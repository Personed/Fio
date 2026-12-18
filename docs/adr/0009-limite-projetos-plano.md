# ADR 0009: admissão de projetos conforme a franquia do plano

## Contexto

F30 versionou `active_projects` no catálogo, mas a sincronização da GitHub App ainda admitia qualquer quantidade de repositórios como projetos utilizáveis. Um excedente não pode ser removido silenciosamente porque fatos, objetivos e evidências precisam permanecer legíveis.

## Decisão

- `projects.plan_state` separa `included` de `plan_limited`. O projeto excedente continua visível e preservado, mas não pode receber objetivo novo nem vínculo novo de critério.
- A admissão/promoção durante a sincronização é serializada por trava advisory do espaço e conta projetos incluídos em todas as instalações, não apenas na instalação sincronizada.
- Enquanto não existir fluxo comercial completo, um espaço sem qualquer período usa a hipótese trial como teto restritivo inicial. Um espaço que já teve período e não tem período vigente tem limite zero para novos projetos. Estado `read_only`/cancelado também não admite novos projetos.
- Uma sincronização repetida preserva o estado já atribuído. Não há promoção nem remoção silenciosa quando a franquia muda; upgrade, rebaixamento e escolha explícita de excedentes continuam pendentes.
- APIs de listagem expõem `plan_state`; a interface marca o excedente, impede sua seleção como projeto ativo e explica o bloqueio.

## Consequências e reversão

A migração `0031_project_plan_state.sql` é aditiva e preserva projetos existentes como `included`. Para retornar antes de uso real, remover a coluna/verificações; depois de uso real, preservar histórico e exportar o estado antes de qualquer migração equivalente. Ainda faltam upgrade/downgrade comercial, escolha explícita de projetos excedentes, arquivamento pela interface e bloqueio de execuções já existentes quando uma redução futura tornar um projeto excedente.
