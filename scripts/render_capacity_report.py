#!/usr/bin/env python3
import json
import sys
from pathlib import Path
from statistics import mean

out = Path(sys.argv[1])
meta = json.loads((out / 'metadata.json').read_text())
rows = []
for profile_dir in sorted(out.iterdir()):
    if not profile_dir.is_dir() or not profile_dir.name.endswith('MiB'):
        continue
    mib = int(profile_dir.name.removesuffix('MiB'))
    for round_dir in sorted(profile_dir.glob('round-*')):
        for phase in ('rest', 'load', 'burst', 'recovery'):
            combined = round_dir / f'{phase}.combined.json'
            if not combined.exists():
                continue
            data = json.loads(combined.read_text())
            load = data['load']
            before = data['before']
            after = data['after']
            rows.append({
                'mib': mib,
                'round': round_dir.name,
                'phase': phase,
                'http_ops': load['http_operations'],
                'http_errors': load['http_errors'],
                'http_p95_ms': load['http_p95_us'] / 1000,
                'http_p99_ms': load.get('http_p99_us', 0) / 1000,
                'queue_ops': load['queue_operations'],
                'queue_errors': load['queue_errors'],
                'queue_p95_ms': load['queue_p95_us'] / 1000,
                'queue_p99_ms': load.get('queue_p99_us', 0) / 1000,
                'noisy_p95_ms': load.get('noisy_workspace_p95_us', 0) / 1000,
                'small_p95_ms': load.get('small_workspace_p95_us', 0) / 1000,
                'ops_per_second': load['operations_per_second'],
                'memory_peak_mib': after['memory_peak_bytes'] / 1024 / 1024,
                'memory_end_mib': after['memory_current_bytes'] / 1024 / 1024,
                'cpu_delta_sec': (after['cpu_usage_usec'] - before['cpu_usage_usec']) / 1_000_000,
                'io_read_delta_mib': (after['io_read_bytes'] - before['io_read_bytes']) / 1024 / 1024,
                'io_write_delta_mib': (after['io_write_bytes'] - before['io_write_bytes']) / 1024 / 1024,
                'connections': data['connections'],
                'wal_bytes': data['wal_bytes'],
                'oom_kill': after.get('oom_kill', 0),
                'pids_peak': after['pids_peak'],
            })

print('# Relatório de capacidade do controle e PostgreSQL')
print()
print(f"Revisão: `{meta['revision']}`  ")
print(f"Data UTC: {meta['date_utc']}  ")
print(f"Kernel: `{meta['host_kernel']}`  ")
print(f"Rust: `{meta['rustc']}`  ")
print(f"PostgreSQL: `{meta['postgres']}`  ")
print('CPU: quota fixa de 100% (uma vCPU)  ')
print(f"Fases (s): `{json.dumps(meta.get('phase_seconds'))}`  ")
print(f"Taxas: `{json.dumps(meta.get('rates'))}`  ")
print(f"Pool: {meta.get('database_pool')} conexões; buffers {meta.get('postgres_shared_buffers')}; work_mem {meta.get('postgres_work_mem')}; máximo {meta.get('postgres_max_connections')}  ")
print(f"Semente: {meta.get('seed')}; omitida: {json.dumps(meta.get('seed_skipped'))}  ")
print('Custo de modelo: zero neste ensaio; nenhuma inferência executada  ')
print('Executor Firecracker: medido separadamente; estes limites são controle+banco, não nó executor')
print()
print('## Resultados por rodada')
print()
print('| Perfil | Rodada | Fase | HTTP ops/erros/p95/p99 | Fila ops/erros/p95/p99 | p95 ruidoso/pequeno | Pico RAM | CPU | I/O leitura/escrita | Conexões | WAL | OOM |')
print('| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |')
for row in rows:
    wal_mib = row['wal_bytes'] / 1024 / 1024
    print(
        f"| {row['mib']} MiB | {row['round']} | {row['phase']} | "
        f"{row['http_ops']}/{row['http_errors']}/{row['http_p95_ms']:.1f}/{row['http_p99_ms']:.1f} ms | "
        f"{row['queue_ops']}/{row['queue_errors']}/{row['queue_p95_ms']:.1f}/{row['queue_p99_ms']:.1f} ms | "
        f"{row['noisy_p95_ms']:.1f}/{row['small_p95_ms']:.1f} ms | "
        f"{row['memory_peak_mib']:.0f} MiB | {row['cpu_delta_sec']:.1f} s | "
        f"{row['io_read_delta_mib']:.1f}/{row['io_write_delta_mib']:.1f} MiB | "
        f"{row['connections']} | {wal_mib:.1f} MiB | {row['oom_kill']} |"
    )

