# Run from a checkout or next to the release binaries. No models are downloaded.
[CmdletBinding()]
param(
    [ValidateSet('App','Connected','Benchmark','Indexed','External','VoiceBenchmark','Smoke')]
    [string] $Mode = 'App',
    [ValidateRange(1,1000)][int] $Count = 60,
    [ValidateRange(1024,65535)][int] $Port = 11556,
    [string] $Weights = (Join-Path $env:USERPROFILE '.lmstudio\.internal\bundled-models\nomic-ai\nomic-embed-text-v1.5-GGUF\nomic-embed-text-v1.5.Q4_K_M.gguf'),
    [string] $Store = (Join-Path $PSScriptRoot 'target\models')
)
$ErrorActionPreference = 'Stop'
$root = $PSScriptRoot
if (-not (Test-Path -LiteralPath (Join-Path $root 'opendive.exe'))) {
    $root = Join-Path $root 'target\release'
}
$app = Join-Path $root 'opendive.exe'
$bench = Join-Path $root 'latency.exe'
$exe = if ($Mode -in 'App','Connected','Smoke') { $app } else { $bench }
if (-not (Test-Path -LiteralPath $exe -PathType Leaf)) { throw "Missing $exe. Build with cargo build --release --locked or place the script beside the executables." }
if ($Mode -in 'App','Connected','Smoke') {
    $runMode = @{ App = '--private'; Connected = '--connected'; Smoke = '--smoke' }
    & $app $runMode[$Mode] | Out-Null
    if ($LASTEXITCODE -ne 0) { throw "OpenDive exited with code $LASTEXITCODE" }
    return
}
$ollama = (Get-Command ollama.exe -CommandType Application -ErrorAction Stop | Select-Object -First 1).Source
$base = "http://127.0.0.1:$Port"
$model = 'opendive-embed'
$vars = @{
    OLLAMA_HOST = "127.0.0.1:$Port"
    OLLAMA_MODELS = [IO.Path]::GetFullPath($Store)
    OLLAMA_NO_CLOUD = '1'
    OPENDIVE_EMBED_PORT = "$Port"
    OPENDIVE_EMBED_MODEL = $model
}
$old = @{}
$server = $null
$timer = [Diagnostics.Stopwatch]::StartNew()
try {
    foreach ($key in $vars.Keys) {
        $old[$key] = [Environment]::GetEnvironmentVariable($key,'Process')
        [Environment]::SetEnvironmentVariable($key,$vars[$key],'Process')
    }
    $probe = [Net.Sockets.TcpClient]::new()
    try {
        try { $probe.Connect('127.0.0.1',$Port) } catch [Net.Sockets.SocketException] {}
        if ($probe.Connected) { throw "Port $Port is busy. Use -Port with another local port." }
    } finally { $probe.Dispose() }
    $null = [IO.Directory]::CreateDirectory($vars.OLLAMA_MODELS)
    $server = Start-Process -FilePath $ollama -ArgumentList 'serve' -PassThru -WindowStyle Hidden
    $tags = $null
    for ($i=0; $i -lt 100; $i++) {
        Start-Sleep -Milliseconds 100
        if ($server.HasExited) { throw "Ollama exited before startup. Check port $Port." }
        try {
            $tags = Invoke-RestMethod -Uri "$base/api/tags" -TimeoutSec 2 -MaximumRedirection 0
            break
        } catch { }
    }
    if ($null -eq $tags -or $server.HasExited) { throw 'Local Ollama did not start.' }
    if ($tags.models.name -notcontains ($model + ':latest') -and $tags.models.name -notcontains $model) {
        if (-not (Test-Path -LiteralPath $Weights -PathType Leaf)) {
            throw 'No local GGUF found. Pass -Weights with a local Nomic Embed Text v1.5 GGUF. For exact labels you can start opendive.exe directly.'
        }
        $gguf = (Get-Item -LiteralPath $Weights).FullName
        if ([IO.Path]::GetExtension($gguf) -ne '.gguf' -or $gguf -match '[\r\n"]') { throw 'Invalid GGUF path.' }
        $recipe = Join-Path $vars.OLLAMA_MODELS 'Modelfile.opendive'
        [IO.File]::WriteAllText($recipe, ('FROM "' + $gguf + '"'), [Text.UTF8Encoding]::new($false))
        & $ollama create $model -f $recipe
        if ($LASTEXITCODE -ne 0) { throw 'Could not load the local GGUF into Ollama.' }
    }
    $body = @{model=$model;input=@('search_query: warm up','search_document: Opendive');keep_alive='10m';options=@{num_gpu=0;num_thread=6}} | ConvertTo-Json -Depth 4 -Compress
    $warm = Invoke-RestMethod -Uri "$base/api/embed" -Method Post -Body $body -ContentType 'application/json' -MaximumRedirection 0 -TimeoutSec 60
    if ($warm.embeddings.Count -ne 2) { throw 'Embedding model did not return two vectors.' }
    Write-Host ("Local model ready in {0} ms." -f $timer.ElapsedMilliseconds)
    switch ($Mode) {
        'Benchmark' { & $bench desktop $Count }
        'Indexed' { & $bench indexed $Count }
        'External' { & $bench external $Count }
        'VoiceBenchmark' { & $bench speak }
    }
    if ($LASTEXITCODE -ne 0) { throw "Opendive exited with code $LASTEXITCODE" }
} finally {
    if ($null -ne $server -and -not $server.HasExited) { $server.Kill(); $null=$server.WaitForExit(3000) }
    foreach ($key in $old.Keys) { [Environment]::SetEnvironmentVariable($key,$old[$key],'Process') }
}
