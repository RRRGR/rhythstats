param([Parameter(Mandatory = $true)] [string[]] $Archives)

$ErrorActionPreference = 'Stop'
$previousDataDir = $env:RHYTHSTATS_DATA_DIR
$stage = Join-Path ([IO.Path]::GetTempPath()) ('rhythstats-smoke-' + [guid]::NewGuid().ToString('N'))
New-Item -ItemType Directory -Path $stage | Out-Null
try {
    $i = 0
    foreach ($archive in $Archives) {
        $i++
        $package = Join-Path $stage "package-$i"
        $data = Join-Path $stage "data-$i"
        Expand-Archive -LiteralPath $archive -DestinationPath $package
        New-Item -ItemType Directory -Path $data | Out-Null
        # Avoid discovering or reading any games installed on the runner.
        '{}' | Set-Content -Encoding utf8 -LiteralPath (Join-Path $data 'config.json')
        $env:RHYTHSTATS_DATA_DIR = $data
        $executable = Join-Path $package 'RhythStats/rhythstats.exe'
        if (!(Test-Path -LiteralPath $executable -PathType Leaf)) { throw "Missing executable in $archive" }
        $process = Start-Process -FilePath $executable -WorkingDirectory (Split-Path -Parent $executable) -PassThru
        try {
            $deadline = [DateTime]::UtcNow.AddSeconds(45)
            $database = Join-Path $data 'records.sqlite3'
            while (!(Test-Path -LiteralPath $database -PathType Leaf)) {
                $process.Refresh()
                if ($process.HasExited) { throw "Application exited before initialization: $archive (exit $($process.ExitCode))" }
                if ([DateTime]::UtcNow -ge $deadline) { throw "Application did not initialize within 45 seconds: $archive" }
                Start-Sleep -Milliseconds 500
            }
            $process.Refresh()
            if ($process.HasExited) { throw "Application exited during initialization: $archive (exit $($process.ExitCode))" }
            Write-Output "Started and initialized $archive"
        } finally {
            $process.Refresh()
            if (!$process.HasExited) { Stop-Process -Id $process.Id -Force; $process.WaitForExit() }
            $process.Dispose()
        }
    }
} finally {
    $env:RHYTHSTATS_DATA_DIR = $previousDataDir
    $tempRoot = [IO.Path]::GetFullPath([IO.Path]::GetTempPath()).TrimEnd('\','/')
    if ([IO.Path]::GetDirectoryName([IO.Path]::GetFullPath($stage)) -eq $tempRoot -and
        [IO.Path]::GetFileName($stage) -match '^rhythstats-smoke-[0-9a-f]{32}$') {
        Remove-Item -LiteralPath $stage -Recurse -Force
    }
}
