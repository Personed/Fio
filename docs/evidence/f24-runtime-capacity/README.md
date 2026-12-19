# Capacidade medida do runtime de projeto F24

Benchmark KVM real com `just bench-project-runtime` na revisão desta branch. A rodada executou cinco ondas das sondas `runtime` e `runtime-browser`, cada uma em concorrência 1 e 2. Cada execução usou uma microVM exclusiva com 2 vCPUs, limite de 768 MiB, 128 MiB de disco efêmero, rede bloqueada, IDs distintos e recibo de destruição. Não houve fallback no host.

## Resultados principais

| sonda | concorrência | boot p50/p95 | total p50/p95 | memória máxima por microVM | pico agregado amostrado | CPU média por execução |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| Node | 1 | 49/51 ms | 1.779/1.851 ms | 120,4 MiB | 120,4 MiB | 1,347095 s |
| Node | 2 | 48/55 ms | 1.724/1.919 ms | 122,3 MiB | 234,9 MiB | 1,337920 s |
| browser | 1 | 53/57 ms | 4.183/4.236 ms | 466,7 MiB | 466,7 MiB | 3,949434 s |
| browser | 2 | 49/63 ms | 4.258/4.512 ms | 466,8 MiB | 927,9 MiB | 4,068627 s |

A rootfs usada foi `a50d5548c553d0912fb3563bfb08b59f2249aeb7e8904b9f11986e55ac9be6c1` (173,3 MiB). O compartilhamento por hard link foi observado em todos os lotes: contagem máxima 2 em concorrência 1 (fonte + uma microVM) e 3 em concorrência 2 (fonte + duas microVMs). No browser, a concorrência 2 elevou a CPU média em 3,02%, o total p50 em 75 ms (1,79%) e o boot p95 de 57 para 63 ms; a variação do Node ficou dentro do ruído desta amostra.

O pico agregado de dois browsers simultâneos foi 972.992.512 bytes; portanto, um executor com apenas 1 GiB disponível para a frota teria margem pequena antes mesmo de contar o custo do próprio host/controle. Isso é uma implicação de capacidade, não uma prova de máquina completa de 1 GiB.

## Ambiente e precisão

Host de desenvolvimento com kernel `6.8.0-1060-aws`, 8 CPUs visíveis e 31,3 GiB de RAM; Firecracker/Jailer v1.18.0; kernel convidado `vmlinux-6.18.65`. Memória é o maior valor de `memory.current` observado em amostras de 20 ms, não um contador exato de pico. CPU é `cpu.stat usage_usec` do cgroup inteiro e aproxima vCPU consumido; não inclui todo custo indireto do host. O relatório não atribui preço monetário e não comprova separação física do executor.

O JSON completo está em [`project-runtime-fleet-benchmark.json`](project-runtime-fleet-benchmark.json). Os perfis de 1/2 GiB já existentes em `bench_control_capacity` medem API, consumidores e banco; este benchmark mede separadamente o custo incremental das microVMs de projeto, conforme a separação exigida no ADR 0001. Uma campanha integrada F40 em nó executor dedicado continua pendente.
