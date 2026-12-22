# Asks the C# half and the Rust half the same questions, here and now, and compares
# the answers byte for byte. Unlike the recording in rust\app-cases this does not
# depend on the Windows build, so it is what CI runs.
#
#   .\build.cmd oracle
#   cargo build --release -p nilam-oracle      in rust\
#   pwsh rust\tools\compare.ps1
#Requires -Version 7
param([string]$CsExe = "$PSScriptRoot\..\..\bin\Oracle.exe", [string]$RsExe = "$PSScriptRoot\..\target\release\nilam-oracle.exe")
$ErrorActionPreference = 'Stop'
$CsExe = (Resolve-Path $CsExe).Path
$RsExe = (Resolve-Path $RsExe).Path

$results = [IO.File]::ReadAllLines("$PSScriptRoot\..\oracle\inputs.jsonl") | ForEach-Object -ThrottleLimit 4 -Parallel {
  $ErrorActionPreference = 'Stop'
  $case = $_ | ConvertFrom-Json -DateKind String
  $want, $got = foreach ($exe in $using:CsExe, $using:RsExe) {
    $start = [Diagnostics.ProcessStartInfo]::new($exe)
    foreach ($argument in $case.args) { $start.ArgumentList.Add($argument) }
    $start.RedirectStandardInput = $start.RedirectStandardOutput = $true
    $start.StandardInputEncoding = $start.StandardOutputEncoding = [Text.Encoding]::Latin1
    $process = [Diagnostics.Process]::Start($start)
    # Read while writing, or both sides wait once a pipe is full.
    $reading = $process.StandardOutput.ReadToEndAsync()
    $process.StandardInput.Write($case.stdin); $process.StandardInput.Close()
    if (-not $process.WaitForExit(100000)) { $process.Kill(); "no end: $exe" }
    elseif ($process.ExitCode) { "code $($process.ExitCode): $exe" }
    else { $reading.Result }
  }
  $asked = $case.stdin.Split("`n"); $a = $want.Split("`n"); $b = $got.Split("`n")
  $at = 0; while ($at -lt $a.Count -and $a[$at] -ceq $b[$at]) { $at++ }
  [pscustomobject]@{
    Name = $case.name; Answers = $a.Count - 1; Same = $got -ceq $want
    Detail = "line $($at + 1): $($asked[$at])`n      C#    $($a[$at])`n      Rust  $($b[$at])"
  }
}

# A half that answers nothing, or fails the same way as the other, proves nothing.
$bad = @($results | Where-Object { -not $_.Same -or $_.Answers -lt 1 })
$bad | ForEach-Object { "FAIL  $($_.Name), $($_.Detail)" }
"$(@($results).Count) cases, $(($results | Measure-Object Answers -Sum).Sum) answers, $($bad.Count) case(s) differ"
if (-not $results) { throw 'nothing was compared' }
exit [int]($bad.Count -gt 0)
