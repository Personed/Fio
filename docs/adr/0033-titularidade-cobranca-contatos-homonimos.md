# ADR 0033 — Titularidade de cobrança por vínculo verificado com contatos homônimos

## Estado

Aceito para o piloto em modo teste, na sincronização comercial de F32.

## Contexto

Dois espaços podem atender contatos com o mesmo nome, e importações de sistemas diferentes podem reutilizar identificadores locais. Se a cobrança inferisse titularidade por nome, e-mail, contato ou dados fornecidos no evento, uma fatura poderia afetar o espaço errado. O cancelamento também não pode ser revertido por uma reentrega posterior da fatura.

## Decisão

- Clientes, contatos e entregas continuam com chaves compostas por espaço. O mesmo UUID local pode existir em espaços diferentes sem representar a mesma pessoa ou titularidade comercial.
- Eventos de cobrança de teste usam esquema versionado estrito: campos desconhecidos, inclusive espaço, cliente de cobrança ou contato injetados no corpo, são rejeitados antes do efeito.
- Após HMAC e ambiente, o roteamento comercial usa somente o índice verificado `billing_subscription_provider_index`. Nome, e-mail ou contato atendido não participam da decisão.
- Renovação/fatura reentregada após cancelamento fica auditada quando autenticada e vinculada, mas não reabre assinatura, períodos, custos, mensagens ou qualquer permissão operacional.
- A prova cria os mesmos UUIDs, nome e e-mail de contato em dois espaços, confirma visibilidade RLS de uma linha por espaço, rejeita corpo com dados de contato/espaço forjados e reentrega a fatura após cancelamento sem mutação comercial nos dois espaços.

## Consequências

Homonímia deixa de ser critério de titularidade. O contrato fica menos tolerante a extensões não versionadas; novos campos exigem nova versão de esquema. A ausência atual de um modelo completo de permissões de canal é compensada nesta fatia pela verificação de que não há outbox, custo ou período novo, mas a prova final de canais continua dependente das integrações completas.

## Reversão

Antes do uso real, a validação estrita pode ser removida junto com a prova homônima sem alterar períodos existentes. Se novos campos forem necessários, a reversão correta não é afrouxar o esquema v2, e sim introduzir uma versão v3 explicitamente validada.
