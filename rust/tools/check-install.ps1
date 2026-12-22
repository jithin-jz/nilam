# Installs, updates, breaks and removes what is in rust\dist, the way the one-liner,
# `nilam update` and `nilam uninstall` do, in a pretend user account. The real one,
# with an installed Nilam, is left alone, and compared at the end. The cards are
# seen on the desktop for some seconds, and a console window at the end.
#
#   pwsh rust\tools\package.ps1
#   pwsh rust\tools\check-install.ps1
#
# The 2.x it updates from is built from the tag v2.3.2, which has to be there.
#Requires -Version 7
param([string]$Dist = "$PSScriptRoot\..\dist", [switch]$WithoutOriginal)
$Dist = (Resolve-Path $Dist).Path
$repository = (Resolve-Path "$PSScriptRoot\..\..").Path
$fail = 0
if (-not $WithoutOriginal) {
  git -C $repository rev-parse --verify --quiet 'refs/tags/v2.3.2' > $null
  if ($LASTEXITCODE) { throw 'the tag v2.3.2 is not here: git fetch --tags, or check -WithoutOriginal' }
}
function Check($name, $ok, $detail) { if ($ok) { "ok    $name" } else { "FAIL  $name  $detail"; $script:fail++ } }
function Wait-For([scriptblock]$t, $ms = 8000) { $sw = [Diagnostics.Stopwatch]::StartNew(); while ($sw.ElapsedMilliseconds -lt $ms) { if (& $t) { return $true }; Start-Sleep -Milliseconds 100 }; return $false }

$real = Join-Path $env:LOCALAPPDATA 'Nilam'
function Get-Real {
  $key = [Microsoft.Win32.Registry]::CurrentUser
  $listed = $key.OpenSubKey('Software\Microsoft\Windows\CurrentVersion\Uninstall\Nilam')
  $lnk = Join-Path ([Environment]::GetFolderPath('Programs')) 'Nilam.lnk'
  @(
    $key.OpenSubKey('Environment').GetValue('Path', '', 'DoNotExpandEnvironmentNames')
    ${key}?.OpenSubKey('Software\Microsoft\Windows\CurrentVersion\Run')?.GetValue('Nilam')
    if ($listed) { $listed.GetValueNames() | Sort-Object | ForEach-Object { "$_=$($listed.GetValue($_))" } }
    if (Test-Path $lnk) { (Get-FileHash $lnk).Hash }
    if (Test-Path $real) { Get-ChildItem $real -Recurse -File | ForEach-Object { "$($_.FullName) $($_.Length) $($_.LastWriteTimeUtc.Ticks)" } }
    Get-CimInstance Win32_Process -Filter "Name='Nilam.exe'" | Where-Object { $_.ExecutablePath -like "$real\*" } | ForEach-Object { "running $($_.ProcessId)" }
  ) -join "`n"
}
$before = Get-Real

# The path has what used to break scripts: a space and an "&".
$root = Join-Path ([IO.Path]::GetTempPath()) "nilam-install-check-$PID\R&D apps"
[void](New-Item -ItemType Directory $root)
$root = (Get-Item $root).FullName
$key = "Software\Nilam-install-check-$PID"
$dir = Join-Path $root 'Local\Nilam'
$exe = Join-Path $dir 'bin\Nilam.exe'
$version = [regex]::Match((Get-Content "$Dist\install.ps1" -Raw), "ReleaseTag = 'v([^']+)'").Groups[1].Value
$PS64 = "$env:SystemRoot\System32\WindowsPowerShell\v1.0\powershell.exe"
$PS32 = "$env:SystemRoot\SysWOW64\WindowsPowerShell\v1.0\powershell.exe"
# Runs a line of Windows PowerShell in the pretend account; $out has what it said.
function Invoke-Isolated($line, $shell = $PS64, $from = $Dist, $temp = "$root\Temp") {
  $script:out = (& $shell -NoProfile -ExecutionPolicy Bypass -Command ". '$PSScriptRoot\check-install-isolated.ps1' -Root '$root' -Key '$key' -Dist '$from' -Temp '$temp'; $line" 2>&1 | ForEach-Object { "$_" }) -join "`n"
}
# The same, started as a program does that was itself started from PowerShell 7: with
# that one's modules in front, which Windows PowerShell cannot use.
function Invoke-FromSeven($line, $shell = $PS64) {
  $start = [Diagnostics.ProcessStartInfo]::new($shell)
  '-NoProfile', '-ExecutionPolicy', 'Bypass', '-Command', ". '$PSScriptRoot\check-install-isolated.ps1' -Root '$root' -Key '$key' -Dist '$Dist' -Temp '$root\Temp'; $line" | ForEach-Object { $start.ArgumentList.Add($_) }
  $start.Environment['PSModulePath'] = "$PSHOME\Modules;$env:ProgramFiles\WindowsPowerShell\Modules;$env:SystemRoot\System32\WindowsPowerShell\v1.0\Modules"
  $start.RedirectStandardInput = $start.RedirectStandardOutput = $true
  $process = [Diagnostics.Process]::Start($start); $process.StandardInput.Close()
  $script:out = $process.StandardOutput.ReadToEnd(); $process.WaitForExit()
}
function Get-Key($path) { [Microsoft.Win32.Registry]::CurrentUser.OpenSubKey("$key\$path", $true) }
function Get-Listed($name) { $k = Get-Key 'Software\Microsoft\Windows\CurrentVersion\Uninstall\Nilam'; if ($k) { $k.GetValue($name) } }
function Get-Startup { $k = Get-Key 'Software\Microsoft\Windows\CurrentVersion\Run'; if ($k) { $k.GetValue('Nilam') } }
function Get-UserPath { (Get-Key 'Environment').GetValue('Path', $null, 'DoNotExpandEnvironmentNames') }
function Get-App($path = $exe) { @(Get-CimInstance Win32_Process -Filter "Name='Nilam.exe'" | Where-Object { $_.ExecutablePath -ieq $path }) }
function Get-Target { (New-Object -ComObject WScript.Shell).CreateShortcut("$root\Programs\Nilam.lnk").TargetPath }

