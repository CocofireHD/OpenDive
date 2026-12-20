# Windows x64, Windows PowerShell 5.1+ or PowerShell 7
[CmdletBinding()]
param()
$ErrorActionPreference = 'Stop'
$ProgressPreference = 'SilentlyContinue'
$base = Join-Path $PSScriptRoot 'speech'
if (!(Test-Path -LiteralPath (Join-Path $base 'vosk-model-small-de-0.15') -PathType Container) -and
    !(Test-Path -LiteralPath (Join-Path $base 'vosk-model-small-en-us-0.15') -PathType Container)) {
    throw 'Install the streaming speech pack with Get-Speech.ps1 first.'
}
$destination = Join-Path $base 'cohere'
if (Test-Path -LiteralPath $destination) { throw 'speech/cohere already exists. No files replaced.' }
$stage = Join-Path $base ('nano-' + [guid]::NewGuid().ToString('N'))
$files = Join-Path $stage 'cohere'
New-Item -ItemType Directory -Path $files | Out-Null
function Get-OpenDiveAsset([string]$Url,[string]$Path,[string]$Digest) {
    Invoke-WebRequest -UseBasicParsing -Uri $Url -OutFile $Path -TimeoutSec 1200
    if ((Get-FileHash -LiteralPath $Path -Algorithm SHA256).Hash -ne $Digest) {
        throw "Unexpected SHA256 for $Path. No files installed."
    }
}
try {
    $repo = 'https://huggingface.co/gn64/cohere-transcribe-2-nano-onnx-int8/resolve/d8df1420ce818b73c4c422eed4074c93d58f7c46'
    Get-OpenDiveAsset "$repo/LICENSE" (Join-Path $files 'MODEL-LICENSE.txt') '4458503DD48E88C4E0B945FB252A08B93C40EC757309B8FFA7C594DFA1E35104'
    Get-OpenDiveAsset "$repo/cohere-transcribe-2-nano.int8.onnx" (Join-Path $files 'nano.onnx') '74a9968c0c22901cf722f6ed9db641baa3e9023f4b00e04a88fee9fb99823524'
    $wheel = Join-Path $stage 'ort.zip'
    Get-OpenDiveAsset 'https://files.pythonhosted.org/packages/6f/ee/a776ccc71ba54de3739c20c7c815d9695c55db1d08e2b3c621452676c23f/onnxruntime-1.32.0-cp313-cp313-win_amd64.whl' $wheel 'c7f9aa98036ba2a47aa041a4a8c6d0a1f7bfe1bde44c131dcd15ce334f2f148d'
    Expand-Archive -LiteralPath $wheel -DestinationPath (Join-Path $stage 'ort')
    foreach ($asset in 'LICENSE','ThirdPartyNotices.txt','capi\onnxruntime.dll','capi\onnxruntime_providers_shared.dll') {
        Copy-Item -LiteralPath (Join-Path $stage "ort\onnxruntime\$asset") -Destination $files
    }
    [IO.Directory]::Move($files, $destination)
    Write-Output 'Cohere Transcribe 2 Nano installed. Restart OpenDive.'
} finally {
    $parent = (Resolve-Path -LiteralPath $base).Path
    $resolved = (Resolve-Path -LiteralPath $stage).Path
    if ([IO.Path]::GetDirectoryName($resolved) -eq $parent -and [IO.Path]::GetFileName($resolved) -match '^nano-[0-9a-f]{32}$') {
        Remove-Item -LiteralPath $resolved -Recurse -Force
    }
}
