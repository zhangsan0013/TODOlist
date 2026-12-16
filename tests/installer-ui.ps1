$ErrorActionPreference = 'Stop'
$root = [IO.Path]::GetFullPath("$PSScriptRoot\..")
$lab = & "$root\tests\installer.ps1" -BuildOnly
$id = ([guid]$lab.UpgradeCode).ToString()
if ($lab.Root -ne "$root\target\installer-lab\$id" -or $lab.Key -ne "Software\TODOListLab-$id" -or $lab.Menu -ne (Join-Path ([Environment]::GetFolderPath('Programs')) "TODOListLab-$id.lnk")) { throw '沙箱身份不匹配' }
Write-Output $lab.Root
if (!('TodoLabDialog' -as [type])) {
Add-Type -TypeDefinition @'
using System;
using System.Text;
using System.Runtime.InteropServices;
public static class TodoLabDialog {
    [DllImport("user32.dll", CharSet=CharSet.Unicode)] public static extern IntPtr FindWindow(string cls, string title);
    [DllImport("user32.dll", CharSet=CharSet.Unicode)] public static extern IntPtr GetDlgItem(IntPtr dlg, int id);
    [DllImport("user32.dll", CharSet=CharSet.Unicode)] public static extern bool PostMessage(IntPtr wnd, int msg, IntPtr w, IntPtr l);
    [DllImport("user32.dll", CharSet=CharSet.Unicode)] public static extern IntPtr SendMessage(IntPtr wnd, int msg, IntPtr w, string l);
    [DllImport("user32.dll")] public static extern IntPtr GetWindow(IntPtr wnd, int code);
    [DllImport("user32.dll")] public static extern uint GetWindowThreadProcessId(IntPtr wnd,out uint pid);
    [DllImport("user32.dll", CharSet=CharSet.Unicode, EntryPoint="SendMessageW")] public static extern IntPtr Get(IntPtr wnd,int msg,IntPtr w,StringBuilder l);
    public static string Text(IntPtr dlg, int id) { var text=new StringBuilder(1024); Get(GetDlgItem(dlg,id),13,(IntPtr)1024,text); return text.ToString(); }
    public static bool Owns(IntPtr dlg,IntPtr child) { uint a,b; GetWindowThreadProcessId(dlg,out a); GetWindowThreadProcessId(child,out b); return a==b && GetWindow(child,4)==dlg; }
    public static void Press(IntPtr dlg, int id) { if (!PostMessage(GetDlgItem(dlg,id),245,IntPtr.Zero,IntPtr.Zero)) throw new Exception("按键失败"); }
}

'@
}
function Wait-LabWindow([scriptblock]$Check) {
    for ($i = 0; $i -lt 250; $i++) {
        $result = & $Check
        if ($result) { return $result }
        Start-Sleep -Milliseconds 100
    }
    throw '等待安装对话框超时'
}
$mutex = [Threading.Mutex]::new($false,'Local\TODOListLab-Msi'); if (!$mutex.WaitOne(120000)) { throw '串行安装锁超时' }
try {
    foreach ($arch in 'x64','x86') {
        $program = "$($lab.Root)\选择 程序 $arch"
        New-Item -ItemType Directory -Path $program -Force | Out-Null
        $original = "$($lab.LegacyBase)\TODOList"
        if ($arch -eq 'x86') {
            New-Item -ItemType Directory -Path $original | Out-Null
            [IO.File]::WriteAllText("$original\settings.txt",'test')
        }
        $package = "$($lab.Root)\TODOList-$arch.msi"
        $log = "$($lab.Root)\ui-$arch.log"
        if ($lab.$arch -ne $package -or (Test-Path -LiteralPath "HKCU:\$($lab.Key)")) { throw '隔离目录状态异常' }
        $process = Start-Process "$env:SystemRoot\System32\msiexec.exe" -WindowStyle Hidden -ArgumentList "/i `"$package`" /qf /norestart MSIRESTARTMANAGERCONTROL=Disable /l*v `"$log`"" -PassThru
        $dialog = [IntPtr]::Zero
        try {
            $dialog = Wait-LabWindow {
                $w = [TodoLabDialog]::FindWindow('#32770','安装 TODOList')
                if ($w -ne [IntPtr]::Zero -and [TodoLabDialog]::Text($w,101) -eq "$($lab.Root)\默认 安装") { $w }
            }
            Write-Output "$arch 默认程序目录 $([TodoLabDialog]::Text($dialog,101))"
            Write-Output "$arch 默认数据目录 $([TodoLabDialog]::Text($dialog,103))"
            [void][TodoLabDialog]::SendMessage([TodoLabDialog]::GetDlgItem($dialog,101),12,[IntPtr]::Zero,'relative')
            if ([TodoLabDialog]::Text($dialog,101) -ne 'relative') {throw '写入测试地址失败'}
            [void][TodoLabDialog]::PostMessage($dialog,273,[IntPtr]1,[IntPtr]::Zero)
            $message = Wait-LabWindow {
                $w = [TodoLabDialog]::FindWindow('#32770','请检查安装目录')
                if ($w -ne [IntPtr]::Zero -and [TodoLabDialog]::Owns($dialog,$w)) { $w }
            }
            Write-Output "$arch 无效路径反馈 $([TodoLabDialog]::Text($message,65535))"
            Start-Sleep -Milliseconds 400
            [void][TodoLabDialog]::PostMessage($message,16,[IntPtr]::Zero,[IntPtr]::Zero)
            Start-Sleep -Milliseconds 300
            if ([TodoLabDialog]::FindWindow('#32770','请检查安装目录') -eq $message) {throw '提示框仍未消失'}
            Start-Sleep -Milliseconds 300
            [void][TodoLabDialog]::PostMessage($dialog,273,[IntPtr]102,[IntPtr]::Zero)
            # 系统可能先显示磁盘枚举进度，等目录选择器中的路径输入框就绪。
            $picker = Wait-LabWindow {
                $w = [TodoLabDialog]::GetWindow($dialog,6)
                if ($w -ne [IntPtr]::Zero -and $w -ne $dialog -and [TodoLabDialog]::Owns($dialog,$w) -and
                    [TodoLabDialog]::GetDlgItem($w,14148) -ne [IntPtr]::Zero) { $w }
            }
            Start-Sleep -Milliseconds 500
            $edit = [TodoLabDialog]::GetDlgItem($picker,14148)
            if ($edit -eq [IntPtr]::Zero) {throw '选择器没有编辑框'}
            [void][TodoLabDialog]::SendMessage($edit,12,[IntPtr]::Zero,$program)
            Start-Sleep -Milliseconds 400
            [TodoLabDialog]::Press($picker,1)
            [void](Wait-LabWindow { [TodoLabDialog]::Text($dialog,101) -eq $program })
            $address = [TodoLabDialog]::Text($dialog,101)
            Write-Output "$arch 目录选择返回 $address"

            [void][TodoLabDialog]::SendMessage([TodoLabDialog]::GetDlgItem($dialog,101),12,[IntPtr]::Zero,"$program\输入目录")
            $data = [TodoLabDialog]::Text($dialog,103)
            $expected = if ($arch -eq 'x86') { $original } else { "$program\输入目录.data\$([System.Security.Principal.WindowsIdentity]::GetCurrent().User.Value)\TODOList" }
            if ($data -ne $expected) { throw "输入路径预览错误 $data" }
            Write-Output "$arch 编辑后同步预览 $data"
            [void][TodoLabDialog]::PostMessage($dialog,273,[IntPtr]1,[IntPtr]::Zero)
            if (!$process.WaitForExit(30000)) { throw '安装未退出' }
            if ($process.ExitCode -ne 0 -or !(Test-Path -LiteralPath "$program\输入目录\TODOList.exe") -or
                !(Test-Path -LiteralPath $data) -or (Get-ItemPropertyValue -LiteralPath "HKCU:\$($lab.Key)\Storage" -Name DataDirectory) -ne $expected) {
                throw "实际安装目录与界面不一致 $($process.ExitCode)"
            }
            Write-Output "$arch 安装路径与向导一致"
        } finally {
            if (!$process.HasExited -and $dialog -ne [IntPtr]::Zero) {
                for ($retry=0; $retry -lt 10 -and !$process.WaitForExit(1200); $retry++) {
                    $popup = [TodoLabDialog]::GetWindow($dialog,6)
                    if ($popup -ne [IntPtr]::Zero -and [TodoLabDialog]::Owns($dialog,$popup)) {
                        [void][TodoLabDialog]::PostMessage($popup,16,[IntPtr]::Zero,[IntPtr]::Zero)
                    }
                    [void][TodoLabDialog]::PostMessage($dialog,16,[IntPtr]::Zero,[IntPtr]::Zero)
                }
            }
            if (Test-Path -LiteralPath "HKCU:\$($lab.Key)") {
                $un = Start-Process "$env:SystemRoot\System32\msiexec.exe" -WindowStyle Hidden -ArgumentList "/x `"$package`" /qn /norestart /l*v `"$($lab.Root)\ui-$arch-remove.log`"" -PassThru -Wait
                if ($un.ExitCode -ne 0) { throw '测试包卸载失败' }
                Remove-Item -LiteralPath "HKCU:\$($lab.Key)" -Recurse
            }
        }
    }
} finally { $mutex.ReleaseMutex(); $mutex.Dispose() }
