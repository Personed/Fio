# Relatório de capacidade do controle e PostgreSQL

Revisão: `13f06a71a49e4775c017334ef79c0fe984af008c`  
Data UTC: 2026-12-16T18:45:10Z  
Kernel: `6.8.0-1060-aws`  
Rust: `rustc 1.100.0 (0ef1bc386 2026-11-09)`  
PostgreSQL: `psql (PostgreSQL) 14.25 (Ubuntu 14.25-0ubuntu0.22.04.2)`  
CPU: quota fixa de 100% (uma vCPU)  
Fases (s): `{"rest": 600, "load": 900, "burst": 60, "recovery": 600}`  
Taxas: `{"load_http_rps": 5, "load_queue_rps": 2, "burst_http_rps": 20, "burst_queue_rps": 20}`  
Pool: 4 conexões; buffers 64MB; work_mem 2MB; máximo 40  
Semente: 100 espaços, 300 projetos, 1000 objetivos em espera e 100000 eventos históricos sintéticos; omitida: false  
Custo de modelo: zero neste ensaio; nenhuma inferência executada  
Executor Firecracker: medido separadamente; estes limites são controle+banco, não nó executor

## Resultados por rodada

| Perfil | Rodada | Fase | HTTP ops/erros/p95/p99 | Fila ops/erros/p95/p99 | p95 ruidoso/pequeno | Pico RAM | CPU | I/O leitura/escrita | Conexões | WAL | OOM |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| 1024 MiB | round-1 | rest | 0/0/0.0/0.0 ms | 0/0/0.0/0.0 ms | 0.0/0.0 ms | 215 MiB | 0.0 s | 0.0/0.0 MiB | 7 | 47.8 MiB | 0 |
| 1024 MiB | round-1 | load | 4490/0/2.9/5.5 ms | 1782/0/13.8/25.6 ms | 13.0/14.1 ms | 216 MiB | 8.6 s | 0.0/133.3 MiB | 10 | 55.3 MiB | 0 |
| 1024 MiB | round-1 | burst | 1200/0/4.1/7.1 ms | 1200/0/27.8/34.7 ms | 24.2/27.8 ms | 216 MiB | 2.5 s | 0.0/23.0 MiB | 10 | 59.7 MiB | 0 |
| 1024 MiB | round-1 | recovery | 0/0/0.0/0.0 ms | 0/0/0.0/0.0 ms | 0.0/0.0 ms | 216 MiB | 0.0 s | 0.0/0.0 MiB | 7 | 59.7 MiB | 0 |
| 1024 MiB | round-2 | rest | 0/0/0.0/0.0 ms | 0/0/0.0/0.0 ms | 0.0/0.0 ms | 215 MiB | 0.0 s | 0.0/0.0 MiB | 7 | 47.8 MiB | 0 |
| 1024 MiB | round-2 | load | 4490/0/3.5/6.0 ms | 1782/0/15.1/24.7 ms | 15.0/15.4 ms | 215 MiB | 9.1 s | 0.4/134.6 MiB | 8 | 55.5 MiB | 0 |
| 1024 MiB | round-2 | burst | 1200/0/7.9/11.4 ms | 1200/0/17.9/30.1 ms | 15.4/17.9 ms | 215 MiB | 3.2 s | 0.0/24.2 MiB | 8 | 59.8 MiB | 0 |
| 1024 MiB | round-2 | recovery | 0/0/0.0/0.0 ms | 0/0/0.0/0.0 ms | 0.0/0.0 ms | 215 MiB | 0.0 s | 0.0/0.0 MiB | 7 | 59.8 MiB | 0 |
| 1024 MiB | round-3 | rest | 0/0/0.0/0.0 ms | 0/0/0.0/0.0 ms | 0.0/0.0 ms | 216 MiB | 0.0 s | 0.0/0.0 MiB | 7 | 47.8 MiB | 0 |
| 1024 MiB | round-3 | load | 4485/0/2.7/7.9 ms | 1782/0/16.0/26.8 ms | 15.5/16.3 ms | 217 MiB | 9.2 s | 0.0/133.4 MiB | 11 | 55.4 MiB | 0 |
| 1024 MiB | round-3 | burst | 1200/0/4.3/7.6 ms | 1200/0/21.0/29.7 ms | 22.0/20.9 ms | 217 MiB | 2.4 s | 0.0/22.8 MiB | 14 | 59.7 MiB | 0 |
| 1024 MiB | round-3 | recovery | 0/0/0.0/0.0 ms | 0/0/0.0/0.0 ms | 0.0/0.0 ms | 217 MiB | 0.0 s | 0.0/0.0 MiB | 7 | 59.7 MiB | 0 |
| 1024 MiB | round-4 | rest | 0/0/0.0/0.0 ms | 0/0/0.0/0.0 ms | 0.0/0.0 ms | 218 MiB | 0.0 s | 0.0/0.0 MiB | 7 | 47.8 MiB | 0 |
| 1024 MiB | round-4 | load | 4485/0/3.2/7.2 ms | 1782/0/17.4/32.8 ms | 16.6/17.9 ms | 218 MiB | 9.8 s | 0.4/133.4 MiB | 10 | 55.5 MiB | 0 |
| 1024 MiB | round-4 | burst | 1200/0/3.8/5.2 ms | 1200/0/23.4/34.7 ms | 23.4/23.4 ms | 218 MiB | 2.5 s | 0.0/23.3 MiB | 10 | 59.7 MiB | 0 |
| 1024 MiB | round-4 | recovery | 0/0/0.0/0.0 ms | 0/0/0.0/0.0 ms | 0.0/0.0 ms | 218 MiB | 0.0 s | 0.0/0.0 MiB | 7 | 59.7 MiB | 0 |
| 2048 MiB | round-1 | rest | 0/0/0.0/0.0 ms | 0/0/0.0/0.0 ms | 0.0/0.0 ms | 216 MiB | 0.0 s | 0.0/0.0 MiB | 7 | 47.8 MiB | 0 |
| 2048 MiB | round-1 | load | 4485/0/3.1/6.5 ms | 1782/0/15.8/26.2 ms | 16.1/15.4 ms | 230 MiB | 8.9 s | 0.0/133.2 MiB | 10 | 55.5 MiB | 0 |
| 2048 MiB | round-1 | burst | 1200/0/4.5/6.1 ms | 1200/0/19.8/24.8 ms | 18.0/19.9 ms | 243 MiB | 2.5 s | 0.0/24.3 MiB | 10 | 59.9 MiB | 0 |
| 2048 MiB | round-1 | recovery | 0/0/0.0/0.0 ms | 0/0/0.0/0.0 ms | 0.0/0.0 ms | 243 MiB | 0.0 s | 0.0/0.0 MiB | 7 | 59.9 MiB | 0 |
| 2048 MiB | round-2 | rest | 0/0/0.0/0.0 ms | 0/0/0.0/0.0 ms | 0.0/0.0 ms | 214 MiB | 0.0 s | 0.0/0.0 MiB | 7 | 47.8 MiB | 0 |
| 2048 MiB | round-2 | load | 4490/0/3.8/8.0 ms | 1782/0/18.7/33.7 ms | 18.4/19.0 ms | 214 MiB | 10.1 s | 0.4/133.3 MiB | 8 | 55.6 MiB | 0 |
| 2048 MiB | round-2 | burst | 1200/0/5.6/8.8 ms | 1200/0/35.9/49.0 ms | 36.7/35.8 ms | 214 MiB | 2.9 s | 0.0/23.7 MiB | 8 | 59.8 MiB | 0 |
| 2048 MiB | round-2 | recovery | 0/0/0.0/0.0 ms | 0/0/0.0/0.0 ms | 0.0/0.0 ms | 214 MiB | 0.0 s | 0.0/0.0 MiB | 7 | 59.8 MiB | 0 |
| 2048 MiB | round-3 | rest | 0/0/0.0/0.0 ms | 0/0/0.0/0.0 ms | 0.0/0.0 ms | 215 MiB | 0.0 s | 0.0/0.0 MiB | 7 | 47.8 MiB | 0 |
| 2048 MiB | round-3 | load | 4485/0/3.2/13.5 ms | 1780/0/22.7/37.2 ms | 21.8/23.9 ms | 216 MiB | 10.9 s | 0.6/133.1 MiB | 11 | 55.3 MiB | 0 |
| 2048 MiB | round-3 | burst | 1200/0/3.8/8.0 ms | 1200/0/39.2/48.9 ms | 37.4/39.2 ms | 216 MiB | 3.0 s | 0.0/25.1 MiB | 14 | 59.7 MiB | 0 |
| 2048 MiB | round-3 | recovery | 0/0/0.0/0.0 ms | 0/0/0.0/0.0 ms | 0.0/0.0 ms | 216 MiB | 0.0 s | 0.0/0.0 MiB | 7 | 59.7 MiB | 0 |
| 2048 MiB | round-4 | rest | 0/0/0.0/0.0 ms | 0/0/0.0/0.0 ms | 0.0/0.0 ms | 218 MiB | 0.0 s | 0.0/0.0 MiB | 7 | 47.8 MiB | 0 |
| 2048 MiB | round-4 | load | 4485/0/4.5/12.0 ms | 1778/0/28.0/42.0 ms | 26.9/28.9 ms | 219 MiB | 12.5 s | 0.0/133.2 MiB | 10 | 55.4 MiB | 0 |
| 2048 MiB | round-4 | burst | 1200/0/6.5/12.2 ms | 1200/0/30.4/43.8 ms | 37.0/30.1 ms | 219 MiB | 3.0 s | 0.0/22.9 MiB | 10 | 59.7 MiB | 0 |
| 2048 MiB | round-4 | recovery | 0/0/0.0/0.0 ms | 0/0/0.0/0.0 ms | 0.0/0.0 ms | 219 MiB | 0.0 s | 0.0/0.0 MiB | 7 | 59.7 MiB | 0 |

