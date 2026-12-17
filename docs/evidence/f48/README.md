# Evidência sanitizada F48 · vínculos da entrega

Data UTC da coleta: 2026-12-17. Dados exclusivamente sintéticos. Comandos executados na revisão local: `just test-delivery-links`, `just check`, `just test`, `just e2e` e verificação manual adversarial em navegador real pelo agente de testes.

## Resultados

- Backend PostgreSQL real: clientes idempotentes, contato opcional, entrega interna sem contato, dois clientes com título idêntico, mesmo título em outro espaço, contato de cliente errado rejeitado, referência cruzada rejeitada, dois PRs ligados ao mesmo critério, edição de critério com remoção de vínculo, prova afetada marcada `outdated` e revisão anterior preservada.
- API: entrega manual sem pedido/resultado retorna 400; objetivo interno sem vínculos permanece compatível.
- Navegador real: login sintético, campos obrigatórios, criação de cliente com contato, vínculo a PRs 11/12, reaparecimento após reload, três áreas, teclado, viewport de 360 px e ausência de botões decorativos novos.
- Correções de UX verificadas: causa exata do contato incompleto visível, seletor legível, cliente recém-criado selecionado e banner de erro sem sobrepor o botão.

## Arquivos

- `fluxo-principal.png`: composite do primeiro fluxo em navegador real.
- `reteste-correcoes.png`: composite das correções de contrato, contraste e seleção de cliente.
- `erro-sem-sobreposicao.png`: erro em fluxo normal sem cobrir “Ativar objetivo”.
- `teste-backend.log`: saída final sanitizada do teste dedicado.

Vídeos curtos foram usados na revisão local, mas não são versionados para evitar binários grandes; as capturas mostram os estados assertivos. F48 ainda não está totalmente encerrada: falta integrar a correção visual completa de vínculos, a projeção privada de F49 e o fluxo de prova de F13.
