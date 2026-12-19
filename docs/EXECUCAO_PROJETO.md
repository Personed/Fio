# Execução inicial de código de projeto em Firecracker/KVM

Este documento descreve a primeira implementação executável da F24. Ela usa uma microVM exclusiva por execução, separada logicamente da microVM do agente e sempre destruída antes do retorno do controle.

## Componentes

- `crates/guest-project`: PID 1 estático da microVM de projeto. Monta `procfs` e, quando presente, o disco efêmero `/dev/vdb` em `/work` com `/tmp` ligado a esse disco; só então remove privilégios para UID/GID 65534. Recebe contexto e chunks de payload por vsock, valida sequência/tamanho/digest no convidado, aplica rlimits e executa uma pipeline sequencial de até quatro comandos contratados com argumentos tipados, sem shell e sem variáveis de ambiente controladas pelo cliente. Os comandos compartilham somente o disco efêmero `/work` da mesma execução, param na primeira falha/timeout e produzem resultado separado por comando; o tempo de parede é total da pipeline e o orçamento de CPU restante é recalculado entre comandos. O formato `tar_static` extrai somente arquivos/diretórios regulares, sem links, com caminhos confinados, até 64 entradas e digest/versão fixados pelo contrato. O formato `node22_script` aceita somente `.js`/`.mjs` no pacote digestado, impede `node_modules` fornecido pelo payload e executa cada entrada contratada no runtime fixado `/opt/node/bin/node` com dependências pré-instaladas somente por referência controlada.
- `crates/firecracker/src/project.rs`: valida o contrato F23 e o digest do payload, cria a microVM com rede desabilitada, media o canal, recebe artefatos em chunks, valida tar/caminhos/tipos/limites no host, confere operação/lease/digest/HMAC do resultado e destrói o ambiente.
- `scripts/build_project_probes.sh`: monta sondas sintéticas x86-64 estáticas para saída controlada, CPU, memória, processos, rede e órfãos. Elas não são executadas no host.
- `scripts/prepare_project_runtime_rootfs.sh`: monta rootfs de projeto SquashFS/zstd somente leitura com Node 22.12.0, `playwright-core` 1.66.1, Chrome headless shell 161.0.8219.4, ffmpeg revision 1013, DejaVu 2.37 e configuração fontconfig mínima controlada. O ext4 é apenas área temporária de montagem e é descartado; datas/xattrs são normalizados para permitir comparação bit a bit. `scripts/project-runtime-dependencies.json` é a fonte canônica compartilhada pelo builder e pelo servidor para nome, versão, origem HTTPS e SHA-256 desses artefatos; o build também grava `project-runtime.squashfs.runtime-manifest.json`, usado pelo orquestrador para comparar dependências declaradas antes do efeito. As bibliotecas de sistema não vêm do builder: `scripts/project-runtime-system-packages.tsv` fixa 53 pacotes `.deb` do snapshot Ubuntu assinado `20261218T000000Z` por versão/SHA-256/tamanho, com closure `Depends`/`Pre-Depends` validada, módulos NSS/GIO/GCONV, dados runtime X11/ALSA/GLib/DRM e copyrights preservados na imagem.
- `scripts/test_kvm_project.sh`: prova operacional real em KVM, incluindo pipeline de três comandos e parada na primeira falha.

## Isolamento aplicado nesta fatia

