"""对独立桌面中的指定测试副本重复开关图片预览，保存进程采样。"""
import csv
import ctypes as c
import ctypes.wintypes as w
import hashlib
import json
import os
from pathlib import Path
import shutil
import statistics
import sys
import time
import uuid


ROOT = Path(__file__).resolve().parents[2]
CLOCK = time.perf_counter
P = c.c_void_p
U = w.DWORD
S = c.c_size_t
I = c.c_int
K = c.WinDLL('kernel32', use_last_error=True)
W = c.WinDLL('user32', use_last_error=True)
G = c.WinDLL('gdi32', use_last_error=True)


class Startup(c.Structure):
    _fields_ = [('cb', U), ('reserved', P), ('desktop', w.LPWSTR), ('title', P),
                ('geometry', U * 7), ('flags', U), ('show', w.WORD), ('count', w.WORD),
                ('reserved2', P), ('streams', P * 3)]


class Process(c.Structure):
    _fields_ = [('handle', P), ('thread', P), ('pid', U), ('tid', U)]


class Memory(c.Structure):
    # 与 Windows SDK 的 PROCESS_MEMORY_COUNTERS_EX2 对齐。
    _fields_ = [('cb', U), ('faults', U), ('peak_ws', S), ('ws', S), ('quotas', S * 4),
                ('pagefile', S), ('peak_commit', S), ('private', S), ('private_ws', S),
                ('shared_commit', c.c_uint64)]


def api(fn, result, *args):
    fn.argtypes, fn.restype = args, result
    return fn


def check(value):
    if not value:
        raise c.WinError(c.get_last_error())
    return value


create_desktop = api(W.CreateDesktopW, P, w.LPCWSTR, P, P, U, U, P)
set_desktop = api(W.SetThreadDesktop, I, P)
create = api(K.CreateProcessW, I, w.LPCWSTR, w.LPWSTR, P, P, I, U, P, w.LPCWSTR, P, P)
close = api(K.CloseHandle, I, P)
terminate = api(K.TerminateProcess, I, P, U)
wait = api(K.WaitForSingleObject, U, P, U)
find = api(W.FindWindowW, P, w.LPCWSTR, w.LPCWSTR)
get_pid = api(W.GetWindowThreadProcessId, U, P, P)
visible = api(W.IsWindowVisible, I, P)
enabled = api(W.IsWindowEnabled, I, P)
child = api(W.GetDlgItem, P, P, I)
client = api(W.GetClientRect, I, P, P)
outer = api(W.GetWindowRect, I, P, P)
resize = api(W.SetWindowPos, I, P, P, I, I, I, I, U)
dpi = api(W.GetDpiForWindow, U, P)
post = api(W.PostMessageW, I, P, U, S, c.c_ssize_t)
get_dc = api(W.GetDC, P, P)
release_dc = api(W.ReleaseDC, I, P, P)
pixel = api(G.GetPixel, U, P, I, I)
memory = api(K.K32GetProcessMemoryInfo, I, P, P, U)
times = api(K.GetProcessTimes, I, P, P, P, P, P)
handles = api(K.GetProcessHandleCount, I, P, P)
resources = api(W.GetGuiResources, U, P, U)


def belong(hwnd):
    pid = U()
    return hwnd and get_pid(hwnd, c.byref(pid)) and pid.value == proc.pid


def send(hwnd, message, wp=0, lp=0):
    if not belong(hwnd):
        raise RuntimeError('窗口不属于测试进程')
    check(post(hwnd, message, wp, lp))


