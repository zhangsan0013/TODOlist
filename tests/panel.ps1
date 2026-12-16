param([string]$Arch='x64')
$ErrorActionPreference='Stop'
$project=Join-Path $PSScriptRoot '..'
$copy=Join-Path $project 'target\panel-test'
New-Item -ItemType Directory -Force -Path $copy | Out-Null
foreach($f in 'src','build.rs','Cargo.toml','Cargo.lock','rust-toolchain.toml','.cargo') {Copy-Item -LiteralPath "$project\$f" -Destination $copy -Recurse -Force}
$path=Join-Path $copy 'src\app.rs'
$text=[IO.File]::ReadAllText($path).Replace('            WM_INPUT => {', '            n if n==WM_APP+20 => { self.panel.test_point=POINT{x:wparam as i32,y:lparam as i32}; self.on_pointer_input(); 0 }'+"`n"+'            WM_INPUT => {')
[IO.File]::WriteAllText($path,$text)
$path=Join-Path $copy 'src\app\edge.rs'
$text=[IO.File]::ReadAllText($path).Replace('    side: Option<Side>,', '    pub(super) test_point:POINT,'+"`n"+'    side: Option<Side>,')
$a=$text.IndexOf('        let mut p = POINT::default();'); $b=$text.IndexOf('        if self.panel.open() {',$a)
if($a -lt 0 -or $b -lt 0){throw '请核对侧栏采样入口。'}
$text=$text.Substring(0,$a)+"        let p = self.panel.test_point;`n"+$text.Substring($b)
[IO.File]::WriteAllText($path,$text)
$target=if($Arch -eq 'x86'){'i686-pc-windows-msvc'}else{'x86_64-pc-windows-msvc'}
$env:Path="$env:USERPROFILE\.cargo\bin;$env:Path"
$opts=if($Arch -eq 'x64') { @('--config','profile.release.opt-level=2') } else { @() }
& cargo rustc @opts --offline --manifest-path "$copy\Cargo.toml" --release --target $target -- -C debug-assertions=yes
if($LASTEXITCODE){exit $LASTEXITCODE}
& "$PSScriptRoot\ui.ps1" -Exe "$copy\target\$target\release\todolist.exe" -PanelTest
