param([Parameter(Mandatory = $true)] [string] $Binary)

# Inspect the executable itself: a build flag alone does not guarantee that all
# native dependencies use the static MSVC runtime.
$ErrorActionPreference = 'Stop'
$stream = [IO.File]::OpenRead((Resolve-Path -LiteralPath $Binary).Path)
$reader = [IO.BinaryReader]::new($stream)
try {
    $stream.Position = 0x3c
    $peOffset = $reader.ReadUInt32()
    $stream.Position = $peOffset
    if ($reader.ReadUInt32() -ne 0x4550 -or $reader.ReadUInt16() -ne 0x8664) {
        throw 'Expected an x64 Windows PE executable.'
    }
    $sectionCount = $reader.ReadUInt16()
    $stream.Position = $peOffset + 20
    $optionalSize = $reader.ReadUInt16()
    $optionalOffset = $peOffset + 24
    $stream.Position = $optionalOffset
    if ($reader.ReadUInt16() -ne 0x20b) { throw 'Expected a PE32+ optional header.' }
    $stream.Position = $optionalOffset + 120 # Import table directory in PE32+
    $importRva = $reader.ReadUInt32()
    $importSize = $reader.ReadUInt32()
    if (!$importRva -or !$importSize) { throw 'PE import table is missing.' }
    $sections = @()
    $stream.Position = $optionalOffset + $optionalSize
    for ($i = 0; $i -lt $sectionCount; $i++) {
        $start = $stream.Position
        $stream.Position = $start + 8
        $virtualSize = $reader.ReadUInt32()
        $virtualAddress = $reader.ReadUInt32()
        $rawSize = $reader.ReadUInt32()
        $rawOffset = $reader.ReadUInt32()
        $sections += @{ Address = $virtualAddress; Size = $rawSize; Offset = $rawOffset }
        $stream.Position = $start + 40
    }
    function Resolve-Rva([uint32] $Rva) {
        foreach ($section in $sections) {
            if ($Rva -ge $section.Address -and [uint64]$Rva -lt ([uint64]$section.Address + $section.Size)) {
                return [long]$section.Offset + ($Rva - $section.Address)
            }
        }
        throw "PE RVA $Rva is outside the file-backed sections."
    }
    $imports = @()
    for ($offset = 0; $offset + 20 -le $importSize; $offset += 20) {
        $stream.Position = (Resolve-Rva $importRva) + $offset
        $lookup = $reader.ReadUInt32()
        $reader.ReadUInt32() | Out-Null
        $reader.ReadUInt32() | Out-Null
        $nameRva = $reader.ReadUInt32()
        $address = $reader.ReadUInt32()
        if (!$lookup -and !$nameRva -and !$address) { break }
        if (!$nameRva) { throw 'Invalid PE import descriptor.' }
        $stream.Position = Resolve-Rva $nameRva
        $bytes = [Collections.Generic.List[byte]]::new()
        while (($byte = $reader.ReadByte()) -ne 0) {
            $bytes.Add($byte)
            if ($bytes.Count -gt 255) { throw 'Invalid PE import name.' }
        }
        $imports += [Text.Encoding]::ASCII.GetString($bytes.ToArray())
    }
    $runtimeImports = @($imports | Where-Object { $_ -match '^(vcruntime|msvcp|msvcr|concrt)\d.*\.dll$' })
    if ($runtimeImports.Count) { throw "Executable depends on a redistributable MSVC runtime: $($runtimeImports -join ', ')" }
    Write-Output "Verified x64 executable has no direct MSVC redistributable runtime imports."
} finally {
    $reader.Dispose()
    $stream.Dispose()
}
