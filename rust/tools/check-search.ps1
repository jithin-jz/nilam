# Runs the Rust app on a throwaway profile and checks its search box and its clear
# taskbar. Neither the keyboard nor the mouse is used: the box gets its messages
# directly, and it opens without Alt+Space, which an installed Nilam may hold.
# For a few seconds the box is seen on screen. The only thing it starts is a
# shortcut this script makes, which writes a file into the throwaway profile.
#
#   .\build.cmd
#   cargo build --release --manifest-path rust\Cargo.toml
#   pwsh rust\tools\check-search.ps1
#Requires -Version 7
[Diagnostics.CodeAnalysis.SuppressMessageAttribute('PSReviewUnusedParameter', '', Justification = 'Used inside a function.')]
param(
  [string]$RsExe = "$PSScriptRoot\..\target\release\Nilam.exe",
  # A folder for pictures of the box. They show some of the apps you have.
  [string]$Pictures
)
. "$PSScriptRoot\check-common.ps1"
Add-Type -AssemblyName System.Drawing
$Dir = Join-Path ([IO.Path]::GetTempPath()) "nilam-check-$PID"
$Name = "Zqxnilamcheck $PID"
$Link = Join-Path ([Environment]::GetFolderPath('Programs')) "$Name.lnk"
$Ran = Join-Path $Dir 'ran.txt'
[void](New-Item -ItemType Directory $Dir)
$env:NILAM_STATE_DIR = $Dir
$KEYDOWN = 0x100; $CHAR = 0x102; $HOTKEY = 0x312; $SYSKEYDOWN = 0x104; $ACTIVATE = 6
$launcher = [IntPtr]::Zero
function Box { [B]::Of([uint32]$app.Id) | Where-Object { [B]::Title($_) -eq 'Nilam search' } | Select-Object -First 1 }
function Hotkey { [void][B]::PostMessageW($launcher, $HOTKEY, [IntPtr]0x4E4C, [IntPtr]0x200001) }
function Key($code) { [void][B]::PostMessageW((Box), $KEYDOWN, [IntPtr]$code, [IntPtr]1) }
function Type-Text($text) { $h = Box; foreach ($c in $text.ToCharArray()) { [void][B]::PostMessageW($h, $CHAR, [IntPtr][int]$c, [IntPtr]1) } }
# In rows, which is all that changes its height.
function Rows { $r=[B+R]::new(); $h = Box; if (-not $h) { return -1 }; [void][B]::GetWindowRect($h,[ref]$r); $dip=($r.B-$r.T)/$scale; if ($dip -lt 74) { 0 } else { [Math]::Round(($dip-74)/50) } }
function Log { Get-Content (Join-Path $Dir 'widgets.log') -Raw -ErrorAction Ignore }
function Snap($name) { if (-not $Pictures) { return }; $r=[B+R]::new(); $h=Box; [void][B]::GetWindowRect($h,[ref]$r); $b=[Drawing.Bitmap]::new($r.Rt-$r.L,$r.B-$r.T,[Drawing.Imaging.PixelFormat]::Format32bppPArgb); $g=[Drawing.Graphics]::FromImage($b); $dc=$g.GetHdc(); [void][B]::PrintWindow($h,$dc,2); $g.ReleaseHdc($dc); $b.Save((Join-Path $Pictures "$name.png")); $g.Dispose(); $b.Dispose() }

