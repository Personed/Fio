# Evidências F19 — decisões humanas com validade, custo e impacto

Escopo desta fatia: decisões operacionais de escopo criadas a partir de passos bloqueados de planos pausados. Ainda não cobre autorização de envio externo.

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
- `regra-salva-backend.json`, `regra-repeticao-idempotente.json`, `regra-diferente-conflito.json` e `regra-contexto-memoria.json`: regra delimitada separada foi criada uma vez, repetiu idempotentemente, recusou variação e ficou recuperável pela memória real.

## Navegador real

O primeiro teste adversarial encontrou duplicidade de decisões ativas quando o digest mudava. A reconciliação foi corrigida e o reteste passou; o vídeo compactado está em `navegador-decisoes.mp4`.

Capturas da validação final:

- `navegador-final-inicial.webp`: fila reconciliada sem duplicidade ativa.
- `navegador-cancelamento-aplicado.webp`: `cancel_plan` aplicado pela UI, com digest e versão respondida após reload.
- `navegador-final-cancelamento.mp4`: vídeo curto da validação final.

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

Na validação final, aprovar `cancel_plan` pela UI persistiu `applied`, versão respondida 1, digest e plano `cancelled`; reload preservou a resposta e estados terminais não tinham botões ativos. Em navegador real, uma decisão recusada gerou regra delimitada separada com validade de 12 horas; a regra persistiu após reload, apareceu na memória e o formulário ficou sem overflow em 360 px. No reteste anterior, `hold_for_scope_change`, recusa com motivo e adiamento também persistiram. O console não teve erros.

## Limitações explícitas

- A corrida visual exata em duas abas não foi comprovada porque a atualização incremental sincronizou a interface; a concorrência real foi comprovada no backend pelas duas chamadas simultâneas com resultado 200/409.
- A decisão de escopo é distinta do aceite do cliente e da futura permissão de envio externo.
- Envio com destinatário/texto/mídia/ambiente e invalidação de concessões fora do escopo interno do passo continuam pendentes em F19.
