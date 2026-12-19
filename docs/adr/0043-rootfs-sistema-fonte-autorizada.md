# ADR 0043: fixar bibliotecas de sistema da rootfs por snapshot autorizado

## Estado

Aceito em modo teste na fatia operacional de F24.

## Contexto

A rootfs de projeto já fixava Node, Playwright, Chrome Headless Shell, FFmpeg e fontes por versão e digest. As bibliotecas de sistema exigidas pelo Node e pelo navegador, porém, eram copiadas do sistema operacional do builder com `ldd`. Isso tornava a imagem sensível ao estado de atualização da máquina que a construía, sem versão independente, fonte autorizada explícita ou falha fechada quando o builder divergisse.

## Decisão

1. O build usa o snapshot assinado do Ubuntu `20261218T000000Z` para `jammy`, `jammy-updates` e `jammy-security`, validado pelo keyring oficial do Ubuntu.
2. `scripts/project-runtime-system-packages.tsv` fixa os 53 pacotes `.deb` necessários por nome, versão, nome de arquivo, SHA-256 e tamanho. Cache divergente é descartado e baixado novamente; se o resultado final divergir, o build falha antes de montar a rootfs. `scripts/check_project_runtime_dependency_closure.py` valida nos próprios metadados dos pacotes que `Depends` e `Pre-Depends` estão fechados dentro do manifesto e que as versões fixadas satisfazem as restrições.
3. Os pacotes são extraídos em um sysroot temporário. O resolvedor de `ldd` valida que toda biblioteca exigida pelos binários existe nesse sysroot, sem seguir symlink para o host. O build copia as bibliotecas compartilhadas e módulos de suporte da closure de pacotes — inclusive NSS, GIO e GCONV carregados dinamicamente — e somente os dados de runtime necessários (`X11`, ALSA, GLib e DRM), sem copiar o restante do sistema operacional.
4. A rootfs inclui `/opt/fio/system-packages.tsv` e `/opt/fio/runtime-manifest.json` com snapshot, versões e digest do manifesto. Isso permite que a própria execução na microVM comprove a procedência esperada. Os arquivos `copyright` de todos os pacotes são copiados para `/opt/fio/licenses/system/`, inclusive dependências base sem biblioteca própria exigidas por esses pacotes.
5. Atualizações de segurança das bibliotecas exigem mudança deliberada do snapshot/manifesto, novo digest e nova validação KVM. Não há atualização silenciosa por estado do builder. A closure completa elevou o teto virtual da rootfs de 512 para 768 MiB; na medição local o uso interno passou de 457 para 478 MiB (+21 MiB) e a imagem continua compartilhada somente leitura por hard link entre execuções, sem duplicar esses bytes por microVM.

## Alternativas consideradas

- **Continuar copiando do host.** Rejeitado porque a imagem mudava conforme o builder e não havia fonte autorizada independente.
- **Usar uma rootfs Ubuntu completa.** Rejeitado porque aumenta superfície e ainda não cobriria todos os pacotes gráficos/NSS exigidos sem seleção adicional.
- **Baixar sempre o canal `latest` do Ubuntu.** Rejeitado porque não é reproduzível e mudaria a imagem sem revisão.
- **Staticamente ligar Node e navegador.** Rejeitado nesta fatia porque os artefatos oficiais usados não são distribuídos nessa forma; recompilar esses projetos ampliaria demais a cadeia de build.

## Medições e verificação esperada

`./scripts/prepare_project_runtime_rootfs.sh` deve falhar se algum pacote ausente/divergente não puder ser substituído pelo pacote exato do snapshot, se alguma biblioteca exigida não existir no sysroot ou se a keyring oficial estiver ausente. `just test-kvm` deve comprovar que Node e o navegador continuam executando na microVM e `./scripts/test_project_execution_integration.sh` deve ler o manifesto dentro do convidado, conferindo snapshot `20261218T000000Z`, 53 pacotes de sistema e Node `22.12.0`.

## Limite desta fatia

A imagem ext4 ainda não precisa ser bit a bit reproduzível entre builds porque metadados do filesystem podem variar; a reprodutibilidade exigida aqui é de versões, bytes de entrada e procedência. Dependências arbitrárias declaradas pelo projeto do cliente continuam pendentes; pipelines, dependências fixadas do runtime e importação autorizada inicial de repositório foram complementados pelos ADRs 0044, 0045 e 0047. O snapshot fixo precisa de revisão operacional para receber correções de segurança. O builder precisa de `apt`/`dpkg-deb` e do keyring oficial do Ubuntu; sem esse keyring a construção falha fechada em vez de usar uma fonte não autenticada.

## Reversão

A mudança é aditiva no build e não altera dados persistidos. Para reverter, restaurar a versão anterior do script/manifesto e reconstruir a rootfs em nova revisão operacional. Imagens já utilizadas em execuções históricas não são reescritas; seus digests e recibos permanecem preservados.
