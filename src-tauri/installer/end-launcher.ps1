# Run by the installer and uninstaller (installer/hooks.nsh) before Tauri's "is running" check.
# Ends the launcher processes that run from this install folder: zirtola-launcher.exe and the
# msedgewebview2.exe of the WebView2 runtime shipped in it. Only processes whose exe is inside
# -Dir are touched (never a launcher installed somewhere else, never the system's WebView2).
#   -WaitSec     give a launcher that is already closing (the updater just started this setup) time to go
#   -Kill        then end what is left (Stop-Process, then taskkill /T /F)
#   -Elevate     then ask Windows (one UAC prompt) to end what is still left with administrator rights, and
#                wait up to -ElevateWaitSec for it. The prompt is shown by a separate hidden PowerShell, so an
#                unanswered prompt never holds up the setup; the elevated command only ends the process ids
#                found here, after checking again that their exe is in -Dir (a late "Yes" can't end the new
#                launcher the setup has started since).
# Exit code: how many zirtola-launcher.exe processes from -Dir are still there (0 = all gone).
#
# (0.2.19) Every list is wrapped in @(...) where it is used: Windows PowerShell 5.1 hands a one-item array
# back from a function as the item itself, and .Count of a single CimInstance is $null. 0.2.18 read that as
# "nothing running", so with the usual single leftover launcher it never waited, ended or retried anything.
param([Parameter(Mandatory)][string]$Dir, [int]$WaitSec = 0, [switch]$Kill, [switch]$Elevate, [int]$ElevateWaitSec = 60)
$ErrorActionPreference = 'SilentlyContinue'
$root = ($Dir.TrimEnd('\') + '\').ToLowerInvariant()

function Get-Ours {
    # A launcher running as administrator can show no exe path to a setup that isn't: counted as ours
    # (one launcher install per Windows user) so the elevated step gets its chance; never ended unchecked.
    @(Get-CimInstance Win32_Process -Filter "Name='zirtola-launcher.exe' OR Name='msedgewebview2.exe'" |
        Where-Object { ($_.ExecutablePath -and $_.ExecutablePath.ToLowerInvariant().StartsWith($root)) -or
                       (-not $_.ExecutablePath -and $_.Name -ieq 'zirtola-launcher.exe') })
}
function Get-Launchers { @(Get-Ours | Where-Object { $_.Name -ieq 'zirtola-launcher.exe' }) }

$found = @(Get-Launchers)
if ($found.Count -eq 0) { "no launcher running from $Dir"; exit 0 }
"launcher running from ${Dir}: pid $($found.ProcessId -join ', ')"

$deadline = (Get-Date).AddSeconds($WaitSec)
while (@(Get-Launchers).Count -gt 0 -and (Get-Date) -lt $deadline) { Start-Sleep -Milliseconds 250 }

if ($Kill -and @(Get-Launchers).Count -gt 0) {
    foreach ($p in @(Get-Ours | Where-Object { $_.ExecutablePath } | Sort-Object { $_.Name -ine 'zirtola-launcher.exe' })) {
        Stop-Process -Id $p.ProcessId -Force
    }
    Start-Sleep -Milliseconds 500
    foreach ($p in @(Get-Launchers | Where-Object { $_.ExecutablePath })) {
        # (the whole tree: the WebView2 processes and anything else it started)
        & taskkill.exe /PID $p.ProcessId /T /F 2>&1 | Out-Null
    }
    $deadline = (Get-Date).AddSeconds(5)
    while (@(Get-Launchers).Count -gt 0 -and (Get-Date) -lt $deadline) { Start-Sleep -Milliseconds 250 }
}

$left = @(Get-Launchers)
if ($Elevate -and $left.Count -gt 0) {
    $ids = ($left.ProcessId | ForEach-Object { [int]$_ }) -join ','
    $d = $root.Replace("'", "''")
    # runs elevated: only these ids, only if their exe is still in the install folder
    $cmd = "foreach (`$p in @(Get-Process -Id $ids -EA SilentlyContinue)) { if (`$p.Path -and `$p.Path.ToLowerInvariant().StartsWith('$d')) { & taskkill.exe /PID `$p.Id /T /F | Out-Null; Stop-Process -Id `$p.Id -Force -EA SilentlyContinue } }"
    $enc = [Convert]::ToBase64String([Text.Encoding]::Unicode.GetBytes($cmd))
    $ps = "$env:SystemRoot\System32\WindowsPowerShell\v1.0\powershell.exe"
    $asker = "Start-Process -FilePath '$ps' -Verb RunAs -WindowStyle Hidden -ArgumentList '-NoProfile -NonInteractive -EncodedCommand $enc'"
    "asking Windows to end pid $ids with administrator rights (waiting up to $ElevateWaitSec s)"
    $askEnc = [Convert]::ToBase64String([Text.Encoding]::Unicode.GetBytes($asker))
    Start-Process -FilePath $ps -WindowStyle Hidden -ArgumentList "-NoProfile -NonInteractive -EncodedCommand $askEnc" | Out-Null
    $deadline = (Get-Date).AddSeconds($ElevateWaitSec)
    while (@(Get-Launchers).Count -gt 0 -and (Get-Date) -lt $deadline) { Start-Sleep -Milliseconds 500 }
    $left = @(Get-Launchers)
}

if ($left.Count -gt 0) { "still running (could not be ended): pid $($left.ProcessId -join ', ')" } else { "all launcher processes from $Dir have ended" }
exit $left.Count
