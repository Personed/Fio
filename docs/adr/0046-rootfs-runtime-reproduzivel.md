# ADR 0046: rootfs de runtime de projeto reproduzível em SquashFS

## Estado

Aceito em modo teste na fatia F24/R16 de reprodutibilidade da rootfs de projeto.

## Contexto

A rootfs ext4 do runtime continha os mesmos pacotes fixados, mas dois builds do mesmo conteúdo produziam digests diferentes porque o formato ext4 e a montagem usada na construção da imagem preservam metadados variáveis. O digest, portanto, provava a integridade da imagem local, mas não permitia verificar reprodução bit a bit nem comparar builds independentes. A imagem também ocupava 768 MiB virtuais e cerca de 499 MiB alocados, embora grande parte fosse metadados/espaço do ext4.

## Decisão

1. A rootfs grande de runtime de projeto passa a ser `project-runtime.squashfs`, uma imagem SquashFS comprimida com zstd. O ext4 continua apenas como área temporária de montagem para reunir os arquivos com dono/permissões corretos e é descartado antes da publicação da imagem.
2. O builder fixa `LC_ALL=C` e `umask 022`, remove `lost+found`, gera a imagem com `mksquashfs -comp zstd -all-time 0 -mkfs-time 0 -no-xattrs -noappend` e valida o magic `hsqs` antes de substituir a imagem anterior. Datas e xattrs não entram no digest; conteúdo, caminhos, donos, grupos, permissões e links continuam materialmente representados.
3. O dispositivo virtio permanece somente leitura e compartilhado por hard link entre execuções. O disco ext4 efêmero exclusivo de `/work` não muda; código de projeto continua gravando somente nele. A sonda de runtime passa a exigir `/` em `squashfs` somente leitura e `/tmp` gravável no disco efêmero.
4. O sidecar de runtime mantém o nome derivado da imagem (`project-runtime.squashfs.runtime-manifest.json`) e o digest cacheado passa a cobrir a imagem SquashFS. O contrato do executor não muda: ele continua recebendo o digest da rootfs efetiva.
5. `scripts/test_kvm_project.sh` constrói a mesma rootfs duas vezes a partir dos artefatos fixados e exige igualdade de SHA-256 e comparação byte a byte antes de iniciar a matriz KVM. Também recompila o `fio-guest-project` em um caminho fonte/target independente e exige binário byte-idêntico, porque ele é incorporado à imagem. A evidência registra formato, versão de `mksquashfs`, digest e tamanho.

## Alternativas consideradas

- **Tentar ext4 reproduzível.** Rejeitado nesta fatia porque superbloco, journal, inode/mount timestamps e metadados de alocação exigiriam controles frágeis de `mkfs`/`debugfs`, sem benefício funcional para uma rootfs somente leitura.
- **SquashFS sem compressão.** Rejeitado porque aumentaria custo de armazenamento/transferência; zstd mostrou saída byte-idêntica nas duas montagens de teste e boot funcional em KVM.
- **Trocar o kernel ou exigir kernel customizado.** Rejeitado porque o kernel já usado contém suporte a SquashFS e a prova real inicializou a microVM sem alteração de kernel.
- **Montar diretório do host.** Rejeitado; continua proibido compartilhar filesystem do host com o convidado.

## Medições e verificação esperada

A prova deve comparar os dois builds independentes byte a byte, executar a sonda Node/Playwright/pipeline e a matriz KVM completa. Na rodada medida, a imagem passou de 805.306.368 bytes virtuais/522.334.208 bytes alocados em ext4 para 181.690.368 bytes/181.694.464 bytes alocados em SquashFS zstd, redução de 65,22% nos bytes alocados. Em três execuções `runtime-browser` alternadas por formato, as medianas totais foram 3222 ms em ext4, 3669 ms em SquashFS sem compressão, 3725 ms em lz4 e 3868 ms em zstd. lz4 economizou só 143 ms de mediana frente ao zstd, mas ocupou 93.990.912 bytes a mais; por isso zstd foi mantido. Os dados completos ficam em `docs/evidence/f24-reproducible-rootfs/compression-benchmark.json`.

## Limite desta fatia

A reprodutibilidade é bit a bit para o mesmo conjunto fixado de entradas e a mesma versão operacional das ferramentas de build registradas na evidência; uma mudança de `mksquashfs`, zstd, kernel ou conteúdo pode produzir digest diferente legítimo. A rootfs mínima das sondas e a rootfs do agente continuam ext4 e fora desta fatia. Dependências arbitrárias do projeto e separação física do executor continuam pendentes; a importação autorizada inicial de repositório foi complementada pelo ADR 0047.

## Reversão

Não há migração de banco. Para reverter, voltar o builder e os caminhos operacionais para a imagem ext4 em nova revisão. Execuções, evidências e custos históricos não são reescritos; o sidecar/digest anterior permanece somente como trilha operacional.
