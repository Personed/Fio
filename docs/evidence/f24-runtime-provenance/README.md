# Evidência sanitizada F24 · proveniência da rootfs de sistema

Data UTC da coleta: 2026-12-19. Dados exclusivamente sintéticos. Comandos executados em Linux com `/dev/kvm`, Firecracker/Jailer locais, PostgreSQL real e snapshot Ubuntu assinado.

## Resultados principais

- `scripts/project-runtime-system-packages.tsv` fixa 53 pacotes `.deb` do snapshot Ubuntu `20261218T000000Z` por nome, versão, arquivo, SHA-256 e tamanho. A closure completa de `Depends`/`Pre-Depends` foi validada nos metadados dos próprios pacotes; o teste negativo sem `xkb-data` foi rejeitado e uma versão incorreta de `gcc-12-base` também foi rejeitada por não satisfazer a restrição exata de `libgcc-s1`/`libstdc++6`.
- Um pacote removido do cache (`libxau6`) foi baixado novamente do snapshot assinado e só então aceito pelo SHA-256/tamanho fixados. Além disso, os 53 pacotes foram baixados novamente em diretório independente usando o snapshot assinado e todos os SHA-256/tamanhos conferiram. O build não copiou bibliotecas do sistema operacional do builder.
- A rootfs final contém `/opt/fio/runtime-manifest.json`, `/opt/fio/system-packages.tsv` e 53 copyrights em `/opt/fio/licenses/system/`. Também contém módulos carregados dinamicamente de NSS/GIO/GCONV e dados runtime X11/ALSA/GLib/DRM, com propriedade root. O manifesto dentro da microVM foi lido pela execução real e conferiu snapshot `20261218T000000Z`, 53 pacotes, SHA-256 `fc4cba9d6b4798025d485f3289ebfd9b5a7d8b623b0fa7d205cf067923b55924` e Node `22.12.0`.
- A imagem validada teve digest SHA-256 `f92ff8e5082c2fbe5551c65a92dfc4cb76aca8c48f19c71bcc18e3c1e90b055f`, teto virtual de 768 MiB e 478 MiB usados no filesystem. Antes eram 512 MiB virtuais, 457 MiB usados e 474 MiB alocados; depois ficaram 768/478/499 MiB, ou +21 MiB usados para a closure completa. Ela continua compartilhada somente leitura por hard link entre microVMs.
- `just test-kvm` passou completo: boot do agente em 63 ms, Node e Chromium/Playwright executaram na rootfs nova, vídeo WebM foi produzido offline, a matriz de isolamento/cancelamento/descarte passou, a importação F26 de artefatos passou e o fluxo F17/KVM passou.

## Arquivos

- `build-rootfs.txt`: saída final do build, com closure validada, digest e versões.
- `teste-kvm.txt`: saída sanitizada da matriz KVM completa.
- `resumo.json`: fatos estruturados da validação.

## Limites

A imagem ext4 não é bit a bit reproduzível entre builds por metadados do filesystem; a reprodutibilidade comprovada nesta fatia é de versões, bytes de entrada e procedência. Dependências do projeto do cliente, importação real de repositório, pipelines com vários comandos e separação física/capacidade do executor continuam pendentes.
