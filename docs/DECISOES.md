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
- Decisão de envio é uma permissão pontual separada da decisão de escopo e do aceite do cliente. Ela mostra destinatário, texto exato, referências de mídia com digest, ambiente `test`, custo e validade. A aprovação `authorize_send` consome a decisão uma vez e grava intenção pendente na outbox; não afirma despacho, entrega, leitura ou aceite. Tentativa de aplicar a outro destinatário/destino é recusada antes do efeito. Recusa, expiração ou invalidação libera a reserva e não cria outbox.
- Salvar regra é uma ação separada do aceite pontual. A regra exige projeto afetado, trecho aprovado, texto delimitado e validade de até 7 dias; vira `memory_decisions` real, com trilha `rule_saved`, e pode orientar inferências futuras somente nesse escopo.

## Limitação desta fatia

Ainda não há despacho real por provedor/WhatsApp/email, liquidação do envio, janela/consentimento de canal, verificação de preferência de silêncio nem transporte binário de mídia; as referências de mídia são metadados com digest. A autorização aprovada permanece como intenção pendente na outbox até existir o adaptador de envio. Regra delimitada continua disponível em decisões `send` terminais porque é uma ação separada e não reaplica a autorização; ela apenas influencia memória dentro do escopo. Esses pontos continuam na issue F19.


## Rotinas e priorização determinística

A área **Decisões** também mostra preferências de silêncio, rotinas locais/por evento e notificações internas determinísticas; **Projetos** mostra a ordem de trabalho elegível. Esses avisos não são envio ao cliente e não chamam modelo. Rotina pausada cancela o job pendente; retomada usa nova versão. Rotinas por evento ficam sem job em repouso e disparam quando alteração de objetivo, espera, decisão solicitada ou dependência liberada é persistida. Repetição por queda não duplica notificação porque a deduplicação é por causa e revisão. A fila global limita elegíveis por espaço no lote e alterna pelo último atendimento para evitar monopólio seriado de uma conta. Catálogo completo de eventos, admission control do executor e envio externo continuam fora desta fatia.
