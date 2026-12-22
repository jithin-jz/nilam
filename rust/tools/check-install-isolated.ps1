# Used by check-install.ps1, in a Windows PowerShell of its own: makes the installer
# and uninstaller see an empty user account in $Root instead of the real one, and
# files from $Dist instead of GitHub. Everything here ends with the process.
[Diagnostics.CodeAnalysis.SuppressMessageAttribute('PSAvoidUsingInvokeExpression', '', Justification = 'A type has to be looked up again, after the redirection.')]
[Diagnostics.CodeAnalysis.SuppressMessageAttribute('PSAvoidOverwritingBuiltInCmdlets', '', Justification = 'The point of it: the scripts get files from $Dist.')]
[Diagnostics.CodeAnalysis.SuppressMessageAttribute('PSReviewUnusedParameter', '', Justification = 'Used inside a function, or there for the scripts to name.')]
param([string]$Root, [string]$Key, [string]$Dist, [string]$Temp = (Join-Path $Root 'Temp'))
$ErrorActionPreference = 'Stop'
$places = @{ Temp = $Temp }
foreach ($name in 'Local', 'Roaming', 'Temp', 'Programs', 'Startup', 'State') {
  if (-not $places[$name]) { $places[$name] = Join-Path $Root $name }
  [void](New-Item -ItemType Directory -Force $places[$name])
}
$env:LOCALAPPDATA = $places.Local; $env:APPDATA = $places.Roaming
$env:TEMP = $places.Temp; $env:TMP = $places.Temp; $env:NILAM_STATE_DIR = $places.State

# The registry: HKEY_CURRENT_USER is $Key for this process.
Add-Type -Namespace Isolated -Name Registry -MemberDefinition '[DllImport("advapi32.dll")] public static extern int RegOverridePredefKey(IntPtr key, IntPtr to);'
$isolatedKey = [Microsoft.Win32.Registry]::CurrentUser.CreateSubKey($Key)
if ([Isolated.Registry]::RegOverridePredefKey([IntPtr]([int]0x80000001), $isolatedKey.Handle.DangerousGetHandle())) { throw 'the registry could not be redirected' }
[void][Microsoft.Win32.Registry]::CurrentUser.CreateSubKey('Environment')

# The Start menu's folders, which Windows does not take from there. The scripts ask
# [Environment] for them, and get this one.
Add-Type -TypeDefinition @"
namespace Isolated {
  public static class Environment {
    public static string Root;
    public static System.OperatingSystem OSVersion { get { return System.Environment.OSVersion; } }
    public static string GetFolderPath(string name) {
      if (name != "Programs" && name != "Startup") throw new System.ArgumentException(name + " is not redirected");
      return System.IO.Path.Combine(Root, name);
    }
  }
}
namespace NilamInstall {
  public static class Native {
    public static System.IntPtr SendMessageTimeout(System.IntPtr w, uint m, System.UIntPtr p, string l, uint f, uint t, out System.UIntPtr r) { r = System.UIntPtr.Zero; return System.IntPtr.Zero; }
  }
}
"@
[Isolated.Environment]::Root = $Root
[psobject].Assembly.GetType('System.Management.Automation.TypeAccelerators')::Add('Environment', [Isolated.Environment])

# GitHub.
function Invoke-WebRequest {
  param([string]$Uri, [string]$OutFile, [switch]$UseBasicParsing)
  if ($Uri -notmatch '^https://github\.com/jithin-jz/nilam/releases/download/v[^/]+/([^/]+)$') { throw "unexpected address: $Uri" }
  $file = Join-Path $Dist $Matches[1]
  if (-not (Test-Path -LiteralPath $file)) { throw '(404) Not Found' }
  Copy-Item -LiteralPath $file -Destination $OutFile
}

# Nothing runs unless all of that holds. (A command line that names [Environment]
# itself fails here: PowerShell has looked it up before this file is read.)
if ((Test-Path 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Explorer\Advanced') -or
  (Invoke-Expression '[Environment]::GetFolderPath("Programs")') -ne $places.Programs -or
  -not [IO.Path]::GetTempPath().StartsWith($Temp)) { throw 'this process still sees the real user account' }
$ErrorActionPreference = 'Continue'
