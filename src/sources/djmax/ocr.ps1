$ErrorActionPreference = 'Stop'
[Console]::OutputEncoding = [System.Text.UTF8Encoding]::new($false)
Add-Type -AssemblyName System.Runtime.WindowsRuntime
Add-Type -AssemblyName System.Drawing
Add-Type @'
using System;
using System.Runtime.InteropServices;
public static class DjmaxWindow {
    [DllImport("user32.dll")] public static extern bool SetProcessDPIAware();
    [DllImport("user32.dll")] public static extern IntPtr GetForegroundWindow();
    [DllImport("user32.dll")] public static extern uint GetWindowThreadProcessId(IntPtr window, out uint process);
    [DllImport("user32.dll")] public static extern bool GetClientRect(IntPtr window, out RECT rect);
    [DllImport("user32.dll")] public static extern bool ClientToScreen(IntPtr window, ref POINT point);
    [StructLayout(LayoutKind.Sequential)] public struct RECT { public int Left, Top, Right, Bottom; }
    [StructLayout(LayoutKind.Sequential)] public struct POINT { public int X, Y; }
}
'@
[void][Windows.Storage.StorageFile,Windows.Storage,ContentType=WindowsRuntime]
[void][Windows.Graphics.Imaging.BitmapDecoder,Windows.Foundation,ContentType=WindowsRuntime]
[void][Windows.Media.Ocr.OcrEngine,Windows.Foundation,ContentType=WindowsRuntime]
$asTask = [System.WindowsRuntimeSystemExtensions].GetMethods() | Where-Object { $_.Name -eq 'AsTask' -and $_.IsGenericMethod -and $_.GetParameters().Count -eq 1 -and $_.GetParameters()[0].ParameterType.Name -eq 'IAsyncOperation`1' } | Select-Object -First 1
function Await($operation, $type) {
    $task = $asTask.MakeGenericMethod($type).Invoke($null, @($operation))
    $task.Wait()
    return $task.Result
}
$temporary = $null
try {
    $file = $env:DJMAX_OCR_FILE
    if (!$file) {
        [void][DjmaxWindow]::SetProcessDPIAware()
        $window = [DjmaxWindow]::GetForegroundWindow()
        $pidValue = [uint32]0
        [void][DjmaxWindow]::GetWindowThreadProcessId($window, [ref]$pidValue)
        if (!$pidValue) { return }
        $process = Get-Process -Id $pidValue -ErrorAction SilentlyContinue
        if (!$process -or $process.ProcessName -ine 'DJMAX RESPECT V') { return }
        if ($process.MainModule.FileName -ine $env:DJMAX_EXE) { return }
        $rect = New-Object DjmaxWindow+RECT
        $point = New-Object DjmaxWindow+POINT
        if (![DjmaxWindow]::GetClientRect($window, [ref]$rect) -or ![DjmaxWindow]::ClientToScreen($window, [ref]$point)) { return }
        $width = $rect.Right - $rect.Left; $height = $rect.Bottom - $rect.Top
        if ($width -lt 640 -or $height -lt 360) { return }
        $bitmap = New-Object System.Drawing.Bitmap($width, $height)
        try {
            $graphics = [System.Drawing.Graphics]::FromImage($bitmap)
            try { $graphics.CopyFromScreen($point.X, $point.Y, 0, 0, $bitmap.Size) } finally { $graphics.Dispose() }
            $temporary = [IO.Path]::Combine([IO.Path]::GetTempPath(), [Guid]::NewGuid().ToString() + '.png')
            $bitmap.Save($temporary, [System.Drawing.Imaging.ImageFormat]::Png)
        } finally { $bitmap.Dispose() }
        $file = $temporary
    }
    $storage = Await ([Windows.Storage.StorageFile]::GetFileFromPathAsync($file)) ([Windows.Storage.StorageFile])
    $stream = Await ($storage.OpenAsync([Windows.Storage.FileAccessMode]::Read)) ([Windows.Storage.Streams.IRandomAccessStream])
    try {
        $decoder = Await ([Windows.Graphics.Imaging.BitmapDecoder]::CreateAsync($stream)) ([Windows.Graphics.Imaging.BitmapDecoder])
        $software = Await ($decoder.GetSoftwareBitmapAsync()) ([Windows.Graphics.Imaging.SoftwareBitmap])
        try {
            $profileEngine = [Windows.Media.Ocr.OcrEngine]::TryCreateFromUserProfileLanguages()
            $engine = $profileEngine
            if ($env:RHYTHSTATS_OCR_TEXT_ONLY -eq '1') {
                # K-Shoot's stock result banners, judgement labels and digits use a Latin display font.
                $english = [Windows.Media.Ocr.OcrEngine]::TryCreateFromLanguage([Windows.Globalization.Language,Windows.Globalization,ContentType=WindowsRuntime]::new('en-US'))
                if ($english) { $engine = $english }
            }
            if (!$engine) { throw 'Windows OCR has no installed recognition language.' }
            $result = Await ($engine.RecognizeAsync($software)) ([Windows.Media.Ocr.OcrResult])
            if ($env:RHYTHSTATS_OCR_TEXT_ONLY -eq '1') {
                function Read-Lines($recognition) {
                    $recognition.Lines | ForEach-Object {
                        $words = @($_.Words)
                        if ($words.Count) {
                            $left = ($words | ForEach-Object { $_.BoundingRect.X } | Measure-Object -Minimum).Minimum
                            $top = ($words | ForEach-Object { $_.BoundingRect.Y } | Measure-Object -Minimum).Minimum
                            [PSCustomObject]@{ text = $_.Text; x = $left / $decoder.PixelWidth; y = $top / $decoder.PixelHeight }
                        }
                    }
                }
                $lines = @(Read-Lines $result)
                $native = @()
                if ($profileEngine -and $profileEngine.RecognizerLanguage.LanguageTag -ne $engine.RecognizerLanguage.LanguageTag) {
                    $localized = Await ($profileEngine.RecognizeAsync($software)) ([Windows.Media.Ocr.OcrResult])
                    $native = @(Read-Lines $localized)
                }
                [PSCustomObject]@{ lines = $lines; native_lines = $native; width = $decoder.PixelWidth; height = $decoder.PixelHeight } | ConvertTo-Json -Depth 5 -Compress
                return
            }
            # The small difficulty badge needs its own enlarged OCR pass. The
            # neighboring stars share its color; count only a contiguous prefix.
            $picture = [System.Drawing.Bitmap]::FromFile($file)
            $cropPath = $null
            $difficulty = ''; $mode = ''; $level = 0
            try {
                $sx = $picture.Width / 1920.0; $sy = $picture.Height / 1080.0
                $stripe = $picture.GetPixel([int](62*$sx), [int](40*$sy))
                if ($stripe.G -gt 150 -and $stripe.G -gt $stripe.R*1.3 -and $stripe.G -gt $stripe.B*1.1) { $mode = '4B' }
                elseif ($stripe.R -gt 170 -and $stripe.R -gt $stripe.G*1.15 -and $stripe.G -gt $stripe.B*1.3) { $mode = '6B' }
                elseif ($stripe.B -gt 150 -and $stripe.B -gt $stripe.G*1.15 -and $stripe.B -gt $stripe.R*1.15) { $mode = '8B' }
                $crop = New-Object System.Drawing.Bitmap(400,112)
                try {
                    $g = [System.Drawing.Graphics]::FromImage($crop)
                    try { $g.DrawImage($picture, (New-Object System.Drawing.Rectangle(0,0,400,112)), (New-Object System.Drawing.Rectangle([int](705*$sx),[int](81*$sy),[int](100*$sx),[int](28*$sy))), [System.Drawing.GraphicsUnit]::Pixel) } finally { $g.Dispose() }
                    $cropPath = [IO.Path]::Combine([IO.Path]::GetTempPath(), [Guid]::NewGuid().ToString() + '.png')
                    $crop.Save($cropPath, [System.Drawing.Imaging.ImageFormat]::Png)
                } finally { $crop.Dispose() }
                $cropFile = Await ([Windows.Storage.StorageFile]::GetFileFromPathAsync($cropPath)) ([Windows.Storage.StorageFile])
                $cropStream = Await ($cropFile.OpenAsync([Windows.Storage.FileAccessMode]::Read)) ([Windows.Storage.Streams.IRandomAccessStream])
                try {
                    $cropDecoder = Await ([Windows.Graphics.Imaging.BitmapDecoder]::CreateAsync($cropStream)) ([Windows.Graphics.Imaging.BitmapDecoder])
                    $cropBitmap = Await ($cropDecoder.GetSoftwareBitmapAsync()) ([Windows.Graphics.Imaging.SoftwareBitmap])
                    try { $difficulty = (Await ($engine.RecognizeAsync($cropBitmap)) ([Windows.Media.Ocr.OcrResult])).Text.Trim().ToUpperInvariant().Replace(' ','') } finally { $cropBitmap.Dispose() }
                } finally { $cropStream.Dispose() }
                if ($difficulty -eq 'MAXIMUM') { $difficulty = 'MX' }
                if ($difficulty -eq 'HARD') { $difficulty = 'HD' }
                if ($difficulty -eq 'NORMAL') { $difficulty = 'NM' }
                if ($difficulty -in @('SC','MX')) {
                    for ($i=0; $i -lt 15; $i++) {
                        $matches = 0
                        for ($dx=0; $dx -lt 20; $dx+=2) { for ($dy=0; $dy -lt 22; $dy+=2) {
                            $p = $picture.GetPixel([int]((814 + 27*$i + $dx)*$sx), [int]((83+$dy)*$sy))
                            $scColor = ($p.R -gt 110 -and $p.B -gt 80 -and $p.G -lt $p.R*0.65 -and $p.G -lt $p.B*0.65) -or ($p.B -gt 150 -and $p.B -gt $p.R*2 -and $p.B -gt $p.G*1.4)
                            $mxColor = $p.R -gt 160 -and $p.R -gt $p.B*1.4 -and ($p.G -gt 50 -or $p.B -gt 40)
                            if (($difficulty -eq 'SC' -and $scColor) -or ($difficulty -eq 'MX' -and $mxColor)) { $matches++ }
                        } }
                        if ($matches -lt 4) { break }; $level++
                    }
                } elseif ($difficulty -notin @('NM','HD','MX')) { $difficulty = '' }
            } finally { $picture.Dispose(); if ($cropPath) { Remove-Item -LiteralPath $cropPath -Force -ErrorAction SilentlyContinue } }
            $lines = @($result.Lines | ForEach-Object {
                $words = @($_.Words)
                if ($words.Count) {
                    $left = ($words | ForEach-Object { $_.BoundingRect.X } | Measure-Object -Minimum).Minimum
                    $top = ($words | ForEach-Object { $_.BoundingRect.Y } | Measure-Object -Minimum).Minimum
                    [PSCustomObject]@{ text = $_.Text; x = $left / $decoder.PixelWidth; y = $top / $decoder.PixelHeight }
                }
            })
            [PSCustomObject]@{ lines = $lines; mode = $mode; difficulty = $difficulty; level = $level } | ConvertTo-Json -Depth 5 -Compress
        } finally { $software.Dispose() }
    } finally { $stream.Dispose() }
} finally { if ($temporary) { Remove-Item -LiteralPath $temporary -Force -ErrorAction SilentlyContinue } }
