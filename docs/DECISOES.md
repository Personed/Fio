# Decisões humanas operacionais

A área **Decisões** mostra escolhas operacionais pendentes com alternativas, recomendação, projetos afetados, evidência sanitizada, custo, validade, digest do alvo e efeito da recusa. A primeira implementação cobre decisões de escopo criadas quando um passo de plano fica bloqueado e o plano pausado.

## Invariantes

- Toda resposta exige sessão, CSRF, versão esperada, validade vigente e digest atual do alvo.
- O digest é recalculado imediatamente antes do efeito. Novo HEAD, orçamento reduzido, ferramenta/permissão alterada, concessão F18 compatível revogada/expirada/consumida, plano/objetivo/passo alterado ou validade vencida impedem aplicação.
- Duas abas concorrentes não aplicam duas respostas: a linha é bloqueada na transação e somente uma transição `pending` é aceita.
- Se o alvo mudar, a substituta materializada substitui atomicamente pendências/adiamentos antigos do mesmo passo; nunca há duas decisões ativas para o mesmo passo.
- Aprovação não é texto livre nem comando do modelo. O servidor só aceita uma chave presente nas alternativas persistidas.
- `retry_step` retoma o passo exato com um único job deduplicado; `cancel_plan` cancela trabalhos pendentes; `hold_paused` não cria trabalho.
- Recusa exige motivo. Adiamento é limitado e reabre depois do prazo, com nova versão.
- A trilha `human_decision_events` registra criação, resposta, aplicação, expiração, substituição e reabertura sem segredos.
- Decisão de escopo não é aceite do cliente nem permissão de envio externo.
- Salvar regra é uma ação separada do aceite pontual. A regra exige projeto afetado, trecho aprovado, texto delimitado e validade de até 7 dias; vira `memory_decisions` real, com trilha `rule_saved`, e pode orientar inferências futuras somente nesse escopo.

## Limitação desta fatia

Ainda não existem decisões de envio com destinatário, texto exato, mídia, ambiente e custo externo; nem aplicação a outro tipo de destino. Esses pontos continuam na issue F19.
