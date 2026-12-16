# 只编译隔离副本。工作区和发布目录中的程序都不会启动。
$ErrorActionPreference = 'Stop'
$root = [IO.Path]::GetFullPath("$PSScriptRoot\..\..")
$id = [Guid]::NewGuid().ToString('N')
$run = "$root\target\gallery\$id"
$source = "$run\source"
New-Item -ItemType Directory -Path $source | Out-Null
foreach ($item in 'src','assets','.cargo','build.rs','Cargo.toml','Cargo.lock','rust-toolchain.toml') {
    Copy-Item -LiteralPath "$root\$item" -Destination $source -Recurse
}
$app = "$source\src\app.rs"
$text = [IO.File]::ReadAllText($app)
if (!$text.Contains('"TODOList.NativeWindow.Preview"') -or !$text.Contains('let isolated = false;')) {
    throw '隔离入口已变化，请核对测试副本。'
}
$text = $text.Replace('"TODOList.NativeWindow.Preview"', "`"TODOList.Gallery.$id`"")
$guard = @"
let isolated = false;
    if !isolated || std::env::var_os("TODOLIST_GALLERY").is_none() {
        return Err("仅供隔离图片测试".into());
    }
"@
$text = $text.Replace('let isolated = false;', $guard)
[IO.File]::WriteAllText($app,$text)
$paths = "$source\src\paths.rs"
$text = [IO.File]::ReadAllText($paths)
if (!$text.Contains('std::env::var_os("LOCALAPPDATA")')) { throw '数据目录入口已变化。' }
$text = $text.Replace('std::env::var_os("LOCALAPPDATA")','std::env::var_os("TODOLIST_GALLERY")')
[IO.File]::WriteAllText($paths,$text)

$cargo = (Get-Command cargo -ErrorAction SilentlyContinue).Source
if (!$cargo) { $cargo = "$env:USERPROFILE\.cargo\bin\cargo.exe" }
$kits = Get-ItemPropertyValue 'HKLM:\SOFTWARE\Microsoft\Windows Kits\Installed Roots' KitsRoot10
$rc = Get-ChildItem (Join-Path $kits 'bin\*\x86\rc.exe') | Sort-Object { [version]$_.Directory.Parent.Name } -Descending | Select-Object -First 1 -ExpandProperty FullName
Push-Location $source
try {
    & $rc /nologo /fo "$run\app.res" assets\TODOList.rc | Out-Host
    if ($LASTEXITCODE) { throw '资源编译失败。' }
    $hashes = @{}
    foreach ($arch in 'x64','x86') {
        $target = if ($arch -eq 'x64') { 'x86_64-pc-windows-msvc' } else { 'i686-pc-windows-msvc' }
        & $cargo rustc --release --offline --locked --target $target --target-dir "$run\build" -- -C debug-assertions=yes -C "link-arg=$run\app.res" | Out-Host
        if ($LASTEXITCODE) { throw "$arch 测试版编译失败。" }
        $exe = "$run\Gallery-$arch.exe"
        Copy-Item -LiteralPath "$run\build\$target\release\todolist.exe" -Destination $exe
        $hashes[$arch] = (Get-FileHash -LiteralPath $exe).Hash
    }
    $hashes | ConvertTo-Json | Set-Content -LiteralPath "$run\hashes.json" -Encoding utf8
} finally { Pop-Location }
$run
