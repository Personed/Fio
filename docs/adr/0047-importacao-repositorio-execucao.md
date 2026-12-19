# ADR 0047: importação autorizada de repositório para execução de projeto

## Estado

Aceito em modo teste na fatia F24/R16 de importação real de repositório autorizado.

## Contexto

A execução operacional de projeto já usava microVM Firecracker/KVM exclusiva, mas o pacote precisava ser enviado embutido em base64 pela API. Isso não representa o fluxo de um projeto GitHub autorizado: a revisão exata do repositório deve ser obtida pelo plano de controle, sem colocar credencial de instalação na microVM e sem permitir que um payload do cliente declare ter vindo de um repositório que não veio.

Ao mesmo tempo, a importação não pode executar código no host nem abrir uma exceção de rede para o convidado. O token de instalação, o acesso ao banco e a política de autorização permanecem fora das microVMs por decisão anterior.

## Decisão

1. `project.test_run` aceita exatamente uma fonte de pacote: conteúdo embutido já existente ou `source.kind = github_repository_archive` com SHA-1 completo de 40 caracteres hexadecimais minúsculos. A fonte de repositório exige projeto explícito vinculado a uma instalação GitHub do espaço e formato `tar_static` ou `node22_script`; o formato de executável único é rejeitado porque um tarball não representa o binário bruto esperado por esse contrato.
2. A admissão grava, na mesma transação da intenção, uma linha imutável em `project_execution_package_sources` com formato, entrada, argumentos, pipeline, dependências, instalação, `owner/repository` e revisão. A execução fica em `admitting`; não há microVM nem liquidação de custo nesse estado.
3. Um trabalho durável separado, `project_package_prepare`, baixa o tarball no servidor. O token de instalação é criado sob demanda com escopo reduzido `contents: read`, usado apenas em memória e nunca persistido ou enviado ao convidado. Em produção, a autenticação do aplicativo usa JWT RS256 de curta duração como no fluxo de concessão; no modo teste, o endpoint configurado recebe a credencial sintética explícita.
4. O endpoint de tarball é chamado sem seguir redirecionamento automaticamente. Quando o GitHub responde 302, o servidor valida o destino antes da segunda transferência: produção aceita somente HTTPS em `codeload.github.com`; o modo teste aceita somente HTTPS ou loopback local usado pelo mock. A segunda transferência não leva `Authorization`, porque a URL assinada é a credencial transitória do próprio provedor; redirecionamento relativo, com credencial de usuário ou para outro host falha fechado. O tarball é limitado a 1 MiB comprimido/transportado nesta fatia. O servidor normaliza o conteúdo antes de qualquer execução: remove somente o prefixo raiz único do tarball do GitHub, ordena os caminhos, zera metadados, aceita somente arquivo regular e diretório, preserva apenas executabilidade como modo `0555` e leitura como `0444`, limita a 64 entradas, 128 bytes por caminho e 1 MiB no tar final, rejeita links, tipos especiais, traversal, nomes fora do alfabeto confinado, duplicidade/conflito de caminho e `node_modules`. O resultado é um tar USTAR digestado, não execução nem montagem de código no host.
5. A finalização revalida em uma transação única: execução ainda `admitting`, projeto/instalação ainda apontando para o mesmo repositório externo, política, concessão, projeto, objetivo, reserva e revisões da admissão. Somente então grava o pacote imutável, marca `queued` e cria `project.test_run`. Não há transação aberta durante a chamada HTTP ao provedor.
6. Falha terminal de download/normalização, revogação, mudança de alvo ou mudança de política encerra a execução como `failed` antes do efeito, libera a reserva e grava auditoria na nova fase `preparation`. Erros transitórios usam no máximo três tentativas; ao esgotar, seguem o mesmo caminho sem custo.
7. O cancelamento em `admitting` cancela a intenção mesmo que o download esteja em curso ou o trabalho já esteja morto. Se a resposta HTTP chegar depois, a finalização encontra a execução cancelada e não grava pacote, fila de microVM ou custo. O cancelamento de uma execução já `queued` continua no fluxo pendente/em execução existente. Se o trabalho durável esgotar tentativas sem resposta, um reconciliador do servidor encerra a intenção como `repository_prepare_worker_exhausted` antes do efeito e libera a reserva.
8. A repetição idempotente da admissão continua reconciliando pela mesma execução. A preparação é idempotente porque pacote, transição para `queued`, auditoria e criação da fila de execução ocorrem em um único commit; se o efeito já aconteceu ou a intenção foi cancelada, a tentativa tardia é descartada sem duplicar trabalho ou custo.

