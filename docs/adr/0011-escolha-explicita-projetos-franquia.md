# ADR 0011: escolha explícita de projetos na franquia

## Contexto

F30 passou a marcar projetos excedentes como `plan_limited`, mas a ordem de sincronização decidia qual projeto ocupava a franquia. Isso preservava dados, porém não permitia ao responsável escolher beta no lugar de alpha sem uma transição comercial silenciosa.

## Decisão

- `POST /v1/projects/{project_id}/plan-selection` é a única forma de incluir/remover um projeto ativo da franquia pela interface/API.
- A operação exige CSRF, `idempotency_key`, projeto ativo e confirmação explícita na interface para remoção. A resposta repetida é reconciliada pelo estado atual.
- Inclusão em franquia cheia falha com `project_plan_capacity`; o servidor nunca rebaixa outro projeto automaticamente para abrir vaga.
- A contagem e a transição usam a mesma trava advisory por espaço da sincronização GitHub, serializando escolhas e novas admissões.
- `project_plan_selection_events` guarda projeto, ação, estados anterior/posterior, motivo, usuário e chave, com RLS forçada.
- Objetivos já existentes não são cancelados pela troca; novos objetivos/vínculos continuam proibidos no projeto `plan_limited`.

## Consequências e reversão

A migração `0033_project_plan_selection.sql` é aditiva. Antes de uso real, basta remover endpoint/tabela; depois de uso real, preservar eventos para auditoria e reverter somente a interface/aceitação de novos eventos. Upgrade/downgrade com redução futura de limite ainda não escolhe automaticamente excedentes; essa política continuará exigindo escolha explícita.