def sample(stage, latency=0):
    mem = Memory()
    mem.cb = c.sizeof(mem)
    check(memory(proc.handle, c.byref(mem), mem.cb))
    if not mem.private_ws:
        raise RuntimeError('未取得私有工作集')
    count = U()
    check(handles(proc.handle, c.byref(count)))
    start, end, kernel, user = [c.c_uint64() for _ in range(4)]
    check(times(proc.handle, c.byref(start), c.byref(end), c.byref(kernel), c.byref(user)))
    row = dict(arch=arch, pid=proc.pid, dpi=dpi(window), batch=batch, cycle=cycle,
               stage=stage, ms=round((CLOCK() - began)*1000, 2), frame_ms=round(latency, 2),
               cpu_ms=(kernel.value + user.value)/10000, private_ws_kib=mem.private_ws//1024,
               private_kib=mem.private//1024, total_ws_kib=mem.ws//1024,
               handles=count.value, gdi=resources(proc.handle, 0), user=resources(proc.handle, 1),
               lifetime_ws_peak_kib=mem.peak_ws//1024, lifetime_commit_peak_kib=mem.peak_commit//1024)
    if stage == 'baseline':
        writer.writerow(row.keys())
    writer.writerow(row.values())
    return row


def frame(hwnd):
    # 夹具 large.jpg 的上部为蓝紫色天空，下部为深色山脊，排除空背景和错误文本。
    if not belong(hwnd):
        raise RuntimeError('预览窗口已退出')
    ok = child(hwnd, 1)
    if not belong(ok) or not enabled(ok):
        return False
    r = w.RECT()
    check(client(hwnd, c.byref(r)))
    dc = check(get_dc(hwnd))
    try:
        sky = pixel(dc, r.right//2, round(r.bottom*0.20))
        ridge = pixel(dc, r.right//2, round(r.bottom*0.70))
    finally:
        release_dc(hwnd, dc)
    return 90 < (sky & 255) < 195 and (sky >> 16) > ((sky >> 8) & 255) + 30 and (ridge & 255) < 110


def until(condition, stage):
    deadline = CLOCK() + 12
    while CLOCK() < deadline:
        if wait(proc.handle, 0) != 258:
            raise RuntimeError(f'测试进程已退出，阶段 {stage}')
        value = condition()
        if value:
            return value
        if window:
            sample(stage)
        time.sleep(.004)
    raise RuntimeError(f'{stage} 超时')


def open_and_close():
    begin = CLOCK()
    for msg, wp in [(0x200, 0), (0x201, 1), (0x202, 0)]:
        send(window, msg, wp, point)
    dialog = until(lambda: owned_window('#32770', '图片预览'), 'opening')
    until(lambda: frame(dialog), 'painting')
    elapsed = (CLOCK() - begin)*1000
    sample('frame', elapsed)
    send(dialog, 0x111, 1)
    until(lambda: not belong(dialog) and enabled(window), 'closing')
    time.sleep(.080)
    sample('closed')
    return elapsed


def owned_window(cls, title):
    hwnd = find(cls, title)
    if belong(hwnd) and visible(hwnd):
        return hwnd


def snapshot():
    return {p.relative_to(folder).as_posix(): hashlib.sha256(p.read_bytes()).hexdigest()
            for p in folder.rglob('*') if p.is_file()}


def measure():
    global window, batch, cycle, point
    window = until(lambda: owned_window('TODOList.Gallery.' + run.name, 'TODOList'), 'startup')
    scale = dpi(window)/96
    r, inside = w.RECT(), w.RECT()
    check(outer(window, c.byref(r)))
    check(client(window, c.byref(inside)))
    check(resize(window, None, 0, 0, round(856*scale)+r.right-r.left-inside.right,
                 round(602*scale)+r.bottom-r.top-inside.bottom, 0x16))
    point = (round(249*scale) << 16) | round(791*scale)
    time.sleep(.5)
    sample('baseline')
    for batch, repetitions in enumerate([5, 10, 10, 10]):
        latencies = []
        for cycle in range(1, repetitions+1):
            latencies.append(open_and_close())
        time.sleep(1)
        for _ in range(5):
            time.sleep(.1)
            last = sample('steady')
        if snapshot() != original:
            raise RuntimeError('批次后文件集合或内容发生变化')
        output.flush()
        print('batch', batch, 'first/median/max', [round(n, 2) for n in
              (latencies[0], statistics.median(latencies), max(latencies))], last, flush=True)
    start = CLOCK()
    for elapsed in range(0, idle+1, 5):
        time.sleep(max(0, start+elapsed-CLOCK()))
        if not belong(window) or not visible(window):
            raise RuntimeError('常驻观察中主窗口消失')
        last = sample('idle')
        output.flush()
    if snapshot() != original:
        raise RuntimeError('常驻后文件集合或内容发生变化')
    print('idle complete', last, 'files', len(original))


run = Path(sys.argv[1]).resolve()
arch = sys.argv[2]
idle = int(sys.argv[3]) if len(sys.argv) > 3 else 300
if idle < 0 or idle % 5:
    raise ValueError('常驻秒数须为 5 的非负整数倍')
if run.parent != ROOT/'target'/'gallery' or uuid.UUID(hex=run.name).hex != run.name or arch not in ('x86', 'x64'):
    raise ValueError('需要 tests/gallery/build.ps1 生成的工作目录和 x64 或 x86')
exe = run/f'Gallery-{arch}.exe'
hashes = json.loads((run/'hashes.json').read_text('utf-8-sig'))
if hashlib.sha256(exe.read_bytes()).hexdigest().upper() != hashes[arch]:
    raise RuntimeError('测试副本校验失败')
lab = run/f'{arch}-{uuid.uuid4().hex}'
folder = lab/'data'/'TODOList'
(folder/'images').mkdir(parents=True)
image_id = 'a'*32
shutil.copyfile(ROOT/'target'/'wic'/'fixtures'/'large.jpg', folder/'images'/f'{image_id}.img')
(folder/'todos.txt').write_text(f'TODOLIST_V2\n0\t0\t1\t1797379200\t\t{image_id}\t山景样本\n', encoding='utf-8')
original = snapshot()
print('samples', lab, original, flush=True)
for name in ['APPDATA', 'LOCALAPPDATA', 'TODOLIST_GALLERY']:
    os.environ[name] = str(folder.parent)
os.environ['TODOLIST_ISOLATED'] = '1'
info, proc = Startup(), Process()
info.cb = c.sizeof(info)
info.desktop = 'Gallery-' + lab.name
check(set_desktop(check(create_desktop(info.desktop, None, None, 0, 0x1ff, None))))
W.SetProcessDPIAware()
window, batch, cycle = None, 0, 0
began = CLOCK()
check(create(str(exe), None, None, None, False, 0, None, str(lab), c.byref(info), c.byref(proc)))
close(proc.thread)
try:
    with (lab/'samples.csv').open('w', newline='') as output:
        writer = csv.writer(output)
        measure()
finally:
    if wait(proc.handle, 0) == 258:
        check(terminate(proc.handle, 0))
        wait(proc.handle, 3000)
    close(proc.handle)
