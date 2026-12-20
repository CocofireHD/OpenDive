# Windows x64, Windows PowerShell 5.1+ or PowerShell 7
[CmdletBinding()]
param([switch]$RuntimeOnly)
$ErrorActionPreference = 'Stop'
$ProgressPreference = 'SilentlyContinue'
$base = Join-Path $PSScriptRoot 'speech'
if (!$RuntimeOnly -and !(Test-Path -LiteralPath (Join-Path $base 'vosk-model-small-de-0.15') -PathType Container) -and
    !(Test-Path -LiteralPath (Join-Path $base 'vosk-model-small-en-us-0.15') -PathType Container)) {
    throw 'Install the streaming speech pack with Get-Speech.ps1 first.'
}
$pack = if ($RuntimeOnly) { 'runtime' } else { 'full' }
$destination = Join-Path $base $pack
if (Test-Path -LiteralPath $destination) { throw "speech/$pack already exists. No files replaced." }
$stage = Join-Path $base ('full-' + [guid]::NewGuid().ToString('N'))
$files = Join-Path $stage 'full'
New-Item -ItemType Directory -Path $files | Out-Null
function Get-OpenDiveAsset([string]$Url,[string]$Path,[string]$Digest) {
    Invoke-WebRequest -UseBasicParsing -Uri $Url -OutFile $Path -TimeoutSec 1200
    if ((Get-FileHash -LiteralPath $Path -Algorithm SHA256).Hash -ne $Digest) {
        throw "Unexpected SHA256 for $Path. No files installed."
    }
}
try {
    $repo = 'https://huggingface.co/ggml-org/cohere-transcribe-2.0-GGUF/resolve/85835b317ef5a84e574b0fc0bce3e9bb11880f84'
    $llama = 'https://github.com/ggml-org/llama.cpp/releases/download/b13504/llama-b13504-bin-win-vulkan-x64.zip'
    $zip = Join-Path $stage 'runtime.zip'
    Get-OpenDiveAsset $llama $zip 'f3901a2d52d93a5f22b30925da3c676938cd695b7c7534fba349d97ea161a608'
    Get-OpenDiveAsset 'https://raw.githubusercontent.com/ggml-org/llama.cpp/b13504/LICENSE' (Join-Path $files 'LLAMA-LICENSE.txt') '94f29bbed6a22c35b992c5c6ebf0e7c92f13b836b90f36f461c9cf2f0f1d010d'
    if (!$RuntimeOnly) {
        Get-OpenDiveAsset 'https://huggingface.co/gn64/cohere-transcribe-2-2b-onnx-int8/resolve/dea20293acc6bc8190b7c63c2a2eeb5ef0478627/LICENSE' (Join-Path $files 'MODEL-LICENSE.txt') '4458503dd48e88c4e0b945fb252a08b93c40ec757309b8ffa7c594dfa1e35104'
    }
    Expand-Archive -LiteralPath $zip -DestinationPath (Join-Path $files 'bin')
    if (!(Test-Path -LiteralPath (Join-Path $files 'bin\llama-server.exe'))) { throw 'Missing runtime.' }
    if ($RuntimeOnly) {
        [IO.Directory]::Move($files, $destination)
        Write-Output 'llama.cpp installed. Restart OpenDive to use local GGUF weights.'
        return
    }
    $decoder = 'cohere-transcribe-2.0-Q8_0.gguf'
    $encoder = 'mmproj-cohere-transcribe-2.0-Q8_0.gguf'
    Get-OpenDiveAsset "$repo/$decoder" (Join-Path $files $decoder) 'b23eb2c2005438a5650886205076d1028e90c2a79c3cdd7f8ccb398ec9b5b477'
    Get-OpenDiveAsset "$repo/$encoder" (Join-Path $files $encoder) '26e7375fee38355261599fce1c478c05e1ef2e90008760121f7dfcf0a49848f0'
    [IO.Directory]::Move($files, $destination)
    Write-Output 'Cohere Transcribe 2 (2B) installed. Restart OpenDive. Choose GPU or CPU in settings.'
} finally {
    $parent = (Resolve-Path -LiteralPath $base).Path
    $resolved = (Resolve-Path -LiteralPath $stage).Path
    if ([IO.Path]::GetDirectoryName($resolved) -eq $parent -and [IO.Path]::GetFileName($resolved) -match '^full-[0-9a-f]{32}$') {
        Remove-Item -LiteralPath $resolved -Recurse -Force
    }
}
