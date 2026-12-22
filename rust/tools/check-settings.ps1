# Runs the Rust app's settings window on a throwaway profile and checks it the way
# a screen reader sees it, and with keys and clicks sent to the window directly.
# Neither the keyboard nor the mouse is used, but the window is seen on screen for
# some seconds. It leaves "Start with Windows" and the brightness as they are,
# because those are not part of a profile. One city is searched for on the internet.
#
#   cargo build --release --manifest-path rust\Cargo.toml
#   pwsh rust\tools\check-settings.ps1
#Requires -Version 7
[Diagnostics.CodeAnalysis.SuppressMessageAttribute('PSReviewUnusedParameter', '', Justification = 'Used inside a function.')]
param(
  [string]$RsExe = "$PSScriptRoot\..\target\release\Nilam.exe",
  # A folder for pictures of the window.
  [string]$Pictures
)
. "$PSScriptRoot\check-common.ps1"
Add-Type -AssemblyName System.Drawing
$Dir = Join-Path ([IO.Path]::GetTempPath()) "nilam-check-$PID"
[void](New-Item -ItemType Directory $Dir)
$env:NILAM_STATE_DIR = $Dir
$File = Join-Path $Dir 'settings.json'
$KEYDOWN = 0x100; $KEYUP = 0x101; $CHAR = 0x102; $MOVE = 0x200; $DOWN = 0x201; $UP = 0x202; $CLOSE = 0x10; $WHEEL = 0x20A
$TAB = 9; $ENTER = 13; $ESC = 27; $SPACE = 32
$Toggle = [Windows.Automation.TogglePattern]; $Value = [Windows.Automation.ValuePattern]
$Select = [Windows.Automation.SelectionItemPattern]; $Slide = [Windows.Automation.RangeValuePattern]
$Run = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Run'
function Startup { Get-ItemPropertyValue $Run 'Nilam' -ErrorAction Ignore }
function Window { [B]::Of([uint32]$app.Id) | Where-Object { [B]::Title($_) -eq 'Nilam settings' } | Select-Object -First 1 }
function Open-It { $script:app = Start-Process $RsExe -ArgumentList '--settings' -PassThru; [void]$app.Handle; if (-not (Wait-For { Window } 8000)) { throw 'the window did not open' }; $script:w = Window }
function Post($message, $w1, $l) { [void][B]::PostMessageW($w, $message, [IntPtr]$w1, [IntPtr]$l) }
function Key($code) { Post $KEYDOWN $code 1; Post $KEYUP $code 0xC0000001L }
function Find($kind, $name) { Element $w $Kinds::$kind $name }
function Is-On($name) { (Pattern-Of (Find CheckBox $name) $Toggle).Current.ToggleState -eq 'On' }
function Text-Of($name) { (Pattern-Of (Find Edit $name) $Value).Current.Value }
function Focused { $Auto::FromHandle($w).FindAll('Descendants', [Windows.Automation.PropertyCondition]::new($Auto::HasKeyboardFocusProperty, $true)) | ForEach-Object { $_.Current.Name } }
function Saved { Get-Content $File -Raw -ErrorAction Ignore | ConvertFrom-Json }
function Has-Ended { $app.WaitForExit(6000) -and $app.ExitCode -eq 0 }
# In the middle of an element, in the window's own pixels.
function Click($element) {
  $r = $element.Current.BoundingRectangle
  $p = [B+P2]::new(); $p.X = [int]($r.X + $r.Width / 2); $p.Y = [int]($r.Y + $r.Height / 2); [void][B]::ScreenToClient($w, [ref]$p)
  $l = ($p.Y -shl 16) -bor $p.X
  Post $MOVE 0 $l; Post $DOWN 1 $l; Post $UP 0 $l
}
function Snap($name) { if (-not $Pictures) { return }; Start-Sleep -Milliseconds 150; $r=[B+R]::new(); [void][B]::GetWindowRect($w,[ref]$r); $b=[Drawing.Bitmap]::new($r.Rt-$r.L,$r.B-$r.T); $g=[Drawing.Graphics]::FromImage($b); $dc=$g.GetHdc(); [void][B]::PrintWindow($w,$dc,2); $g.ReleaseHdc($dc); $b.Save((Join-Path $Pictures "$name.png")); $g.Dispose(); $b.Dispose() }