try {
  # What was there: a PATH of the user's own, and Desktop Widgets 1.x.
  $k = [Microsoft.Win32.Registry]::CurrentUser.CreateSubKey("$key\Environment")
  $userPath = '%USERPROFILE%\bin;;C:\Tools;'
  $k.SetValue('Path', $userPath, 'ExpandString'); $k.Close()
  $old = "$root\Local\DesktopWidgets"
  [void](New-Item -ItemType Directory "$old\bin", "$old\fonts", "$root\Startup")
  Set-Content "$old\bin\DesktopWidgets.exe" 'old'; Set-Content "$old\fonts\Mine.otf" 'a font'
  $lnk = (New-Object -ComObject WScript.Shell).CreateShortcut("$root\Startup\DesktopWidgets.lnk"); $lnk.TargetPath = "$old\bin\DesktopWidgets.exe"; $lnk.Save()

  '-- the one-liner'
  Invoke-Isolated "Invoke-Expression (Get-Content -LiteralPath '$Dist\install.ps1' -Raw)"
  Check 'it ends well' ($out -match '(?m)^Done\.' -and $out -notmatch 'WARN|FAIL') $out
  Check 'the download was checked' ($out -match 'checksum verified') $out
  Check 'the right version is there' ((Get-Content "$dir\VERSION") -eq $version -and (Get-Item $exe).VersionInfo.ProductVersion -eq $version)
  Check 'the widgets run' ((Get-App).Count -eq 1)
  Check 'they start with Windows' ((Get-Startup) -eq "`"$exe`"") (Get-Startup)
  Check 'the Start menu has them' ((Get-Target) -eq $exe) (Get-Target)
  Check 'PATH has the command, and what it had' ((Get-UserPath) -ceq "$userPath$dir\bin\cli;" -and (Get-Key 'Environment').GetValueKind('Path') -eq 'ExpandString') (Get-UserPath)
  Check 'Settings > Apps lists it' ((Get-Listed 'DisplayVersion') -eq $version -and (Get-Listed 'InstallLocation') -eq $dir -and (Get-Listed 'EstimatedSize') -gt 1000)
  Check '1.x is gone, but for its font' (-not (Test-Path $old) -and -not (Test-Path "$root\Startup\DesktopWidgets.lnk") -and (Test-Path "$dir\fonts\Mine.otf"))
  Check 'nothing is left in the temp folder' (-not (Get-ChildItem "$root\Temp" -Filter 'nilam-install-*'))
  Check 'the command knows its install' ((& "$dir\bin\cli\nilam.exe" help) -match 'nilam uninstall')

  '-- a damaged download'
  $app = (Get-App).ProcessId
  $bad = Join-Path $root 'bad'; Copy-Item $Dist $bad -Recurse
  $zip = "$bad\Nilam-$version-install-x64.zip"
  $bytes = [IO.File]::ReadAllBytes($zip); $bytes[$bytes.Length / 2] = $bytes[$bytes.Length / 2] -bxor 1; [IO.File]::WriteAllBytes($zip, $bytes)
  Invoke-Isolated "& '$bad\install.ps1'; `"code `$LASTEXITCODE`"" -from $bad
  Check 'it is refused' ($out -match 'do not match their published checksum' -and $out -match 'code 1') $out
  Check 'and the widgets go on' ((Get-App).ProcessId -eq $app)

  '-- a program that does not run'
  Expand-Archive "$Dist\Nilam-$version-install-x64.zip" "$root\broken"
  Set-Content "$root\broken\bin\Nilam.exe" 'not a program'
  Invoke-Isolated "& '$root\broken\install.ps1'; `"code `$LASTEXITCODE`""
  Check 'it is refused too' ($out -match 'does not run on this PC.*Nothing was changed' -and $out -match 'code 1') $out
  Check 'and the widgets go on' ((Get-App).ProcessId -eq $app)

  '-- a clone of the repository with the C# app built in it'
  $clone = Join-Path $root 'clone'; [void](New-Item -ItemType Directory "$clone\bin\cli")
  Copy-Item "$repository\install.ps1", "$repository\VERSION" $clone; Set-Content "$clone\bin\Nilam.exe", "$clone\bin\cli\nilam.exe" 'C#'
  Invoke-Isolated "& '$clone\install.ps1'; `"code `$LASTEXITCODE`""
  Check 'it is not taken for a release' ($out -match 'belongs to no release' -and $out -match 'code 1' -and (Get-App).ProcessId -eq $app) $out

  '-- an older release'
  Invoke-Isolated "& '$Dist\install.ps1' -Ref v2.3.2; `"code `$LASTEXITCODE`""
  Check 'it says what to use instead' ($out -match 'v2\.3\.2/install\.ps1' -and $out -match 'code 1') $out

  '-- an update, as `nilam update` starts it'
  (Get-Key 'Software\Microsoft\Windows\CurrentVersion\Run').DeleteValue('Nilam')
  Set-Content "$dir\bin\left-over.dll" 'x'
  Invoke-Isolated "& '$Dist\install.ps1' -InstallDir '$dir'; `"code `$LASTEXITCODE`""
  Check 'it ends well' ($out -match '(?m)^Done\.' -and $out -notmatch 'WARN|FAIL') $out
  Check 'the running copy is replaced' ($out -match 'stopped the running copy' -and (Get-App).Count -eq 1 -and (Get-App).ProcessId -ne $app)
  Check 'starting with Windows stays off' ($null -eq (Get-Startup)) (Get-Startup)
  Check 'the added font stays, old files do not' ((Test-Path "$dir\fonts\Mine.otf") -and -not (Test-Path "$dir\bin\left-over.dll"))
  Check 'PATH has the command once' ((Get-UserPath) -ceq "$userPath$dir\bin\cli;") (Get-UserPath)

  '-- an update from PowerShell 7'
  $app = (Get-App).ProcessId
  $own = Join-Path $root 'Nilam-update'; [void](New-Item -ItemType Directory $own); Copy-Item "$Dist\install.ps1" $own
  Invoke-FromSeven "& '$own\install.ps1' -InstallDir '$dir'; `"code `$LASTEXITCODE`"" $PS32
  Check 'it ends well' ($out -match '(?m)^Done\.' -and $out -match 'checksum verified' -and $out -notmatch 'WARN|FAIL|Press Enter' -and (Get-App).ProcessId -ne $app) $out
  Invoke-FromSeven "& '$own\install.ps1' -InstallDir '$dir' -Ref v2.3.2; `"code `$LASTEXITCODE`""
  Check 'a failure stays on the screen until it is read' ($out -match 'FAIL.*(?s).*Press Enter.*code 1') $out

  '-- a repair from the install folder itself'
  Invoke-Isolated "& '$dir\install.ps1' -NoLaunch; `"code `$LASTEXITCODE`""
  Check 'it ends well' ($out -match '(?m)^Done\.' -and $out -match 'installing from this folder' -and (Test-Path $exe) -and (Get-App).Count -eq 0) $out

  '-- removing it'
  Set-Content "$root\State\notes.txt" 'milk'
  $data = "$root\Roaming\Nilam"; [void](New-Item -ItemType Directory $data); Set-Content "$data\notes.txt" 'milk'
  Invoke-FromSeven "& '$dir\uninstall.ps1' -InstallDir '$dir'"
  Check 'the folder is gone' (-not (Test-Path $dir)) $out
  Check 'and every entry' (-not (Test-Path "$root\Programs\Nilam.lnk") -and -not (Get-Listed 'DisplayName') -and -not (Get-Startup))
  Check 'PATH is what it was' ((Get-UserPath) -ceq $userPath) (Get-UserPath)
  Check 'the notes are kept' (Test-Path "$data\notes.txt")

  if (-not $WithoutOriginal) {
    '-- from 2.x, whose `nilam update` is a 32-bit program'
    $source = Join-Path $root '2.x'
    git -C $repository archive --format=zip --output "$source.zip" v2.3.2
    Expand-Archive "$source.zip" $source
    # That one builds in the temp folder, and cannot when its path has an "&".
    Invoke-Isolated "& '$source\install.ps1' -InstallDir '$dir'" $PS32 -temp (Join-Path (Split-Path $root) 'Temp')
    $was = (Get-Item $exe -ErrorAction Ignore).VersionInfo.ProductVersion
    Check '2.x is installed and runs' ($was -like '2.*' -and (Get-App).Count -eq 1 -and (Test-Path "$dir\src\WidgetApp.cs")) $out
    Invoke-Isolated "& '$Dist\install.ps1' -InstallDir '$dir'; `"code `$LASTEXITCODE`"" $PS32
    Check 'the update ends well' ($out -match '(?m)^Done\.' -and $out -notmatch 'WARN|FAIL' -and $out -match 'stopped the running copy') $out
    Check "$was became $version, and runs" ((Get-Item $exe).VersionInfo.ProductVersion -eq $version -and (Get-App).Count -eq 1)
    Check 'its source is gone' (-not (Get-ChildItem $dir | Where-Object Name -In 'src', 'cli', 'assets', 'build.cmd', 'app.manifest'))
    Check 'it still starts with Windows' ((Get-Startup) -eq "`"$exe`"") (Get-Startup)
    Check 'Settings > Apps has the new version' ((Get-Listed 'DisplayVersion') -eq $version)
  }

  '-- nilam uninstall, elsewhere'
  # Two copies with one profile: the second would leave again at once.
  if (Test-Path $exe) { Start-Process $exe -ArgumentList '--exit' -Environment @{ NILAM_STATE_DIR = "$root\State" } -Wait; [void](Wait-For { -not (Get-App) }) }
  $other = Join-Path $root 'Other place\Nilam'; $otherExe = "$other\bin\Nilam.exe"
  Invoke-Isolated "& '$Dist\install.ps1' -InstallDir '$other' -NoStartup -NoPath"
  Check 'it is there and runs' ((Get-App $otherExe).Count -eq 1) $out
  $variables = @{ LOCALAPPDATA = "$root\Local"; APPDATA = "$root\Roaming"; TEMP = "$root\Temp"; TMP = "$root\Temp"; NILAM_STATE_DIR = "$root\State" }
  $asked = New-Object Diagnostics.ProcessStartInfo "$other\bin\cli\nilam.exe", 'uninstall'
  $asked.UseShellExecute = $false; $asked.RedirectStandardInput = $true; $asked.RedirectStandardOutput = $true
  foreach ($name in $variables.Keys) { $asked.Environment[$name] = $variables[$name] }
  $p = [Diagnostics.Process]::Start($asked); $p.StandardInput.Close(); $said = $p.StandardOutput.ReadToEnd(); $p.WaitForExit()
  Check 'without a person it wants --yes' ($p.ExitCode -eq 1 -and $said -match [regex]::Escape($other) -and $said -match '--yes' -and (Test-Path $otherExe)) $said
  $asked.Arguments = 'uninstall --yes'
  $p = [Diagnostics.Process]::Start($asked); $p.StandardInput.Close(); $said = $p.StandardOutput.ReadToEnd(); $p.WaitForExit()
  Check 'with it, all of it goes' ($p.ExitCode -eq 0 -and (Wait-For { -not (Test-Path $other) } 20000)) $said
  Check 'the notes are kept' (Test-Path "$data\notes.txt")
  Invoke-Isolated "& '$dir\uninstall.ps1' -InstallDir '$dir' -Purge" -from $Dist
  if (-not $WithoutOriginal) { Check 'unless told otherwise' (-not (Test-Path $data) -and -not (Test-Path $dir)) $out }
}
finally {
  # Only what was started from the pretend account's folders.
  Get-CimInstance Win32_Process -Filter "Name='Nilam.exe'" | Where-Object { $_.ExecutablePath -like "$([WildcardPattern]::Escape($root))\*" } | ForEach-Object { "stopping my own $($_.ProcessId)"; Stop-Process -Id $_.ProcessId -Force }
  [Microsoft.Win32.Registry]::CurrentUser.DeleteSubKeyTree($key, $false)
  Start-Sleep -Milliseconds 300
  Remove-Item (Split-Path $root) -Recurse -Force -ErrorAction Continue
}
$after = Get-Real
Check 'the real install is as it was' ($after -ceq $before) (Compare-Object ($before -split "`n") ($after -split "`n") | Out-String)
"$fail failed"
exit [int]($fail -gt 0)
