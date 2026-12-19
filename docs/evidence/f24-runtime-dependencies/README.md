# F24 — manifesto de dependências do runtime de projeto

Escopo: fatia operacional de F24/R16 que torna explícitas, imutáveis e validadas as dependências pré-instaladas do runtime Node/Playwright usado por `project.test_run`.

Ambiente da prova: PostgreSQL real local, `/dev/kvm` real, jailer Firecracker, rede `default_deny`, sem fallback no host. A rootfs da rodada tem SHA-256 `f883bf6a34e068d6983ac37cae8ff20dd473a4de45c7e3c6401a4bd75aabcf2c`; como nas fatias anteriores, o digest do ext4 é evidência operacional e não promessa de reprodução bit a bit.

## Arquivos

- `operational-dependencies-response.json`: resposta real da execução persistida. A API aceitou cinco dependências fixadas (`node`, `playwright-core`, `chrome-headless-shell`, `ffmpeg` e `dejavu-fonts`) com origem/SHA-256; a pipeline executou três comandos em microVM exclusiva, observou `network_error`, cobrou 1 crédito e importou artefatos em F26.
- `runtime-mismatch-worker.json`: divergência introduzida no sidecar da rootfs. O orquestrador recusou a execução antes do efeito com `invalid_execution_contract`, informando Node esperado `22.12.0` versus `0.0.0-divergente`; a reserva foi liberada e nenhum custo/microVM foi criado.
- `resumo.json`: consolidação sanitizada dos números e asserções.

## Resultado final da rodada

- Execução operacional `passed`, boot de configuração em 52 ms, total de 2920 ms e microVM descartada.
- Dependências persistidas no pacote e no manifesto da fonte: 5/5.
- Versão fora do catálogo rejeitada com HTTP 400 `invalid_execution_dependencies` e zero execuções persistidas.
- Divergência da rootfs terminou `failed_before_effect`/`invalid_execution_contract`, com reserva liberada e total de custo inalterado.
- `test.js` validou dentro da microVM Node `22.12.0`, Playwright `1.66.1`, Chromium `161.0.8219.4`, ffmpeg `1013` e DejaVu `2.37`; o artefato `result.json` sanitizado preserva esses valores.

## Limitações explícitas

O manifesto cobre somente dependências já pré-instaladas na rootfs. Não há `package-lock`, pacotes npm arbitrários, dependências transitivas, cache offline, gerenciador de dependências do projeto, links de binários, scripts de ciclo de vida nem importação real de repositório nesta fatia. Dois builds locais consecutivos do mesmo conteúdo de runtime produziram digests ext4 diferentes (`38f85a7fa30f79ee79451eb513e5ce7d196de8ec1546d7ea622e02afc1e9378e` e `f883bf6a34e068d6983ac37cae8ff20dd473a4de45c7e3c6401a4bd75aabcf2c`); reprodutibilidade bit a bit continua pendente.
