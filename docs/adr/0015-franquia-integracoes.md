# ADR 0015: franquia explícita de integrações por plano

## Contexto

`integration_units` existia no catálogo, mas não havia enforcement. Uma primeira tentativa de recusar conexões excedentes conflitou com o fluxo já validado: conectar uma integração não é, por si só, execução de trabalho, e excedentes precisam permanecer visíveis para escolha — assim como projetos fora da franquia.

## Decisão

- Conectar uma instalação excedente é permitido, mas ela nasce `plan_limited`; o padrão seguro da coluna também é `plan_limited`; o servidor nunca remove nem promove outra integração automaticamente.
- A franquia conta somente instalações `active` em `included`. Sem período algum, a hipótese trial ativa é teto restritivo de onboarding sem criar assinatura nem direito de execução. Período vencido/read-only não cria nova inclusão.
- `POST /v1/integrations/github/installations/{id}/plan` é a única escolha explícita por API, com CSRF, idempotência, motivo, evento auditável sob RLS e lock por espaço.
- Incluir além da franquia falha com `integration_plan_capacity`. Excluir uma integração coloca projetos incluídos dependentes em `plan_limited` porque a origem deixou de estar autorizada; incluir a integração não promove projetos automaticamente.
- Projetos cuja integração está `plan_limited` não podem ser incluídos na franquia de projetos; a sincronização continua podendo projetar metadados como excedentes, sem autorizar novos objetivos.

## Consequências e reversão

Migração aditiva. A migração classifica instalações ativas existentes deterministicamente por ordem de criação: as mais antigas até o limite vigente ficam `included`; excedentes ficam `plan_limited` e visíveis para escolha, sem remoção. Reverter exige preservar eventos e estados já escolhidos, desligando apenas novas mudanças de franquia.
