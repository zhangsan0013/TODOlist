param([Parameter(Mandatory)][int]$ProcessId, [int]$Seconds=60, [int]$Interval=5, [Parameter(Mandatory)][string]$Output)
$ErrorActionPreference='Stop'
Add-Type -TypeDefinition @"
using System;
using System.Runtime.InteropServices;
public static class TodoCounters {
    [DllImport("user32.dll")] public static extern uint GetGuiResources(IntPtr h, uint kind);
    [DllImport("user32.dll")] public static extern uint GetDpiForWindow(IntPtr h);
    [DllImport("user32.dll")] public static extern uint GetDpiForSystem();
}
"@
$p = Get-Process -Id $ProcessId
$version = (Get-Item -LiteralPath $p.Path).VersionInfo.ProductVersion
$exe = [IO.File]::ReadAllBytes($p.Path)
$arch = switch ([BitConverter]::ToUInt16($exe,[BitConverter]::ToInt32($exe,60)+4)) {0x8664 {'x64'} 0x14c {'x86'} default {throw 'unexpected architecture'}}
$start=[Diagnostics.Stopwatch]::StartNew()
for ($n=0; $n*$Interval -le $Seconds; $n++) {
    $delay=$n*$Interval*1000-$start.ElapsedMilliseconds
    if ($delay -gt 0) {Start-Sleep -Milliseconds $delay}
    if ($p.HasExited) {break}
    $perf=Get-CimInstance -ClassName Win32_PerfFormattedData_PerfProc_Process -Filter "IDProcess = $ProcessId"
    if (-not $perf) {throw 'missing process performance counters'}
    $p.Refresh()
    $dpi=if ($p.MainWindowHandle -ne [IntPtr]::Zero) { [TodoCounters]::GetDpiForWindow($p.MainWindowHandle) } else { [TodoCounters]::GetDpiForSystem() }
    $sample=[pscustomobject]@{time=(Get-Date -Format 'HH:mm:ss');version=$version;arch=$arch;visible=($p.MainWindowHandle -ne [IntPtr]::Zero);dpi=$dpi;cpuMs=$p.TotalProcessorTime.TotalMilliseconds;privateWSKiB=$perf.WorkingSetPrivate/1024;privateKiB=$perf.PrivateBytes/1024;totalWSKiB=$perf.WorkingSet/1024;handles=$p.HandleCount;gdi=[TodoCounters]::GetGuiResources($p.Handle,0);user=[TodoCounters]::GetGuiResources($p.Handle,1)}
    $sample | Export-Csv -LiteralPath $Output -NoTypeInformation -Append:($n -gt 0)
    if($n -eq 0 -or ($n+1)*$Interval -gt $Seconds){$sample | Format-List}
}
