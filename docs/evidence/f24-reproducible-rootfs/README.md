# Evidência F24 — rootfs de runtime reproduzível

Data/ambiente da rodada: 19/12/2026, mesma VM x86_64 de desenvolvimento com `/dev/kvm`, jailer Firecracker, PostgreSQL real e dados sintéticos. Não é homologação em produção.

## Resultado

- Formato final: `squashfs-zstd`, `mksquashfs` 4.5.
- SHA-256 da rootfs final: `a50d5548c553d0912fb3563bfb08b59f2249aeb7e8904b9f11986e55ac9be6c1`.
- Tamanho: 181.690.368 bytes; bytes alocados medidos: 181.694.464.
- Dois builds independentes da mesma entrada fixada produziram o mesmo SHA-256 e passaram em `cmp` byte a byte.
- O `fio-guest-project` incorporado foi recompilado em caminho fonte/target independente com SHA-256 idêntico `0afe352fc5d581843922808508175e0a9905d93937a25c979f1678bca3834531` antes da matriz KVM.
- Comparação com a rootfs ext4 anterior da mesma rodada lógica: 805.306.368 bytes virtuais e 522.334.208 bytes alocados; a imagem zstd reduziu 65,22% dos bytes alocados.

Arquivos:

- `project-runtime-reproducibility.json`: saída estruturada dos dois builds e da recompilação independente do binário convidado.
- `compression-benchmark.json`: três execuções `runtime-browser` alternadas por formato, com medianas e tamanhos; usada para escolher zstd conscientemente.
- `kvm-project-summary.json`: resumo final da matriz KVM de projeto.
- `operational-squashfs-response.json`: execução operacional PostgreSQL/Firecracker/KVM com pipeline, dependências fixadas e importação sanitizada de artefatos.
- `runtime-mismatch-worker.json`: divergência proposital do sidecar falhando antes do efeito.

## Medição de compressão

Na sonda browser, em três execuções alternadas por formato, as medianas totais foram:

| formato | bytes alocados | mediana total | mediana do comando browser |
| --- | ---: | ---: | ---: |
| ext4 anterior | 522.334.208 | 3222 ms | 1797 ms |
| SquashFS sem compressão | 494.129.152 | 3669 ms | 2244 ms |
| SquashFS lz4 | 275.685.376 | 3725 ms | 2287 ms |
| SquashFS zstd escolhido | 181.694.464 | 3868 ms | 2480 ms |

Interpretação registrada no ADR 0046: SquashFS tem custo de leitura frente ao ext4, mas lz4 reduziu apenas 143 ms da mediana total em relação ao zstd enquanto ocupou 93.990.912 bytes a mais. A escolha privilegia reprodutibilidade e redução de armazenamento/transferência com impacto pequeno de latência; não é uma declaração de melhoria de desempenho.

## Provas executadas na árvore final

- `./scripts/test_kvm_project.sh` dentro de `just test-kvm`: construiu a rootfs duas vezes, exigiu igualdade/byte a byte, recompilou o binário convidado em caminho independente e passou em pipeline, browser offline, V29, limites de CPU/memória/disco/processos/tempo, rede bloqueada, descarte, órfãos e recusa sem KVM.
- `./scripts/test_project_execution_integration.sh` dentro de `just test-kvm`: `passed`, boot de configuração 52 ms, total 3050 ms, cobrança única de 1 crédito, três comandos, cinco dependências fixadas e divergência do sidecar como `failed_before_effect`/`invalid_execution_contract` sem custo adicional.
- `just check`, `just test` e `just e2e` passaram na mesma árvore.

## Limites explícitos

- Reprodutibilidade bit a bit é comprovada para as entradas fixadas e a versão operacional das ferramentas registradas (`mksquashfs` 4.5 e toolchain Rust estável da máquina). Mudança legítima de ferramenta/conteúdo pode mudar o digest.
- A rootfs mínima das sondas e a rootfs do agente continuam ext4 e fora desta fatia.
- Não há ainda gerenciador/cache de dependências arbitrárias do projeto, `package-lock`, importação real de repositório nem separação física/capacidade de nós executores. A issue #25 permanece aberta.
