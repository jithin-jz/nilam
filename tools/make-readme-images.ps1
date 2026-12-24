<#
    Generates the images README.md uses, into docs\images\.

        hero.png             every card and the banner on a generated backdrop
        settings.png         the settings window
        layout-light/dark    where the cards go on a tall and on a short screen
        perf-light/dark      the measured idle cost, 2.3.2 against 3.0

    Nothing here is drawn by hand. The cards and the settings window are painted
    by the app itself, in its tests named readme_*, with sample content. The
    layouts come from the C# app's LayoutPlanner, which the Rust one is compared
    with. So when the app changes, running this again brings the pictures up to
    date. It needs Rust, see rust\README.md:

        .\build.cmd
        powershell -ExecutionPolicy Bypass -File tools\make-readme-images.ps1

    bin\Nilam.exe is a 32-bit assembly, so this needs 32-bit Windows PowerShell;
    started from anything else it relaunches itself there.
#>
[CmdletBinding()]
param([string]$Repo)

$ErrorActionPreference = 'Stop'
if (-not $Repo) { $Repo = Split-Path -Parent (Split-Path -Parent $MyInvocation.MyCommand.Path) }

if ([IntPtr]::Size -ne 4 -or $PSVersionTable.PSVersion.Major -gt 5) {
    $x86 = Join-Path $env:WINDIR 'SysWOW64\WindowsPowerShell\v1.0\powershell.exe'
    & $x86 -NoProfile -ExecutionPolicy Bypass -File $MyInvocation.MyCommand.Path -Repo $Repo
    exit $LASTEXITCODE
}

Add-Type -AssemblyName PresentationFramework, PresentationCore, WindowsBase, System.Xaml

$exe = Join-Path $Repo 'bin\Nilam.exe'
if (-not (Test-Path $exe)) { throw "bin\Nilam.exe was not found. Run build.cmd first." }
$out = Join-Path $Repo 'docs\images'
New-Item -ItemType Directory -Force $out | Out-Null

# ---------------------------------------------------------------- the app's own code
$asm = [Reflection.Assembly]::LoadFile($exe)
$all = [Reflection.BindingFlags]'Static, Instance, Public, NonPublic'
function Get-AppType([string]$name) { $asm.GetType("Nilam.$name", $true) }
function Get-Static([string]$type, [string]$field) { (Get-AppType $type).GetField($field, $all).GetValue($null) }
function Get-Field($object, [string]$field) { $object.GetType().GetField($field, $all).GetValue($object) }
function Invoke-App([string]$type, [string]$method, [object[]]$arguments) {
    # PowerShell hands some objects over inside a wrapper, which reflection
    # will not accept in place of the real thing; unwrap each argument.
    $raw = New-Object object[] $arguments.Length
    for ($i = 0; $i -lt $arguments.Length; $i++) {
        if ($null -ne $arguments[$i]) { $raw[$i] = $arguments[$i].PSObject.BaseObject }
    }
    (Get-AppType $type).GetMethod($method, $all).Invoke($null, $raw)
}
function ConvertTo-Brush([string]$colour) { (New-Object Windows.Media.BrushConverter).ConvertFromString($colour) }

# ---------------------------------------------------------------- measured values
# Measured on one machine (1920x1200 at 150%, nothing playing), both versions
# running side by side over the same minute. See docs\ARCHITECTURE.md.
$measured = @(
    @{ Label = 'Idle CPU'; Unit = '% of one core'; Old = 0.20; New = 0.16; Format = '{0:0.00}%' },
    @{ Label = 'Memory'; Unit = 'MB private'; Old = 52.1; New = 12.5; Format = '{0:0} MB' }
)

# ---------------------------------------------------------------- helpers
function Save-Png($visual, [double]$width, [double]$height, [double]$scale, [string]$path) {
    $visual.Measure((New-Object Windows.Size($width, $height)))
    $visual.Arrange((New-Object Windows.Rect(0, 0, $width, $height)))
    $visual.UpdateLayout()
    $bitmap = New-Object Windows.Media.Imaging.RenderTargetBitmap(
        [int][Math]::Round($width * $scale), [int][Math]::Round($height * $scale),
        (96 * $scale), (96 * $scale), [Windows.Media.PixelFormats]::Pbgra32)
    $bitmap.Render($visual)
    $encoder = New-Object Windows.Media.Imaging.PngBitmapEncoder
    $encoder.Frames.Add([Windows.Media.Imaging.BitmapFrame]::Create($bitmap))
    $stream = [IO.File]::Create($path)
    try { $encoder.Save($stream) } finally { $stream.Close() }
    Write-Host ("  {0}  {1} x {2}  {3:N0} KB" -f (Split-Path -Leaf $path), $bitmap.PixelWidth, $bitmap.PixelHeight, ((Get-Item $path).Length / 1KB))
    return $bitmap
}

