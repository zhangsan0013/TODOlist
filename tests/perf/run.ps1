param(
    [Parameter(Mandatory)][string]$Directory,
    [ValidateRange(0,3600)][int]$IdleSeconds = 300,
    [ValidateRange(0,10)][int]$Batches = 3
)
$ErrorActionPreference='Stop'
$base = [IO.Path]::GetFullPath("$PSScriptRoot\..\..\target\perf-v3")
$dir = (Get-Item -LiteralPath $Directory).FullName
$lab = Get-Content -LiteralPath "$dir\test.json" -Raw | ConvertFrom-Json
$id = [guid]$lab.Id
$exe = "$dir\installed\TODOList.exe"
$program = Split-Path -Parent $exe
$data = "$program.data\$([System.Security.Principal.WindowsIdentity]::GetCurrent().User.Value)\TODOList"
$key = "HKCU:\Software\TODOListLab-$id"
$menu = Join-Path ([Environment]::GetFolderPath('Programs')) "TODOListLab-$id.lnk"
$package = "$dir\msi\target\installer-lab\$id\TODOList-$($lab.Arch).msi"
if ((Split-Path -Parent $dir) -ne $base -or $dir -ne $lab.Root -or $lab.Package -ne $package -or
    $lab.Key -ne "Software\TODOListLab-$id" -or $lab.Window -ne "TODOListPerf.$id" -or $lab.Menu -ne $menu -or
    (Get-FileHash -LiteralPath $package).Hash -ne $lab.MsiHash -or (Test-Path -LiteralPath $key) -or
    (Test-Path -LiteralPath $menu) -or (Test-Path -LiteralPath $program)) { throw '隔离测试身份或目录校验失败。' }
function Invoke-TestMsi([string]$Action) {
    $gate = [Threading.Mutex]::new($false,'Local\TODOListLab-Msi')
    if (!$gate.WaitOne(240000)) {throw '另一个隔离安装测试正在进行。'}
    try {
        $args = "/$Action `"$package`" /qn /norestart MSIRESTARTMANAGERCONTROL=Disable /l*v `"$dir\$Action.log`""
        if ($Action -eq 'i') { $args += " INSTALLDIR=`"$program`"" }
        $p = Start-Process -FilePath "$env:SystemRoot\System32\msiexec.exe" -WindowStyle Hidden -ArgumentList $args -Wait -PassThru
        if ($p.ExitCode) { throw "MSI 退出码 $($p.ExitCode)，日志 $dir\$Action.log" }
        Write-Host "MSI $Action 0 $id"
    } finally { $gate.ReleaseMutex(); $gate.Dispose() }
}
Invoke-TestMsi i
try {
    if ((Get-FileHash -LiteralPath $exe).Hash -ne $lab.ExeHash -or
        (Get-ItemPropertyValue -LiteralPath "$key\Storage" -Name DataDirectory) -ne $data -or
        !(Get-Content -LiteralPath "$program\TODOList.install" -Raw).Contains("StorageKey=$($lab.Key)\Storage") -or
        !(Test-Path -LiteralPath $menu)) { throw '安装后的程序、标记或独立数据目录不匹配。' }
    $items = @('TODOLIST_V1'; foreach ($i in 1..60) {"0`t0`t$i`t测试待办 $i"})
    [IO.File]::WriteAllLines("$data\todos.txt",[string[]]$items)
    [IO.File]::WriteAllText("$data\settings.txt","dark=false`nhotkeys=true`nedge=both`nauto_hide=true`ndelay_ms=350`n")
    & python -B -u "$PSScriptRoot\measure.py" $dir $data $IdleSeconds $Batches
    if ($LASTEXITCODE) { throw '性能采样失败。' }
} finally {
    Invoke-TestMsi x
    if ((Test-Path -LiteralPath $menu) -or (Test-Path -LiteralPath $exe)) { throw '隔离副本或快捷方式卸载失败。' }
    if ($key -eq "HKCU:\Software\TODOListLab-$id" -and (Test-Path -LiteralPath $key)) {
        Remove-Item -LiteralPath $key -Recurse
    }
}
