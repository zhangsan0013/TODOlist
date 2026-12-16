# MSI 安装验证

2026 年 12 月 16 日在 Windows 11 x64 上用 Rust 1.77.2 和 Windows SDK 离线构建测试包。两种架构均执行了当前用户安装。测试使用独立的产品、组件、升级 GUID、开始菜单名称、临时目录及 `HKCU\Software\TODOListLab-<GUID>`，启动项指向该测试键下的 `Run`。旧包由 `f231ec9` 的安装脚本和 `dist/0.2.0` 的 x64 文件生成，替换测试身份和路径。新版测试负载只调用 `src/paths.rs` 并输出实际数据目录。

| 场景 | 实测结果 |
| --- | --- |
| 安装向导 | x64、x86 均可浏览和输入目录。输入相对路径后可在原窗口修正。D 盘中文、空格路径及数据位置与确认前的预览一致。 |
| 新装与旧数据 | 新装创建 `<程序目录>.data\<当前用户 SID>\TODOList`。有旧清单或只有旧设置时，向导显示并沿用原位置。 |
| 升级与重装 | C 盘 v0.2.0 x64 升级到 D 盘新版 x86，并验证新版双向切换架构。程序散列、快捷方式目标和工作目录均匹配，重装可找回原来的清单、设置、图片。 |
| 登录启动 | 原安装版开启时更新为带引号的新路径并保留 `--startup`。原来关闭时维持关闭。升级和卸载保留同名便携版命令，正常卸载移除本安装版命令。 |
| 异常目录 | 目标父路径为文件、记录的数据目录缺失时，安装在写入前以 1603 中止。启动探针也拒绝缺失的数据目录。双架构单元测试用未挂载的盘符和高于可用空间的需求量覆盖失败分支。 |

## 复现

在含 `f231ec9` 的 Git 工作区根目录使用 PowerShell 7。需要 Windows Installer 可创建自定义操作进程、可交互桌面、项目工具链、Git 及本机 `dist/0.2.0/TODOList-x64.exe`。跨盘用例使用非系统盘工作区和系统盘临时目录。

```powershell
.\tests\installer.ps1
.\tests\installer-ui.ps1
foreach ($target in 'x86_64-pc-windows-msvc', 'i686-pc-windows-msvc') {
    cargo test --locked --offline --manifest-path installer/Cargo.toml --target-dir target/installer-lab/dependencies --target $target
}
```

第一组真实安装回归共 14 步，12 步成功、2 步按预期拒绝无效目标。第二组通过系统文件夹选择器验证交互界面。脚本在安装前读取 MSI 表核对隔离范围，完成后卸载测试产品并清理临时注册表键，安装日志与测试文件留在 `target/installer-lab/<GUID>/`。只生成测试包可使用 `-BuildOnly`。

## 实际目录与启动命令

以下来自隔离 MSI 的安装日志与安装后读取结果。`<SID>` 代替当前用户的 Windows 安全标识，`%TEMP%` 是本次位于 C 盘的临时目录。所有产品使用各自独立的注册表子键、开始菜单名称和升级标识。

- 14 步回归所用根目录为 `D:\MyDeskTop\todolist\target\installer-lab\993c3c85-b91a-4b4d-b0ea-a3eb09bd22ae`，下文用 `<根目录>` 表示。
- 初装程序为 `<根目录>\中文 安装目录\TODOList.exe`，数据为 `<根目录>\中文 安装目录.data\<SID>\TODOList`。切换架构并改装到 `%TEMP%\TODOListLab-993c3c85-b91a-4b4d-b0ea-a3eb09bd22ae-跨盘 安装` 后，数据位置不变。
- 旧版升级用例的启动命令由 `"%TEMP%\TODOListLab-993c3c85-b91a-4b4d-b0ea-a3eb09bd22ae\TODOList.exe" --startup` 更新为 `"<根目录>\中文 安装目录\TODOList.exe" --startup`。清单、设置和图片仍从 `<根目录>\旧版 数据\TODOList` 读取。禁用与同名便携版用例分别核对值不存在和原命令逐字一致。
- 发布后另用两份正式 EXE 作为隔离 MSI 负载，实际安装到 `D:\MyDeskTop\todolist\target\installer-lab\2acec696-6e73-4841-9a02-0654f355c0f0\程序 验收 x64` 和同级的 `程序 验收 x86`。分别检查开始菜单、独立数据目录和卸载结果。安装所得程序、正式 MSI 管理解包所得程序与便携版逐字节一致。随后已卸载这两次安装并清理测试键。
