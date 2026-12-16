param([Parameter(Mandatory)][string]$Directory)
$ErrorActionPreference = 'Stop'
$dir = (Get-Item -LiteralPath $Directory).FullName
$base = [IO.Path]::GetFullPath("$PSScriptRoot\..\..\target\perf-v3")
$lab = Get-Content -Raw -LiteralPath "$dir\test.json" | ConvertFrom-Json
if ($lab.Root -ne $dir -or (Split-Path -Parent $dir) -ne $base) { throw '未知实验目录。' }
$focus = 'ole32.dll','comdlg32.dll','comctl32.dll','WindowsCodecs.dll','imm32.dll','msctf.dll','shell32.dll','gdi32.dll','dwmapi.dll','uxtheme.dll','combase.dll'
$recorded = @{}
$timer = [Diagnostics.Stopwatch]::StartNew()
while ($timer.Elapsed.TotalSeconds -lt 800) {
    if (Test-Path -LiteralPath "$dir\samples.csv") {
        $line = Get-Content -LiteralPath "$dir\samples.csv" -Tail 1
        if ($line -match '^(candidate|baseline),x(64|86),(\d+),(\d+),([^,]+),') {
            $iteration = $Matches[3]
            $testId = [int]$Matches[4]
            $stage = $Matches[5]
            # 跨进程读取模块，等首次创建控件后再记录交互进程。
            if (!$recorded.ContainsKey($testId) -and $stage -notin 'startup','first_visible','warm_start','warm_tick','visible_start','visible_tick') {
                $proc = Get-Process -Id $testId -ErrorAction SilentlyContinue
                if ($proc -and $proc.Path -eq "$dir\installed\TODOList.exe") {
                    $mods = $proc.Modules | Where-Object { $_.ModuleName -in $focus } | ForEach-Object { $_.ModuleName.ToLowerInvariant() }
                    $shot = [pscustomobject]@{Batch=$iteration; Pid=$testId; Stage=$stage; Loaded=($mods -join ',')}
                    $shot | Export-Csv -LiteralPath "$dir\modules.csv" -NoTypeInformation -Append
                    $recorded[$testId] = $true
                    if ($iteration -eq '3') { break }
                }
            }
        }
    }
    if ((Test-Path -LiteralPath "$dir\x.log") -and !(Test-Path -LiteralPath "$dir\installed\TODOList.exe")) { break }
    Start-Sleep -Seconds 2
}
if ($recorded.Count -ne 4) { throw "仅记录了 $($recorded.Count) 个进程，预期 1 个静默进程和 3 个交互进程。" }
