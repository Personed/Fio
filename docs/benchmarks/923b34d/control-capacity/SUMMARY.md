# Relatório de capacidade do controle e PostgreSQL

Revisão: `923b34d508ad81824faf0b0ee4fcbf17f9075f88`  
Data UTC: 2026-12-16T18:18:28Z  
Kernel: `6.8.0-1060-aws`  
Rust: `rustc 1.100.0 (0ef1bc386 2026-11-09)`  
PostgreSQL: `psql (PostgreSQL) 14.25 (Ubuntu 14.25-0ubuntu0.22.04.2)`  
CPU: quota fixa de 100% (uma vCPU)  
Fases (s): `{"rest": 2, "load": 5, "burst": 2, "recovery": 2}`  
Taxas: `{"load_http_rps": 5, "load_queue_rps": 2, "burst_http_rps": 20, "burst_queue_rps": 20}`  
Pool: 4 conexões; buffers 64MB; work_mem 2MB; máximo 40  
Semente: 100 espaços, 300 projetos, 1000 objetivos em espera e 100000 eventos históricos sintéticos; omitida: false  
Custo de modelo: zero neste ensaio; nenhuma inferência executada  
Executor Firecracker: medido separadamente; estes limites são controle+banco, não nó executor

## Resultados por rodada

| Perfil | Rodada | Fase | HTTP ops/erros/p95/p99 | Fila ops/erros/p95/p99 | p95 ruidoso/pequeno | Pico RAM | CPU | I/O leitura/escrita | Conexões | WAL | OOM |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| 1024 MiB | round-1 | rest | 0/0/0.0/0.0 ms | 0/0/0.0/0.0 ms | 0.0/0.0 ms | 215 MiB | 0.0 s | 0.0/0.0 MiB | 7 | 47.8 MiB | 0 |
| 1024 MiB | round-1 | load | 25/0/4.2/4.8 ms | 10/0/11.0/11.0 ms | 11.0/9.5 ms | 215 MiB | 0.1 s | 0.0/0.2 MiB | 10 | 47.8 MiB | 0 |
| 1024 MiB | round-1 | burst | 40/0/6.7/6.7 ms | 40/0/23.2/23.2 ms | 14.8/23.2 ms | 232 MiB | 0.1 s | 0.0/0.5 MiB | 10 | 47.9 MiB | 0 |
| 1024 MiB | round-1 | recovery | 0/0/0.0/0.0 ms | 0/0/0.0/0.0 ms | 0.0/0.0 ms | 232 MiB | 0.0 s | 0.0/0.0 MiB | 7 | 47.9 MiB | 0 |

## Síntese por perfil

| Perfil | Erros | OOM | Maior pico RAM | Margem de 20% | p95 HTTP na carga | p95 fila na carga | Veredito preliminar |
| --- | --- | --- | --- | --- | --- | --- | --- |
| 1024 MiB | 0 | 0 | 232 MiB | sim | 4.2 ms | 11.0 ms | elegível neste recorte |

## Variantes

| Perfil | Rodada | Pool | shared_buffers | Dimensão |
| --- | --- | --- | --- | --- |
| 1024MiB | round-1 | 4 | 64MB | baseline |

## Reinício controlado

| Perfil | Rodada | Tempo até readiness após matar API |
| --- | --- | --- |
| 1024MiB | round-1 | 224 ms |

## Limites desta execução

- O ensaio usa dados sintéticos e não executa inferência, provedores externos, cobrança ou código de cliente.
- O gerador de carga fica fora do cgroup; PostgreSQL e API ficam dentro do cgroup medido.
- `memory.peak` inclui inicialização do alvo e não é reiniciado entre fases neste kernel.
- Este relatório não infere quantidade de assinantes nem custo monetário sem tarifa real configurada.
- A relação final com o nó executor depende da campanha Firecracker separada e da execução em nó dedicado.
