# Execução inicial de código de projeto em Firecracker/KVM

Este documento descreve a primeira implementação executável da F24. Ela usa uma microVM exclusiva por execução, separada logicamente da microVM do agente e sempre destruída antes do retorno do controle.

## Componentes

- `crates/guest-project`: PID 1 estático da microVM de projeto. Remove privilégios para UID/GID 65534, recebe contexto e chunks de payload por vsock, valida sequência/tamanho/digest no convidado, aplica rlimits e executa o único comando contratado com argumentos tipados, sem shell e sem variáveis de ambiente. O formato `tar_static` extrai somente arquivos/diretórios regulares, sem links, com caminhos confinados, até 64 entradas e digest/versão fixados pelo contrato.
- `crates/firecracker/src/project.rs`: valida o contrato F23 e o digest do payload, cria a microVM com rede desabilitada, media o canal, confere operação/lease/digest/HMAC do resultado e destrói o ambiente.
- `scripts/build_project_probes.sh`: monta sondas sintéticas x86-64 estáticas para saída controlada, CPU, memória, processos, rede e órfãos. Elas não são executadas no host.
- `scripts/test_kvm_project.sh`: prova operacional real em KVM.

## Isolamento aplicado nesta fatia

- microVM Firecracker/KVM exclusiva, descartável e sem dispositivo de rede;
- rootfs copiada por operação, sem montagem de diretórios do host;
- credencial curta por operação/lease, sem credencial permanente no convidado;
- payload limitado a 1 MiB nesta etapa, dividido em chunks de até 16 KiB, conferido pelo digest do contrato antes da execução e revalidado dentro do convidado após montagem; pacotes `tar_static` têm o mesmo teto e não permitem caminho absoluto, `..`, links ou tipos especiais;
- processo do payload executa como `nobody`, com `env_clear`, grupo de processo próprio, `RLIMIT_CPU`, `RLIMIT_NPROC`, `RLIMIT_AS` e `RLIMIT_FSIZE`;
- saída limitada e tratada como dado não confiável;
- descritor do canal vsock é aberto com `CLOEXEC`, impedindo herança direta pelo payload;
- destruição da microVM é obrigatória mesmo em timeout, erro, payload inválido ou saída inesperada.

## Prova automatizada

`scripts/test_kvm_project.sh` exige `/dev/kvm` real e executa:

1. microVM de agente e microVM de projeto executando concorrentemente com IDs e resultados distintos;
2. sonda `success` com saída `probe-ok` e código 42, seguida da sonda `large_success` de 209.528 bytes transmitida em chunks com saída `large-ok` e código 43;
3. sonda `args_echo` recebendo argumentos contratados `alpha beta`, com código 45 somente quando argc e conteúdo inicial conferem; pacote tar contendo executável e dependência `data/answer.txt`, com código 44 somente após leitura real da dependência; pacote com `../evil`, symlink e checksum corrompido rejeitados antes da execução;
4. duas execuções sucessivas com microVMs distintas;
5. timeout de parede com destruição;
6. limite de CPU antes do timeout de parede;
7. tentativa de mmap acima do teto, resultando em `memory-blocked`;
8. escrita acima do limite de arquivo, encerrada antes do timeout de parede;
9. tentativa de conexão TCP, resultando em `network-blocked` por ausência de dispositivo de rede;
10. saturação controlada de processos com contenção e destruição;
11. payload cujo digest diverge do contrato, rejeitado antes da criação;
12. órfão deixado sem destruição e reconciliado com validação de ID/cgroup;
13. KVM inválido, rejeitado sem fallback no host.

A evidência sanitizada fica em `docs/evidence/f24/`.

## Limites desta fatia

- O pacote `tar_static` aceita arquivos fixados pelo digest até 1 MiB; ainda não há manifesto de fontes autorizadas, gerenciador de dependências, cache ou importação real de repositório.
- Apenas um comando por execução é suportado nesta fatia; pipelines, múltiplos comandos e resultados separados por comando continuam pendentes.
- Ainda não há integração com fila, objetivos, ferramentas tipadas, reservas F14 ou reconciliação monetária.
- A prova usa binários sintéticos controlados, não código real de cliente. Isso demonstra o isolamento operacional, mas não homologa um projeto externo.
- O controle e o executor ainda rodam no mesmo nó de desenvolvimento; separação física e capacidade/custos continuam pendentes.
