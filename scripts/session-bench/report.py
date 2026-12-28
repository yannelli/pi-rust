"""Prints the result tables of docs/benchmarks/README.md and writes the compact data file.

Usage: report.py <data.json> <main results dir> <startup results dir>
A cell is the median over rounds of one batch statistic. Ranges give the lowest and highest round.
"""
import json
import statistics
import sys
from collections import defaultdict
from pathlib import Path

TIERS = ['none', 'couple', 'few', 'many', 'all']
HARNESSES = ['pi-rust', 'node-pi']
HEADLINE_SESSIONS = 100
TIER_SESSIONS = 20


def median(values):
    values = [v for v in values if v is not None]
    return statistics.median(values) if values else None


def batch_stats(result: dict) -> dict:
    summary, records = result['summary'], result['records']
    mib = lambda kib: kib / 1024 if kib else None
    return {
        'id': summary['id'], 'label': f"{summary['label']} {summary['version']}", 'extensions': summary['extensions'],
        'valid': summary['valid'], 'sessions': summary['sessions'],
        'batch_peak_mib': mib(summary['batch_peak_kib']), 'peak_pss_mib': mib(summary['peak_pss_kib']),
        'peak_rss_mib': mib(summary['peak_rss_kib']), 'elapsed_s': summary['elapsed_seconds'],
        'other_cores': summary.get('other_cores_on_session_cpus'),
        'provider_lag_s': summary.get('max_provider_lag_seconds'),
        'session_peak_mib': median(mib(r['cgroup_peak_kib']) for r in records),
        'harness_hwm_mib': median(mib(r['harness_hwm_kib']) for r in records),
        'cpu_s': median(r['cpu_seconds'] for r in records),
        'first_request_s': median(r['first_request_seconds'] for r in records),
        'gap_s': median(g for r in records for g in r['gaps_seconds']),
        'sessions_detail': [[r['task'], r['cgroup_peak_kib'], r['harness_hwm_kib'], r['cpu_seconds'],
                             r['first_request_seconds'], r['seconds']] for r in records],
    }


def collect(directory: Path) -> dict:
    groups = defaultdict(list)
    for path in sorted(directory.glob('r*/result.json')):
        result = json.loads(path.read_text())
        s = result['summary']
        groups[(s['harness'], s['tier'], s['sessions'])].append(batch_stats(result))
    return groups


def fmt(value, digits: int) -> str:
    return '–' if value is None else f'{value:,.{digits}f}'


def mid(rounds: list[dict], key: str) -> float | None:
    return median(r[key] for r in rounds)


def ranged(rounds: list[dict], key: str, digits: int) -> str:
    values = [r[key] for r in rounds if r[key] is not None]
    if not values:
        return '–'
    low, middle, high = fmt(min(values), digits), fmt(statistics.median(values), digits), fmt(max(values), digits)
    return middle if low == high else f'{middle} ({low}–{high})'


def valid(rounds: list[dict]) -> str:
    return f"{sum(r['valid'] for r in rounds):,}/{sum(r['sessions'] for r in rounds):,}"


def tier_label(groups: dict, tier: str) -> str:
    rounds = next(v for (h, t, n), v in groups.items() if t == tier)
    return 'None' if tier == 'none' else str(rounds[0]['extensions'])


def headline(main: dict) -> str:
    rust, node = (main[(h, 'none', HEADLINE_SESSIONS)] for h in HARNESSES)
    rows = [('Peak memory of all sessions (MiB)', 'batch_peak_mib', 0), ('Peak memory per session (MiB)', 'session_peak_mib', 1),
            ('Peak RSS of the harness process (MiB)', 'harness_hwm_mib', 1), ('Peak summed PSS (MiB)', 'peak_pss_mib', 0),
            ('Peak summed RSS (MiB)', 'peak_rss_mib', 0), ('CPU time per session (s)', 'cpu_s', 3),
            ('Time to first request (s)', 'first_request_s', 3), ('Batch elapsed time (s)', 'elapsed_s', 1)]
    lines = [f"| Measurement | {rust[0]['label']} | {node[0]['label']} |", '| --- | ---: | ---: |']
    lines += [f'| {name} | {fmt(mid(rust, key), d)} | {fmt(mid(node, key), d)} |' for name, key, d in rows]
    lines.append(f'| Valid sessions | {valid(rust)} | {valid(node)} |')
    return '\n'.join(lines)


def tier_chart(main: dict) -> str:
    rust_label, node_label = (main[(h, 'none', TIER_SESSIONS)][0]['label'] for h in HARNESSES)
    lines = [f'| Extensions | {rust_label} | {node_label} |', '| --- | ---: | ---: |']
    for tier in TIERS:
        rust, node = (main[(h, tier, TIER_SESSIONS)] for h in HARNESSES)
        lines.append(f"| {tier_label(main, tier)} | {fmt(mid(rust, 'batch_peak_mib'), 0)} | {fmt(mid(node, 'batch_peak_mib'), 0)} |")
    return '\n'.join(lines)


