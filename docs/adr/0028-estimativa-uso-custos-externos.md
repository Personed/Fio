# ADR 0028 · Estimativa de uso e custos externos antes da contratação

Data: 2026-12-18
Estado: aceito em modo de teste

## Contexto

A comparação comercial já mostra preço total, periodicidade, franquia, minutos incluídos e conversão de execução. Ainda faltava separar três informações antes do checkout: quanto um exemplo de uso consome e custa estimadamente dentro da franquia, qual é apenas a média contábil estimada do minuto incluído e como custos externos serão representados sem dupla cobrança. Como o piloto não vende excedente, apresentar essa média como tarifa variável seria falsa publicidade.

## Decisão

1. O catálogo expõe `usage_estimate` derivado no servidor a partir da versão ativa: minutos incluídos, créditos por minuto, arredondamento, exemplo de 61 segundos com preço estimado dentro da franquia, regra de excedente e política de custos externos.
2. O exemplo usa uma operação contínua de 61 segundos. Com arredondamento por operação, ela conta 2 minutos e, na conversão atual, 2 créditos da mesma franquia; quando há preço positivo, o servidor calcula também o valor estimado desse exemplo dentro da franquia. Fila, webhook e repouso não entram nesse tempo.
3. Quando houver preço de teste positivo, o servidor calcula uma média contábil estimada por minuto incluído com quatro casas decimais. Avaliação gratuita não recebe média aritmética zero; a interface informa explicitamente ausência de cobrança. Preço de teste ausente é divulgado como indisponível e não pode ser confundido com gratuidade. Essa média divide o preço da assinatura pelos minutos incluídos apenas para comparação; ela não é tarifa de excedente, não autoriza cobrança variável e não altera o contrato.
4. Uso acima da franquia permanece bloqueado, não cobrado, no piloto. A interface precisa dizer isso junto da estimativa para evitar a interpretação de venda por excedente.
5. Custos externos são representados separadamente com pagador e origem. O provedor de teste atual não possui custo externo conhecido; quando existir custo cobrado diretamente do cliente ou do Fio, ele nunca será debitado novamente em créditos internos sem tarifa própria explicitamente contratada.
6. A estimativa é derivada e não vira termo contratual novo nem migração. Os termos imutáveis do período continuam sendo o contrato copiado e digestado.

## Alternativas consideradas

- **Inventar preço de excedente:** rejeitado porque o piloto não vende excedente e cobrança variável exigiria provedor, reconciliação e consentimento ainda ausentes.
- **Esconder qualquer equivalente monetário:** rejeitado porque dificulta comparar Solo e Pro; a média é apresentada com a ressalva explícita de não ser tarifa.
- **Calcular apenas no frontend:** rejeitado porque a interpretação comercial e o arredondamento precisam vir do servidor e da versão do catálogo.
- **Guardar a estimativa no contrato:** rejeitado porque ela não é um termo de cobrança; congelar estimativa derivada criaria ambiguidade sem alterar direitos.

## Consequências

O responsável pode comparar preço total, franquia, equivalência operacional e custo médio estimado antes de criar checkout, sem confundir média contábil com cobrança por uso. Custos cobrados externamente ficam conceitualmente separados da franquia interna.

A implementação não fecha a cobertura completa de custos externos: fornecedores reais, preços externos conhecidos por ferramenta e reconciliação financeira continuam pendentes. Também não introduz venda de excedente.

## Reversão

Remover `usage_estimate` da resposta e os textos da comparação. Não há migração nem efeito financeiro a desfazer.