## Síntese por perfil

| Perfil | Erros | OOM | Maior pico RAM | Margem de 20% | p95 HTTP na carga | p95 fila na carga | Veredito preliminar |
| --- | --- | --- | --- | --- | --- | --- | --- |
| 1024 MiB | 0 | 0 | 218 MiB | sim | 3.1 ms | 15.6 ms | elegível neste recorte |
| 2048 MiB | 0 | 0 | 243 MiB | sim | 3.7 ms | 21.3 ms | elegível neste recorte |

## Variantes

| Perfil | Rodada | Pool | shared_buffers | Dimensão |
| --- | --- | --- | --- | --- |
| 1024MiB | round-1 | 4 | 64MB | baseline |
| 1024MiB | round-2 | 2 | 64MB | database_pool |
| 1024MiB | round-3 | 8 | 64MB | database_pool |
| 1024MiB | round-4 | 4 | 128MB | postgres_shared_buffers |
| 2048MiB | round-1 | 4 | 64MB | baseline |
| 2048MiB | round-2 | 2 | 64MB | database_pool |
| 2048MiB | round-3 | 8 | 64MB | database_pool |
| 2048MiB | round-4 | 4 | 128MB | postgres_shared_buffers |

## Reinício controlado

| Perfil | Rodada | Tempo até readiness após matar API |
| --- | --- | --- |
| 1024MiB | round-1 | 224 ms |
| 1024MiB | round-2 | 224 ms |
| 1024MiB | round-3 | 224 ms |
| 1024MiB | round-4 | 227 ms |
| 2048MiB | round-1 | 226 ms |
| 2048MiB | round-2 | 224 ms |
| 2048MiB | round-3 | 265 ms |
| 2048MiB | round-4 | 237 ms |

## Limites desta execução

- O ensaio usa dados sintéticos e não executa inferência, provedores externos, cobrança ou código de cliente.
- O gerador de carga fica fora do cgroup; PostgreSQL e API ficam dentro do cgroup medido.
- `memory.peak` inclui inicialização do alvo e não é reiniciado entre fases neste kernel.
- Este relatório não infere quantidade de assinantes nem custo monetário sem tarifa real configurada.
- A relação final com o nó executor depende da campanha Firecracker separada e da execução em nó dedicado.
