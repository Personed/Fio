# Evidência de artefatos de projeto F24

Dados sintéticos gerados por sondas assembly x86-64 executadas apenas dentro da microVM.

- `artifact.json`: arquivo de 122.880 bytes retornado por vsock em múltiplos chunks, com digest, quantidade e descarte.
- `artifact-link.json`: symlink em `/work/out` rejeitado; nenhum artefato é disponibilizado e a microVM é destruída.
- `artifact-denied.json`: política sem `file` permitido descarta artefato produzido sem falhar o comando e sem devolver bytes.
- `resumo.json`: resumo higienizado e limitações.

Não contém credenciais, dados pessoais nem código de cliente real.
