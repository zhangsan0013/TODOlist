"""只向本次独立安装、PID 和窗口类都已核对的进程发送消息。"""
import csv
import ctypes as c
import ctypes.wintypes as w
import hashlib
import json
import os
from pathlib import Path
import sys
import time

u = c.WinDLL('user32', use_last_error=True)
k = c.WinDLL('kernel32', use_last_error=True)
ptr = c.c_void_p
uint = w.DWORD
size = c.c_size_t
now = time.perf_counter


class Startup(c.Structure):
    _fields_ = [('cb', uint), ('reserved', ptr), ('desktop', w.LPWSTR), ('title', ptr),
                ('geometry', uint * 7), ('flags', uint), ('show', w.WORD), ('count', w.WORD),
                ('reserved2', ptr), ('streams', ptr * 3)]


class Process(c.Structure):
    _fields_ = [('handle', ptr), ('thread', ptr), ('pid', uint), ('tid', uint)]


class Memory(c.Structure):
    _fields_ = [('cb', uint), ('faults', uint), ('peak_ws', size), ('ws', size),
                ('quotas', size * 4), ('pagefile', size), ('peak_commit', size),
                ('private', size), ('private_ws', size), ('shared', c.c_uint64)]


def win(fn, result, *args):
    fn.argtypes, fn.restype = args, result
    return fn


def check(value):
    if not value:
        raise c.WinError(c.get_last_error())
    return value


create_desktop = win(u.CreateDesktopW, ptr, w.LPCWSTR, ptr, ptr, uint, uint, ptr)
set_desktop = win(u.SetThreadDesktop, w.BOOL, ptr)
create = win(k.CreateProcessW, w.BOOL, w.LPCWSTR, w.LPWSTR, ptr, ptr, w.BOOL, uint, ptr, w.LPCWSTR, ptr, ptr)
wait = win(k.WaitForSingleObject, uint, ptr, uint)
wait_input = win(u.WaitForInputIdle, uint, ptr, uint)
find = win(u.FindWindowW, ptr, w.LPCWSTR, ptr)
owner = win(u.GetWindowThreadProcessId, uint, ptr, ptr)
child = win(u.GetDlgItem, ptr, ptr, c.c_int)
visible = win(u.IsWindowVisible, w.BOOL, ptr)
dpi = win(u.GetDpiForWindow, uint, ptr)
message = win(u.SendMessageTimeoutW, size, ptr, uint, size, c.c_ssize_t, uint, uint, ptr)
memory = win(k.K32GetProcessMemoryInfo, w.BOOL, ptr, ptr, uint)
times = win(k.GetProcessTimes, w.BOOL, ptr, ptr, ptr, ptr, ptr)
handles = win(k.GetProcessHandleCount, w.BOOL, ptr, ptr)
resources = win(u.GetGuiResources, uint, ptr, uint)
close = win(k.CloseHandle, w.BOOL, ptr)
terminate = win(k.TerminateProcess, w.BOOL, ptr, uint)


def send(hwnd, msg, wp=0, lp=0):
    pid = uint()
    if not owner(hwnd, c.byref(pid)) or pid.value != proc.pid:
        raise RuntimeError('测试窗口不属于独立进程')
    result = size()
    check(message(hwnd, msg, wp, lp, 2, 5000, c.byref(result)))
    return result.value


