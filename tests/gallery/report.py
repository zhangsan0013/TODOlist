"""汇总每批稳态与采样峰值，内存单位为 KiB，时间单位为毫秒。"""
import csv
import math
from pathlib import Path
from statistics import median
import sys


METRICS = ['private_ws_kib', 'private_kib', 'total_ws_kib', 'handles', 'gdi', 'user']


def report(path):
    with path.open(newline='') as source:
        samples = [{k: v if k in ('arch', 'stage') else float(v) for k, v in row.items()}
                   for row in csv.DictReader(source)]
    baseline = samples[0]
    arch = baseline['arch']
    previous = baseline
    print(f"{arch}  {baseline['dpi']:g} DPI  进程 {baseline['pid']:g}")
    print('各项稳态/峰值', *METRICS)
    print('打开前', *[int(baseline[k]) for k in METRICS])
    for batch, count in enumerate([5, 10, 10, 10]):
        group = [s for s in samples if s['batch'] == batch and s['stage'] not in ('idle', 'baseline')]
        steady = [s for s in group if s['stage'] == 'steady']
        frames = [s['frame_ms'] for s in group if s['stage'] == 'frame']
        closed = [s['cpu_ms'] for s in group if s['stage'] == 'closed']
        if len(frames) != count or len(closed) != count or len(steady) != 5:
            raise ValueError(f'{arch} 第 {batch} 批缺少记录')
        stats = [f'{median(s[k] for s in steady):g}/{max(s[k] for s in group):g}' for k in METRICS]
        cpu = steady[-1]['cpu_ms'] - previous['cpu_ms']
        peak_cpu = max(b-a for a, b in zip([previous['cpu_ms']]+closed, closed))
        previous = steady[-1]
        label = f'第 {batch} 批' if batch else '预热'
        print(label, *stats, f'CPU 合计/最大 {cpu:.2f}/{peak_cpu:.2f}',
              f'首帧第 1 次/中位数/最大 {frames[0]:.2f}/{median(frames):.2f}/{max(frames):.2f}')
    frames = sorted(s['frame_ms'] for s in samples if s['batch'] and s['stage'] == 'frame')
    print('正式 30 次首帧中位数/P95/最大', median(frames), frames[math.ceil(len(frames)*.95)-1], frames[-1])
    idle = [s for s in samples if s['stage'] == 'idle']
    if not idle:
        raise ValueError(f'{arch} 缺少常驻记录')
    seconds = (idle[-1]['ms']-idle[0]['ms'])/1000
    print(f'常驻 {seconds:.2f} 秒，采样 {len(idle)} 次，CPU {idle[-1]["cpu_ms"]-idle[0]["cpu_ms"]:.2f} ms')
    if len(idle) > 1:
        increments = [b['cpu_ms'] - a['cpu_ms'] for a, b in zip(idle, idle[1:])]
        print('每 5 秒 CPU 增量中位数/最大值', median(increments), max(increments))
    for k in METRICS:
        data = [s[k] for s in idle]
        print(k, f'{data[0]:g} -> {data[-1]:g} ({min(data):g}..{max(data):g})')
    print('进程累计峰值 WS/提交量', idle[-1]['lifetime_ws_peak_kib'], idle[-1]['lifetime_commit_peak_kib'])


paths = sorted(Path(sys.argv[1]).glob('x*/samples.csv'))
if not paths:
    raise FileNotFoundError('运行目录中没有图片预览采样')
for path in paths:
    print(path)
    report(path)
