# Runs the Rust app on a throwaway profile and checks how it behaves: positions,
# dragging, settings, a second launch, exit. The mouse, the keyboard, other
# windows and an installed Nilam are left alone. Build both versions first:
#
#   .\build.cmd
#   cargo build --release --manifest-path rust\Cargo.toml
#   pwsh rust\tools\check-app.ps1
#Requires -Version 7
param(
  [string]$RsExe = "$PSScriptRoot\..\target\release\Nilam.exe",
  [string]$CsExe = "$PSScriptRoot\..\..\bin\Nilam.exe"
)
. "$PSScriptRoot\check-common.ps1"
Add-Type -AssemblyName System.Drawing
$Dir = Join-Path ([IO.Path]::GetTempPath()) "nilam-check-$PID"
[void](New-Item -ItemType Directory $Dir)
$env:NILAM_STATE_DIR = $Dir
function Pixel($h) { $b=[Drawing.Bitmap]::new((Px 160),(Px 160),[Drawing.Imaging.PixelFormat]::Format32bppPArgb); $g=[Drawing.Graphics]::FromImage($b); $dc=$g.GetHdc(); [void][B]::PrintWindow($h,$dc,2); $g.ReleaseHdc($dc); $c=$b.GetPixel((Px 80),(Px 13)); $g.Dispose(); $b.Dispose(); $c.R }
function Card { $l = [B]::Of([uint32]$app.Id); if ($l.Count) { $l[0] } else { [IntPtr]::Zero } }
$settings = Join-Path $Dir 'settings.json'; $layout = Join-Path $Dir 'layout.json'
$start = '{"Clock":{"Left":600,"Top":200},"_locked":false}'
$cards = ('DayBanner','Weather','Media','System','Battery','Notes' | ForEach-Object { """$_"":false" }) -join ','
$base = '{"version":1,"cardOpacity":78,"cards":{"Clock":true,' + $cards + '}}'
Set-Content $settings $base -NoNewline
Set-Content $layout $start -NoNewline
$suffix = Suffix-Of $Dir
$app = Start-Process $RsExe -PassThru; [void]$app.Handle
try {
  Check 'shows one card' (Wait-For { [B]::Of([uint32]$app.Id).Count -eq 1 })
  Start-Sleep 1
  $w = Card
  Check 'saved position is used' ((Spot $w) -eq "$(Px 600),$(Px 200)") (Spot $w)
  Check 'card lies behind every app window' ([B]::Behind($w) -eq 0) "$([B]::Behind($w)) behind it"
  Check 'opacity 78 on the card' ((Pixel $w) -eq 14) (Pixel $w)

  $second = Start-Process $RsExe -PassThru
  Check 'a second launch ends by itself' ($second.WaitForExit(4000) -and -not $app.HasExited)

  # While a card is held it follows the real mouse, so that has to keep still.
  $mouse = ''
  $isStill = { $was = $script:mouse; $script:mouse = [B]::Mouse(); Start-Sleep -Milliseconds 700; $was -eq $script:mouse -and [B]::Mouse() -eq $was }
  [void](Wait-For $isStill 15000)
  $before = Get-Content $layout -Raw
  [void][B]::Drag($w, 0, 0, $false); Start-Sleep -Milliseconds 900
  $afterClick = Get-Content $layout -Raw

  $held = [B]::Drag($w, (Px 669), (Px 281), $true); Start-Sleep -Milliseconds 1000
  $isDisturbed = [B]::Mouse() -ne $mouse
  Check 'the drag took place' $held
  if ($isDisturbed) { '      the mouse was moved meanwhile, so what a drag does was not checked: run this again' }
  else {
    Check 'a click alone saves nothing' ($afterClick -eq $before) $afterClick
    Check 'a move snaps to the 8px grid' ((Spot $w) -eq "$(Px 672),$(Px 280)") (Spot $w)
    $j = Get-Content $layout -Raw | ConvertFrom-Json
    Check 'and is saved' ($j.Clock.Left -eq 672 -and $j.Clock.Top -eq 280) (Get-Content $layout -Raw)
  }
  $place = Spot $w

  Set-Content $settings ($base -replace '"cardOpacity":78','"cardOpacity":50') -NoNewline
  $e = [Threading.EventWaitHandle]::OpenExisting("Nilam.Reload$suffix"); [void]$e.Set(); $e.Dispose(); Start-Sleep 1
  $w = Card
  Check 'reload applies new settings' ((Pixel $w) -eq 9) (Pixel $w)
  Check 'reload keeps the position' ((Spot $w) -eq $place) "$place, then $(Spot $w)"

  Set-Content $settings '{ broken' -NoNewline
  $e = [Threading.EventWaitHandle]::OpenExisting("Nilam.Reload$suffix"); [void]$e.Set(); $e.Dispose(); Start-Sleep 1
  Check 'a damaged settings file is kept aside' (Test-Path "$settings.bad")
  Check 'and the defaults are used' ((Card) -ne [IntPtr]::Zero -and -not $app.HasExited)

  # The C# exe's --exit must find the Rust app: same names, same profile hash.
  Start-Process $CsExe -ArgumentList '--exit' -Wait
  Check 'the C# --exit closes it' ($app.WaitForExit(5000) -and $app.ExitCode -eq 0)
}
finally {
  if (-not $app.HasExited) { "stopping my own pid $($app.Id)"; $app.Kill(); $app.WaitForExit() }
  'settings.json','settings.json.bad','layout.json','widgets.log' | ForEach-Object { Remove-Item (Join-Path $Dir $_) -ErrorAction Ignore }
  Remove-Item $Dir -ErrorAction Ignore
}
"$fail failed"
exit [Math]::Min($fail, 1)
