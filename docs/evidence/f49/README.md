# Evidência sanitizada F49 · projeção da entrega

Data UTC da coleta: 2026-12-17. Dados exclusivamente sintéticos. Comandos executados: `just test-delivery-projection`, `just check`, `just test`, `just e2e` e validação adversarial em navegador real pelo agente de testes.

## Resultados

- PostgreSQL real: falha de check, CI aprovado com provas ausentes, novo commit tornando prova `outdated`, cursor repetido `changed=false`, cursor alterado após evento, custo `100/300`, fonte versionada, comandos somente de transição, prévia sem envio e outro espaço sem acesso.
- Navegador real: bloco único por objetivo após reconciliações, atualização sem reload após novo sinal, composer/foco preservados, injeção exibida como texto sem script/botão arbitrário, comandos conforme estado, fontes/details por teclado, zoom 200%, viewport 360 px, reduced motion, tema escuro e tema claro.
- Contraste do modo claro medido após correção: 6.70:1 no título da prévia, 7.09:1 no estado desatualizado e 8.31:1 no botão de cancelamento.
- Cliente desatualizado/schema maior: fallback textual seguro sem visão rica nem botões, validado por interceptação no navegador.

## Arquivos

- `projecao-e-fallback.png`: visão técnica, prévia privada final e fallback seguro.
- `mobile-claro-escuro.png`: viewport 360 px nos modos claro e escuro.
- `fluxo-e-zoom.png`: fluxo e zoom 200%.
- `navegador-fluxo.json`: contagem de blocos, foco, injeção, comandos, atualização sem reload, zoom, viewport e movimento.
- `contraste-claro.json`: medições objetivas após a correção de contraste.
- `navegador-final.json`: medições estruturadas sanitizadas do reteste final.
- `orca-fala-sanitizada.txt`, `orca-final.json` e `orca-resposta-privada.png`: reteste com Orca/speech-dispatcher reais; critério e prévia lidos com separação, troca de aba enxuta e sem `container-live` herdado.
- `teste-backend.txt`: saída final do teste dedicado.

Limitações registradas em `docs/PROJECAO_ENTREGA.md`: sem voz pt-BR instalada no speech-dispatcher da VM (a semântica foi validada pelo texto enviado à síntese), sem projeção pública externa, sem envio e sem transação única da projeção.
