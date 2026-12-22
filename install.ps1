<#
    Installs Nilam - desktop widgets for Windows - for the current user.

    From a published release - this is what the one-liner in the README runs:
        irm https://github.com/jithin-jz/nilam/releases/latest/download/install.ps1 | iex

    From an extracted Nilam-<version>-install-x64.zip:
        .\install.ps1

    No admin rights and nothing else to install first. The programs come ready
    made, and a download is only used if its checksum is the published one.

    -InstallDir <path>     where to install (default %LOCALAPPDATA%\Nilam)
    -NoStartup             do not start Nilam with Windows
    -NoLaunch              install without starting it
    -NoPath                do not put the nilam command on PATH
    -Ref <tag>             download and install that release, such as v3.0.0
    -SourcePath <path>     install from a folder or zip already on disk
    -SourceSha256 <hash>   refuse a zip that does not match
#>
# The parameters are read inside the child scope further down, which a static
# check cannot see.
[Diagnostics.CodeAnalysis.SuppressMessageAttribute('PSReviewUnusedParameter', '', Justification = 'Used inside the child scope.')]
[CmdletBinding()]
param(
    [string]$InstallDir = (Join-Path $env:LOCALAPPDATA 'Nilam'),
    [switch]$NoStartup,
    [switch]$NoLaunch,
    [switch]$NoPath,
    [string]$Ref,
    [string]$SourcePath,
    [string]$SourceSha256
)

# Filled in by rust\tools\package.ps1 when this file is published with a release, which
# ties a downloaded installer to one exact set of programs. In the repository both
# are empty, meaning "belongs to no release".
$ReleaseTag = ''
$ReleaseSha256 = ''