- microVM Firecracker/KVM exclusiva, descartável e sem dispositivo de rede;
- a rootfs mínima de sondas continua copiada por operação; a rootfs grande de runtime SquashFS é compartilhada somente leitura por hard link, com o dispositivo virtio marcado `ro` e arquivo local `0444`; cada execução recebe um disco ext4 efêmero exclusivo de 128 MiB montado em `/work`, destruído com o jail, sem montagem de diretórios do host;
- credencial curta por operação/lease, sem credencial permanente no convidado;
- payload limitado a 1 MiB nesta etapa, dividido em chunks de até 16 KiB, conferido pelo digest do contrato antes da execução e revalidado dentro do convidado após montagem; pacotes `tar_static` têm o mesmo teto e não permitem caminho absoluto, `..`, links ou tipos especiais;
- artefatos ficam restritos ao diretório `/work/out`; o convidado empacota somente arquivos regulares em tar sem compressão, com caminho confinado, até 32 arquivos, 4 MiB por arquivo e 8 MiB de pacote transportado, e envia chunks autenticados indiretamente pelo digest/HMAC do resultado; links e tipos especiais invalidam a coleta sem executar nada no host;
- processo do payload executa como `nobody`, com `env_clear`, grupo de processo próprio, `RLIMIT_CPU`, `RLIMIT_NPROC` e `RLIMIT_FSIZE`; `RLIMIT_AS` permanece em sondas/executáveis simples, mas é substituído no formato Node/Chromium pelo limite real de memória do cgroup da microVM, porque V8/Chromium reservam espaço de endereçamento virtual muito maior que o consumo físico permitido;
- saída e artefatos são limitados e tratados como dados não confiáveis; o host revalida o tar antes de usar qualquer arquivo;
- descritor do canal vsock é aberto com `CLOEXEC`, impedindo herança direta pelo payload;
- o PID 1 convidado monta `procfs` sem dispositivos/execução antes de perder privilégios; ao encerrar cada comando, encerra processos restantes da microVM antes de coletar artefatos, reduzindo corrida de escrita tardia; a destruição da microVM continua obrigatória mesmo em timeout, erro, payload inválido ou saída inesperada.

## Prova automatizada

`scripts/test_kvm_project.sh` exige `/dev/kvm` real. Antes das execuções, ele constrói a mesma rootfs de runtime duas vezes a partir das entradas fixadas e exige SHA-256 igual e comparação byte a byte; o binário convidado incorporado também é recompilado em caminho fonte/target independente e comparado byte a byte. Depois executa:

1. microVM de agente e microVM de projeto executando concorrentemente com IDs e resultados distintos;
2. sonda `success` com saída `probe-ok` e código 42, seguida da sonda `large_success` de 209.528 bytes transmitida em chunks com saída `large-ok` e código 43;
3. sonda `artifact_success` grava 122.880 bytes em `/work/out/blob.bin`, retornados em múltiplos chunks com digest e metadados íntegros; sonda `artifact_link` preserva o código 47 mas rejeita symlink na coleta, sem artefato; política sem `file` descarta o artefato sem devolver bytes;
4. sonda `runtime_success` executa Node 22.12.0 sem rede, confirma `/` SquashFS somente leitura, `/tmp` gravável no disco efêmero e ausência de resíduo em duas microVMs sequenciais; sonda `runtime_browser` executa Playwright 1.66.1 com Chrome headless shell 161.0.8219.4, interage com página sintética offline, comprova bloqueio de rede externa e retorna `assertions.json`, PNG e WebM válidos;
5. sonda `v29_offline` executa a demonstração sintética F55/V29 em duas sessões independentes de navegador, com relógio Playwright controlado, rede controlada por rotas interceptadas, restauração inicial digestada entre base/candidata, persistência de R$ 920 offline, duas reconexões com uma mutação efetiva, mescla de campos distintos, conflito no mesmo campo e escolha explícita convergindo nas duas sessões; a base legacy serve como teste negativo por critério e os artefatos contêm manifesto, asserções, descrição, dois vídeos e oito screenshots;
6. sonda `args_echo` recebendo argumentos contratados `alpha beta`, com código 45 somente quando argc e conteúdo inicial conferem; pacote tar contendo executável e dependência `data/answer.txt`, com código 44 somente após leitura real da dependência; pacote com `../evil`, symlink e checksum corrompido rejeitados antes da execução;
7. pipeline `runtime_pipeline` com três comandos Node contratados na mesma microVM: `prepare.js` grava estado efêmero, `test.js` o consome, `report.js` produz artefato final e cada comando retorna saída/código/digest/duração separados; a pipeline de falha executa `prepare.js` e `fail.js`, para no código 7 e não executa `never.js`; a pipeline de prazo faz o segundo comando estourar o tempo restante e não executa o terceiro. Na integração operacional, o pacote declara cinco dependências fixadas do runtime, a microVM confere o manifesto efetivo e uma divergência introduzida no sidecar faz o orquestrador falhar antes do efeito, sem microVM/custo;
8. duas execuções sucessivas com microVMs distintas;
9. timeout de parede com destruição;
10. limite de CPU antes do timeout de parede;
11. tentativa de mmap acima do teto, resultando em `memory-blocked`;
12. escrita acima do limite de arquivo, encerrada antes do timeout de parede;
13. tentativa de conexão TCP, resultando em `network-blocked` por ausência de dispositivo de rede;
14. saturação controlada de processos com contenção e destruição;
15. payload cujo digest diverge do contrato, rejeitado antes da criação;
16. órfão deixado sem destruição e reconciliado com validação de ID/cgroup;
17. KVM inválido, rejeitado sem fallback no host.