function Save-Text([string]$path, [string]$text) {
    [IO.File]::WriteAllText($path, $text, (New-Object Text.UTF8Encoding($false)))
    Write-Host ("  {0}  {1:N1} KB" -f (Split-Path -Leaf $path), ((Get-Item $path).Length / 1KB))
}

# ---------------------------------------------------------------- the app's own pictures
$scale = 1.5
$samples = Join-Path $env:TEMP ('nilam-readme-' + [guid]::NewGuid().ToString('N'))
New-Item -ItemType Directory $samples | Out-Null
trap { Remove-Item -Recurse $samples -ErrorAction SilentlyContinue; break }
$env:NILAM_SAMPLES = $samples
Push-Location (Join-Path $Repo 'rust')
try { cargo test --quiet --locked -p nilam-app readme_ } finally { Pop-Location; $env:NILAM_SAMPLES = $null }
if ($LASTEXITCODE -ne 0) { throw 'The app could not paint its pictures.' }

# One of them, as large as it is on a screen at 100%. The size is in its name.
function Get-Sample([string]$name) {
    $file = Get-Item (Join-Path $samples "readme-$name-*.bgra")
    $width, $height = [int[]]($file.BaseName -split '-')[-1].Split('x')
    $bitmap = [Windows.Media.Imaging.BitmapSource]::Create(
        $width, $height, (96 * $scale), (96 * $scale), [Windows.Media.PixelFormats]::Pbgra32, $null,
        [IO.File]::ReadAllBytes($file.FullName), ($width * 4))
    New-Object Windows.Controls.Image -Property @{ Source = $bitmap; Width = $width / $scale; Height = $height / $scale }
}

# ====================================================================== hero.png
Write-Host 'docs\images:'
$workArea = New-Object Windows.Rect(0, 0, 1280, 752)       # 1920x1200 at 150%, the screen this was designed on
$names = New-Object 'System.Collections.Generic.List[string]'
foreach ($n in (Get-Static 'Settings' 'CardNames')) { $names.Add($n) }
$plan = Invoke-App 'LayoutPlanner' 'Plan' @($workArea, $names)
$spots = Get-Field $plan 'Cards'

$scene = New-Object Windows.Controls.Canvas
$scene.Width = $workArea.Width
$scene.Height = $workArea.Height
$scene.ClipToBounds = $true

# A generated backdrop, so the picture depends on nobody's wallpaper.
$sky = New-Object Windows.Media.LinearGradientBrush
$sky.StartPoint = New-Object Windows.Point(0, 0)
$sky.EndPoint = New-Object Windows.Point(1, 1)
foreach ($stop in @(@('#0D1526', 0.0), @('#1B2A52', 0.45), @('#4B2E6B', 0.8), @('#7A3B63', 1.0))) {
    $sky.GradientStops.Add((New-Object Windows.Media.GradientStop(([Windows.Media.ColorConverter]::ConvertFromString($stop[0])), $stop[1])))
}
$back = New-Object Windows.Shapes.Rectangle
$back.Width = $workArea.Width; $back.Height = $workArea.Height; $back.Fill = $sky
[void]$scene.Children.Add($back)
foreach ($glow in @(@('#662FB3A8', 260, 560, 620), @('#55FF9A6B', 1010, 110, 520), @('#404C7DFF', 660, 330, 700))) {
    $brush = New-Object Windows.Media.RadialGradientBrush
    $brush.GradientStops.Add((New-Object Windows.Media.GradientStop(([Windows.Media.ColorConverter]::ConvertFromString($glow[0])), 0)))
    $brush.GradientStops.Add((New-Object Windows.Media.GradientStop(([Windows.Media.ColorConverter]::ConvertFromString(($glow[0] -replace '^#..', '#00'))), 1)))
    $spot = New-Object Windows.Shapes.Ellipse
    $spot.Width = $glow[3]; $spot.Height = $glow[3]; $spot.Fill = $brush
    [Windows.Controls.Canvas]::SetLeft($spot, $glow[1] - ($glow[3] / 2))
    [Windows.Controls.Canvas]::SetTop($spot, $glow[2] - ($glow[3] / 2))
    [void]$scene.Children.Add($spot)
}