def tier_detail(main: dict) -> str:
    columns = [('Peak, all sessions (MiB)', 'batch_peak_mib', 0), ('Peak per session (MiB)', 'session_peak_mib', 0),
               ('CPU per session (s)', 'cpu_s', 2), ('First request (s)', 'first_request_s', 2),
               ('Turn gap (s)', 'gap_s', 3)]
    lines = ['| Extensions | Harness | ' + ' | '.join(c[0] for c in columns) + ' | Valid |',
             '| --- | --- | ' + ' | '.join('---:' for _ in columns) + ' | ---: |']
    for tier in TIERS:
        for harness in HARNESSES:
            rounds = main[(harness, tier, TIER_SESSIONS)]
            cells = ' | '.join(ranged(rounds, key, d) for _, key, d in columns)
            lines.append(f"| {tier_label(main, tier)} | {rounds[0]['label']} | {cells} | {valid(rounds)} |")
    return '\n'.join(lines)


def scale(main: dict) -> str:
    lines = ['| Extensions | Sessions | Pi Rust (MiB) | Node Pi (MiB) | Node Pi ÷ Pi Rust | Pi Rust first request (s) | Node Pi first request (s) |',
             '| --- | ---: | ---: | ---: | ---: | ---: | ---: |']
    counts = sorted({(TIERS.index(t), n) for (h, t, n) in main})
    for tier_index, sessions in counts:
        tier = TIERS[tier_index]
        rust, node = main.get(('pi-rust', tier, sessions)), main.get(('node-pi', tier, sessions))
        if not rust or not node:
            continue
        ratio = mid(node, 'batch_peak_mib') / mid(rust, 'batch_peak_mib')
        lines.append(f"| {tier_label(main, tier)} | {sessions} | {ranged(rust, 'batch_peak_mib', 0)} | "
                     f"{ranged(node, 'batch_peak_mib', 0)} | {ratio:.1f}× | {fmt(mid(rust, 'first_request_s'), 2)} | "
                     f"{fmt(mid(node, 'first_request_s'), 2)} |")
    return '\n'.join(lines)


def startup(alone: dict) -> str:
    lines = ['| Extensions | Pi Rust first request (s) | Node Pi first request (s) | Pi Rust CPU (s) | Node Pi CPU (s) | Pi Rust peak (MiB) | Node Pi peak (MiB) |',
             '| --- | ---: | ---: | ---: | ---: | ---: | ---: |']
    for tier in TIERS:
        rust, node = (alone.get((h, tier, 1)) for h in HARNESSES)
        if not rust or not node:
            continue
        cells = [ranged(rust, 'first_request_s', 3), ranged(node, 'first_request_s', 3), fmt(mid(rust, 'cpu_s'), 3),
                 fmt(mid(node, 'cpu_s'), 3), fmt(mid(rust, 'session_peak_mib'), 0), fmt(mid(node, 'session_peak_mib'), 0)]
        lines.append(f"| {tier_label(alone, tier)} | " + ' | '.join(cells) + ' |')
    return '\n'.join(lines)


def conditions(*groups: dict) -> str:
    rounds = [r for g in groups for v in g.values() for r in v]
    other = [r['other_cores'] for r in rounds if r['other_cores'] is not None]
    lag = [r['provider_lag_s'] for r in rounds if r['provider_lag_s'] is not None]
    total = sum(r['sessions'] for r in rounds)
    good = sum(r['valid'] for r in rounds)
    return (f'batches {len(rounds)}, sessions {good:,}/{total:,} valid, other work on session CPUs median '
            f'{statistics.median(other):.2f} cores (max {max(other):.2f}), worst provider lag {max(lag) if lag else 0:.3f} s')


def main():
    data_path, main_dir, startup_dir = Path(sys.argv[1]), Path(sys.argv[2]), Path(sys.argv[3])
    main_groups, startup_groups = collect(main_dir), collect(startup_dir)
    print('### Headline\n\n' + headline(main_groups) + '\n')
    print('### Tier chart\n\n' + tier_chart(main_groups) + '\n')
    print('### Tier detail\n\n' + tier_detail(main_groups) + '\n')
    print('### Scale\n\n' + scale(main_groups) + '\n')
    print('### Startup\n\n' + startup(startup_groups) + '\n')
    print('### Conditions\n\n' + conditions(main_groups, startup_groups))
    data = {f'{suite}/{h}/{t}/{n}': rounds for suite, groups in (('main', main_groups), ('startup', startup_groups))
            for (h, t, n), rounds in sorted(groups.items())}
    data_path.write_text(json.dumps(data, separators=(',', ':')) + '\n')


if __name__ == '__main__':
    main()
