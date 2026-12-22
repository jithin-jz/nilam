# Runs both versions with every card, each on a throwaway profile, and checks
# that the Rust one puts its cards where the C# one does, keeps what is typed in
# Notes, and has its menus and its tray icon. A menu opens for a moment at the
# mouse; the mouse, the keyboard, the clipboard and an installed Nilam are left
# alone. Build both versions first, as for check-app.ps1:
#
#   pwsh rust\tools\check-cards.ps1
#Requires -Version 7
param(
  [string]$RsExe = "$PSScriptRoot\..\target\release\Nilam.exe",
  [string]$CsExe = "$PSScriptRoot\..\..\bin\Nilam.exe"
)
. "$PSScriptRoot\check-common.ps1"
$root = Join-Path ([IO.Path]::GetTempPath()) "nilam-cards-$PID"
$notes = "$root\rs\notes.txt"
function Start-App($exe, $name) { $env:NILAM_STATE_DIR = "$root\$name"; $p = Start-Process $exe -PassThru; [void]$p.Handle; $p }
function Rects($p) { ([B]::Of([uint32]$p.Id) | ForEach-Object { $r=[B+R]::new(); [void][B]::GetWindowRect($_,[ref]$r); "$($r.L),$($r.T) $($r.Rt-$r.L)x$($r.B-$r.T)" } | Sort-Object) -join '; ' }
function Titled($start) { [B]::Of([uint32]$rs.Id) | Where-Object { [B]::Title($_).StartsWith($start) } | Select-Object -First 1 }
function Type-In($h, $text) { foreach ($c in $text.ToCharArray()) { if ($c -eq "`r") { [void][B]::PostMessageW($h, 0x100, 13, 1) }; [void][B]::PostMessageW($h, 0x102, [int]$c, 1) } }
# Opens a card's menu, reads it, and answers with a key: a first letter, or escape.
function Menu($h, $key) {
  [void][B]::PostMessageW($h, 0x7B, $h, -1)
  if (-not (Wait-For { [B]::Find([uint32]$rs.Id, '#32768', $null) -ne [IntPtr]::Zero })) { return 'no menu' }
  $m = [B]::Find([uint32]$rs.Id, '#32768', $null); [B]::Entries($m)
  if ($key -eq 27) { [void][B]::PostMessageW($m, 0x100, 27, 1) } else { [void][B]::PostMessageW($m, 0x102, $key, 1) }
}
$cs = $null; $rs = $null
try {
  foreach ($name in 'cs','rs') {
    [void](New-Item -ItemType Directory "$root\$name")
    Set-Content "$root\$name\settings.json" '{"version":1,"idlePhotos":false}' -NoNewline
    Set-Content "$root\$name\notes.txt" 'milk' -NoNewline
  }
  $cs = Start-App $CsExe 'cs'; $rs = Start-App $RsExe 'rs'
  $n = 0; [void](Wait-For { $script:n = [B]::Of([uint32]$cs.Id).Count; $n -ge 6 } 8000); Start-Sleep 1
  Check 'every card is where the C# one is' ((Rects $rs) -eq (Rects $cs) -and [B]::Of([uint32]$rs.Id).Count -ge 6) "$(Rects $rs) | $(Rects $cs)"
  Start-Process $CsExe -ArgumentList '--exit' -Wait -Environment @{ NILAM_STATE_DIR = "$root\cs" }

  foreach ($start in 'Weather: Click to set a city','System: CPU','Notes') { Check "a card says '$start'" ($null -ne (Titled $start)) }
  $hub = [B]::Find([uint32]$rs.Id, 'Nilam.Window', 'Nilam')
  Check 'the tray icon is there' ([B]::HasTrayIcon($hub))

  $w = Titled 'Notes'
  Type-In $w "eggs`r"
  Check 'typed notes are saved' (Wait-For { (Get-Content $notes -Raw) -ceq "eggs`r`nmilk" }) (Get-Content $notes -Raw)
  $got = Menu $w 27
  Check 'the text box has an edit menu' ($got -match '^-Cut,-Copy,-?Paste$') $got
  Start-Sleep -Milliseconds 200

  $clock = Titled ((Get-Date).ToString('hh.mm', [cultureinfo]::InvariantCulture))
  $got = Menu $clock ([int][char]'l')
  Check 'a card has the shared menu' ($got -ceq 'Settings...,Lock positions,Reset positions,|,Exit widgets') $got
  Check 'its entry locks the cards' (Wait-For { (Get-Content "$root\rs\layout.json" -Raw -ErrorAction Ignore) -match '"_locked":true' })
  $got = Menu $clock 27
  Check 'and is then ticked' ($got -match '\*Lock positions') $got
  Start-Sleep -Milliseconds 200

  # At once, so that the pause that normally saves has not come yet.
  Type-In $w 'x'
  $env:NILAM_STATE_DIR = "$root\rs"; Start-Process $RsExe -ArgumentList '--exit' -Wait
  Check '--exit ends it' ($rs.WaitForExit(5000) -and $rs.ExitCode -eq 0) $rs.ExitCode
  Check 'and saves what was typed just before' ((Get-Content $notes -Raw) -ceq "eggs`r`nxmilk") (Get-Content $notes -Raw)
  Check 'the tray icon is gone' (-not [B]::HasTrayIcon($hub))

  $rs = Start-App $RsExe 'rs'; [void](Wait-For { [B]::Of([uint32]$rs.Id).Count -ge 6 })
  [void](Menu (Titled 'System') ([int][char]'e'))
  Check 'the menu ends it too' ($rs.WaitForExit(5000) -and $rs.ExitCode -eq 0) $rs.ExitCode
  $log = Get-Content "$root\rs\widgets.log"
  Check 'nothing went wrong on the way' (-not ($log -match ' (ERROR|WARN) ')) ($log -join "`n")
}
finally {
  foreach ($p in $cs, $rs) { if ($p -and -not $p.WaitForExit(3000)) { "stopping my own pid $($p.Id)"; $p.Kill(); $p.WaitForExit() } }
  foreach ($name in 'cs','rs') { 'settings.json','layout.json','notes.txt','widgets.log' | ForEach-Object { Remove-Item "$root\$name\$_" -ErrorAction Ignore }; Remove-Item "$root\$name" -ErrorAction Ignore }
  Remove-Item $root -ErrorAction Ignore
}
"$fail failed"
exit [Math]::Min($fail, 1)
