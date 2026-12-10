param(
    [Parameter(Mandatory = $true)] [string] $OutputDirectory
)
$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
$target = 'x86_64-pc-windows-msvc'
Push-Location $root
try {
    $json = & cargo metadata --locked --format-version 1 --filter-platform $target
    if ($LASTEXITCODE -ne 0) { throw 'cargo metadata failed' }
    $metadata = $json | ConvertFrom-Json
    $packages = @{}
    foreach ($package in $metadata.packages) { $packages[$package.id] = $package }
    $nodes = @{}
    foreach ($node in $metadata.resolve.nodes) { $nodes[$node.id] = $node }
    $visited = @{}
    $queue = [System.Collections.Generic.Queue[string]]::new()
    $queue.Enqueue($metadata.resolve.root)
    while ($queue.Count -gt 0) {
        $id = $queue.Dequeue()
        if ($visited.ContainsKey($id)) { continue }
        $visited[$id] = $true
        if (-not $nodes.ContainsKey($id)) { throw "Missing resolved node: $id" }
        foreach ($dependency in $nodes[$id].deps) {
            # Include normal and build dependencies, but not test-only dependencies.
            if (@($dependency.dep_kinds | Where-Object { $_.kind -ne 'dev' }).Count -gt 0) {
                $queue.Enqueue($dependency.pkg)
            }
        }
    }
    New-Item -ItemType Directory -Force -Path $OutputDirectory | Out-Null
    $index = [System.Collections.Generic.List[string]]::new()
    $index.Add("# Rust dependency notices`n")
    $index.Add("Generated from Cargo.lock for $target, including normal and build dependencies. The metadata may include packages not present in the finished binary. License expressions are package metadata and do not replace the license texts.`n")
    $missing = [System.Collections.Generic.List[string]]::new()
    foreach ($id in @($visited.Keys | Where-Object { $_ -ne $metadata.resolve.root } | Sort-Object)) {
        $package = $packages[$id]
        if (-not $package) { throw "Missing package metadata: $id" }
        $directory = Split-Path -Parent $package.manifest_path
        $name = "$($package.name)-$($package.version)"
        $destination = Join-Path $OutputDirectory $name
        $files = @(Get-ChildItem -LiteralPath $directory -File -Recurse | Where-Object {
            $_.Name -match '^(?i:licen[cs]e|copying|notice|copyright)([._-].*)?$'
        })
        # REUSE-style packages keep SPDX-named license texts in LICENSES/.
        $licenseDirectory = Join-Path $directory 'LICENSES'
        $directoryLicenses = @()
        if (Test-Path -LiteralPath $licenseDirectory -PathType Container) {
            $directoryLicenses = @(Get-ChildItem -LiteralPath $licenseDirectory -File)
            $files += $directoryLicenses
        }
        if ($package.license_file -and (Test-Path -LiteralPath $package.license_file -PathType Leaf)) {
            $files += Get-Item -LiteralPath $package.license_file
        }
        $files = @($files | Sort-Object FullName -Unique)
        $expression = if ($package.license) { $package.license } else { 'unspecified' }
        $index.Add("## $name`n`nLicense: $expression  `nSource: $($package.source)  `nRepository: $($package.repository)`n")
        $supplement = Join-Path $root "third-party-license-supplements/$name"
        if (Test-Path -LiteralPath $supplement -PathType Container) {
            New-Item -ItemType Directory -Force -Path (Join-Path $destination 'upstream') | Out-Null
            Copy-Item -Path (Join-Path $supplement '*') -Destination (Join-Path $destination 'upstream') -Recurse -Force
            $index.Add("- Supplemental license references: ``$name/upstream/`` (provenance and limitations in SOURCE.txt)")
        }
        if ($name -eq 'mac-0.1.1') {
            $index.Add('- Distribution uses the Apache-2.0 option.')
        }
        if ($name -eq 'zune-inflate-0.2.54') {
            $index.Add('- Distribution uses the Apache-2.0 option for the crate code and includes the libdeflate MIT notice.')
        }
        $rootLicenses = @(Get-ChildItem -LiteralPath $directory -File | Where-Object { $_.Name -match '^(?i:licen[cs]e|copying)([._-].*)?$' })
        if ($package.source -like 'git+https://github.com/aleju03/mania-tracker?rev=*') {
            # These crates share the repository license and the LeoBlack port notice.
            $rootLicenses = @(Get-Item -LiteralPath (Join-Path $directory '../../../../LICENSE'))
            $files += $rootLicenses
            $files += Get-Item -LiteralPath (Join-Path $directory '../../../dan-calc/LICENSE-LEOBLACK')
        }
        if ($rootLicenses.Count -eq 0 -and $directoryLicenses.Count -eq 0 -and -not $package.license_file -and -not (Test-Path -LiteralPath $supplement -PathType Container)) {
            $missing.Add("$name ($expression)")
            $index.Add("No package-level license file was found in the downloaded crate. Obtain and review the applicable license and copyright notice before distribution.`n")
        }
        foreach ($file in $files) {
            $relative = [System.IO.Path]::GetRelativePath($directory, $file.FullName)
            if ($relative.StartsWith('..')) { $relative = $file.Name }
            $output = Join-Path $destination $relative
            New-Item -ItemType Directory -Force -Path (Split-Path -Parent $output) | Out-Null
            Copy-Item -LiteralPath $file.FullName -Destination $output -Force
            $index.Add("- ``$name/$($relative.Replace('\', '/'))``")
        }
        $index.Add('')
    }
    $index | Set-Content -Encoding utf8 -LiteralPath (Join-Path $OutputDirectory 'INDEX.md')
    if ($missing.Count -gt 0) {
        Write-Warning ("Packages without package-level license files: `n" + ($missing -join "`n"))
    }
} finally { Pop-Location }
