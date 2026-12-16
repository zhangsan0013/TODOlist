param(
    [switch]$BuildOnly,
    [string]$ExeDirectory,
    [ValidateSet('x64', 'x86')][string]$Architecture,
    [guid]$LabId = [guid]::NewGuid()
)

$ErrorActionPreference = 'Stop'
$root = [IO.Path]::GetFullPath("$PSScriptRoot\..")
$lab = "$root\target\installer-lab\$LabId"
$name = "TODOListLab-$LabId"
$upgrade = $LabId.ToString('B').ToUpperInvariant()
$key = "Software\$name"
$run = "$key\Run"
$legacy = "$lab\旧版 数据"
$menu = Join-Path ([Environment]::GetFolderPath('Programs')) "$name.lnk"
$previous = Join-Path ([IO.Path]::GetTempPath()) $name
$original = '{7E6FFD60-FC91-4C08-A650-FA33992780C3}'
if ($LabId -eq [guid]::Empty -or $upgrade -eq $original -or (Test-Path -LiteralPath $lab) -or
    (Test-Path -LiteralPath "HKCU:\$key") -or (Test-Path -LiteralPath $menu) -or (Test-Path -LiteralPath $previous)) {
    throw '本次验证需要一组全新、独立的测试标识。'
}
if (-not (Get-Command cargo.exe -ErrorAction SilentlyContinue)) {
    $env:Path = "$env:USERPROFILE\.cargo\bin;$env:Path"
}
$version = (Get-Content -LiteralPath "$root\Cargo.toml" | Select-String '^version = "([^"]+)"').Matches[0].Groups[1].Value
$msi = New-Object -ComObject WindowsInstaller.Installer
New-Item -ItemType Directory -Path $lab | Out-Null

function Invoke-InstallerMethod($Object, $Method, [object[]]$Arguments) {
    $Object.GetType().InvokeMember($Method, 'InvokeMethod', $null, $Object, $Arguments)
}

function Invoke-InstallerSql($Database, $Sql) {
    $view = Invoke-InstallerMethod $Database OpenView $Sql
    try {
        [void](Invoke-InstallerMethod $view Execute)
        while ($row = Invoke-InstallerMethod $view Fetch) {
            try { $row.GetType().InvokeMember('StringData', 'GetProperty', $null, $row, @(1)) }
            finally { [void][Runtime.InteropServices.Marshal]::FinalReleaseComObject($row) }
        }
    } finally {
        [void](Invoke-InstallerMethod $view Close)
        [void][Runtime.InteropServices.Marshal]::FinalReleaseComObject($view)
    }
}

function Assert-Installer($Condition, $Description) {
    if (-not $Condition) { throw "验证失败，$Description。工作目录 $lab" }
}