$before = Startup
Set-Content $File '{"version":1,"units":"c","cardOpacity":63,"photoFolder":"%SystemRoot%\\Web","cards":{"Notes":false}}' -NoNewline
$reload = [Threading.EventWaitHandle]::new($false, 'AutoReset', "Nilam.Reload$(Suffix-Of $Dir)")
try {
  Open-It
  Check 'it opens' $true
  Check 'with what is saved' ((Is-On 'Clock card') -and -not (Is-On 'Notes card') -and (Pattern-Of (Find RadioButton 'Celsius') $Select).Current.IsSelected)
  Check 'the opacity is off a tick' ((Pattern-Of (Find Slider 'Card opacity') $Slide).Current.Value -eq 63)
  Check 'the folder is spelled out' ((Text-Of 'Picture folder') -eq "$env:SystemRoot\Web") (Text-Of 'Picture folder')
  Check 'the startup switch tells the truth' ((Is-On 'Start with Windows') -eq [bool]$before)
  Check 'the displays are found' (Wait-For { -not (Find Text 'Looking for your displays...') } 10000)
  $sliders = @(Elements $w $Kinds::Slider | Where-Object { $_.Current.Name -like 'Brightness of *' })
  "      $($sliders.Count) can be changed: $(($sliders | ForEach-Object { $_.Current.Name + ' ' + (Pattern-Of $_ $Slide).Current.Value }) -join ', ')"
  Snap 'open'

  # Again, while it is open.
  $second = Start-Process $RsExe -ArgumentList '--settings' -PassThru; [void]$second.Handle
  Check 'a second one does not open' ($second.WaitForExit(5000) -and -not $app.HasExited)

  Click (Find CheckBox 'Media card')
  Check 'a click turns a card off' (Wait-For { -not (Is-On 'Media card') })
  (Pattern-Of (Find CheckBox 'Media card') $Toggle).Toggle()
  Check 'a screen reader turns it on' (Wait-For { Is-On 'Media card' })
  (Find CheckBox 'Clock card').SetFocus(); Key $SPACE
  Check 'the space bar turns one off' (Wait-For { -not (Is-On 'Clock card') })
  Key 0x6B
  Check 'and plus turns it on' (Wait-For { Is-On 'Clock card' })
  Snap 'focus'
  (Pattern-Of (Find RadioButton 'Fahrenheit') $Select).Select()
  Check 'one unit instead of another' (Wait-For { (Pattern-Of (Find RadioButton 'Fahrenheit') $Select).Current.IsSelected -and -not (Pattern-Of (Find RadioButton 'Celsius') $Select).Current.IsSelected })

  $opacity = Find Slider 'Card opacity'; $opacity.SetFocus()
  Check 'what has the keyboard can be seen' (Wait-For { -not (Find Slider 'Card opacity').Current.IsOffscreen })
  Key 0x25
  Check 'an arrow key moves the slider to a tick' (Wait-For { (Pattern-Of $opacity $Slide).Current.Value -eq 60 }) (Pattern-Of $opacity $Slide).Current.Value
  Key 0x24
  Check 'home to its end' (Wait-For { (Pattern-Of $opacity $Slide).Current.Value -eq 40 })
  (Pattern-Of $opacity $Slide).SetValue(73)
  Check 'and any value goes to the nearest' (Wait-For { (Pattern-Of $opacity $Slide).Current.Value -eq 75 })
  Snap 'slider'

  $city = Find Edit 'City to search for'; $city.SetFocus()
  foreach ($c in 'Berlin'.ToCharArray()) { Post $CHAR ([int]$c) 1 }
  Check 'a city can be typed' (Wait-For { (Text-Of 'City to search for') -eq 'Berlin' }) (Text-Of 'City to search for')
  Key $ENTER
  $places = { @(Elements $w $Kinds::ListItem) }
  if (Wait-For { (& $places).Count -gt 0 } 20000) {
    $all = & $places
    Check 'enter finds places' ($all[0].Current.Name -like 'Berlin*') $all[0].Current.Name
    Check 'the first one is chosen' ((Pattern-Of $all[0] $Select).Current.IsSelected)
    Click $all[1]
    Check 'a click chooses another' (Wait-For { (Pattern-Of (& $places)[1] $Select).Current.IsSelected })
    $chosen = (& $places)[1].Current.Name
    Snap 'places'
  } else { '      the search service does not answer, so there are no places to check' }

  $words = Find Edit 'Picture folder'
  (Pattern-Of $words $Value).SetValue('')
  (Find Button 'Save').SetFocus(); Key $ENTER
  Check 'save closes it' (Has-Ended)
  Check 'the widgets are told' ($reload.WaitOne(0))
  $s = Saved
  Check 'and everything is saved' ($s.units -eq 'f' -and $s.cardOpacity -eq 75 -and $s.photoFolder -eq '' -and $s.cards.Clock -and $s.cards.Media -and -not $s.cards.Notes) (Get-Content $File -Raw)
  if ($chosen) { Check 'the place too' ($chosen.StartsWith($s.weather.name) -and $s.weather.lat) ($s.weather | ConvertTo-Json -Compress) }

  $text = Get-Content $File -Raw
  Open-It
  Check 'it opens with that' (((Pattern-Of (Find RadioButton 'Fahrenheit') $Select).Current.IsSelected) -and (Text-Of 'Picture folder') -like '*\wallpaper')
  (Pattern-Of (Find CheckBox 'Weather card') $Toggle).Toggle()
  Check 'a change' (Wait-For { -not (Is-On 'Weather card') })
  Key $ESC
  Check 'escape closes it' (Has-Ended)
  Check 'without saving' ((Get-Content $File -Raw) -eq $text -and -not $reload.WaitOne(0))

  # Round and round with the Tab key, which stops once in a group of choices.
  Open-It
  [void](Wait-For { -not (Find Text 'Looking for your displays...') } 10000)
  $stops = [Collections.Generic.List[string]]::new()
  $front = [B]::GetForegroundWindow() -eq $w
  do { Key $TAB; Start-Sleep -Milliseconds 60; $stops.Add([string](Focused)) } until (-not $front -or ($stops.Count -gt 2 -and $stops[-1] -eq $stops[0]) -or $stops.Count -gt 40)
  $front = $front -and [B]::GetForegroundWindow() -eq $w
  if ($front) { "      $($stops -join ' > ')" }
  if (-not $front) { '      another window was in front, so the tab key was not checked' }
  else { Check 'tab goes everywhere' ($stops[0] -eq 'Clock card' -and ($stops -eq 'Automatic').Count -eq 2 -and $stops -notcontains 'Celsius' -and $stops[-2] -eq 'Cancel') }
  Post $WHEEL (-120 -shl 16) 0
  Post $CLOSE 0 0
  Check 'the cross closes it' (Has-Ended)
  Check 'the startup entry is as it was' ((Startup) -eq $before)
  $log = Get-Content (Join-Path $Dir 'widgets.log') -Raw -ErrorAction Ignore
  Check 'nothing went wrong' (-not ($log -match 'ERROR|CRASH')) $log
}
finally {
  if ($app -and -not $app.HasExited) { Post $CLOSE 0 0; if (-not $app.WaitForExit(5000)) { "stopping my own pid $($app.Id)"; $app.Kill(); $app.WaitForExit() } }
  $reload.Dispose()
  'settings.json','widgets.log' | ForEach-Object { Remove-Item (Join-Path $Dir $_) -ErrorAction Ignore }
  Remove-Item $Dir -ErrorAction Ignore
}
"$fail failed"
exit [Math]::Min($fail, 1)
