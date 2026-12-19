# Evidência sanitizada F55/V29 — edição offline e concorrente

Execução real em microVM Firecracker/KVM de projeto, sem dispositivo de rede e sem execução no host. A sonda `v29_offline` executou Node v22.12.0, `playwright-core` 1.66.1 e Chrome headless shell 161.0.8219.4 na rootfs fixada.

## Resultado

- classificação: `functional_pass`;
- C1 persistência offline: candidata observou R$ 920 após fechar/reabrir; base negativa observou R$ 850;
- C2 reconexão: candidata teve 1 mutação efetiva em duas reconexões; base negativa teve 2;
- C3 campos distintos: candidata convergiu para valor 920 e prazo 2026-03-15; base perdeu o prazo editado;
- C4 mesmo campo: escolha explícita local aplicada uma vez, convergindo as duas sessões para R$ 975; base não exibiu conflito;
- microVM `3ac3969c-356d-480a-85fa-1eead5c39c0d`, saída contratada `v29-ok`, código 51, boot/configuração 54 ms, total 9012 ms e recibo de destruição em `destroyed_at_epoch_seconds = 1797583000`;
- pacote de artefatos com 12 arquivos, digest `1e181d723390abb84a032f0749f1c8e1658ca4f346d49ec50e78f210f3366e12` e HMAC do resultado validado pelo host;
- vídeos validados dentro da microVM por decodificação ffmpeg antes do retorno; tentativas extras de gravação: 0.

## Arquivos

- `assertions.json`: manifesto único de base/candidata, digest dos manifestos, quatro critérios, resultado positivo, teste negativo e classificação de prova por critério;
- `descricao.txt`: descrição textual sanitizada da demonstração;
- dois vídeos WebM curtos (`candidate-conflict-a.webm` e `candidate-distinct-a.webm`), um por cenário concorrente; screenshots cobrem as duas sessões porque gravações simultâneas de dois contextos no mesmo navegador produziram arquivo inválido intermitente;
- oito screenshots PNG, incluindo reabertura offline, conflito e convergência final;
- `v29-run.json`: resultado autenticado, metadados/sha256 dos artefatos e recibo de destruição;
- `resumo-kvm.json`: resumo da matriz KVM completa.

## Comandos e ambiente

Na revisão desta branch, em máquina Linux com `/dev/kvm`:

```sh
just check
just test
just e2e
./scripts/test_kvm_project.sh
```

A matriz KVM completa passou com boot real, artefatos confinados, reset de disco efêmero, limites, órfão reconciliado, adulteração rejeitada e recusa sem fallback quando KVM é inválido.

## Limitações

A aplicação e o servidor são sintéticos, como exigido para dados de demonstração sem TALOS. O controle de rede usa rotas Playwright `fulfill/abort`, não TCP externo nem um backend real de cliente. A prova demonstra o comportamento offline/concorrente em microVM isolada. Os artefatos são importados e verificados no armazenamento F26 por `./scripts/test_evidence_v29_import.sh`; essa importação ainda não é automática a partir de toda execução Firecracker, o que pertence à integração operacional posterior. Não há dados privados ou reais de TALOS nos artefatos; os vídeos contêm apenas a interface sintética gerada para o teste.

## Auditoria de escopo F55

O critério próprio de F55 pede uma demonstração funcional curta com Playwright em microVM de projeto, dados sintéticos, versões fixadas, duas sessões independentes, relógio/rede controlados, restauração entre base/candidata, os quatro comportamentos C1–C4, artefatos por critério, classificação de prova, manifesto base/candidata, teste negativo, vídeo e recibo de destruição. Esses pontos estão cobertos pelos artefatos acima e pela importação F26. Executar um repositório real de cliente ou automatizar a ingestão contínua não é critério oculto desta issue.
