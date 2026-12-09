# Run by the installer and uninstaller (installer/hooks.nsh) before Tauri's "is running" check.
# Ends the launcher processes that run from this install folder: zirtola-launcher.exe and the
# msedgewebview2.exe of the WebView2 runtime shipped in it. Only processes whose exe is inside
# -Dir are touched (never a launcher installed somewhere else, never the system's WebView2).
#   -WaitSec  give a launcher that is already closing (the updater just started this setup) time to go
#   -Kill     then end what is left (Stop-Process, then taskkill /T /F)
# Exit code: how many zirtola-launcher.exe processes from -Dir are still there (0 = all gone).
param([Parameter(Mandatory)][string]$Dir, [int]$WaitSec = 0, [switch]$Kill)
$ErrorActionPreference = 'SilentlyContinue'
$root = ($Dir.TrimEnd('\') + '\').ToLowerInvariant()

function Get-Ours {
    # WMI reports the exe path of every process of this user, elevated ones included.
    @(Get-CimInstance Win32_Process -Filter "Name='zirtola-launcher.exe' OR Name='msedgewebview2.exe'" |
        Where-Object { $_.ExecutablePath -and $_.ExecutablePath.ToLowerInvariant().StartsWith($root) })
}
function Get-Launchers { @(Get-Ours | Where-Object { $_.Name -ieq 'zirtola-launcher.exe' }) }

$found = Get-Launchers
if ($found.Count -eq 0) { "no launcher running from $Dir"; exit 0 }
"launcher running from ${Dir}: pid $($found.ProcessId -join ', ')"

$deadline = (Get-Date).AddSeconds($WaitSec)
while ((Get-Launchers).Count -gt 0 -and (Get-Date) -lt $deadline) { Start-Sleep -Milliseconds 250 }

if ($Kill) {
    foreach ($p in (Get-Ours | Sort-Object { $_.Name -ine 'zirtola-launcher.exe' })) {
        Stop-Process -Id $p.ProcessId -Force
    }
    Start-Sleep -Milliseconds 500
    foreach ($p in (Get-Launchers)) {
        # (the whole tree: the WebView2 processes and anything else it started)
        & taskkill.exe /PID $p.ProcessId /T /F 2>&1 | Out-Null
    }
    $deadline = (Get-Date).AddSeconds(5)
    while ((Get-Launchers).Count -gt 0 -and (Get-Date) -lt $deadline) { Start-Sleep -Milliseconds 250 }
}

$left = Get-Launchers
if ($left.Count) { "still running (could not be ended): pid $($left.ProcessId -join ', ')" } else { "all launcher processes from $Dir have ended" }
exit $left.Count