$failed = $false
try {
    # Everything runs in a child scope. Piped into iex, this script executes
    # inside the user's own session, and without the scope its settings and
    # helper functions would be left behind there.
    & {
        $ErrorActionPreference = 'Stop'
        $ProgressPreference = 'SilentlyContinue'    # the progress bar makes downloads several times slower

        # `nilam update` typed in PowerShell 7 hands that one's module folders down to
        # this Windows PowerShell, which then finds no Get-FileHash. Its own go first.
        # Only in a process of its own: piped into iex, this is the user's session.
        if ($PSCommandPath -and $PSVersionTable.PSVersion.Major -lt 6) {
            $env:PSModulePath = (Join-Path $PSHOME 'Modules') + ';' + $env:PSModulePath
        }

        $Repo = 'jithin-jz/nilam'
        $AppId = 'Nilam'            # folder, registry and process name
        $AppName = 'Nilam'          # the name a person reads
        $Publisher = 'jithin-jz'

        function Say ($m) { Write-Host $m }
        function Good ($m) { Write-Host "  OK    $m" -ForegroundColor Green }
        function Warn ($m) { Write-Host "  WARN  $m" -ForegroundColor Yellow }

        function Get-File ($url, $path) {
            try { Invoke-WebRequest -Uri $url -OutFile $path -UseBasicParsing }
            catch { throw "download failed ($url): $($_.Exception.Message)" }
        }

        # The processes started from one exe - not every one that shares its name.
        # Asked of Windows' management service rather than Get-Process, because
        # `nilam update` of 2.x is a 32-bit program and so starts a 32-bit
        # PowerShell, which cannot see where a 64-bit process comes from.
        function Get-Running ($exe) {
            $name = Split-Path $exe -Leaf
            @(Get-CimInstance Win32_Process -Filter "Name='$name'" | Where-Object { $_.ExecutablePath -ieq $exe } |
                ForEach-Object { Get-Process -Id $_.ProcessId -ErrorAction SilentlyContinue })
        }

        function Remove-Tree ($path) {
            # A file can stay locked for a moment after its process exits.
            for ($try = 1; $try -le 5; $try++) {
                try { Remove-Item -LiteralPath $path -Recurse -Force; return }
                catch { if ($try -eq 5) { throw "could not replace $path - is something using it? ($($_.Exception.Message))" }; Start-Sleep -Milliseconds 400 }
            }
        }

        function New-Shortcut ($path, $target, $workDir, $description) {
            $shell = New-Object -ComObject WScript.Shell
            $lnk = $shell.CreateShortcut($path)
            $lnk.TargetPath = $target
            $lnk.WorkingDirectory = $workDir
            $lnk.Description = $description
            $lnk.IconLocation = "$target,0"
            $lnk.Save()
        }

        # Adds or removes one folder in the user's PATH. The registry is edited
        # directly, keeping the value's type: [Environment]::SetEnvironmentVariable
        # rewrites PATH as a plain string, which stops entries such as
        # %USERPROFILE%\bin from expanding ever again.
        function Set-UserPath ($dir, [bool]$present) {
            $key = [Microsoft.Win32.Registry]::CurrentUser.OpenSubKey('Environment', $true)
            if (-not $key) { return $false }
            try {
                $raw = [string]$key.GetValue('Path', '', [Microsoft.Win32.RegistryValueOptions]::DoNotExpandEnvironmentNames)
                $kind = [Microsoft.Win32.RegistryValueKind]::ExpandString
                if ($key.GetValueNames() -contains 'Path') { $kind = $key.GetValueKind('Path') }
                # Split without dropping anything, and write nothing unless our
                # own entry has to change. A PATH often holds an empty entry or
                # a trailing ";", and those are not ours to tidy away.
                $parts = @($raw -split ';')
                $others = @($parts | Where-Object { $_.TrimEnd('\') -ine $dir.TrimEnd('\') })
                $isThere = $others.Count -ne $parts.Count
                if ($present -eq $isThere) { return $false }
                if (-not $present) { $new = $others -join ';' }
                elseif ($raw -eq '') { $new = $dir }
                # Keep a trailing ";" trailing, so that removing the entry again
                # gives back exactly the value that was there before.
                elseif ($raw.EndsWith(';')) { $new = $raw + $dir + ';' }
                else { $new = $raw + ';' + $dir }
                $key.SetValue('Path', $new, $kind)
                return $true
            }
            finally { $key.Close() }
        }

        # Tells running programs (Explorer, and so new terminals) that the
        # environment changed. Best effort: without it the change still applies
        # from the next sign-in.
        function Send-EnvironmentChanged {
            try {
                if (-not ('NilamInstall.Native' -as [type])) {
                    Add-Type -Namespace NilamInstall -Name Native -MemberDefinition '[DllImport("user32.dll", CharSet = CharSet.Unicode)] public static extern IntPtr SendMessageTimeout(IntPtr hWnd, uint msg, UIntPtr wParam, string lParam, uint flags, uint timeout, out UIntPtr result);'
                }
                $result = [UIntPtr]::Zero
                [void][NilamInstall.Native]::SendMessageTimeout([IntPtr]0xffff, 0x1A, [UIntPtr]::Zero, 'Environment', 2, 2000, [ref]$result)
            }
            catch { Write-Verbose "could not announce the PATH change: $($_.Exception.Message)" }
        }

        Say ''
        Say "$AppName - installer"
        Say '================='

        # Windows PowerShell 5.1 can still default to TLS 1.0, which GitHub refuses.
        try {
            [Net.ServicePointManager]::SecurityProtocol =
                [Net.ServicePointManager]::SecurityProtocol -bor [Net.SecurityProtocolType]::Tls12
        }
        catch { Write-Verbose "could not enable TLS 1.2 explicitly: $($_.Exception.Message)" }

        # ------------------------------------------------------------ requirements
        # Windows.Media.Control, which the media card needs, first appeared in
        # Windows 10 version 1809.
        $os = [Environment]::OSVersion.Version
        if ($os.Major -lt 10 -or $os.Build -lt 17763) {
            throw "Windows 10 version 1809 (build 17763) or later is required; this is build $($os.Build)."
        }
        $arch = $env:PROCESSOR_ARCHITEW6432
        if (-not $arch) { $arch = $env:PROCESSOR_ARCHITECTURE }
        # Windows on Arm runs programs for Intel and AMD, 64-bit ones since Windows 11.
        if (-not ($arch -eq 'AMD64' -or ($arch -eq 'ARM64' -and $os.Build -ge 22000))) {
            throw "a 64-bit Windows is required (on Arm, Windows 11). Nilam 2 runs on this one: https://github.com/$Repo/releases"
        }
        Good "Windows build $($os.Build), 64-bit"

        $InstallDir = [IO.Path]::GetFullPath($InstallDir)
        $exe = Join-Path $InstallDir 'bin\Nilam.exe'

        # Until 2.0 this app was called Desktop Widgets and lived in
        # %LOCALAPPDATA%\DesktopWidgets. Installing to the default folder
        # replaces that copy. Installing anywhere else leaves it alone, which
        # is also what keeps a test install from touching a real one.
        $oldDir = Join-Path $env:LOCALAPPDATA 'DesktopWidgets'
        $oldExe = Join-Path $oldDir 'bin\DesktopWidgets.exe'
        $isDefaultDir = $InstallDir.TrimEnd('\') -ieq (Join-Path $env:LOCALAPPDATA $AppId)
        $replaceOld = $isDefaultDir -and (Test-Path -LiteralPath $oldExe)
        $upgrade = (Test-Path -LiteralPath $exe) -or $replaceOld

        $temp = Join-Path ([IO.Path]::GetTempPath()) ('nilam-install-' + [guid]::NewGuid().ToString('N'))
        New-Item -ItemType Directory -Force $temp | Out-Null
        try {
            # ------------------------------------------------------------- get files
            # Works from an extracted zip, from the install folder itself, and from
            # the piped one-liner, where $PSScriptRoot is empty because there is no
            # script file on disk.
            # THIRD-PARTY.txt is in every package and nowhere else. In a clone of the
            # repository, bin\ has the C# app of 2.x once somebody has built it.
            $isNilam = { param($dir) -not ('bin\Nilam.exe', 'bin\cli\nilam.exe', 'THIRD-PARTY.txt' | Where-Object { -not (Test-Path -LiteralPath (Join-Path $dir $_)) }) }
            $files = $null
            $zip = $null
            $expected = $SourceSha256

            if ($SourcePath) {
                if (-not (Test-Path -LiteralPath $SourcePath)) { throw "-SourcePath '$SourcePath' does not exist." }
                $resolved = (Resolve-Path -LiteralPath $SourcePath).Path
                if (Test-Path -LiteralPath $resolved -PathType Container) { $files = $resolved } else { $zip = $resolved }
            }
            elseif (-not $Ref -and $PSScriptRoot -and (& $isNilam $PSScriptRoot)) {
                $files = $PSScriptRoot
                Good "installing from this folder: $files"
            }
            else {
                $want = $Ref
                if (-not $want) { $want = $ReleaseTag }
                if (-not $want) { throw "this copy of the installer belongs to no release. The README has the line that installs the latest one: https://github.com/$Repo#install. To install something else, name a release with -Ref, or files with -SourcePath." }
                if ($want -notmatch '^v\d+(\.\d+)+[\w.+-]*$') { throw "'$want' is not a release; they are named like v3.0.0." }
                $name = "Nilam-$($want.Substring(1))-install-x64.zip"
                $from = "https://github.com/$Repo/releases/download/$want"
                Say ''
                Say "  Downloading $want ..."
                if (-not $expected -and $want -eq $ReleaseTag) { $expected = $ReleaseSha256 }
                if (-not $expected) {
                    $sums = Join-Path $temp 'SHA256SUMS.txt'
                    Get-File "$from/SHA256SUMS.txt" $sums
                    $line = Get-Content -LiteralPath $sums | Where-Object { ($_ -split '\s+')[-1].TrimStart('*') -ieq $name } | Select-Object -First 1
                    if (-not $line) { throw "release $want has no $name. Releases before 3.0 come with an installer of their own: $from/install.ps1" }
                    $expected = ($line -split '\s+')[0]
                }
                $zip = Join-Path $temp $name
                Get-File "$from/$name" $zip
                Good 'downloaded'
            }

            if ($zip) {
                if ($expected) {
                    $actual = (Get-FileHash -LiteralPath $zip -Algorithm SHA256).Hash
                    if ($actual -ine $expected) {
                        throw "the files do not match their published checksum (expected $expected, got $actual). Nothing was installed."
                    }
                    Good 'checksum verified'
                }
                $files = Join-Path $temp 'files'
                Expand-Archive -LiteralPath $zip -DestinationPath $files -Force
            }
            elseif ($expected) {
                Warn '-SourceSha256 applies to a zip and was ignored for a folder'
            }

            # Everything is put together, and tried, in a folder of its own first.
            # The installed copy is not touched, and keeps running, until there is
            # one that works to replace it with. That also lets the installer run
            # from the very folder it installs to.
            $stage = Join-Path $temp 'stage'
            New-Item -ItemType Directory -Force $stage | Out-Null
            foreach ($item in 'bin', 'fonts', 'check-font.ps1', 'install.ps1', 'install.cmd', 'uninstall.ps1',
                'README.md', 'LICENSE', 'NOTICE', 'THIRD-PARTY.txt', 'VERSION') {
                $path = Join-Path $files $item
                if (Test-Path -LiteralPath $path) { Copy-Item -LiteralPath $path -Destination $stage -Recurse -Force }
            }
            foreach ($needed in 'bin\Nilam.exe', 'bin\cli\nilam.exe', 'fonts\Michroma-Regular.ttf', 'uninstall.ps1', 'THIRD-PARTY.txt', 'VERSION') {
                if (-not (Test-Path -LiteralPath (Join-Path $stage $needed))) { throw "the files are incomplete: $needed is missing. Nothing was changed." }
            }
            # Files from a zip that a browser fetched are marked as such, and Windows
            # would ask about Nilam at every sign-in.
            Get-ChildItem -LiteralPath $stage -Recurse -File | Unblock-File
            $version = ([string](Get-Content -LiteralPath (Join-Path $stage 'VERSION') -TotalCount 1)).Trim()

            # Started with --exit it ends at once, having shown that this PC can and
            # may run it. It gets an empty profile, so no running copy hears of it.
            # Not with Start-Process: this session's own environment would have to change.
            $trial = New-Object Diagnostics.ProcessStartInfo (Join-Path $stage 'bin\Nilam.exe'), '--exit'
            $trial.UseShellExecute = $false
            $trial.EnvironmentVariables['NILAM_STATE_DIR'] = Join-Path $temp 'profile'
            try {
                $process = [Diagnostics.Process]::Start($trial)
                if (-not $process.WaitForExit(20000)) { $process.Kill(); throw 'it does not respond' }
                if ($process.ExitCode -ne 0) { throw "it ended with code $($process.ExitCode)" }
            }
            catch { throw "Nilam $version does not run on this PC: $($_.Exception.Message) Nothing was changed." }
            Good "Nilam $version runs on this PC"

            # The clear taskbar's two files run inside Explorer (see taskbar\), and
            # only there on Windows 11 for Intel and AMD. Without them the option is
            # greyed out in the settings window.
            $taskbar = Join-Path $stage 'bin\taskbar'
            if ($os.Build -lt 22000 -or $arch -ne 'AMD64') {
                if (Test-Path -LiteralPath $taskbar) { Remove-Item -LiteralPath $taskbar -Recurse -Force }
            }
            elseif (-not (Test-Path -LiteralPath $taskbar)) { Warn 'the clear taskbar is not included in these files' }

            # ---------------------------------------------------------- stop running
            $running = @(Get-Running $exe)
            if ($running.Count -gt 0) {
                # It saves and closes when asked; anything that ignores the
                # request is stopped.
                try { Start-Process -FilePath $exe -ArgumentList '--exit' -Wait }
                catch { Write-Verbose "could not ask the running copy to exit: $($_.Exception.Message)" }
                foreach ($p in $running) { [void]$p.WaitForExit(5000) }
                $running | Where-Object { -not $_.HasExited } | Stop-Process -Force -ErrorAction SilentlyContinue
                foreach ($p in $running) { [void]$p.WaitForExit(3000) }
                Good 'stopped the running copy'
            }
            if ($replaceOld) {
                # 1.x has no way to be asked, so it is simply stopped.
                $oldRunning = @(Get-Process DesktopWidgets -ErrorAction SilentlyContinue |
                    Where-Object { $_.Path -and ($_.Path -ieq $oldExe) })
                if ($oldRunning.Count -gt 0) {
                    $oldRunning | Stop-Process -Force -ErrorAction SilentlyContinue
                    foreach ($p in $oldRunning) { [void]$p.WaitForExit(3000) }
                    Good 'stopped Desktop Widgets 1.x'
                }
            }

            # ------------------------------------------------------------ copy files
            New-Item -ItemType Directory -Force $InstallDir | Out-Null
            # bin\ only ever holds files this installer put there, and is replaced
            # whole. fonts\ is merged instead: it may hold a font the user added.
            # The others are what 2.x was compiled from on the spot.
            foreach ($old in 'bin', 'src', 'cli', 'assets', 'build.cmd', 'app.manifest') {
                $target = Join-Path $InstallDir $old
                if (Test-Path -LiteralPath $target) { Remove-Tree $target }
            }
            Copy-Item -Path (Join-Path $stage '*') -Destination $InstallDir -Recurse -Force
            Good "installed $version to $InstallDir"

            # --------------------------------------------- retire the 1.x install
            if ($replaceOld) {
                # The one thing of the user's in that folder is a font they may
                # have dropped in - their own copy of Anurati, say.
                $oldFonts = Join-Path $oldDir 'fonts'
                if (Test-Path -LiteralPath $oldFonts) {
                    Get-ChildItem -LiteralPath $oldFonts -File |
                        Where-Object { $_.Extension -in '.otf', '.ttf' } |
                        ForEach-Object {
                            $to = Join-Path (Join-Path $InstallDir 'fonts') $_.Name
                            if (-not (Test-Path -LiteralPath $to)) { Copy-Item -LiteralPath $_.FullName -Destination $to }
                        }
                }
                Remove-Tree $oldDir
                # Its `dwx` command was a copy dropped into the folder Windows
                # reserves for Store app aliases.
                $oldAlias = Join-Path $env:LOCALAPPDATA 'Microsoft\WindowsApps\dwx.exe'
                if (Test-Path -LiteralPath $oldAlias) { Remove-Item -LiteralPath $oldAlias -Force -ErrorAction SilentlyContinue }
                Good 'replaced Desktop Widgets 1.x - its layout, notes and weather location carry over on first start'
            }
            elseif (Test-Path -LiteralPath $oldExe) {
                Warn "Desktop Widgets 1.x is still installed in $oldDir. Remove it with the uninstall.ps1 in that folder, or there will be two sets of cards."
            }
        }
        finally {
            Remove-Item -LiteralPath $temp -Recurse -Force -ErrorAction SilentlyContinue
        }

        # ----------------------------------------------------------------- startup
        # A per-user Run value pointing straight at the exe. 1.x used a
        # Startup-folder shortcut that ran a VBScript launcher through wscript;
        # VBScript is being retired from Windows and was never needed.
        $runKey = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Run'
        $runValue = '"' + $exe + '"'
        $hadStartup = $null -ne (Get-ItemProperty -Path $runKey -Name $AppId -ErrorAction SilentlyContinue)

        $oldLnk = Join-Path ([Environment]::GetFolderPath('Startup')) 'DesktopWidgets.lnk'
        if ($replaceOld -and (Test-Path -LiteralPath $oldLnk)) {
            $old = (New-Object -ComObject WScript.Shell).CreateShortcut($oldLnk)
            # Only if it belonged to the install that was just replaced.
            if (("$($old.TargetPath) $($old.Arguments)").ToLowerInvariant().Contains($oldDir.ToLowerInvariant())) {
                Remove-Item -LiteralPath $oldLnk -Force
                $hadStartup = $true
            }
        }

        if ($NoStartup) {
            Warn 'not set to start with Windows (-NoStartup). It can be switched on in the settings window.'
        }
        elseif ($upgrade -and -not $hadStartup) {
            # It was turned off on purpose; an update must not turn it back on.
            Good 'start with Windows left off, as it was'
        }
        else {
            if (-not (Test-Path $runKey)) { New-Item -Path $runKey -Force | Out-Null }
            Set-ItemProperty -Path $runKey -Name $AppId -Value $runValue
            Good 'starts with Windows'
        }

        # ----------------------------------------------- start menu and apps list
        $startLnk = Join-Path ([Environment]::GetFolderPath('Programs')) "$AppName.lnk"
        New-Shortcut $startLnk $exe $InstallDir "$AppName - desktop widgets"
        Good 'added to the Start menu'

        # Makes it appear under Settings > Apps > Installed apps, with a working
        # Uninstall button. HKCU, so still no admin rights.
        $uninstallKey = "HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\$AppId"
        $uninstaller = Join-Path $InstallDir 'uninstall.ps1'
        New-Item -Path $uninstallKey -Force | Out-Null
        Set-ItemProperty -Path $uninstallKey -Name DisplayName -Value $AppName
        Set-ItemProperty -Path $uninstallKey -Name DisplayVersion -Value $version
        Set-ItemProperty -Path $uninstallKey -Name Publisher -Value $Publisher
        Set-ItemProperty -Path $uninstallKey -Name InstallLocation -Value $InstallDir
        Set-ItemProperty -Path $uninstallKey -Name DisplayIcon -Value "$exe,0"
        Set-ItemProperty -Path $uninstallKey -Name URLInfoAbout -Value "https://github.com/$Repo"
        Set-ItemProperty -Path $uninstallKey -Name UninstallString -Value "powershell.exe -NoProfile -ExecutionPolicy Bypass -File `"$uninstaller`" -InstallDir `"$InstallDir`""
        Set-ItemProperty -Path $uninstallKey -Name NoModify -Value 1 -Type DWord
        Set-ItemProperty -Path $uninstallKey -Name NoRepair -Value 1 -Type DWord
        $sizeKb = [int]((Get-ChildItem $InstallDir -Recurse -File | Measure-Object Length -Sum).Sum / 1KB)
        Set-ItemProperty -Path $uninstallKey -Name EstimatedSize -Value $sizeKb -Type DWord
        Good 'listed under Settings > Apps'

        # -------------------------------------------------------------------- path
        # bin\cli holds only the command-line tool. bin\ itself holds Nilam.exe,
        # the widgets - and since Windows file names are not case-sensitive, the
        # two cannot share a folder.
        if ($NoPath) {
            Warn 'the nilam command was not put on PATH (-NoPath)'
        }
        else {
            if (Set-UserPath (Join-Path $InstallDir 'bin\cli') $true) { Send-EnvironmentChanged }
            Good 'nilam command installed - open a new terminal and try: nilam version'
        }

        # ------------------------------------------------------------------ launch
        if (-not $NoLaunch) {
            Start-Process -FilePath $exe -WorkingDirectory $InstallDir
            Start-Sleep -Seconds 2
            if (@(Get-Running $exe).Count -gt 0) { Good 'the widgets are running' }
            else { Warn "the widgets did not stay running. See widgets.log in $(Join-Path $env:APPDATA $AppId)" }
        }

        Say ''
        Say 'Done.'
        Say "  Installed to : $InstallDir"
        Say "  Settings     : right-click any card, or click the icon in the notification area"
        Say "  Your data    : $(Join-Path $env:APPDATA $AppId)"
        Say "  Uninstall    : Settings > Apps, nilam uninstall, or uninstall.ps1 in the install folder"
        Say ''
    }
}
catch {
    Write-Host ''
    Write-Host "  FAIL  $($_.Exception.Message)" -ForegroundColor Red
    Write-Host ''
    # `nilam update` runs this from a folder of that name, in a window that closes
    # with it.
    if ($PSScriptRoot -and (Split-Path $PSScriptRoot -Leaf) -eq 'Nilam-update') {
        Write-Host '  Press Enter to close this window.'
        [void][Console]::ReadLine()
    }
    $failed = $true
}

# `exit` is only safe when this is running as a file. Piped into iex it would
# end the user's own PowerShell session - closing the window before the message
# above could be read.
if ($failed -and $PSCommandPath) { exit 1 }