print()
print('## Síntese por perfil')
print()
print('| Perfil | Erros | OOM | Maior pico RAM | Margem de 20% | p95 HTTP na carga | p95 fila na carga | Veredito preliminar |')
print('| --- | --- | --- | --- | --- | --- | --- | --- |')
for mib in sorted({row['mib'] for row in rows}):
    subset = [row for row in rows if row['mib'] == mib]
    load_rows = [row for row in subset if row['phase'] == 'load']
    errors = sum(row['http_errors'] + row['queue_errors'] for row in subset)
    oom = sum(row['oom_kill'] for row in subset)
    peak = max(row['memory_peak_mib'] for row in subset)
    margin_ok = peak <= mib * 0.8
    http_p95 = mean(row['http_p95_ms'] for row in load_rows) if load_rows else 0
    queue_p95 = mean(row['queue_p95_ms'] for row in load_rows) if load_rows else 0
    latency_ok = http_p95 < 300 and queue_p95 < 1000
    verdict = 'elegível neste recorte' if errors == 0 and oom == 0 and margin_ok and latency_ok else 'reprovado ou inconcluso'
    print(f'| {mib} MiB | {errors} | {oom} | {peak:.0f} MiB | {"sim" if margin_ok else "não"} | {http_p95:.1f} ms | {queue_p95:.1f} ms | {verdict} |')



print()
print('## Variantes')
print()
print('| Perfil | Rodada | Pool | shared_buffers | Dimensão |')
print('| --- | --- | --- | --- | --- |')
for profile_dir in sorted(out.iterdir()):
    if not profile_dir.is_dir() or not profile_dir.name.endswith('MiB'):
        continue
    for round_dir in sorted(profile_dir.glob('round-*')):
        variant = round_dir / 'variant.json'
        if variant.exists():
            data = json.loads(variant.read_text())
            print(f"| {profile_dir.name} | {round_dir.name} | {data['database_pool']} | {data['postgres_shared_buffers']} | {data['dimension']} |")

print()
print('## Reinício controlado')
print()
print('| Perfil | Rodada | Tempo até readiness após matar API |')
print('| --- | --- | --- |')
for profile_dir in sorted(out.iterdir()):
    if not profile_dir.is_dir() or not profile_dir.name.endswith('MiB'):
        continue
    for round_dir in sorted(profile_dir.glob('round-*')):
        restart = round_dir / 'restart-recovery.json'
        if restart.exists():
            data = json.loads(restart.read_text())
            print(f"| {profile_dir.name} | {round_dir.name} | {data['restart_recovery_ms']} ms |")

print()
print('## Limites desta execução')
print()
print('- O ensaio usa dados sintéticos e não executa inferência, provedores externos, cobrança ou código de cliente.')
print('- O gerador de carga fica fora do cgroup; PostgreSQL e API ficam dentro do cgroup medido.')
print('- `memory.peak` inclui inicialização do alvo e não é reiniciado entre fases neste kernel.')
print('- Este relatório não infere quantidade de assinantes nem custo monetário sem tarifa real configurada.')
print('- A relação final com o nó executor depende da campanha Firecracker separada e da execução em nó dedicado.')
