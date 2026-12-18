# ADR 0012: duração da avaliação trial

> Estado: a duração de 7 dias permanece vigente; a concessão preguiçosa descrita como etapa temporária foi substituída pelo [ADR 0013](0013-ativacao-trial-por-convite.md).

## Contexto

As hipóteses comerciais documentam avaliação sem renovação que encerra em 7 dias. A implementação inicial preguiçosa criava um período mensal começado no primeiro dia do mês, o que alongava a avaliação e tornava a cópia do contrato incoerente com a hipótese.

## Decisão

- Enquanto não existir convite/checkout, o período trial preguiçoso usado apenas no ambiente de teste começa na data da primeira concessão e termina 7 dias depois.
- A regra de não renovação permanece: qualquer período já existente impede nova concessão automática; período vencido fica somente em histórico/leitura até evento comercial auditado.
- O resumo de custos consulta o período iniciado mais recente, mesmo vencido, para não exibir um limite sintético de primeiro dia do mês quando houver histórico real.
- Contratos copiados antes desta mudança permanecem imutáveis; não há reescrita retroativa.

## Consequências e reversão

A alteração é pequena e não exige migração. Reverter o código restaura a duração mensal incorreta, mas não deve reescrever períodos já criados. A avaliação ainda não está completa: falta convite controlado de ponta a ponta, checkout e renovação comercial.
