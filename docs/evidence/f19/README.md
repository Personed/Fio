# Evidências F19 — decisões humanas com validade, custo e impacto

Escopo desta fatia: decisões operacionais de escopo criadas a partir de passos bloqueados e decisões pontuais de envio em modo teste. Ainda não cobre despacho real por provedor externo.

## Backend PostgreSQL + fila + Firecracker/KVM

`./scripts/test_goal_plan_flow.sh` passou de ponta a ponta em PostgreSQL real e worker Firecracker/KVM. A saída está em `teste-fluxo.txt`.

Cobertura específica F19:

- `decisoes-lista-inicial.json`: 8 decisões materializadas com alternativas, recomendação, projetos afetados, evidência sanitizada, custo explícito, efeito da recusa, validade e digest.
- `decisao-detalhe-criada.json`: decisão e evento inicial `created` na trilha.
- `decisao-concorrencia-status.txt`, `decisao-concorrencia-a.json` e `decisao-concorrencia-b.json`: duas respostas simultâneas na mesma versão; uma retornou 200 e a outra 409.
- `decisao-aplicada.json`: aprovação vinculada a usuário, alvo, versão 1 da resposta, digest e validade; aplicação única `retry_step` na mesma transação.
- `worker-retomada.json`: o job criado pela decisão retomou o passo exato e terminou `succeeded` em microVM real.
- `decisao-reaplicacao.json`: nova tentativa com o mesmo payload retornou 409 `decision_not_pending`.
- `decisao-adiada.json` e `decisoes-reabertas.json`: adiamento persistido e reabertura posterior com nova versão.
- `decisao-recusada.json`: recusa com motivo, sem retomada nem efeito externo.
- `decisao-expirada.json`: validade vencida impede aplicação e marca `expired`.
- `decisao-head-invalidada.json`, `decisao-concessao-invalidada.json`, `decisao-ferramenta-invalidada.json` e `decisao-orcamento-invalidada.json`: novo HEAD, revogação de concessão individual F18, ferramenta desabilitada e orçamento reduzido invalidam a decisão antes do efeito. `concessao-revogada.json` mostra a revogação real pela API.
- `decisoes-reconciliadas.json`: depois da mudança do alvo, substitutas foram criadas e pendências antigas viraram `superseded`; nenhum passo ficou com mais de uma decisão `pending`/`deferred`.
- `decisao-cancelamento.json`: a alternativa `cancel_plan` foi aplicada uma vez e cancelou o plano pausado.
- `decisao-alteracao-plano.json`: cancelamento público do plano antes da resposta invalidou a decisão pendente como `superseded`; a tentativa posterior retornou 409 sem efeito.
- `regra-salva-backend.json`, `regra-repeticao-idempotente.json`, `regra-diferente-conflito.json` e `regra-contexto-memoria.json`: regra delimitada separada foi criada uma vez, repetiu idempotentemente, recusou variação e ficou recuperável pela memória real.
- `envio-*.json`/`envio-*.txt`: decisão de envio criada idempotentemente com destinatário, texto exato, mídia por digest, ambiente `test` e custo; tentativa em outro destino foi recusada; corrida simultânea convergiu para 200/409; uma única outbox pendente foi criada sem declarar despacho; criação simultânea convergiu para um único rascunho; mudança de destinatário invalidou antes do efeito; recusa e expiração preguiçosa liberaram reservas sem outbox.

## Navegador real

O primeiro teste adversarial encontrou duplicidade de decisões ativas quando o digest mudava. A reconciliação foi corrigida e o reteste passou; o vídeo compactado está em `navegador-decisoes.mp4`.

Capturas da validação final:

- `navegador-final-inicial.webp`: fila reconciliada sem duplicidade ativa.
- `navegador-cancelamento-aplicado.webp`: `cancel_plan` aplicado pela UI, com digest e versão respondida após reload.
- `navegador-final-cancelamento.mp4`: vídeo curto da validação final.

Corrida visual exigida pelo critério:

- `decision-two-tabs-before.webp`: a mesma decisão pendente visível nas duas abas reais.
- `decision-two-tabs-winner.webp` e `decision-two-tabs-loser.webp`: as duas abas clicaram na mesma versão antes de qualquer resposta; uma obteve 200 e a outra 409.
- `decision-two-tabs-mobile.webp`: a decisão aplicada permaneceu consistente após reload em 360 px.
- `decision-two-tabs-browser.json`: horário relativo dos cliques, status por aba, ausência de ação obsoleta após o conflito, estado `applied/send_queued/not_dispatched` e console sem erros inesperados. O erro de recurso 409 da aba perdedora é esperado e contado separadamente; nenhum mock substituiu o servidor PostgreSQL/outbox. Nesta revisão antiga do Vite, um proxy local transparente apenas encaminha a porta fixa 4100 ao backend real em 4115; ele não responde nem altera payload.

Capturas do reteste anterior de reconciliação, ainda pertinentes porque o layout estrutural não mudou:

- `navegador-aplicada-adiada.webp`: aprovação e adiamento persistidos após reload.
- `navegador-recusada-substituidas.webp`: recusa, expirada e substituídas sem ações ativas.
- `navegador-mobile-360.webp` e `navegador-mobile-foco.webp`: viewport de 360 px sem overflow horizontal e foco visível por teclado.

Dados estruturados:

- `navegador-final-evidence.json`: resumo da validação final e contadores.
- `navegador-final-dom-inicial.json` e `navegador-final-dom-final.json`: estados renderizados antes/depois do cancelamento.
- `navegador-cancelamento.txt` e `navegador-plano-cancelado.txt`: decisão e plano após `cancel_plan`.
- `navegador-evidence.json`: resumo do reteste de reconciliação.
- `navegador-mobile-teclado.json`: medidas de overflow e foco.

Na validação final, aprovar `cancel_plan` pela UI persistiu `applied`, versão respondida 1, digest e plano `cancelled`; reload preservou a resposta e estados terminais não tinham botões ativos. Na corrida em duas abas, a aba cuja resposta perdeu a disputa sincronizou imediatamente após o 409 e removeu a ação obsoleta sem depender de reload manual. Em navegador real, uma decisão recusada gerou regra delimitada separada com validade de 12 horas; a regra persistiu após reload, apareceu na memória e o formulário ficou sem overflow em 360 px. No reteste anterior, `hold_for_scope_change`, recusa com motivo e adiamento também persistiram. O console não teve erros.

## Limitações explícitas

- A decisão de escopo é distinta do aceite do cliente e da futura permissão de envio externo.
- Despacho real por provedor, liquidação do envio, transporte binário de mídia, janela/consentimento/preferências do canal e concessões externas específicas são integrações posteriores; nesta prova de modo teste a autorização aprovada vira somente intenção pendente, sem declarar envio. O botão `Salvar regra delimitada` permanece em decisões `send` terminais por ser ação separada que não reaplica a autorização.

Na validação de envio em navegador real, a criação partiu do formulário da área Decisões; o cartão mostrou destinatário/email/canal, ambiente, finalidade, mídia com digest, texto exato, custo 1 USD e validade. Aprovar `authorize_send` persistiu `applied` e gerou exatamente uma outbox pendente, sem afirmar despacho externo. Capturas em `envio-cartao-pendente.webp`, `envio-aplicado-reload.webp`, `envio-mobile-360.webp` e vídeo `envio-navegador.mp4`.