foreach ($name in $names) {
    $card = Get-Sample $name
    [Windows.Controls.Canvas]::SetLeft($card, $spots[$name].Left)
    [Windows.Controls.Canvas]::SetTop($card, $spots[$name].Top)
    [void]$scene.Children.Add($card)
}

[void](Save-Png $scene $workArea.Width $workArea.Height $scale (Join-Path $out 'hero.png'))

# ================================================================== settings.png
# Drawn in the dark theme, to sit with the cards in hero.png. The default
# Windows accent is used, not this machine's.
$picture = Get-Sample 'Settings'

# A plain frame standing in for the window's title bar, which the app gives
# the page's own colour.
$frame = New-Object Windows.Controls.Border
$frame.Background = ConvertTo-Brush '#FF202020'
$frame.BorderBrush = ConvertTo-Brush '#FF3A3A3A'
$frame.BorderThickness = New-Object Windows.Thickness(1)
$frame.CornerRadius = New-Object Windows.CornerRadius(8)
$frame.Margin = New-Object Windows.Thickness(16)
$frame.Effect = New-Object Windows.Media.Effects.DropShadowEffect -Property @{ BlurRadius = 18; ShadowDepth = 3; Opacity = 0.3; Direction = 270 }
$stack = New-Object Windows.Controls.StackPanel
$title = New-Object Windows.Controls.DockPanel
$title.Height = 32
$close = New-Object Windows.Controls.TextBlock -Property @{ Text = [string][char]0xE8BB; FontFamily = (New-Object Windows.Media.FontFamily('Segoe Fluent Icons, Segoe MDL2 Assets')); FontSize = 10; VerticalAlignment = 'Center'; Margin = (New-Object Windows.Thickness(0, 0, 16, 0)); Foreground = (ConvertTo-Brush '#FFE0E0E0') }
[Windows.Controls.DockPanel]::SetDock($close, 'Right')
[void]$title.Children.Add($close)
$icon = New-Object Windows.Controls.Image -Property @{ Width = 16; Height = 16; Margin = (New-Object Windows.Thickness(12, 0, 8, 0)); VerticalAlignment = 'Center' }
$decoder = New-Object Windows.Media.Imaging.IconBitmapDecoder((New-Object Uri((Join-Path $Repo 'assets\app.ico'))), 'None', 'OnLoad')
$icon.Source = ($decoder.Frames | Sort-Object PixelWidth | Where-Object { $_.PixelWidth -ge 32 } | Select-Object -First 1)
[void]$title.Children.Add($icon)
[void]$title.Children.Add((New-Object Windows.Controls.TextBlock -Property @{ Text = 'Nilam settings'; FontFamily = (New-Object Windows.Media.FontFamily('Segoe UI')); FontSize = 12; VerticalAlignment = 'Center'; Foreground = (ConvertTo-Brush '#FFE0E0E0') }))
[void]$stack.Children.Add($title)
[void]$stack.Children.Add($picture)
$frame.Child = $stack
$canvas = New-Object Windows.Controls.Grid
[void]$canvas.Children.Add($frame)
[void](Save-Png $canvas ($picture.Width + 34) ($picture.Height + 32 + 34) $scale (Join-Path $out 'settings.png'))
Remove-Item -Recurse $samples

# ============================================================== layout-*.svg
# Two work areas through LayoutPlanner: the tall one fits all four rows in one
# block; on the short one (1080p at 150%) the rows split into two blocks.
$palette = @{
    light = @{ Surface = '#fcfcfb'; Ink = '#0b0b0b'; Secondary = '#52514e'; Muted = '#898781'; Line = '#c3c2b7'; Grid = '#e1e0d9'; Accent = '#2a78d6'; OnAccent = '#ffffff'; Good = '#006300'; Border = '#e1e0d9' }
    dark  = @{ Surface = '#1a1a19'; Ink = '#f0efec'; Secondary = '#c3c2b7'; Muted = '#898781'; Line = '#383835'; Grid = '#2c2c2a'; Accent = '#3987e5'; OnAccent = '#0b0b0b'; Good = '#0ca30c'; Border = '#2c2c2a' }
}
$fontStack = 'system-ui, -apple-system, &quot;Segoe UI&quot;, sans-serif'
$inv = [Globalization.CultureInfo]::InvariantCulture
function N([double]$v) { $v.ToString('0.##', $inv) }

