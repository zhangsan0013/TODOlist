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

    foreach ($target in 'x86_64-pc-windows-msvc', 'i686-pc-windows-msvc') {
        cargo rustc --release --target $target -- -C "link-arg=$resource"
        if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
    }

    New-Item -ItemType Directory -Force -Path dist | Out-Null
    Copy-Item target/x86_64-pc-windows-msvc/release/todolist.exe dist/TODOList-x64.exe -Force
    Copy-Item target/i686-pc-windows-msvc/release/todolist.exe dist/TODOList-x86.exe -Force

    Get-ChildItem dist/TODOList-*.exe | Select-Object Name, Length
}
finally {
    Pop-Location
}
