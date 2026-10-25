# Original vector artwork: a key signal routed through a ring into an arrow.
Add-Type -AssemblyName System.Drawing
$assetDirectory = Join-Path $PSScriptRoot '../Assets'
$frames = @()
foreach ($size in @(16, 24, 32, 48, 64, 128, 256)) {
    $bitmap = [System.Drawing.Bitmap]::new($size, $size)
    $graphics = [System.Drawing.Graphics]::FromImage($bitmap)
    $graphics.SmoothingMode = 'AntiAlias'
    $graphics.ScaleTransform($size / 256.0, $size / 256.0)
    $background = [System.Drawing.SolidBrush]::new([System.Drawing.ColorTranslator]::FromHtml('#155E75'))
    $path = [System.Drawing.Drawing2D.GraphicsPath]::new()
    $path.AddArc(8, 8, 72, 72, 180, 90)
    $path.AddArc(176, 8, 72, 72, 270, 90)
    $path.AddArc(176, 176, 72, 72, 0, 90)
    $path.AddArc(8, 176, 72, 72, 90, 90)
    $path.CloseFigure()
    $graphics.FillPath($background, $path)
    $ring = [System.Drawing.Pen]::new([System.Drawing.Color]::White, 19)
    $graphics.DrawArc($ring, 55, 55, 146, 146, 48, 264)
    $signal = [System.Drawing.Pen]::new([System.Drawing.ColorTranslator]::FromHtml('#67E8F9'), 19)
    $signal.StartCap = 'Round'
    $signal.EndCap = 'Round'
    $signal.LineJoin = 'Round'
    $graphics.DrawLines($signal, [System.Drawing.PointF[]]@(
        [System.Drawing.PointF]::new(87, 128), [System.Drawing.PointF]::new(168, 128),
        [System.Drawing.PointF]::new(145, 105)))
    $graphics.DrawLine($signal, 168, 128, 145, 151)
    $stream = [System.IO.MemoryStream]::new()
    $bitmap.Save($stream, [System.Drawing.Imaging.ImageFormat]::Png)
    $frames += ,@($size, $stream.ToArray())
    if ($size -eq 256) { $bitmap.Save((Join-Path $assetDirectory 'App.png'), [System.Drawing.Imaging.ImageFormat]::Png) }
    $stream.Dispose()
    $signal.Dispose()
    $ring.Dispose()
    $path.Dispose()
    $background.Dispose()
    $graphics.Dispose()
    $bitmap.Dispose()
}
$file = [System.IO.File]::Create((Join-Path $assetDirectory 'App.ico'))
$writer = [System.IO.BinaryWriter]::new($file)
try {
    $writer.Write([uint16]0)
    $writer.Write([uint16]1)
    $writer.Write([uint16]$frames.Count)
    $offset = 6 + 16 * $frames.Count
    foreach ($frame in $frames) {
        $dimension = if ($frame[0] -eq 256) { 0 } else { $frame[0] }
        $writer.Write([byte]$dimension)
        $writer.Write([byte]$dimension)
        $writer.Write([byte]0)
        $writer.Write([byte]0)
        $writer.Write([uint16]1)
        $writer.Write([uint16]32)
        $writer.Write([uint32]$frame[1].Length)
        $writer.Write([uint32]$offset)
        $offset += $frame[1].Length
    }
    foreach ($frame in $frames) { $writer.Write([byte[]]$frame[1]) }
} finally { $writer.Dispose() }
