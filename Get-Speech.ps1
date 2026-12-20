# Windows PowerShell 5.1+ or PowerShell 7. Only needed for a source checkout.
[CmdletBinding()]
param([ValidateSet('en','de')][string] $Language = 'en')
$ErrorActionPreference = 'Stop'
$ProgressPreference = 'SilentlyContinue'
$destination = Join-Path $PSScriptRoot 'speech'
$model = if ($Language -eq 'en') { 'vosk-model-small-en-us-0.15' } else { 'vosk-model-small-de-0.15' }
$hash = if ($Language -eq 'en') { '30F26242C4EB449F948E42CB302DD7A686CB29A3423A8367F99FF41780942498' } else { 'B7E53C90B1F0A38456F4CD62B366ECD58803CD97CD42B06438E2C131713D5E43' }
if (Test-Path -LiteralPath (Join-Path $destination $model)) {
    throw "Model already present at $destination\$model. No files replaced."
}
$stage = Join-Path ([System.IO.Path]::GetTempPath()) ('OpenDive-' + [guid]::NewGuid().ToString('N'))
New-Item -ItemType Directory -Path $stage | Out-Null
function Get-OpenDiveArchive([string]$Id, [string]$Url, [string]$Sha256) {
    $archive = Join-Path $stage "$Id.zip"
    Invoke-WebRequest -UseBasicParsing -Uri $Url -OutFile $archive -TimeoutSec 240
    if ((Get-FileHash -LiteralPath $archive -Algorithm SHA256).Hash -ne $Sha256) {
        throw "Unexpected SHA256 for $Id. No files installed."
    }
    Expand-Archive -LiteralPath $archive -DestinationPath (Join-Path $stage $Id)
}
try {
    Get-OpenDiveArchive engine 'https://files.pythonhosted.org/packages/c0/4c/deb0861f7da9696f8a255f1731bb73e9412cca29c4b3888a3fcb2a930a59/vosk-0.3.45-py3-none-win_amd64.whl' '6994DDC68556C7E5730C3B6F6BAD13320E3519B13CE3ED2AA25A86724E7C10AC'
    Get-OpenDiveArchive model "https://alphacephei.com/vosk/models/$model.zip" $hash
    $bundle = Join-Path $stage 'speech'
    New-Item -ItemType Directory -Path $bundle | Out-Null
    foreach ($dll in @('libvosk.dll','libwinpthread-1.dll','libgcc_s_seh-1.dll','libstdc++-6.dll')) {
        $new = Join-Path $stage "engine\vosk\$dll"
        $current = Join-Path $destination $dll
        if (Test-Path -LiteralPath $current) {
            if ((Get-FileHash -LiteralPath $current).Hash -ne (Get-FileHash -LiteralPath $new).Hash) {
                throw "Existing $dll differs. No files replaced."
            }
        } else {
            Copy-Item -LiteralPath $new -Destination $bundle
        }
    }
    Copy-Item -LiteralPath (Join-Path $stage "model\$model") -Destination $bundle -Recurse
    if (Test-Path -LiteralPath $destination) {
        Get-ChildItem -LiteralPath $bundle | Copy-Item -Destination $destination -Recurse
    } else {
        Copy-Item -LiteralPath $bundle -Destination $destination -Recurse
    }
    Write-Output "Installed $model in $destination"
} finally {
    $tempRoot = [System.IO.Path]::GetFullPath([System.IO.Path]::GetTempPath()).TrimEnd('\')
    $checked = (Resolve-Path -LiteralPath $stage).Path
    if ((Split-Path -Parent $checked) -eq $tempRoot -and (Split-Path -Leaf $checked) -match '^OpenDive-[0-9a-f]{32}$') {
        Remove-Item -LiteralPath $checked -Recurse -Force
    }
}
