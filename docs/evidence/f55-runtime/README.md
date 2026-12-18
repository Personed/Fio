# Evidência do runtime Node/Playwright em microVM

Dados sintéticos gerados dentro de microVM Firecracker/KVM, sem rede na microVM e sem executar a sonda no host.

- `runtime.json`: Node 22.12.0, `/` ext4 somente leitura, `/tmp` gravável no disco efêmero e artefato textual.
- `runtime-sequence.json`: duas microVMs distintas, ambas sem resíduo `/work/residue.txt` da execução anterior.
- `runtime-browser.json`: Playwright 1.66.1 + Chrome headless shell 161.0.8219.4, interação offline e artefatos.
- `assertions.json`: asserções produzidas dentro da microVM.
- `tela.png`: screenshot sintético após clicar em Incrementar.
- `video.webm`: vídeo curto da sessão sintética.

Os arquivos não contêm credenciais, dados pessoais nem código de cliente real. Esta evidência não fecha F55: ainda falta o aplicativo offline/concorrente completo, restauração entre base/candidata, duas sessões independentes do cenário V29, manifesto F26 integrado e recibos destruição ligados ao objetivo. Fontes DejaVu 2.37 são fixadas; bibliotecas dinâmicas ainda vêm do host de build.
