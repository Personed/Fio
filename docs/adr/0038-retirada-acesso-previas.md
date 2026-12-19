# ADR 0038 — Retirada de acesso a prévias sem apagar dados

## Status

Aceito em modo teste para a fatia atual de F34. Não fecha F34 nem implementa o portal público de prévias, que permanece em tarefas posteriores.

## Contexto

F34 exige que, ao fim da vigência, o espaço consiga retirar acesso a prévias sem remover projetos, entregas, evidências ou histórico. O modelo já possui `preview_sessions` independentes da sessão do painel, com hash de token, expiração e revogação, mas não havia ação operacional auditada que revogasse essas sessões. A ausência dessa ação deixaria links/sessões representados sem um caminho de retirada mesmo quando a assinatura terminasse.

Ao mesmo tempo, a emissão de convites, a troca por sessão externa e a projeção pública completa ainda são escopo posterior. Esta fatia não pode inventar esse portal; precisa prover a fronteira de controle real para sessões já persistidas e manter explícita a limitação.

## Decisão

1. Criar `POST /v1/account/preview-access/withdraw`, exigindo sessão autenticada do dono, CSRF e confirmação explícita (`confirmed=true`).
2. Usar chave idempotente curta e segura. A repetição da mesma chave devolve a mesma retirada sem executar novo efeito; disputas simultâneas são serializadas por lock de espaço e produzem uma criação e uma reconciliação.
3. Revogar todas as sessões de prévia ainda não revogadas do espaço, inclusive sessões já expiradas mas não marcadas, em uma única transação. A revogação é unilateral: `preview_sessions.revoked_at_unix` não pode ser apagado nem alterado depois de gravado.
4. Persistir trilha imutável em `preview_access_withdrawals` com operador, versão de confirmação, motivo fixo de modo teste, contagens de sessões sem revogação/já revogadas antes e depois e instante. Persistir em `preview_access_withdrawal_sessions` exatamente quais sessões foram revogadas e se já estavam expiradas.
5. Não apagar entregas, destinatários, evidências, objetos de mídia, períodos, histórico ou a própria linha de sessão. A retirada interrompe novos acessos autorizados pelo servidor quando o portal de prévias for exercido; não promete recolher arquivos que o destinatário já tenha recebido.
6. Expor na Conta somente contagens e metadados da última retirada, nunca token, hash, conteúdo da entrega ou identificador de sessão externo. A ação fica visível quando existe sessão sem revogação ou trilha anterior.

## Alternativas consideradas

- Excluir sessões e dados associados: rejeitada porque F34 exige preservação e separa retirada de exclusão.
- Retirada automática e silenciosa no encerramento: rejeitada nesta fatia porque o critério pede permitir a retirada; automação por classe de dado pertence à política completa de retenção.
- Endpoint por sessão individual: adiado porque ainda não há listagem/emissão pública de prévias que permita ao dono escolher uma sessão real sem expor identificadores. A retirada total é a ação segura disponível hoje.
- Reutilizar a sessão do painel ou vincular o destinatário ao usuário: rejeitada porque o destinatário externo não vira membro nem compartilha credencial do espaço.
- Não auditar sessões já expiradas: rejeitada porque a contagem precisa distinguir expiração temporal de revogação explícita.

## Consequências

- A ação é total no espaço. Se o produto futuro exigir retirada individual, o portal/emissão de prévias deverá adicionar listagem com minimização e uma operação específica; a trilha desta fatia permanece válida para retirada geral.
- O efeito de acesso só pode ser exercido ponta a ponta quando o portal público de prévias existir. Nesta fatia a prova cobre controle, revogação durável, idempotência, concorrência, RLS, imutabilidade e interface real; a verificação externa do token permanece pendente com F58.
- A retenção contratual por classe de dado e a separação operacional entre cancelamento e pedido de exclusão continuam abertas. A revogação não é exclusão e não altera prazos já registrados em evidências.

## Reversão

As tabelas e o endpoint são aditivos. A reversão operacional é deixar de oferecer a ação; não remover trilhas nem limpar `revoked_at_unix`. Não existe operação de desfazer revogação porque isso reabilitaria acesso sem novo consentimento do destinatário/dono.
