param([string]$Exe="$PSScriptRoot\..\target\debug\todolist.exe", [string]$Fixtures="$PSScriptRoot\..\target\wic\fixtures", [switch]$PanelTest)
$ErrorActionPreference='Stop'
$base=Join-Path $PSScriptRoot ("..\target\ui-v3\"+[guid]::NewGuid())
$env:LOCALAPPDATA=Join-Path $base 'local'
$env:APPDATA=$env:LOCALAPPDATA
$env:TODOLIST_ISOLATED='1'
$folder=Join-Path $env:LOCALAPPDATA 'TODOList'
New-Item -ItemType Directory -Path $folder,"$base/screens" -Force | Out-Null
$base=(Resolve-Path $base).Path
$srcFile=Join-Path $base '样本 图片.jpg'
Copy-Item -LiteralPath "$Fixtures/large.jpg" -Destination $srcFile
$records=Join-Path $folder 'todos.txt'
@('TODOLIST_V1',"0`t0`t1`t整理旅行照片", "1`t0`t2`t预约周五下午的牙科复诊") | Set-Content -LiteralPath $records -Encoding utf8NoBOM
Write-Output $base
Add-Type -AssemblyName System.Drawing
Add-Type -TypeDefinition @"
using System;
using System.Runtime.InteropServices;
public class TodoTest {
  [DllImport("user32.dll",CharSet=CharSet.Unicode)] public static extern IntPtr FindWindowEx(IntPtr parent,IntPtr last,string cls,string title);
  [DllImport("user32.dll")] public static extern uint GetWindowThreadProcessId(IntPtr h,out uint pid);
  [DllImport("user32.dll",CharSet=CharSet.Unicode)] public static extern int GetWindowText(IntPtr h,System.Text.StringBuilder str,int length);
  [DllImport("user32.dll")] public static extern bool IsWindowEnabled(IntPtr h);
  [DllImport("user32.dll")] public static extern bool IsWindow(IntPtr h);
  [DllImport("user32.dll",CharSet=CharSet.Unicode)] public static extern IntPtr GetWindow(IntPtr h,uint action);
  [DllImport("user32.dll")] public static extern IntPtr GetLastActivePopup(IntPtr h);
  [DllImport("user32.dll")] public static extern bool PrintWindow(IntPtr h,IntPtr dc,uint flags);
  [DllImport("user32.dll")] public static extern int GetDlgCtrlID(IntPtr h);
  public static IntPtr Child(IntPtr hwnd,int id) {
    for(var c=GetWindow(hwnd,5);c!=IntPtr.Zero;c=GetWindow(c,2)){
      if(GetDlgCtrlID(c)==id && IsWindowVisible(c)){return c;}
      var sub=Child(c,id);if(sub!=IntPtr.Zero){return sub;}
    }
    return IntPtr.Zero;
  }
  [DllImport("user32.dll")] public static extern uint GetGuiResources(IntPtr h, uint flags);
  [StructLayout(LayoutKind.Sequential)] public struct Rect {public int l,t,r,b;}
  [DllImport("user32.dll")] public static extern bool SetProcessDPIAware();
  [DllImport("user32.dll")] public static extern uint GetDpiForWindow(IntPtr h);
  [DllImport("user32.dll")] public static extern bool GetClientRect(IntPtr h,out Rect r);
  [DllImport("user32.dll")] public static extern bool GetWindowRect(IntPtr h,out Rect r);
  [DllImport("user32.dll")] public static extern bool SetWindowPos(IntPtr h,IntPtr order,int x,int y,int w,int height,uint flags);
  [DllImport("user32.dll")] public static extern IntPtr GetDC(IntPtr h);
  [DllImport("user32.dll")] public static extern IntPtr ReleaseDC(IntPtr h,IntPtr dc);
  [DllImport("gdi32.dll")] public static extern bool BitBlt(IntPtr dest,int x, int y,int w,int height,IntPtr source,int sx,int sy,uint rop);
  [DllImport("user32.dll")] public static extern IntPtr GetDlgItem(IntPtr h,int n);
  [DllImport("user32.dll", CharSet=CharSet.Unicode,EntryPoint="SendMessageW")] public static extern IntPtr SendText(IntPtr h, uint msg,IntPtr wp,string value);
  [DllImport("user32.dll", CharSet=CharSet.Unicode)] public static extern IntPtr SendMessage(IntPtr h, uint msg,IntPtr wp,IntPtr lp);
  [DllImport("user32.dll", CharSet=CharSet.Unicode, EntryPoint="SendMessageW")] public static extern int GetEditText(IntPtr h,uint msg, IntPtr wp, System.Text.StringBuilder text);
  [DllImport("user32.dll")] public static extern bool PostMessage(IntPtr h, uint msg,IntPtr wp,IntPtr lp);
  [DllImport("user32.dll")] public static extern bool IsWindowVisible(IntPtr h);
}
"@
[void][TodoTest]::SetProcessDPIAware()

function Assert-State($ok,$label) {if(-not $ok){throw "验证失败 $label"};Write-Output "OK $label"}
function Wait-State([scriptblock]$condition,[string]$label) {
    for($i=0; $i -lt 120; $i++) {if (& $condition) {return}; if($proc.HasExited) {throw "进程退出 $($proc.ExitCode)"};Start-Sleep -Milliseconds 50}
    throw "等待超时 $label"
}
function Get-TestWindow([string]$title,[string]$class='#32770'){
    for($i=0;$i -lt 90;$i++) {
        $h=[IntPtr]::Zero
        do {
            $h=[TodoTest]::FindWindowEx(0,$h,$class,$title)
            if($h -eq 0){break}
            [uint32]$owner=0
            [void][TodoTest]::GetWindowThreadProcessId($h,[ref]$owner)
            if($owner -eq $proc.Id -and [TodoTest]::IsWindowVisible($h)){
                $s=[Text.StringBuilder]::new(512); [void][TodoTest]::GetWindowText($h,$s,512)
                if(!$title -or $s.ToString() -eq $title){return $h}
            }
        }while($h -ne 0)
        Start-Sleep -Milliseconds 60
    }
    $proc.Refresh();throw "找不到窗口 $title $class, pid $($proc.Id), process title $($proc.MainWindowTitle), exited $($proc.HasExited)"
}
function Save-Screen($h,$label) {
    Start-Sleep -Milliseconds 220
    $r=[TodoTest+Rect]::new(); [void][TodoTest]::GetClientRect($h,[ref]$r)
    $bmp=[Drawing.Bitmap]::new($r.r,$r.b);$g=[Drawing.Graphics]::FromImage($bmp); $dc=$g.GetHdc()
    $src=[TodoTest]::GetDC($h)
    [void][TodoTest]::BitBlt($dc,0,0,$r.r,$r.b,$src,0,0,0xcc0020)
    [void][TodoTest]::ReleaseDC($h,$src);$g.ReleaseHdc($dc);$g.Dispose()
    $bmp.Save("$base/screens/$label.png",[Drawing.Imaging.ImageFormat]::Png);$bmp.Dispose()
}
function Send-Click([int]$x,[int]$y){
    $point=(([int]($y*$scale) -shl 16) -bor [int]($x*$scale))
    [void][TodoTest]::PostMessage($hwnd,0x200,0,$point)
    [void][TodoTest]::PostMessage($hwnd,0x201,1,$point)
    [void][TodoTest]::PostMessage($hwnd,0x202,0,$point)
    Start-Sleep -Milliseconds 120
}
function Send-Key($handle,$vk){[void][TodoTest]::PostMessage($handle,256,$vk,0);Start-Sleep -Milliseconds 140}
function Send-Button($handle,$id){[void][TodoTest]::PostMessage($handle,273,$id,0);Start-Sleep -Milliseconds 100}
function Set-Field($h,$id,$value){$control=[TodoTest]::GetDlgItem($h,$id); if ($control -eq 0 -or [TodoTest]::SendText($control,12,0,$value) -eq 0) {throw "控件写入失败 $id"}}
function Get-Field($h,$id){$s=[Text.StringBuilder]::new(512);[void][TodoTest]::GetEditText([TodoTest]::GetDlgItem($h,$id),13,512,$s);return $s.ToString()}
function Start-List {
    $script:proc=Start-Process -FilePath $Exe -WindowStyle Hidden -PassThru
    $script:hwnd=Get-TestWindow 'TODOList' 'TODOList.NativeWindow.Preview'
    $script:scale=[TodoTest]::GetDpiForWindow($hwnd)/96
}
function Set-Layout($w,$height){
    $r=[TodoTest+Rect]::new();$c=[TodoTest+Rect]::new()
    [void][TodoTest]::GetWindowRect($hwnd,[ref]$r);[void][TodoTest]::GetClientRect($hwnd,[ref]$c)
    [void][TodoTest]::SetWindowPos($hwnd,0,30,30,($w*$scale+$r.r-$r.l-$c.r),($height*$scale+$r.b-$r.t-$c.b),0x10)
    Start-Sleep -Milliseconds 130
}
function Add-Picture($dialog,$file){
    $before=@(Get-ChildItem "$folder/images/*.part" -ErrorAction SilentlyContinue).Count
    Wait-State {[TodoTest]::IsWindowEnabled([TodoTest]::GetDlgItem($dialog,450))} '添加按钮就绪'
    Send-Button $dialog 450
    Wait-State { $f=[TodoTest]::GetLastActivePopup($hwnd); $f -ne $dialog -and $f -ne $hwnd -and [TodoTest]::IsWindowVisible($f) } '文件选择器'
    $picker=[TodoTest]::GetLastActivePopup($hwnd)
    $field=[TodoTest]::Child($picker,1148)
    if(!$field.ToInt64()){$field=[TodoTest]::Child($picker,1152)}
    if(!$field.ToInt64()){throw '文件名输入框缺失'}
    [void][TodoTest]::SendText($field,12,0,(Resolve-Path -LiteralPath $file).Path)
    Send-Button $picker 1
    Wait-State {![TodoTest]::IsWindow($picker)} '选取图片'
    if ([IO.Path]::GetFileName($file) -ne 'corrupt.jpg') {
        Wait-State {@(Get-ChildItem "$folder/images/*.part").Count -gt $before} '新图片已复制'
    }
    Wait-State {[TodoTest]::IsWindowEnabled([TodoTest]::GetDlgItem($dialog,1))} '后台解码完成'
}
function Stop-List {if($proc -and !$proc.HasExited){$proc.Kill();$proc.WaitForExit()}}
try {
    Start-List
    Set-Layout 856 602
    Send-Click 350 143
    Set-Field $hwnd 101 '提交产品界面评审稿'
    Send-Click 300 188
    $date=Get-TestWindow '截止时间'
    Set-Field $date 410 '2026-02-29 18:00'
    Send-Button $date 1
    Assert-State ((Get-Field $date 410) -eq '2026-02-29 18:00') 'invalid date retained'
    Set-Field $date 410 '2026-12-20 09:00'
    $datebox=[TodoTest]::GetDlgItem($date,411)
    $clock=[TodoTest]::GetDlgItem($date,412)
    [void][TodoTest]::SendMessage($date,40,$datebox,1)
    Send-Key $datebox 39
    Send-Key $datebox 38
    Save-Screen $date 'picker'
    Assert-State ((Get-Field $date 410) -ne '2026-12-20 09:00') 'system date picker updates edit'
    [void][TodoTest]::SendMessage($date,40,$clock,1)
    Send-Key $clock 38
    Assert-State ((Get-Field $date 410) -notlike '*09:00') 'system time picker updates edit'
    Set-Field $date 410 '2026-12-20 09:00'
    Save-Screen $date 'deadline'
    Send-Button $date 1
    Send-Click 775 188
    $gallery=Get-TestWindow '管理图片'
    Save-Screen $gallery 'empty-gallery'
    Add-Picture $gallery $srcFile
    Save-Screen $gallery 'image'
    Add-Picture $gallery "$Fixtures/a/same.png"
    Add-Picture $gallery "$Fixtures/b/same.png"
    Wait-State {[TodoTest]::IsWindowEnabled([TodoTest]::GetDlgItem($gallery,452))} '上一张按钮就绪'
    Send-Button $gallery 452
    Wait-State {[TodoTest]::IsWindowEnabled([TodoTest]::GetDlgItem($gallery,453))} 'previous image'
    Send-Button $gallery 453
    Wait-State {[TodoTest]::IsWindowEnabled([TodoTest]::GetDlgItem($gallery,451))} 'next image'
    Assert-State (@(Get-ChildItem "$folder/images/*.part").Count -eq 3) 'distinct imported copies of same name'
    Send-Button $gallery 451
    Send-Button $gallery 451
    Add-Picture $gallery "$Fixtures/corrupt.jpg"
    Assert-State (@(Get-ChildItem "$folder/images/*.part").Count -eq 1) 'bad input retains previous image only'
    Save-Screen $gallery 'invalid'
    Send-Button $gallery 1
    Save-Screen $hwnd 'draft'
    Send-Key ([TodoTest]::GetDlgItem($hwnd,101)) 13
    Wait-State { (Get-Content $records -Raw).Contains('提交产品界面评审稿') } 'save task'
    $row=((Get-Content $records)[1]).Split("`t")
    Assert-State ($row[3] -match '^\d+$' -and $row[4] -match 'Z$' -and $row[5] -match '^[a-f0-9]{32}$') 'created, timed deadline, image ID'
    Save-Screen $hwnd 'main'
    Stop-List
    Rename-Item -LiteralPath $srcFile -NewName '已移动.jpg'
    Start-List
    Set-Layout 856 602
    Send-Click 791 249
    $gallery=Get-TestWindow '图片预览'
    Wait-State {[TodoTest]::IsWindowEnabled([TodoTest]::GetDlgItem($gallery,1))} 'decode after restart'
    Save-Screen $gallery 'preview'
    Send-Button $gallery 1
    Send-Click 434 224
    Send-Key $hwnd 113
    Send-Click 300 187
    $date=Get-TestWindow '截止时间'
    Assert-State ((Get-Field $date 410) -eq '2026-12-20 09:00') 'local-time roundtrip'
    Set-Field $date 410 '2026-12-20'
    Send-Button $date 1
    Send-Key ([TodoTest]::GetDlgItem($hwnd,101)) 13
    $changed=((Get-Content $records)[1]).Split("`t")
    Assert-State ($changed[4] -eq '2026-12-20' -and $row[3] -eq $changed[3]) 'date-only and creation unchanged'
    Send-Click 434 224
    Send-Key $hwnd 46
    $tmp=Join-Path $folder 'images/todo-import-bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb.part'
    [IO.File]::WriteAllBytes($tmp,[byte[]]::new(8192))
    Send-Click 179 37
    Save-Screen $hwnd 'before-clean'
    Send-Click 455 491
    Save-Screen $hwnd 'after-clean'
    Assert-State (!(Test-Path -LiteralPath $tmp)) 'stale import cleared'
    Send-Key $hwnd 27
    Send-Click 610 578
    Wait-State {(Get-Content $records -Raw).Contains($row[5])} 'undo'
    Assert-State (Test-Path -LiteralPath (Join-Path $folder "images/$($row[5]).img")) 'undo image survives cleanup'
    Send-Click 791 249
    $gallery=Get-TestWindow '图片预览'
    Wait-State {[TodoTest]::IsWindowEnabled([TodoTest]::GetDlgItem($gallery,1))} 'preview after undo'
    Save-Screen $gallery 'after-undo'
    Send-Button $gallery 1
    Send-Click 40 574
    Save-Screen $hwnd 'dark'
    Set-Layout 420 430
    Save-Screen $hwnd 'narrow'
    Send-Click 118 262
    Send-Key $hwnd 113
    Send-Click 84 180
    $date=Get-TestWindow '截止时间'
    Save-Screen $date 'deadline-dark'
    Send-Button $date 414
    Send-Key ([TodoTest]::GetDlgItem($hwnd,101)) 13
    $cleared=((Get-Content $records)[1]).Split("`t")
    Assert-State ($cleared[4] -eq '' -and $cleared[3] -eq $row[3]) 'clear date preserves creation'
    Send-Click 120 136
    Set-Field $hwnd 101 '未提交的窗口草稿'
    Send-Click 352 181
    $gallery=Get-TestWindow '管理图片'
    Add-Picture $gallery "$Fixtures/a/same.png"
    Send-Button $gallery 2
    Assert-State (@(Get-ChildItem "$folder/images/*.part").Count -eq 0) 'cancel attachment removes staged file'
    [void][TodoTest]::PostMessage($hwnd,0x312,2,0)
    Start-Sleep -Milliseconds 350
    Set-Field $hwnd 103 '快速记录样例'
    Send-Click 99 125
    $date=Get-TestWindow '截止时间'
    Set-Field $date 410 '2026-12-20 00:00'
    Send-Button $date 1
    Save-Screen $hwnd 'quick'
    Send-Key ([TodoTest]::GetDlgItem($hwnd,103)) 13
    Wait-State {![TodoTest]::IsWindowVisible($hwnd)} 'quick submit'
    $quick=((Get-Content $records)[1]).Split("`t")
    Assert-State ($quick[3] -match '^\d+$' -and $quick[4] -match 'Z$') 'quick creation and explicit midnight'
    [void][TodoTest]::SendMessage($hwnd,0x8002,0,0)
    Start-Sleep -Milliseconds 260
    Assert-State ((Get-Field $hwnd 101) -eq '未提交的窗口草稿') 'preserve draft on hide'
    Set-Field $hwnd 101 ''
    [void][TodoTest]::SendMessage($hwnd,16,0,0)
    if($PanelTest){
        [void][TodoTest]::SendMessage($hwnd,0x8014,0,310)
        Wait-State {[TodoTest]::IsWindowVisible($hwnd)} 'panel visible'
        Start-Sleep -Milliseconds 520
        Send-Click 123 136
        Set-Field $hwnd 101 '侧栏测试记录'
        Send-Click 70 182
        $date=Get-TestWindow '截止时间'
        [void][TodoTest]::SendMessage($hwnd,0x8014,800,340)
        Start-Sleep -Milliseconds 690
        Assert-State ([TodoTest]::IsWindowVisible($hwnd)) 'keep panel while calendar open'
        [void][TodoTest]::SendMessage($hwnd,0x8014,150,310)
        Send-Button $date 2
        Send-Click 382 181
        $gallery=Get-TestWindow '管理图片'
        [void][TodoTest]::SendMessage($hwnd,0x8014,800,350)
        Add-Picture $gallery "$Fixtures/large.jpg"
        Start-Sleep -Milliseconds 700
        Assert-State ([TodoTest]::IsWindowVisible($hwnd)) 'keep panel during file selection and preview'
        [void][TodoTest]::SendMessage($hwnd,0x8014,150,310)
        Send-Button $gallery 1
        Assert-State ((Get-Field $hwnd 101) -eq '侧栏测试记录') 'preserve sidebar draft'
        Send-Key ([TodoTest]::GetDlgItem($hwnd,101)) 13
        Wait-State {(Get-Content $records -Raw).Contains('侧栏测试记录')} 'sidebar save'
        $side=((Get-Content $records)[1]).Split("`t")
        Assert-State ($side[3] -match '^\d+$' -and $side[5] -match '^[a-f0-9]{32}$') 'sidebar creation and attachment'
        Save-Screen $hwnd 'panel'
        Send-Click 240 367
        [void][TodoTest]::SendMessage($hwnd,0x8014,800,378)
        Wait-State {![TodoTest]::IsWindowVisible($hwnd)} 'panel resumes auto-hide'
    }
} finally {Stop-List}
