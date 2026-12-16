"""按测试进程汇总采样和延迟，分开显示静默启动与交互结果。"""
import csv
import math
from pathlib import Path
import statistics
import sys


COLUMNS = ('private_ws_kib', 'private_kib', 'total_ws_kib', 'handles', 'gdi', 'user')


def summarize(folder):
    with (folder / 'samples.csv').open() as stream:
        rows = list(csv.DictReader(stream))
    if not rows or len({row['dpi'] for row in rows}) != 1:
        raise ValueError('未取得样本或 DPI 变化')
    print(folder.name, 'dpi', rows[0]['dpi'])
    for row in rows:
        for name in (*COLUMNS, 'ms', 'cpu_ms', 'latency_ms', 'peak_ws_kib', 'peak_commit_kib'):
            row[name] = float(row[name])

    def select(stage):
        matches = [r for r in rows if r['stage'] == stage]
        if not matches:
            raise ValueError(f'缺少阶段 {stage}')
        return matches

    def report(label, samples, aggregate=statistics.median):
        print(label, *(round(aggregate(r[k] for r in samples), 2) for k in COLUMNS), sep='\t')

    print('stage', *COLUMNS, sep='\t')
    report('startup', select('startup'))
    report('idle', select('idle_tick'))
    report('idle peak', select('idle_tick'), max)
    for phase in ('idle', 'movement'):
        first = select(phase + '_start')[0]
        last = select(phase + '_end')[0]
        print(phase, len(select(phase + '_tick')), 'samples',
              round((last['ms'] - first['ms']) / 1000, 2), 'seconds',
              round(last['cpu_ms'] - first['cpu_ms'], 3), 'ms CPU')
    for stage in ('visible_end', 'hidden_end', 'draft_end', 'open', 'fold', 'settled_end'):
        report(stage, select(stage))
    ui = [r for r in rows if r['batch'] != '0']
    report('UI sampled peak', ui, max)
    print('UI peak WS/commit', *(int(max(r[k] for r in ui)) for k in ('peak_ws_kib', 'peak_commit_kib')))
    for stage in ('startup', 'first_visible', 'reopen', 'open', 'fold'):
        times = sorted(r['latency_ms'] for r in select(stage))
        print(stage, len(times), 'samples, p50/p95 ms', round(statistics.median(times), 2),
              times[math.ceil(len(times)*.95)-1])
    for batch in sorted({r['batch'] for r in ui}):
        warm = [r for r in select('warm_fold') if r['batch'] == batch]
        folded = [r for r in select('fold') if r['batch'] == batch]
        if len(warm) != 2 or len(folded) != 8:
            raise ValueError('侧栏轮数异常')
        print('batch', batch, 'CPU ms, 8 cycles', folded[-1]['cpu_ms']-warm[-1]['cpu_ms'],
              'folded delta', *(int(folded[-1][k]-folded[0][k]) for k in COLUMNS))


if __name__ == '__main__':
    for directory in sys.argv[1:]:
        summarize(Path(directory))
