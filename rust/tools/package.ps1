# Makes the files of a release in rust\dist:
#
#   install.ps1                    the installer, stamped with the tag and with the
#                                  checksum of the files it will install
#   Nilam-<ver>-install-x64.zip    those files
#   Nilam-<ver>-win-x64.zip        portable: the same without an installer and
#                                  without the nilam command, which manages an
#                                  installed copy and would turn the folder into one
#   SHA256SUMS.txt                 checksums of the files above
#
# `nilam update` looks for install.ps1 and SHA256SUMS.txt under those names, in the
# versions that are out there too. It publishes nothing.
#
#   .\taskbar\build.cmd            once, from the repository root
#   pwsh rust\tools\package.ps1
#Requires -Version 7
param(
  # Go on without the clear taskbar's helper, which needs a C++ compiler.
  [switch]$WithoutTaskbar,
  # Use the programs that are in target\release already.
  [switch]$NoBuild
)
$ErrorActionPreference = 'Stop'
$rust = Split-Path $PSScriptRoot
$root = Split-Path $rust
$dist = Join-Path $rust 'dist'

Push-Location $rust
try {
  if (-not $NoBuild) {
    cargo build --release --locked -p nilam-app -p nilam-cli
    if ($LASTEXITCODE) { throw 'the build failed' }
  }
  $version = ((cargo metadata --no-deps --locked --format-version 1 | ConvertFrom-Json).packages | Where-Object name -EQ 'nilam-app').version
  # Without the crates that only run while compiling.
  $crates = cargo tree -e 'normal,no-proc-macro' --prefix none --format '{p}|{l}' -p nilam-app -p nilam-cli --target x86_64-pc-windows-msvc |
    Where-Object { $_ -and $_ -notmatch '^nilam-' } | ForEach-Object { ($_ -replace ' \(\*\)$') } | Sort-Object -Unique
  $sources = @{}
  (cargo metadata --locked --format-version 1 --filter-platform x86_64-pc-windows-msvc | ConvertFrom-Json).packages |
    ForEach-Object { $sources["$($_.name) v$($_.version)"] = Split-Path $_.manifest_path }
}
finally { Pop-Location }
if (-not $version -or -not $crates) { throw 'cargo said nothing about the packages' }
$written = (Get-Content (Join-Path $root 'VERSION') -TotalCount 1).Trim()
if ($version -ne $written) { throw "rust\Cargo.toml says $version, but VERSION says $written" }

$app = Join-Path $rust 'target\release\Nilam.exe'
$cli = Join-Path $rust 'target\release\nilam-cli.exe'
foreach ($exe in $app, $cli) {
  $stamped = (Get-Item $exe).VersionInfo.ProductVersion
  if ($stamped -ne $version) { throw "$exe says it is $stamped, not $version. Build it again." }
  # Not part of Windows; see .cargo\config.toml.
  if ([Text.Encoding]::ASCII.GetString([IO.File]::ReadAllBytes($exe)) -match 'VCRUNTIME\d+\.dll') { throw "$exe needs $($Matches[0]), which a PC may not have" }
}

if (Test-Path $dist) { Remove-Item $dist -Recurse -Force }
$portable = New-Item -ItemType Directory (Join-Path $dist 'files\portable')
$install = Join-Path $dist 'files\install'
[void](New-Item -ItemType Directory (Join-Path $portable 'bin'), (Join-Path $portable 'fonts'))
Copy-Item $app (Join-Path $portable 'bin')
$helper = 'NilamTaskbar.dll', 'NilamTaskbarLoader.exe' | ForEach-Object { Join-Path $root "bin\taskbar\$_" }
if (-not $WithoutTaskbar) {
  if ($helper | Where-Object { -not (Test-Path $_) }) { throw 'the clear taskbar is not built: run taskbar\build.cmd, or package -WithoutTaskbar' }
  [void](New-Item -ItemType Directory (Join-Path $portable 'bin\taskbar'))
  Copy-Item $helper (Join-Path $portable 'bin\taskbar')
}
# By name: a font of your own in that folder may not be passed on.
foreach ($font in 'Michroma-Regular.ttf', 'Michroma-OFL.txt', 'README.txt') { Copy-Item (Join-Path $root "fonts\$font") (Join-Path $portable 'fonts') }
foreach ($file in 'check-font.ps1', 'README.md', 'LICENSE', 'NOTICE') { Copy-Item (Join-Path $root $file) $portable }
[IO.File]::WriteAllText((Join-Path $portable 'VERSION'), "$version`r`n")