# 只从隔离目录读取 MSI，逐项检查实际数据库后才允许调用 msiexec。
function Test-LabPackage($Path, [switch]$Old) {
    Assert-Installer ([IO.Path]::GetDirectoryName($Path) -eq $lab) '安装包目录不匹配'
    $db = Invoke-InstallerMethod $msi OpenDatabase $Path,0
    try {
        $product = Invoke-InstallerSql $db "SELECT ``Value`` FROM ``Property`` WHERE ``Property``='ProductCode'"
        $title = Invoke-InstallerSql $db "SELECT ``Value`` FROM ``Property`` WHERE ``Property``='ProductName'"
        $family = Invoke-InstallerSql $db "SELECT ``Value`` FROM ``Property`` WHERE ``Property``='UpgradeCode'"
        Assert-Installer ($title -eq $name -and $family -eq $upgrade) '产品身份未隔离'
        $component = Invoke-InstallerSql $db "SELECT ``ComponentId`` FROM ``Component`` WHERE ``Component``='App'"
        Assert-Installer ($component -and $component -notin '{D503708F-F39A-4B9A-8C21-8B7A5B9DD1A9}', '{375A2BF3-0B00-4BD4-B33D-F9FEAA37A5D1}') '组件仍使用原版标识'
        $related = @(Invoke-InstallerSql $db 'SELECT `UpgradeCode` FROM `Upgrade`')
        Assert-Installer ($related.Count -eq 2 -and !($related | Where-Object { $_ -ne $upgrade })) "升级范围未隔离 $upgrade / $($related.Count) / $related"
        $entries = @(Invoke-InstallerSql $db 'SELECT `Key` FROM `Registry`') + @(Invoke-InstallerSql $db 'SELECT `Key` FROM `RegLocator`')
        foreach ($entry in $entries) {
            Assert-Installer ($entry.StartsWith("$key\") -or $entry -in '[CommandKey]', '[StartupKey]') "注册表目标未隔离 $entry"
        }
        $shortcut = Invoke-InstallerSql $db 'SELECT `Name` FROM `Shortcut`'
        Assert-Installer ($shortcut -eq $name) '开始菜单目标未隔离'
        $startup = Invoke-InstallerSql $db "SELECT ``Target`` FROM ``CustomAction`` WHERE ``Action``='SelectRunKey'"
        Assert-Installer ($startup -eq $run) '测试启动项未隔离'
        $folder = if ($Old) { 'AppFolder' } else { 'INSTALLDIR' }
        $default = Invoke-InstallerSql $db "SELECT ``DefaultDir`` FROM ``Directory`` WHERE ``Directory``='$folder'"
        Assert-Installer ($default -eq $name) '应用目录未隔离'
        if ($Old) {
            $marker = Invoke-InstallerSql $db "SELECT ``Value`` FROM ``Property`` WHERE ``Property``='CommandKey'"
            Assert-Installer ($marker -eq "$key\$upgrade") '旧版注册表标记未隔离'
        } else {
            $storage = Invoke-InstallerSql $db "SELECT ``Value`` FROM ``Property`` WHERE ``Property``='StorageKey'"
            $startupKey = Invoke-InstallerSql $db "SELECT ``Value`` FROM ``Property`` WHERE ``Property``='StartupKey'"
            Assert-Installer ($startupKey -eq "$key\$upgrade\Startup") '模拟启动项默认位置未隔离'
            $base = Invoke-InstallerSql $db "SELECT ``Target`` FROM ``CustomAction`` WHERE ``Action``='LegacyLocation'"
            $path = Invoke-InstallerSql $db "SELECT ``Target`` FROM ``CustomAction`` WHERE ``Action``='DefaultProgram'"
            Assert-Installer ($base -eq $legacy -and $storage -eq "$key\Storage" -and $path -eq "$lab\默认 安装") '数据或程序位置未隔离'
        }
        return $product
    } finally {
        [void][Runtime.InteropServices.Marshal]::FinalReleaseComObject($db)
    }
}

$kits = Get-ItemPropertyValue 'HKLM:\SOFTWARE\Microsoft\Windows Kits\Installed Roots' KitsRoot10
$rc = Get-ChildItem (Join-Path $kits 'bin\*\x86\rc.exe') | Sort-Object { [version]$_.Directory.Parent.Name } -Descending | Select-Object -First 1 -ExpandProperty FullName
if (-not $ExeDirectory) {
    # 测试负载只读安装标记并输出数据目录，不启动应用、注册热键或访问真实 Run。
    $ExeDirectory = "$lab\payload"
    New-Item -ItemType Directory -Path $ExeDirectory | Out-Null
    $probe = @"
#[path=r"$root\src\paths.rs"] mod paths;
fn wide(value:&str) -> Vec<u16> { value.encode_utf16().chain([0]).collect() }
fn main() { match paths::data_directory() {
    Ok(path) => println!("{}", path.join("TODOList").display()),
    Err(message) => { eprintln!("{message}"); std::process::exit(1); }
} }
"@
    [IO.File]::WriteAllText("$lab\probe.rs", $probe)
    & $rc /nologo /fo "$lab\probe.res" "$root\assets\TODOList.rc"
    if ($LASTEXITCODE -ne 0) { throw '测试资源编译失败。' }
} elseif (-not $BuildOnly) { throw '自备二进制文件仅用于 -BuildOnly。' }

$products = @{}
$architectures = if ($Architecture) {
    if (-not $BuildOnly) { throw '单架构只用于 -BuildOnly。' }
    @($Architecture)
} else { @('x64', 'x86') }
foreach ($arch in $architectures) {
    $exe = "$ExeDirectory\TODOList-$arch.exe"
    if ($PSBoundParameters.ContainsKey('ExeDirectory')) { $version = (Get-Item -LiteralPath $exe).VersionInfo.ProductVersion }
    if (-not $PSBoundParameters.ContainsKey('ExeDirectory')) {
        $target = if ($arch -eq 'x64') { 'x86_64-pc-windows-msvc' } else { 'i686-pc-windows-msvc' }
        $deps = "$root\target\installer-lab\dependencies"
        & cargo build --manifest-path "$root\installer\Cargo.toml" --target $target --target-dir $deps --locked --offline
        if ($LASTEXITCODE -ne 0) { throw '测试负载依赖构建失败。' }
        $libs = "$deps\$target\debug\deps"
        $sys = Get-ChildItem -LiteralPath $libs -Filter 'libwindows_sys-*.rlib' | Select-Object -First 1 -ExpandProperty FullName
        & rustc --edition=2021 --target $target -C target-feature=+crt-static -C opt-level=z -C "link-arg=$lab\probe.res" -L "dependency=$libs" --extern "windows_sys=$sys" "$lab\probe.rs" -o $exe
        if ($LASTEXITCODE -ne 0) { throw '测试负载编译失败。' }
    }
    & "$root\installer\build-msi.ps1" -Arch $arch -Exe $exe -Version $version -Output $lab -LabId $LabId -ResourceCompiler $rc | Out-Null
    $products[$arch] = Test-LabPackage "$lab\TODOList-$arch.msi"
}
$info = [pscustomobject]@{
    Root=$lab; Version=$version; X64="$lab\TODOList-x64.msi"; X86="$lab\TODOList-x86.msi"
    Key=$key; RunKey=$run; Menu=$menu; LegacyBase=$legacy; UpgradeCode=$upgrade; Products=$products
}
$info | ConvertTo-Json | Set-Content -LiteralPath "$lab\lab.json" -Encoding utf8
if ($BuildOnly) { return $info }

function Invoke-LabInstall($Architecture, $Step, $Folder, [switch]$Uninstall, [switch]$ExpectFailure) {
    $package = if ($Architecture -eq 'old') { "$lab\old.msi" } else { "$lab\TODOList-$Architecture.msi" }
    $guid = Test-LabPackage $package -Old:($Architecture -eq 'old')
    Assert-Installer ($products[$Architecture] -eq $guid) '产品 ID 与隔离记录不一致'
    $action = if ($Uninstall) { '/x' } else { '/i' }
    $log = "$lab\$Step.log"
    $arguments = "$action `"$package`" /qn /norestart MSIRESTARTMANAGERCONTROL=Disable /l*v `"$log`""
    if ($Folder) { $arguments += " INSTALLDIR=`"$Folder`"" }
    $process = Start-Process -FilePath "$env:SystemRoot\System32\msiexec.exe" -ArgumentList $arguments -WindowStyle Hidden -Wait -PassThru
    $code = $process.ExitCode
    if ($ExpectFailure) { Assert-Installer ($code -eq 1603) "$Step 应在写入前终止，实际退出码 $code" }
    else { Assert-Installer ($code -eq 0) "$Step 安装服务退出码 $code，日志 $log" }
    Write-Host "$Step  msiexec=$code"
}

function Read-LabValue($SubKey, $Value = 'TODOList') {
    [Microsoft.Win32.Registry]::GetValue("HKEY_CURRENT_USER\$SubKey", $Value, $null)
}

function Test-LabInstall($Arch, $Folder, $Data) {
    $target = "$Folder\TODOList.exe"
    Assert-Installer ((Get-FileHash -LiteralPath $target).Hash -eq (Get-FileHash -LiteralPath "$ExeDirectory\TODOList-$Arch.exe").Hash) "$Arch 程序文件不匹配"
    Assert-Installer (Test-Path -LiteralPath $menu -PathType Leaf) '没有创建测试快捷方式'
    $shortcut = (New-Object -ComObject WScript.Shell).CreateShortcut($menu)
    Assert-Installer ($shortcut.TargetPath -eq $target -and $shortcut.WorkingDirectory.TrimEnd('\') -eq $Folder) '快捷方式目标或工作目录不正确'
    Assert-Installer ((Read-LabValue "$key\Storage" 'DataDirectory') -eq $Data) '记录的数据目录不正确'
    Assert-Installer (Test-Path -LiteralPath $Data -PathType Container) '未创建数据目录'
    Assert-Installer ((Get-Content -LiteralPath "$Folder\TODOList.install" -Raw).Contains("StorageKey=$key\Storage")) '安装标记未隔离'
    $reported = & $target
    Assert-Installer ($LASTEXITCODE -eq 0 -and $reported -eq $Data) "程序实际报告的数据位置不一致 $reported"
}

function Get-LabState($Product) {
    $msi.GetType().InvokeMember('ProductState', 'GetProperty', $null, $msi, @($Product))
}

# 基线脚本仍按原逻辑生成 0.2.0 的升级登记，只替换测试身份和路径。
function New-LegacyPackage {
    $old = "$lab\baseline"
    New-Item -ItemType Directory -Path "$old\installer", "$old\assets" | Out-Null
    Copy-Item -LiteralPath "$root\assets\TODOList.ico" -Destination "$old\assets\TODOList.ico"
    $builder = (git -C $root show f231ec9:installer/build-msi.ps1) -join "`n"
    if ($LASTEXITCODE -ne 0) { throw '读取 f231ec9 基线脚本失败。' }
    git -C $root show f231ec9:installer/_Validation.idt | Set-Content -LiteralPath "$old\installer\_Validation.idt" -Encoding ascii
    if ($LASTEXITCODE -ne 0) { throw '读取 f231ec9 基线校验表失败。' }
    $builder = $builder.TrimStart([char]0xfeff).Replace($original, $upgrade).Replace('Software\TODOList\',"$key\").Replace('Software\Microsoft\Windows\CurrentVersion\Run', $run)
    $builder = $builder.Replace('{D503708F-F39A-4B9A-8C21-8B7A5B9DD1A9}', [guid]::NewGuid().ToString('B').ToUpperInvariant())
    $builder = $builder.Replace('ProductName|TODOList',"ProductName|$name").Replace('StartMenu|ProgramMenuFolder|TODOList|',"StartMenu|ProgramMenuFolder|$name|")
    $builder = $builder.Replace('AppFolder|Programs|TODOList',"TempFolder|TARGETDIR|.'`n        'AppFolder|TempFolder|$name")
    [IO.File]::WriteAllText("$old\installer\build-msi.ps1", $builder, [Text.UTF8Encoding]::new($true))
    & "$old\installer\build-msi.ps1" -Arch x64 -Exe "$root\dist\0.2.0\TODOList-x64.exe" -Version '0.2.0' -Output $old | Out-Null
    Copy-Item -LiteralPath "$old\TODOList-x64.msi" -Destination "$lab\old.msi"
    $products['old'] = Test-LabPackage "$lab\old.msi" -Old
}

function Set-LabStartup($Folder) {
    [Microsoft.Win32.Registry]::SetValue("HKEY_CURRENT_USER\$run", 'TODOList', "`"$Folder\TODOList.exe`" --startup")
}

function Test-RetainedData($Folder) {
    foreach ($path in 'todos.txt', 'settings.txt', 'images\测试.png') {
        Assert-Installer ([IO.File]::ReadAllText("$Folder\$path") -ceq $path) "原始文件改变 $path"
    }
}

function Write-LabData($Folder) {
    New-Item -ItemType Directory -Path "$Folder\images" | Out-Null
    foreach ($path in 'todos.txt', 'settings.txt', 'images\测试.png') { [IO.File]::WriteAllText("$Folder\$path", $path) }
}

function Remove-LabKey {
    if ($key -ne "Software\TODOListLab-$LabId") { throw '隔离测试键不匹配。' }
    if (Test-Path -LiteralPath "HKCU:\$key") { Remove-Item -LiteralPath "HKCU:\$key" -Recurse }
}

New-LegacyPackage
$sid = [System.Security.Principal.WindowsIdentity]::GetCurrent().User.Value
$first = "$lab\中文 安装目录"
$data = "$first.data\$sid\TODOList"
$alternate = "$previous-跨盘 安装"
$portable = "$lab\便携 版"
$mutex = [Threading.Mutex]::new($false, 'Local\TODOListLab-Msi')
if (-not $mutex.WaitOne(120000)) { throw '另一组隔离安装测试尚未结束。' }
try {
    [IO.File]::WriteAllText("$lab\不可写", 'probe')
    Invoke-LabInstall x86 '00-invalid' "$lab\不可写\目录" -ExpectFailure
    Assert-Installer (!(Test-Path -LiteralPath $menu) -and !(Test-Path -LiteralPath "HKCU:\$key")) '失败后不应注册产品'
    Invoke-LabInstall x64 '01-install' $first
    Test-LabInstall x64 $first $data
    Assert-Installer ($null -eq (Read-LabValue $run)) '新装时意外开启启动项'
    $missing = "$lab\失效盘\TODOList"
    [Microsoft.Win32.Registry]::SetValue("HKEY_CURRENT_USER\$key\Storage", 'DataDirectory', $missing)
    & "$first\TODOList.exe" 2> "$lab\missing.log"
    Assert-Installer ($LASTEXITCODE -eq 1 -and !(Test-Path -LiteralPath $missing)) '原目录不可用时程序未中止'
    [Microsoft.Win32.Registry]::SetValue("HKEY_CURRENT_USER\$key\Storage", 'DataDirectory', $data)
    Write-LabData $data
    Set-LabStartup $first
    Invoke-LabInstall x86 '02-switch' $alternate
    Test-LabInstall x86 $alternate $data
    Test-RetainedData $data
    Assert-Installer (!(Test-Path -LiteralPath "$first\TODOList.exe") -and (Get-LabState $products.x64) -ne 5) '旧架构没有移除'
    Assert-Installer ((Read-LabValue $run) -eq "`"$alternate\TODOList.exe`" --startup") '跨盘升级后启动项未更新'
    Invoke-LabInstall x86 '03-uninstall' -Uninstall
    Assert-Installer (!(Test-Path -LiteralPath $menu) -and !(Test-Path -LiteralPath "$alternate\TODOList.exe")) '卸载后残留快捷方式或程序'
    Assert-Installer ($null -eq (Read-LabValue $run)) '卸载未清理本程序的启动项'
    Assert-Installer ((Read-LabValue "$key\Storage" 'DataDirectory') -eq $data) '卸载删除了定位记录'
    Test-RetainedData $data
    [Microsoft.Win32.Registry]::SetValue("HKEY_CURRENT_USER\$key\Storage", 'DataDirectory', $missing)
    Invoke-LabInstall x64 '04-missing' $alternate -ExpectFailure
    Assert-Installer (!(Test-Path -LiteralPath $missing)) '重新创建了已丢失的数据目录'
    [Microsoft.Win32.Registry]::SetValue("HKEY_CURRENT_USER\$key\Storage", 'DataDirectory', $data)
    Invoke-LabInstall x64 '05-reinstall' $alternate
    Test-LabInstall x64 $alternate $data
    Test-RetainedData $data
    Set-LabStartup $portable
    Invoke-LabInstall x86 '06-portable' $first
    Test-LabInstall x86 $first $data
    Assert-Installer ((Read-LabValue $run) -eq "`"$portable\TODOList.exe`" --startup") '升级覆盖了便携版启动项'
    Invoke-LabInstall x86 '07-remove' -Uninstall
    Assert-Installer ((Read-LabValue $run) -eq "`"$portable\TODOList.exe`" --startup") '卸载删除了便携版启动项'
    Remove-LabKey

    $oldData = "$legacy\TODOList"
    Write-LabData $oldData
    Invoke-LabInstall old '08-baseline'
    Assert-Installer (Test-Path -LiteralPath "$previous\TODOList.exe") '基线目录不匹配'
    Set-LabStartup $previous
    Invoke-LabInstall x86 '09-upgrade' $first
    Test-LabInstall x86 $first $oldData
    Test-RetainedData $oldData
    Assert-Installer (!(Test-Path -LiteralPath "$previous\TODOList.exe")) '未移除旧版程序'
    Assert-Installer ((Read-LabValue $run) -eq "`"$first\TODOList.exe`" --startup") '未更新原版启动项'
    Remove-ItemProperty -LiteralPath "HKCU:\$run" -Name 'TODOList'
    Invoke-LabInstall x64 '10-disabled' $alternate
    Test-LabInstall x64 $alternate $oldData
    Assert-Installer ($null -eq (Read-LabValue $run)) '升级后意外开启启动项'
    Invoke-LabInstall x64 '11-remove' -Uninstall
    Test-RetainedData $oldData
    Assert-Installer (!(Test-Path -LiteralPath $menu)) '开始菜单快捷方式未移除'
    Remove-LabKey

    # 仅有设置时也应选中原位置。保留原文件，移动操作仅限本轮测试目录。
    Assert-Installer ((Resolve-Path -LiteralPath $oldData).Path -eq "$lab\旧版 数据\TODOList") '旧数据目录超出隔离范围'
    Move-Item -LiteralPath "$oldData\todos.txt" -Destination "$lab\原清单.txt"
    Invoke-LabInstall x86 '12-settings-only' "$lab\仅设置"
    Test-LabInstall x86 "$lab\仅设置" $oldData
    Assert-Installer (!(Test-Path -LiteralPath "$oldData\todos.txt")) '安装创建了空清单'
    Invoke-LabInstall x86 '13-remove' -Uninstall
} finally {
    try {
        foreach ($arch in $products.Keys) {
            if ((Get-LabState $products[$arch]) -eq 5) { Invoke-LabInstall $arch "cleanup-$arch" -Uninstall }
        }
        Remove-LabKey
    } finally { $mutex.ReleaseMutex(); $mutex.Dispose() }
}
$info