A evidência sanitizada desta etapa de artefatos fica em `docs/evidence/f24-artifacts/`; a demonstração F55/V29 fica em `docs/evidence/f55-v29/`; a proveniência da rootfs de sistema fica em `docs/evidence/f24-runtime-provenance/`; a reprodutibilidade e a medição de compressão da rootfs ficam em `docs/evidence/f24-reproducible-rootfs/`; evidências anteriores da execução inicial ficam em `docs/evidence/f24/`.

## Benchmark operacional do runtime

`just bench-project-runtime` executa `scripts/bench_project_runtime_fleet.sh` em KVM real, sem fallback no host. O benchmark roda lotes repetidos das sondas Node e browser em concorrência 1 e 2, medindo boot de configuração, tempo total, IDs distintos/destruição, pico de memória amostrado a cada 20 ms no cgroup v2 e `cpu.stat usage_usec` como aproximação de vCPU consumido por execução. A rootfs compartilhada é medida uma vez por digest/tamanho; hard links evitam duplicar seus bytes por execução.

Os resultados não são preço monetário nem prova de capacidade em máquinas de 1/2 GiB: memória é pico amostrado, não contador exato; CPU é consumo do cgroup inteiro; o benchmark roda em um único nó de desenvolvimento. A rodada saneada fica em `docs/evidence/f24-runtime-capacity/`.

## Limites desta fatia

- O pacote `tar_static` e o pacote de script aceitam arquivos fixados pelo digest até 1 MiB. O manifesto de dependências desta fatia cobre somente o runtime pré-instalado e fixado na rootfs por fonte autorizada; ainda não há `package-lock`, gerenciador de dependências do projeto, cache offline, pacotes npm arbitrários ou importação real de repositório.
- A pipeline é sequencial e limitada a quatro comandos por execução, sempre no mesmo `/work` efêmero e com parada na primeira falha/timeout; não há execução paralela, pipelines condicionais nem continuação após falha nesta fatia. Artefatos saem da microVM, têm metadados/digests no resultado operacional e bytes dos formatos cobertos pelo ADR 0042 são persistidos em F26 por fila interna sanitizada; demais formatos/visibilidade seguem limitados.
- `project.test_run` já é uma operação durável: admissão pela política tipada, pacote digestado/imutável sob RLS, fila separada reivindicada pelo `fio-orchestrator`, revalidação de concessão/plano/reserva antes do efeito, medição de microVM na conversão comercial, liquidação única e cancelamento de trabalho pendente ou em execução. A microVM recebe o ID da operação; cancelamento em execução destrói a instância homônima e reconcilia como cancelado antes do efeito ou incerto após possível efeito. Uma execução `running` recuperada após lease vencida vira incerta sem repetição/custo e a instância homônima validada é removida.
- A prova usa binários, aplicativo e servidor sintéticos controlados, não código real de cliente. Ela demonstra isolamento, runtime, navegador, artefatos e o comportamento V29 em simulação explícita, mas não homologa um projeto externo nem um backend offline real. O controle de rede da demonstração usa interceptação de rotas Playwright, não TCP externo.
- O controle e o executor ainda rodam no mesmo nó de desenvolvimento; a separação física continua pendente. A imagem raiz compartilhada reduz cópia/boot; seu digest usa cache por caminho/dispositivo/inode/tamanho/mtime, sem ctime porque criar hard link altera ctime. Boot, memória, CPU e compartilhamento por hard link têm benchmark dedicado inicial, mas densidade em nó executor separado e custo monetário continuam pendentes.