# The licences of what is compiled in ask to come along. Each text once.
$texts = [ordered]@{}
foreach ($crate in $crates) {
  $name, $licence = $crate -split '\|'
  $wanted = if ($licence -match 'MIT') { 'license-mit*' } else { 'license*' }
  $file = Get-ChildItem $sources[$name] -File -Filter $wanted | Select-Object -First 1
  if (-not $file) { throw "$name ($licence) has no licence file" }
  $text = (Get-Content $file -Raw).Trim() -replace "`r`n", "`n"
  if (-not $texts.Contains($text)) { $texts[$text] = @() }
  $texts[$text] += $name
}
$mit = Get-Content (Join-Path $root 'LICENSE') -Raw
$mit = $mit.Substring($mit.IndexOf('Permission is hereby granted')).Trim() -replace "`r`n", "`n"
$texts["Copyright (c) The Rust Project Contributors`n`n$mit"] = @('The Rust standard library, https://github.com/rust-lang/rust')
$lines = @('Nilam contains the software below, under these licences.', '')
foreach ($text in $texts.Keys) { $lines += ('-' * 72), ($texts[$text] -join "`n"), '', $text, '' }
[IO.File]::WriteAllText((Join-Path $portable 'THIRD-PARTY.txt'), (($lines -join "`n") -replace "`n", "`r`n"))

Copy-Item $portable $install -Recurse
[void](New-Item -ItemType Directory (Join-Path $install 'bin\cli'))
Copy-Item $cli (Join-Path $install 'bin\cli\nilam.exe')
foreach ($file in 'install.ps1', 'install.cmd', 'uninstall.ps1') { Copy-Item (Join-Path $root $file) $install }

$zip = Join-Path $dist "Nilam-$version-install-x64.zip"
Compress-Archive -Path (Join-Path $install '*') -DestinationPath $zip
Compress-Archive -Path (Join-Path $portable '*') -DestinationPath (Join-Path $dist "Nilam-$version-win-x64.zip")
Remove-Item (Join-Path $dist 'files') -Recurse -Force

$hash = (Get-FileHash $zip -Algorithm SHA256).Hash.ToLower()
$installer = Get-Content (Join-Path $root 'install.ps1') -Raw
$stamped = $installer.Replace("`$ReleaseTag = ''", "`$ReleaseTag = 'v$version'").Replace("`$ReleaseSha256 = ''", "`$ReleaseSha256 = '$hash'")
if ($stamped -notmatch "ReleaseTag = 'v$([regex]::Escape($version))'" -or $stamped -notmatch "ReleaseSha256 = '$hash'") { throw 'could not stamp install.ps1: have the two placeholder lines changed?' }
[IO.File]::WriteAllText((Join-Path $dist 'install.ps1'), $stamped)

$sums = Get-ChildItem $dist -File | Sort-Object Name | ForEach-Object { '{0}  {1}' -f (Get-FileHash $_ -Algorithm SHA256).Hash.ToLower(), $_.Name }
[IO.File]::WriteAllLines((Join-Path $dist 'SHA256SUMS.txt'), $sums)
Get-ChildItem $dist -File | ForEach-Object { '{0,9:N0} KB  {1}' -f ($_.Length / 1KB), $_.Name }
