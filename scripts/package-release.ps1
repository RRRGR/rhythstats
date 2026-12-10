[CmdletBinding()]
param(
    [Parameter(Mandatory = $true)]
    [string]$Binary,
    [string]$HelperZip,
    [string]$Tag,
    [string]$OutputDirectory = (Join-Path $PSScriptRoot '../dist')
)

$ErrorActionPreference = 'Stop'
$root = (Resolve-Path (Join-Path $PSScriptRoot '..')).Path
$binaryPath = (Resolve-Path -LiteralPath $Binary).Path
& (Join-Path $PSScriptRoot 'check-release-imports.ps1') -Binary $binaryPath
$manifest = Get-Content -Raw (Join-Path $root 'Cargo.toml')
if ($manifest -notmatch '(?m)^version\s*=\s*"([^"]+)"\s*$') { throw 'Package version missing from Cargo.toml.' }
$versionTag = 'v' + $Matches[1]
if ($Tag -and $Tag -cne $versionTag) { throw "Tag $Tag does not match Cargo version $versionTag." }
$helperVersion = 'v.2.0.7'
$helperHash = '0a606c9dc7026bf356e9d086b12fbce64495898cc62f52da8cef6db31e0d33d9'
$helperUrl = "https://github.com/dj-kata/sdvx_helper/releases/download/$helperVersion/sdvx_helper.zip"
$out = [IO.Path]::GetFullPath($OutputDirectory)
[IO.Directory]::CreateDirectory($out) | Out-Null
$stage = Join-Path ([IO.Path]::GetTempPath()) ("rhythstats-release-" + [guid]::NewGuid().ToString('N'))
[IO.Directory]::CreateDirectory($stage) | Out-Null
Add-Type -AssemblyName System.IO.Compression.FileSystem
try {
    if (!$HelperZip) {
        $HelperZip = Join-Path $stage 'sdvx_helper.zip'
        Invoke-WebRequest -Uri $helperUrl -OutFile $HelperZip -UseBasicParsing
    }
    if ((Get-FileHash -LiteralPath $HelperZip -Algorithm SHA256).Hash -ne $helperHash) {
        throw "sdvx_helper $helperVersion SHA-256 mismatch."
    }

    $package = Join-Path $stage 'RhythStats'
    [IO.Directory]::CreateDirectory((Join-Path $package 'data/sdvx')) | Out-Null
    [IO.Directory]::CreateDirectory((Join-Path $package 'data/oraja')) | Out-Null
    Copy-Item -LiteralPath $binaryPath -Destination (Join-Path $package 'rhythstats.exe')
    foreach ($file in @('README.md', 'README.ja.md', 'LICENSE', 'THIRD_PARTY_NOTICES.md', 'data/sdvx-stream.example.json', 'data/oraja-stream.example.json', 'data/oraja/WALKURE-LICENSE')) {
        Copy-Item -LiteralPath (Join-Path $root $file) -Destination (Join-Path $package $file)
    }
    foreach ($file in @('LICENSE', 'README.md')) {
        Copy-Item -LiteralPath (Join-Path $root "data/sdvx/$file") -Destination (Join-Path $package "data/sdvx/$file")
    }

    & (Join-Path $PSScriptRoot 'generate-dependency-notices.ps1') -OutputDirectory (Join-Path $package 'dependency-notices')

    $standard = Join-Path $out "RhythStats-$versionTag.zip"
    $bundled = Join-Path $out "RhythStats-$versionTag-with-sdvx_helper.zip"
    $standardTemp = Join-Path $stage 'standard.zip'
    $bundledTemp = Join-Path $stage 'bundled.zip'
    [IO.Compression.ZipFile]::CreateFromDirectory($package, $standardTemp, [IO.Compression.CompressionLevel]::Fastest, $true)

    # The pinned upstream archive contains the sdvx_helper directory and its licenses.
    [IO.Compression.ZipFile]::ExtractToDirectory((Resolve-Path -LiteralPath $HelperZip).Path, $package)
    foreach ($file in @('sdvx_helper/sdvx_helper.exe', 'sdvx_helper/LICENSE', 'sdvx_helper/frozen_application_license.txt')) {
        if (!(Test-Path -LiteralPath (Join-Path $package $file) -PathType Leaf)) {
            throw "Missing $file from upstream archive."
        }
    }
    [IO.Compression.ZipFile]::CreateFromDirectory($package, $bundledTemp, [IO.Compression.CompressionLevel]::Fastest, $true)
    Copy-Item -LiteralPath $standardTemp -Destination $standard -Force
    Copy-Item -LiteralPath $bundledTemp -Destination $bundled -Force
    Write-Output $standard, $bundled
} finally {
    $tempRoot = [IO.Path]::GetFullPath([IO.Path]::GetTempPath()).TrimEnd('\','/')
    if ([IO.Path]::GetDirectoryName([IO.Path]::GetFullPath($stage)) -eq $tempRoot -and
        [IO.Path]::GetFileName($stage) -match '^rhythstats-release-[0-9a-f]{32}$') {
        Remove-Item -LiteralPath $stage -Recurse -Force
    }
}