$screens = @(
    @{ Title = '1920 x 1200 at 150%'; Note = 'one block, four rows'; Width = 1280; Height = 752 },
    @{ Title = '1920 x 1080 at 150%'; Note = 'two blocks, below the banner'; Width = 1280; Height = 672 }
)
$labels = @{ Clock = 'Clock'; Weather = 'Weather'; Media = 'Now playing'; System = 'System'; Battery = 'Battery'; Notes = 'Notes' }

foreach ($mode in 'light', 'dark') {
    $c = $palette[$mode]
    $k = 0.27                                   # screen units to picture units
    $panel = 372; $gap = 16; $top = 16
    $svgW = ($panel * 2) + $gap
    $svgH = 290
    $sb = New-Object Text.StringBuilder
    [void]$sb.AppendLine("<svg xmlns=`"http://www.w3.org/2000/svg`" width=`"$svgW`" height=`"$svgH`" viewBox=`"0 0 $svgW $svgH`" role=`"img`" aria-label=`"Default card layout on a tall screen and on a short screen`" font-family=`"$fontStack`">")
    for ($s = 0; $s -lt $screens.Count; $s++) {
        $screen = $screens[$s]
        $area = New-Object Windows.Rect(0, 0, $screen.Width, $screen.Height)
        $p = Get-Field (Invoke-App 'LayoutPlanner' 'Plan' @($area, $names)) 'Cards'
        $x0 = ($s * ($panel + $gap)) + (($panel - ($screen.Width * $k)) / 2)
        $y0 = $top
        $w0 = $screen.Width * $k
        $h0 = ($screen.Height + 48) * $k      # the work area plus a 48-unit taskbar
        [void]$sb.AppendLine("  <rect x=`"$(N ($s * ($panel + $gap)))`" y=`"0`" width=`"$panel`" height=`"$svgH`" rx=`"8`" fill=`"$($c.Surface)`" stroke=`"$($c.Border)`"/>")
        [void]$sb.AppendLine("  <rect x=`"$(N $x0)`" y=`"$(N $y0)`" width=`"$(N $w0)`" height=`"$(N $h0)`" rx=`"4`" fill=`"none`" stroke=`"$($c.Line)`"/>")
        [void]$sb.AppendLine("  <rect x=`"$(N $x0)`" y=`"$(N ($y0 + ($screen.Height * $k)))`" width=`"$(N $w0)`" height=`"$(N (48 * $k))`" fill=`"$($c.Grid)`"/>")
        foreach ($name in $names) {
            $r = $p[$name]
            $x = $x0 + ($r.Left * $k); $y = $y0 + ($r.Top * $k); $rw = $r.Width * $k; $rh = $r.Height * $k
            if ($name -eq 'DayBanner') {
                [void]$sb.AppendLine("  <text x=`"$(N ($x + ($rw / 2)))`" y=`"$(N ($y + ($rh / 2) + 4))`" text-anchor=`"middle`" font-size=`"11`" letter-spacing=`"5`" fill=`"$($c.Secondary)`">WEEKDAY</text>")
            }
            else {
                [void]$sb.AppendLine("  <rect x=`"$(N $x)`" y=`"$(N $y)`" width=`"$(N $rw)`" height=`"$(N $rh)`" rx=`"5`" fill=`"$($c.Accent)`"/>")
                [void]$sb.AppendLine("  <text x=`"$(N ($x + ($rw / 2)))`" y=`"$(N ($y + ($rh / 2) + 3))`" text-anchor=`"middle`" font-size=`"8.5`" font-weight=`"600`" fill=`"$($c.OnAccent)`">$($labels[$name])</text>")
            }
        }
        $cx = ($s * ($panel + $gap)) + ($panel / 2)
        [void]$sb.AppendLine("  <text x=`"$(N $cx)`" y=`"$(N ($svgH - 30))`" text-anchor=`"middle`" font-size=`"13`" font-weight=`"600`" fill=`"$($c.Ink)`">$($screen.Title)</text>")
        [void]$sb.AppendLine("  <text x=`"$(N $cx)`" y=`"$(N ($svgH - 12))`" text-anchor=`"middle`" font-size=`"12`" fill=`"$($c.Secondary)`">$($screen.Note)</text>")
    }
    [void]$sb.AppendLine('</svg>')
    Save-Text (Join-Path $out "layout-$mode.svg") $sb.ToString()
}

# ================================================================ perf-*.svg
# Two stat tiles, each on its own scale: the two measures have different units,
# and a shared axis would invent a relationship between them. The 3.0 bar wears
# the accent; the 2.3 bar is the grey it is compared against.
foreach ($mode in 'light', 'dark') {
    $c = $palette[$mode]
    $tileW = 372; $tileH = 176; $gap = 16
    $svgW = ($tileW * 2) + $gap
    $sb = New-Object Text.StringBuilder
    [void]$sb.AppendLine("<svg xmlns=`"http://www.w3.org/2000/svg`" width=`"$svgW`" height=`"$tileH`" viewBox=`"0 0 $svgW $tileH`" role=`"img`" aria-label=`"Idle CPU and memory, version 2.3.2 against 3.0.0`" font-family=`"$fontStack`">")
    for ($i = 0; $i -lt $measured.Count; $i++) {
        $m = $measured[$i]
        $x0 = $i * ($tileW + $gap)
        $drop = [Math]::Round(100 * ($m.Old - $m.New) / $m.Old)
        [void]$sb.AppendLine("  <rect x=`"$x0`" y=`"0`" width=`"$tileW`" height=`"$tileH`" rx=`"8`" fill=`"$($c.Surface)`" stroke=`"$($c.Border)`"/>")
        [void]$sb.AppendLine("  <text x=`"$($x0 + 20)`" y=`"30`" font-size=`"13`" fill=`"$($c.Secondary)`">$($m.Label), $($m.Unit)</text>")
        [void]$sb.AppendLine("  <text x=`"$($x0 + 20)`" y=`"70`" font-size=`"32`" font-weight=`"600`" fill=`"$($c.Ink)`">$([string]::Format($inv, $m.Format, $m.New))</text>")
        [void]$sb.AppendLine("  <text x=`"$($x0 + 20)`" y=`"92`" font-size=`"13`" fill=`"$($c.Good)`">$drop% lower than 2.3.2</text>")
        $axisX = $x0 + 64
        $full = 232.0                              # the length of the larger bar
        $rows = @(@('2.3.2', $m.Old, $c.Muted, 118), @('3.0.0', $m.New, $c.Accent, 144))
        foreach ($rowSpec in $rows) {
            $len = [Math]::Max(8, $full * $rowSpec[1] / $m.Old)
            $y = $rowSpec[3]; $h = 12; $r = 4
            # Square at the baseline, rounded at the data end.
            $d = "M$(N $axisX) $y h$(N ($len - $r)) a$r $r 0 0 1 $r $r v$(N ($h - (2 * $r))) a$r $r 0 0 1 -$r $r h-$(N ($len - $r)) z"
            [void]$sb.AppendLine("  <text x=`"$($x0 + 20)`" y=`"$($y + 10)`" font-size=`"12`" fill=`"$($c.Secondary)`">$($rowSpec[0])</text>")
            [void]$sb.AppendLine("  <path d=`"$d`" fill=`"$($rowSpec[2])`"/>")
            [void]$sb.AppendLine("  <text x=`"$(N ($axisX + $len + 8))`" y=`"$($y + 10)`" font-size=`"12`" fill=`"$($c.Ink)`">$([string]::Format($inv, $m.Format, $rowSpec[1]))</text>")
        }
        [void]$sb.AppendLine("  <line x1=`"$(N $axisX)`" y1=`"110`" x2=`"$(N $axisX)`" y2=`"164`" stroke=`"$($c.Line)`" stroke-width=`"1`"/>")
    }
    [void]$sb.AppendLine('</svg>')
    Save-Text (Join-Path $out "perf-$mode.svg") $sb.ToString()
}
Write-Host 'done.'
