param(
    [Parameter(Mandatory)][ValidateSet('baseline','candidate')][string]$Build,
    [Parameter(Mandatory)][ValidateSet('x64','x86')][string]$Arch,
    [switch]$OptimizeCpu
)
$ErrorActionPreference = 'Stop'
$root = [IO.Path]::GetFullPath("$PSScriptRoot\..\..")
$labId = [guid]::NewGuid()
$dir = "$root\target\perf-v3\$Build-$Arch-$labId"
$copy = "$dir\source"
$payload = "$dir\payload"
New-Item -ItemType Directory -Path $copy,$payload | Out-Null
if ($Build -eq 'baseline') {
    $zip = "$root\target\v030\baseline\f231ec9.zip"
    if (!(Test-Path -LiteralPath $zip)) {
        $zip = "$dir\f231ec9.zip"
        & git -C $root archive --format=zip "--output=$zip" f231ec9
        if ($LASTEXITCODE) { throw '无法提取 f231ec9。' }
    }
    Expand-Archive -LiteralPath $zip -DestinationPath $copy
} else {
    foreach ($item in 'src','assets','.cargo','Cargo.toml','Cargo.lock','build.rs','rust-toolchain.toml') {
        Copy-Item -LiteralPath "$root\$item" -Destination $copy -Recurse
    }
}
function Replace-Once([string]$Text, [string]$Find, [string]$Replacement) {
    if ($Text.IndexOf($Find) -lt 0 -or $Text.IndexOf($Find) -ne $Text.LastIndexOf($Find)) { throw "测试插入点变化，$Find" }
    $Text.Replace($Find,$Replacement)
}
$window = "TODOListPerf.$labId"
$app = "$copy\src\app.rs"
$text = [IO.File]::ReadAllText($app).Replace("`r`n","`n")
$text = Replace-Once $text '"TODOList.NativeWindow"' "`"$window`""
$text = Replace-Once $text 'TODOList.SingleInstance' "$window.SingleInstance"
# 每个版本和架构占用独立的测试组合键，保留 Ctrl+Alt 修饰键。
$keys = switch ("$Build-$Arch") {
    'baseline-x64' { 21,22,23 }
    'baseline-x86' { 18,19,20 }
    'candidate-x64' { 15,16,17 }
    'candidate-x86' { 13,14,24 }
}
$text = Replace-Once $text "(HOTKEY_LIST, 'T' as u32," "(HOTKEY_LIST, VK_F$($keys[0]) as u32,"
$text = Replace-Once $text "(HOTKEY_ADD, 'N' as u32," "(HOTKEY_ADD, VK_F$($keys[1]) as u32,"
$text = Replace-Once $text "(HOTKEY_PREVIEW, 'P' as u32," "(HOTKEY_PREVIEW, VK_F$($keys[2]) as u32,"
# 接收测试坐标、读取注册结果、在所属线程退出。定时器和动画走原来的代码。
$text = Replace-Once $text '            WM_INPUT => {' @'
            n if n == WM_APP + 20 => {
                self.panel.test_point = Some(POINT{x:wparam as i32, y:lparam as i32});
                self.on_pointer_input(); 0
            }
            n if n == WM_APP + 21 => {
                (self.tray_added as isize) | ((self.hotkey_failures.is_empty() as isize) << 1)
                    | ((self.panel.listening as isize) << 2) | ((self.panel.open() as isize) << 3)
            }
            n if n == WM_APP + 22 => { DestroyWindow(hwnd); 0 }
            WM_INPUT => {
'@
[IO.File]::WriteAllText($app,$text)
$edge = "$copy\src\app\edge.rs"
$text = [IO.File]::ReadAllText($edge).Replace("`r`n","`n")
$text = Replace-Once $text '    listening: bool,' "    pub(super) listening: bool,`n    pub(super) test_point: Option<POINT>,"
$cursor = @'
        let mut p = POINT::default();
        if GetCursorPos(&mut p) == 0 {
            return None;
        }
'@
$text = Replace-Once $text $cursor.Replace("`r`n","`n") '        let p = self.panel.test_point?;'
[IO.File]::WriteAllText($edge,$text)
$settings = "$copy\src\settings.rs"
$text = Replace-Once ([IO.File]::ReadAllText($settings)) 'Software\Microsoft\Windows\CurrentVersion\Run' "Software\TODOListLab-$labId\Run"
[IO.File]::WriteAllText($settings,$text)
# 测试副本即使被单独启动，也不能走本机的真实数据目录。
$paths = if ($Build -eq 'baseline') { "$copy\src\store.rs" } else { "$copy\src\paths.rs" }
$text = Replace-Once ([IO.File]::ReadAllText($paths)) 'std::env::var_os("LOCALAPPDATA")' 'std::env::var_os("TODOLIST_PERF_DATA")'
$text = Replace-Once $text '.or_else(|| std::env::var_os("APPDATA"))' ''
[IO.File]::WriteAllText($paths,$text)
$env:Path = "$env:USERPROFILE\.cargo\bin;$env:Path"
$kits = Get-ItemPropertyValue 'HKLM:\SOFTWARE\Microsoft\Windows Kits\Installed Roots' KitsRoot10
$rc = Get-ChildItem (Join-Path $kits 'bin\*\x86\rc.exe') | Sort-Object { [version]$_.Directory.Parent.Name } -Descending | Select-Object -First 1 -ExpandProperty FullName
$target = if ($Arch -eq 'x64') { 'x86_64-pc-windows-msvc' } else { 'i686-pc-windows-msvc' }
Push-Location $copy
try {
    & $rc /nologo /fo "$dir\app.res" assets\TODOList.rc
    if ($LASTEXITCODE) { throw '测试资源编译失败。' }
    $options = if ($OptimizeCpu) { @('--config','profile.release.opt-level=2') } else { @() }
    & cargo rustc @options --release --locked --offline --target $target --target-dir "$dir\build" -- -C "link-arg=$dir\app.res"
    if ($LASTEXITCODE) { throw '测试副本编译失败。' }
} finally { Pop-Location }
Copy-Item -LiteralPath "$dir\build\$target\release\todolist.exe" -Destination "$payload\TODOList-$Arch.exe"
# 复用安装测试的独立产品、数据键、开始菜单及 MSI 数据库核对。
$installer = "$dir\msi"
New-Item -ItemType Directory -Path "$installer\tests" | Out-Null
Copy-Item -LiteralPath "$root\tests\installer.ps1" -Destination "$installer\tests"
foreach ($item in 'installer','assets','.cargo','Cargo.toml','rust-toolchain.toml') {
    Copy-Item -LiteralPath "$root\$item" -Destination $installer -Recurse
}
New-Item -ItemType Directory -Path "$installer\src" | Out-Null
Copy-Item -LiteralPath "$copy\src\main.rs" -Destination "$installer\src"
$lab = & "$installer\tests\installer.ps1" -BuildOnly -ExeDirectory $payload -LabId $labId -Architecture $Arch
$info = [pscustomobject]@{Id=$labId; Build=$Build; Arch=$Arch; Window=$window; Root=$dir; Package=$lab.$Arch; MsiHash=(Get-FileHash -LiteralPath $lab.$Arch).Hash; ExeHash=(Get-FileHash -LiteralPath "$payload\TODOList-$Arch.exe").Hash; Key=$lab.Key; Version=$lab.Version; Menu=$lab.Menu; Product=$lab.Products[$Arch]}
$info | ConvertTo-Json | Set-Content -LiteralPath "$dir\test.json" -Encoding utf8
$dir
