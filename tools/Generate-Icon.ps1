<#
.SYNOPSIS
  Generates blood/app/assets/App.ico (embedded in the exe and used by the tray): a graphite rounded square, a ring outline and a mint (#3EE6C1) pulse.
  Sizes 16, 24, 32, 48, 64, 128 and 256, PNG-compressed.
#>
Add-Type -AssemblyName System.Drawing
$out = Join-Path $PSScriptRoot '..\blood\app\assets\App.ico'
$sizes = 16, 24, 32, 48, 64, 128, 256

function New-Frame([int]$n) {
    $s = 4 * $n  # supersample, then downscale for clean edges
    $bmp = New-Object System.Drawing.Bitmap $s, $s
    $g = [System.Drawing.Graphics]::FromImage($bmp)
    $g.SmoothingMode = 'AntiAlias'
    $g.Clear([System.Drawing.Color]::Transparent)
    $path = New-Object System.Drawing.Drawing2D.GraphicsPath
    $r = $s * 0.22; $d = 2 * $r; $m = $s * 0.04; $w = $s - 2 * $m
    $path.AddArc($m, $m, $d, $d, 180, 90); $path.AddArc($m + $w - $d, $m, $d, $d, 270, 90)
    $path.AddArc($m + $w - $d, $m + $w - $d, $d, $d, 0, 90); $path.AddArc($m, $m + $w - $d, $d, $d, 90, 90); $path.CloseFigure()
    $g.FillPath((New-Object System.Drawing.SolidBrush ([System.Drawing.ColorTranslator]::FromHtml('#141922'))), $path)
    $g.DrawPath((New-Object System.Drawing.Pen ([System.Drawing.ColorTranslator]::FromHtml('#2A3345')), ($s * 0.02)), $path)
    $mint = [System.Drawing.ColorTranslator]::FromHtml('#3EE6C1')
    $c = $s / 2.0
    $ringR = $s * 0.27
    $pen = New-Object System.Drawing.Pen ([System.Drawing.Color]::FromArgb(110, $mint)), ($s * 0.07)
    $g.DrawEllipse($pen, $c - $ringR, $c - $ringR, 2 * $ringR, 2 * $ringR)
    $dotR = $s * 0.115
    $g.FillEllipse((New-Object System.Drawing.SolidBrush $mint), $c - $dotR, $c - $dotR, 2 * $dotR, 2 * $dotR)
    $g.Dispose()
    $small = New-Object System.Drawing.Bitmap $n, $n
    $g2 = [System.Drawing.Graphics]::FromImage($small)
    $g2.InterpolationMode = 'HighQualityBicubic'; $g2.SmoothingMode = 'HighQuality'; $g2.PixelOffsetMode = 'HighQuality'
    $g2.DrawImage($bmp, 0, 0, $n, $n); $g2.Dispose(); $bmp.Dispose()
    $ms = New-Object System.IO.MemoryStream
    $small.Save($ms, [System.Drawing.Imaging.ImageFormat]::Png); $small.Dispose()
    ,$ms.ToArray()
}

$frames = foreach ($n in $sizes) { ,(New-Frame $n) }
$fs = [System.IO.File]::Create($out)
$bw = New-Object System.IO.BinaryWriter $fs
$bw.Write([uint16]0); $bw.Write([uint16]1); $bw.Write([uint16]$sizes.Count)
$offset = 6 + 16 * $sizes.Count
for ($i = 0; $i -lt $sizes.Count; $i++) {
    $n = $sizes[$i]; $b = $frames[$i]
    $bw.Write([byte]($(if ($n -ge 256) { 0 } else { $n }))); $bw.Write([byte]($(if ($n -ge 256) { 0 } else { $n })))
    $bw.Write([byte]0); $bw.Write([byte]0); $bw.Write([uint16]1); $bw.Write([uint16]32)
    $bw.Write([uint32]$b.Length); $bw.Write([uint32]$offset); $offset += $b.Length
}
foreach ($b in $frames) { $bw.Write([byte[]]$b) }
$bw.Dispose(); $fs.Dispose()
Write-Host "Wrote $out ($($sizes -join ', ') px)"