def sample(stage, latency=0):
    mem = Memory()
    mem.cb = c.sizeof(mem)
    check(memory(proc.handle, c.byref(mem), mem.cb))
    if not mem.private_ws:
        raise RuntimeError('系统未提供独立工作集计数')
    count = uint()
    check(handles(proc.handle, c.byref(count)))
    start, exit_time, kernel, user = [c.c_uint64() for _ in range(4)]
    check(times(proc.handle, c.byref(start), c.byref(exit_time), c.byref(kernel), c.byref(user)))
    row = [lab['Build'], lab['Arch'], batch, proc.pid, stage, round((now()-began)*1000, 2),
           dpi(window), int(visible(window)), (kernel.value + user.value)/10000,
           mem.private_ws//1024, mem.private//1024, mem.ws//1024, count.value,
           resources(proc.handle, 0), resources(proc.handle, 1), round(latency, 2),
           mem.peak_ws//1024, mem.peak_commit//1024]
    writer.writerow(row)
    if not stage.endswith('_tick'):
        output.flush()
        print(*row)


def phase(stage, seconds, period, move=False):
    start = now()
    index = 0
    sample(stage + '_start')
    while now() - start < seconds:
        index += 1
        due = start + min(seconds, index * period)
        if move:
            for i in range(125):
                time.sleep(max(0, due - (125-i)*period/125 - now()))
                send(window, 0x8014, 360 + (i*17) % 300, 240)
        time.sleep(max(0, due-now()))
        sample(stage + '_tick')
    sample(stage + '_end')


def show():
    start = now()
    send(window, 0x8002)
    send(window, 15)
    if not visible(window):
        raise RuntimeError('主窗口没有显示')
    return (now()-start)*1000


def hide():
    send(window, 0x10)
    if visible(window):
        raise RuntimeError('主窗口没有收起')


def draft(text):
    buf = c.create_unicode_buffer(text)
    edit = check(child(window,101))
    check(send(edit,12,0,c.addressof(buf)))
    if send(edit,14) != len(text):
        raise RuntimeError('草稿长度不匹配')


def slide(opening, i):
    start = now()
    send(window, 0x8014, 0 if opening else 820, 280)
    while True:
        sample('sliding_tick')
        if bool(visible(window)) == opening:
            state = send(window, 0x8015)
            if bool(state & 8) == opening:
                if opening:
                    send(window,15)
                break
        if now()-start > 4:
            raise RuntimeError(f'侧栏超时 {opening=} {send(window,0x8015)=}')
        time.sleep(.01)
    sample(('warm_' if i < 2 else '') + ('open' if opening else 'fold'), (now()-start)*1000)


def interact(first):
    if not visible(window):
        first = show()
    sample('first_visible',first)
    phase('visible',1,.1)
    hide()
    sample('first_hidden')
    phase('hidden',1,.1)
    latency = show()
    sample('reopen',latency)
    draft('隔离性能测试草稿')
    hide()
    phase('draft',1,.1)
    show()
    if send(check(child(window,101)),14) != len('隔离性能测试草稿'):
        raise RuntimeError('草稿未保留')
    draft('')
    hide()
    for i in range(10):
        slide(True,i)
        slide(False,i)
    phase('settled',2,.1)


def run(desktop=None):
    global proc, window, began
    info = Startup()
    info.cb = c.sizeof(info)
    info.desktop = desktop
    proc, window = Process(), None
    began = now()
    cmd = c.create_unicode_buffer(f'"{exe}" --startup')
    check(create(str(exe),cmd,None,None,False,0,None,str(exe.parent),c.byref(info),c.byref(proc)))
    close(proc.thread)
    try:
        if wait_input(proc.handle,15000) != 0:
            raise RuntimeError('程序启动未完成')
        window = check(find(lab['Window'],None))
        state = send(window,0x8015)
        ready = (now() - began) * 1000
        print('desktop',desktop,'registration',state)
        if not state & 2:
            raise RuntimeError('隔离热键注册失败')
        if desktop:
            interact(ready)
        else:
            if state != 7 or visible(window):
                raise RuntimeError('静默启动时托盘、热键或边缘监听状态异常')
            sample('startup', ready)
            phase('warm',2,.2)
            phase('idle',idle,min(idle,5))
            phase('movement',10,1,True)
    finally:
        try:
            if window and wait(proc.handle,0) == 258:
                send(window,0x8016)
        finally:
            if wait(proc.handle,3000) != 0:
                check(terminate(proc.handle,1))
                wait(proc.handle,3000)
            close(proc.handle)


root = Path(sys.argv[1]).resolve()
data = Path(sys.argv[2]).resolve()
idle, batches = map(int, sys.argv[3:])
lab = json.loads((root/'test.json').read_text('utf-8-sig'))
exe = root/'installed'/'TODOList.exe'
if (root.parent != Path(__file__).resolve().parents[2]/'target'/'perf-v3' or
        data.parents[1] != root/'installed.data' or lab['Window'] != 'TODOListPerf.' + lab['Id'] or
        hashlib.sha256(exe.read_bytes()).hexdigest().upper() != lab['ExeHash']):
    raise RuntimeError('程序或数据目录不属于本次隔离测试')
for name in ('APPDATA','LOCALAPPDATA','TODOLIST_PERF_DATA'):
    os.environ[name] = str(data.parent)
with (root/'samples.csv').open('w', newline='') as output:
    writer = csv.writer(output)
    writer.writerow('build,arch,batch,pid,stage,ms,dpi,visible,cpu_ms,private_ws_kib,private_kib,total_ws_kib,handles,gdi,user,latency_ms,peak_ws_kib,peak_commit_kib'.split(','))
    batch = 0
    if idle:
        run()
    if batches:
        name = 'TODOListPerf-' + lab['Id']
        desk = check(create_desktop(name,None,None,0,0x1ff,None))
        check(set_desktop(desk))
        for batch in range(1,batches+1):
            run(name)