## Alternativas consideradas

- **Enviar token ou URL autenticada para a microVM baixar o repositório.** Rejeitado porque colocaria credencial e rede no convidado, violando a fronteira de credenciais e a regra de rede bloqueada por padrão.
- **Clonar no host e montar diretório do host no convidado.** Rejeitado porque montagem de diretório do host continua proibida e o clone criaria estado compartilhado/residual.
- **Baixar e repassar o tarball sem normalização.** Rejeitado porque tarballs podem variar em ordem/metadados e conter links/tipos especiais; o digest da execução não seria uma representação confinada e estável do conteúdo autorizado.
- **Executar normalização em uma microVM.** Desejável em fatia futura, mas exige dividir download autenticado, transporte e normalização sem colocar token no convidado. Nesta fatia a normalização é parsing limitado em Rust/memory-safe, sem executar ou montar o conteúdo, com tetos antes da decodificação de arquivos.
- **Permitir repositório genérico por URL.** Rejeitado porque a autoridade nesta fatia é a instalação GitHub vinculada e verificada do espaço, não uma URL arbitrária.

## Origem e licença das dependências novas

As bibliotecas foram incorporadas pelo crates.io e são compatíveis com o projeto por licenças permissivas: `flate2` 1.1.11 (MIT ou Apache-2.0), `tar` 0.4.47 (MIT ou Apache-2.0), `adler2` 2.0.1 (0BSD, MIT ou Apache-2.0), `crc32fast` 1.5.6 (MIT ou Apache-2.0), `miniz_oxide` 0.9.1 (MIT, Zlib ou Apache-2.0), `simd-adler32` 0.3.10 (MIT), `filetime` 0.2.30 (MIT/Apache-2.0), `xattr` 1.7.0 (MIT/Apache-2.0), `rustix` 1.1.6 e `linux-raw-sys` 0.12.1 (Apache-2.0 com LLVM-exception, Apache-2.0 ou MIT). O lockfile também fixa o backend opcional `zlib-rs` 0.6.10 (Zlib), não selecionado pela configuração atual. Nenhum código de terceiro foi copiado para o repositório; o lockfile fixa versões e checksums.

## Medições e verificação esperada

`./scripts/test_project_repository_import.sh` usa PostgreSQL real, mock HTTP local do GitHub, credencial sintética e KVM real. A prova deve demonstrar execução `passed` na microVM com código 0 e destruição, digest estável entre dois tarballs com ordem/metadados diferentes, redirecionamento de download sem `Authorization` no segundo host e recusa de destino fora do host autorizado, repetição idempotente sem duplicar execução, nenhum custo durante preparação, cancelamento em download em curso sem pacote/microVM/custo, revogação da instalação e mudança do repositório alvo antes da finalização sem efeito, symlink/revisão ausente sem custo, e uma única unidade liquidada somente na execução concluída. O resultado operacional fica em `docs/evidence/f24-repository-import/`.

## Limite desta fatia

Esta fatia cobre tarball GitHub de repositório autorizado nos formatos `tar_static`/`node22_script`, revisão SHA-1 completa e pacotes pequenos compatíveis com os limites já existentes do executor. Não há clone recursivo, submódulos, LFS, repositórios grandes, histórico Git, credenciais de outros provedores, `package-lock` ou dependências npm arbitrárias. O limite de 64 entradas, caminhos ASCII confinados e 1 MiB é explícito e fail-closed. A separação física do executor continua pendente.

## Reversão

A migração adiciona uma tabela imutável e amplia a fase de auditoria; não reescreve execuções antigas. Para reverter a admissão da fonte em nova versão, bloquear novas fontes `github_repository_archive` na validação e drenar/cancelar execuções `admitting` com reconciliação. Linhas já gravadas permanecem como trilha histórica sob RLS.
