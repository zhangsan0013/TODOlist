$ErrorActionPreference = "Stop"

if (-not (Get-Command cargo -ErrorAction SilentlyContinue)) {
    $cargoBin = Join-Path $env:USERPROFILE ".cargo\bin"
    if (Test-Path (Join-Path $cargoBin "cargo.exe")) {
        $env:Path = "$cargoBin;$env:Path"
    } else {
        throw "未找到 cargo，请先安装 Rust 或将 .cargo\bin 加入环境变量 PATH。"
    }
}

Push-Location $PSScriptRoot
try {
    cargo test
    if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }

    $rc = (Get-Command rc.exe -ErrorAction SilentlyContinue).Source
    if (-not $rc) {
        $kits = Get-ItemPropertyValue 'HKLM:\SOFTWARE\Microsoft\Windows Kits\Installed Roots' KitsRoot10
        $rc = Get-ChildItem (Join-Path $kits 'bin\*\x86\rc.exe') |
            Sort-Object { [version]$_.Directory.Parent.Name } -Descending |
            Select-Object -First 1 -ExpandProperty FullName
    }
    if (-not $rc) { throw '请安装 Windows SDK 中的资源编译器 rc.exe。' }
    $resource = Join-Path $PSScriptRoot 'target\TODOList.res'
    & $rc /nologo /fo $resource assets\TODOList.rc
    if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }

    $metadata = cargo metadata --format-version 1 --no-deps
    if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
    $version = ($metadata | ConvertFrom-Json).packages[0].version
    $output = Join-Path $PSScriptRoot "dist\$version"
    New-Item -ItemType Directory -Force -Path $output | Out-Null

    $targets = [ordered]@{
        x64 = 'x86_64-pc-windows-msvc'
        x86 = 'i686-pc-windows-msvc'
    }
    foreach ($arch in $targets.Keys) {
        $target = $targets[$arch]
        # x64 侧栏开合的 CPU 实测优先，x86 维持体积优化。
        $options = if ($arch -eq 'x64') { @('--config','profile.release.opt-level=2') } else { @() }
        cargo rustc @options --release --target $target -- -C "link-arg=$resource"
        if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
        & .\installer\build-msi.ps1 -Arch $arch -Exe "target\$target\release\todolist.exe" -Version $version -Output $output -ResourceCompiler $rc
    }
    foreach ($arch in $targets.Keys) {
        Copy-Item -LiteralPath "target\$($targets[$arch])\release\todolist.exe" -Destination "$output\TODOList-$arch.exe" -Force
    }
    Get-ChildItem -LiteralPath $output | Select-Object Name, Length
}
finally {
    Pop-Location
}
