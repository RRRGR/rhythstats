$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName System.Drawing
Add-Type -AssemblyName System.Windows.Forms
$reader = New-Object System.IO.StreamReader([Console]::OpenStandardInput(), [System.Text.Encoding]::UTF8)
$data = $reader.ReadToEnd() | ConvertFrom-Json
$measureBitmap = New-Object System.Drawing.Bitmap(1, 1)
$measureGraphics = [System.Drawing.Graphics]::FromImage($measureBitmap)
$small = New-Object System.Drawing.Font($data.font, 10)
function LampLabelLines($lamps) {
    $lines = 1
    $used = 0.0
    foreach ($lamp in $lamps) {
        $width = [Math]::Min(350, [Math]::Ceiling($measureGraphics.MeasureString($lamp.label, $small).Width) + 20)
        if ($used -gt 0 -and $used + $width -gt 350) { $lines++; $used = 0 }
        $used += $width
    }
    return $lines
}
function StatsRowHeight($row) {
    $lines = 1
    foreach ($cell in $row.cells) { $lines = [Math]::Max($lines, @($cell -split "`n").Count) }
    $height = 20 + 20 * $lines
    if (-not $row.detail -and @($row.lamps).Count -gt 0) {
        $height = [Math]::Max($height, 38 + 20 * (LampLabelLines $row.lamps))
    }
    return $height
}
$height = 152
if ($null -ne $data.stats_rows) {
    foreach ($r in $data.stats_rows) {
        $height += StatsRowHeight $r
    }
    if (@($data.stats_rows).Count -eq 0) { $height += 55 }
}
else {
$lastSection = ''
foreach ($r in $data.rows) {
    if ($r.section -and $r.section -ne $lastSection) { $height += 36; $lastSection = $r.section }
    $height += 86
}
if (@($data.rows).Count -eq 0) { $height += 55 }
}
if ($height -gt 30000) { throw 'The table is too long to create a single image.' }
$bmp = New-Object System.Drawing.Bitmap(1200, $height)
$g = [System.Drawing.Graphics]::FromImage($bmp)
$g.TextRenderingHint = [System.Drawing.Text.TextRenderingHint]::AntiAliasGridFit
function ThemeColor([int]$rgb) {
    [System.Drawing.Color]::FromArgb(255, [System.Drawing.Color]::FromArgb($rgb))
}
$g.Clear((ThemeColor $data.palette.background))
$foreground = New-Object System.Drawing.SolidBrush((ThemeColor $data.palette.text))
$muted = New-Object System.Drawing.SolidBrush((ThemeColor $data.palette.muted))
$panel = New-Object System.Drawing.SolidBrush((ThemeColor $data.palette.panel))
$line = New-Object System.Drawing.Pen((ThemeColor $data.palette.line))
$normal = New-Object System.Drawing.Font($data.font, 12)
$highlightFont = New-Object System.Drawing.Font($data.font, 26, [System.Drawing.FontStyle]::Bold)
$bold = New-Object System.Drawing.Font($data.font, 19, [System.Drawing.FontStyle]::Bold)
$fmt = New-Object System.Drawing.StringFormat
$fmt.Trimming = [System.Drawing.StringTrimming]::EllipsisCharacter
$fmt.FormatFlags = [System.Drawing.StringFormatFlags]::NoWrap
function Draw([string]$text, $font, $brush, [float]$x, [float]$y, [float]$w, [float]$h) {
    $g.DrawString($text, $font, $brush, (New-Object System.Drawing.RectangleF($x, $y, $w, $h)), $fmt)
}
$titleWidth = 1150
if ($null -ne $data.input_highlight) {
    $titleWidth = 790
    $g.FillRectangle($panel, 840, 12, 344, 72)
    $g.DrawRectangle($line, 840, 12, 343, 71)
    Draw $data.input_highlight.label $small $muted 858 18 308 18
    Draw $data.input_highlight.value $highlightFont $foreground 858 36 308 38
}
Draw $data.title $bold $foreground 24 18 $titleWidth 40
$subtitleLines = @($data.subtitle -split "`n", 2)
if ($subtitleLines.Count -gt 1) {
    Draw $subtitleLines[0] $small $muted 24 53 $titleWidth 21
    Draw $subtitleLines[1] $small $muted 24 73 $titleWidth 21
} else {
    Draw $data.subtitle $small $muted 24 61 $titleWidth 24
}
$g.FillRectangle($panel, 16, 96, 1168, $height - 112)
if ($null -ne $data.stats_rows) {
    $x = @(24, 465, 635, 815)
    $widths = @(425, 155, 165, 350)
    for ($i = 0; $i -lt 4; $i++) { Draw $data.headers[$i] $small $muted $x[$i] 108 $widths[$i] 22 }
    $y = 140
    foreach ($r in $data.stats_rows) {
        $rowHeight = StatsRowHeight $r
        $g.DrawLine($line, 24, $y, 1176, $y)
        for ($i = 0; $i -lt 4; $i++) {
            $textX = $x[$i]
            if ($r.detail -and $i -eq 0) { $textX += 16 }
            $lineY = $y + 8
            foreach ($part in ($r.cells[$i] -split "`n")) {
                Draw $part $small $foreground $textX $lineY ($widths[$i] - ($textX - $x[$i])) 20
                $lineY += 20
            }
        }
        if (-not $r.detail -and @($r.lamps).Count -gt 0) {
            $total = ($r.lamps | Measure-Object -Property count -Sum).Sum
            $left = 815.0
            $cumulative = 0
            foreach ($lamp in $r.lamps) {
                $cumulative += $lamp.count
                $right = 815.0 + 350.0 * $cumulative / $total
                $brush = New-Object System.Drawing.SolidBrush([System.Drawing.Color]::FromArgb(255, ($lamp.color -shr 16) -band 255, ($lamp.color -shr 8) -band 255, $lamp.color -band 255))
                $g.FillRectangle($brush, [float]$left, [float]($y + 8), [float]($right - $left), [float]9)
                $brush.Dispose()
                $left = $right
            }
            $labelX = 815.0
            $labelY = $y + 25
            foreach ($lamp in $r.lamps) {
                $labelWidth = [Math]::Min(350, [Math]::Ceiling($measureGraphics.MeasureString($lamp.label, $small).Width) + 20)
                if ($labelX -gt 815 -and $labelX + $labelWidth -gt 1165) { $labelX = 815.0; $labelY += 20 }
                $brush = New-Object System.Drawing.SolidBrush([System.Drawing.Color]::FromArgb(255, ($lamp.color -shr 16) -band 255, ($lamp.color -shr 8) -band 255, $lamp.color -band 255))
                $g.FillRectangle($brush, [float]$labelX, [float]($labelY + 5), [float]8, [float]8)
                $brush.Dispose()
                Draw $lamp.label $small $muted ($labelX + 12) $labelY ($labelWidth - 12) 20
                $labelX += $labelWidth
            }
        }
        $y += $rowHeight
    }
    if (@($data.stats_rows).Count -eq 0) { Draw $data.empty $normal $muted 24 $y 1100 30 }
}
else {
Draw $data.headers[0] $small $muted 24 108 65 22
Draw $data.headers[1] $small $muted 90 108 150 22
Draw $data.headers[2] $small $muted 250 108 94 22
Draw $data.headers[7] $small $muted 347 108 62 22
Draw $data.headers[3] $small $muted 410 108 320 22
Draw $data.headers[4] $small $muted 745 108 130 22
Draw $data.headers[5] $small $muted 885 108 150 22
Draw $data.headers[6] $small $muted 1045 108 130 22
$y = 140
$lastSection = ''
foreach ($r in $data.rows) {
    if ($r.section -and $r.section -ne $lastSection) {
        Draw $r.section $normal $foreground 24 $y 1100 28
        $y += 36
        $lastSection = $r.section
    }
    $g.DrawLine($line, 24, $y, 1176, $y)
    $timeY = $y + 8
    foreach ($part in ($r.time -split "`n")) {
        Draw $part $small $muted 24 $timeY 65 22
        $timeY += 20
    }
    Draw $r.game $small $muted 90 ($y+8) 150 40
    Draw $r.level $small $muted 250 ($y+8) 94 22
    Draw $r.keys $small $muted 347 ($y+8) 62 22
    Draw $r.title $normal $foreground 410 ($y+6) 320 24
    Draw $r.metadata $small $muted 410 ($y+30) 320 20
    Draw $r.options $small $muted 410 ($y+50) 320 20
    Draw $r.score $normal $foreground 745 ($y+8) 130 24
    $changeY = $y+33
    if ($r.accuracy) { Draw $r.accuracy $small $muted 745 $changeY 130 20; $changeY += 20 }
    Draw $r.score_change $small $muted 745 $changeY 130 32
    Draw $r.lamp $small $foreground 885 ($y+8) 150 24
    Draw $r.lamp_change $small $muted 885 ($y+33) 150 40
    Draw $r.misses $normal $foreground 1045 ($y+8) 130 24
    Draw $r.misses_change $small $muted 1045 ($y+33) 130 40
    $y += 86
}
if (@($data.rows).Count -eq 0) { Draw $data.empty $normal $muted 24 $y 1100 30 }
}
if ($data.copy) { [System.Windows.Forms.Clipboard]::SetImage($bmp) } else { $bmp.Save($data.path, [System.Drawing.Imaging.ImageFormat]::Png) }
$g.Dispose(); $bmp.Dispose(); $foreground.Dispose(); $muted.Dispose(); $panel.Dispose(); $line.Dispose(); $normal.Dispose(); $small.Dispose(); $highlightFont.Dispose(); $bold.Dispose(); $fmt.Dispose(); $measureGraphics.Dispose(); $measureBitmap.Dispose()
[Console]::Out.Write('ok')