$settings = Join-Path $Dir 'settings.json'
$cards = ('Clock','DayBanner','Weather','Media','System','Battery','Notes' | ForEach-Object { """$_"":false" }) -join ','
$on = '{"version":1,"launcher":true,"clearTaskbar":true,"cards":{' + $cards + '}}'
Set-Content $settings $on -NoNewline
$shell = New-Object -ComObject WScript.Shell
$made = $shell.CreateShortcut($Link)
$made.TargetPath = "$env:SystemRoot\System32\cmd.exe"; $made.Arguments = "/c echo started> ""$Ran"""; $made.WindowStyle = 7
$made.Save()
$app = Start-Process $RsExe -PassThru; [void]$app.Handle
try {
  Check 'the launcher starts' (Wait-For { $script:launcher = [B]::Find([uint32]$app.Id, 'Nilam.Window', 'NilamLauncher'); $launcher -ne [IntPtr]::Zero })
  Check 'the box is not there yet' (-not (Box))
  Hotkey
  Check 'the hotkey opens it' (Wait-For { Box })
  Check 'without results' ((Rows) -eq 0) (Rows)
  $r=[B+R]::new(); [void][B]::GetWindowRect((Box),[ref]$r)
  Check 'it is 640 wide' (($r.Rt-$r.L) -eq (Px 640)) ($r.Rt-$r.L)
  Snap 'empty'

  # Enter comes before the apps were read, most likely. Either way it starts.
  Type-Text $Name
  Key 13
  Check 'enter starts what was typed' (Wait-For { Test-Path $Ran } 15000)
  Check 'and closes the box' (Wait-For { -not (Box) })
  $file = Join-Path $Dir 'launcher.json'
  Check 'the start is counted' (Wait-For { Test-Path $file })
  Check 'under the shortcut' ((Get-Content $file -Raw | ConvertFrom-Json).launches.PSObject.Properties.Value -eq 1) (Get-Content $file -Raw)

  Hotkey; [void](Wait-For { Box })
  Type-Text 'e'
  Check 'typing shows results' (Wait-For { (Rows) -ge 2 }) (Rows)
  Start-Sleep -Milliseconds 700; Snap 'found'

  # Windows' own UI Automation asks, the way a screen reader does.
  $edit = Element (Box) $Kinds::Edit 'Search apps'
  Check 'a screen reader hears what is typed' ((Pattern-Of $edit ([Windows.Automation.ValuePattern])).Current.Value -eq 'e')
  # Windows brings a window to the front after a real key press. The one here is only
  # a message, so that works or not depending on what is in front already.
  if ([B]::GetForegroundWindow() -ne (Box)) { '      another window stayed in front, so the keyboard was not checked' }
  else { Check 'and that the keyboard is there' ($edit.Current.IsKeyboardFocusable -and $edit.Current.HasKeyboardFocus) }
  $list = Element (Box) $Kinds::List 'Results'; $items = @(Elements (Box) $Kinds::ListItem)
  Check 'it finds every result' ($items.Count -eq (Rows) -and -not ($items | Where-Object { -not $_.Current.Name })) $items.Count
  function Selected { (Pattern-Of $list ([Windows.Automation.SelectionPattern])).Current.GetSelection() }
  Check 'the first one is selected' ((Selected) -eq $items[0])
  Key 40
  Check 'the next one after a key' (Wait-For { (Selected) -eq $items[1] })
  (Pattern-Of $items[0] ([Windows.Automation.SelectionItemPattern])).Select()
  Check 'and it can select one itself' ((Selected) -eq $items[0])
  Type-Text 'zqzqzq'
  Check 'only the web is left for nonsense' (Wait-For { (Rows) -eq 1 }) (Rows)
  Snap 'web'
  Key 27
  Check 'escape closes it' (Wait-For { -not (Box) })
  Hotkey; [void](Wait-For { Box })
  Check 'it opens empty again' ((Rows) -eq 0) (Rows)
  Hotkey
  Check 'the hotkey closes it' (Wait-For { -not (Box) })
  Hotkey; [void](Wait-For { Box })
  [void][B]::PostMessageW((Box), $SYSKEYDOWN, [IntPtr]0x73, [IntPtr]0x20000001)
  Check 'so does Alt+F4' (Wait-For { -not (Box) })
  Hotkey
  Check 'and it opens after that' (Wait-For { Box })
  # What Windows says when another window gets the keyboard.
  [void][B]::PostMessageW((Box), $ACTIVATE, [IntPtr]::Zero, [IntPtr]::Zero)
  Check 'turning to another window closes it' (Wait-For { -not (Box) })

  $helper = Join-Path (Split-Path $RsExe) 'taskbar'
  if (Test-Path $helper) { Check 'the clear taskbar is on' ((Log) -match 'taskbar: clear taskbar on') }
  else { Check 'says why there is no clear taskbar' ((Log) -match 'taskbar: no clear taskbar here: Not included') }

  Set-Content $settings $on.Replace('true','false') -NoNewline
  $e = [Threading.EventWaitHandle]::OpenExisting("Nilam.Reload$(Suffix-Of $Dir)"); [void]$e.Set(); $e.Dispose()
  Check 'both end when switched off' (Wait-For { [B]::Find([uint32]$app.Id, 'Nilam.Window', 'NilamLauncher') -eq [IntPtr]::Zero -and [B]::Find([uint32]$app.Id, 'Nilam.Window', 'NilamTaskbar') -eq [IntPtr]::Zero })
  Check 'nothing went wrong' (-not ((Log) -match 'ERROR|CRASH')) (Log)
}
finally {
  Start-Process $RsExe -ArgumentList '--exit' -Wait
  if (-not $app.WaitForExit(5000)) { "stopping my own pid $($app.Id)"; $app.Kill(); $app.WaitForExit() }
  Remove-Item $Link -ErrorAction Ignore
  'settings.json','layout.json','launcher.json','widgets.log','ran.txt' | ForEach-Object { Remove-Item (Join-Path $Dir $_) -ErrorAction Ignore }
  Remove-Item $Dir -ErrorAction Ignore
}
"$fail failed"
exit [Math]::Min($fail, 1)
