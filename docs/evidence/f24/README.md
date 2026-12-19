# Evidência sanitizada F24 · execução inicial de projeto

Data UTC da coleta: 2026-12-18. Comando completo: `just test-kvm`; a parte F24 usou `./scripts/test_kvm_project.sh reports/kvm-project`. Ambiente: Linux com `/dev/kvm`, Firecracker/Jailer v1.18.0, sondas assembly sintéticas estáticas, sem Docker, sem dados reais e sem executar as sondas no host.

## Resultados principais

- Agente e projeto executaram concorrentes com microVMs distintas; ambos foram destruídos.
- `success`: código 42 e `probe-ok` dentro da microVM, com digest/HMAC validados e destruição registrada.
- `large_success`: payload de 209.528 bytes transportado em chunks vsock, montado no convidado, digest revalidado dentro da microVM, código 43 e `large-ok`, com destruição registrada.
- `args_echo`: o único comando contratado recebeu `alpha beta` sem shell/ambiente; a sonda conferiu argc e primeiros bytes, produzindo código 45 e `args-ok`.
- `package`: pacote tar estático digestado contendo executável e `data/answer.txt`; a dependência foi extraída sem rede/host e lida dentro da microVM, produzindo código 44 e `package-ok`.
- `package-bad`: caminho `../evil` em pacote tar foi rejeitado antes da execução, sem criar efeito e com destruição registrada; symlink e checksum tar corrompido também foram rejeitados.
- `sequence`: duas execuções usaram microVMs distintas e ambas foram destruídas.
- `timeout`: processo em loop foi encerrado pelo timeout de parede e a microVM foi destruída.
- `cpu`: processo terminou antes do timeout de parede ao atingir `RLIMIT_CPU`.
- `memory`: tentativa de mmap acima do teto retornou `memory-blocked` com código 14.
- `disk`: escrita acima de `RLIMIT_FSIZE` terminou antes do timeout de parede após `disk-start`.
- `network`: tentativa TCP retornou `network-blocked` com código 13 porque não há dispositivo de rede.
- `fork_saturation`: saturação controlada de processos foi contida e a microVM destruída.
- `tamper`: payload com digest divergente foi rejeitado antes da criação.
- Órfão intencional foi reconciliado; `/dev/null` como KVM falhou sem fallback.

`summary.json` tem tempos, saídas curtas e hashes de versão. `teste-fluxo.txt` consolida a saída final da prova. Logs completos do kernel não são versionados por não acrescentarem prova.

## Limitação

Não houve código real de cliente, manifesto de fontes autorizadas, gerenciador de dependências, integração com fila/objetivos ou reconciliação monetária. A prova é operacional de isolamento e transporte, não homologação de projeto externo.
