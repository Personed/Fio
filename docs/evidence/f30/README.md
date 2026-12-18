# Evidência sanitizada F30 — catálogo e contrato de plano

Escopo comprovado nesta fatia, em PostgreSQL real e modo de teste:

- catálogo `trial`, `solo` e `pro` legível antes de cobrança, com moeda, periodicidade, identificador de provedor de teste, projetos, simultaneidade, unidades, minutos, retenção, mensagens, integrações, ferramentas e conversão;
- cópia imutável do contrato no período, digest SHA-256 e recusa de reescrita de catálogo/contrato;
- parâmetros `plan_key`, `included_units` e `concurrent_operations` enviados pelo cliente ignorados, sem concessão de Pro;
- inferência trial admitida; segunda inferência bloqueada antes de enfileirar quando já existe operação running no limite 1;
- nova inferência admitida depois que a operação running sai do estado ativo, sem troca de plano;
- período vencido não renova silenciosamente nem enfileira custo, mas permanece no histórico/exportação;
- estado `read_only` mantém leitura e bloqueia inferência e reserva manual de custo antes do efeito;
- worker Firecracker/KVM reverifica o contrato antes da execução e falha antes de criar microVM/custo quando o período vira somente leitura;
- com duas vagas técnicas livres, o plano trial manteve apenas uma execução running; a segunda voltou à fila sem custo e foi processada depois.

Arquivos:

- `plan-catalog.json`: saída resumida de `./scripts/test_plan_catalog.sh`.
- `worker-plan-readonly.json`: saída do worker `--once` na prova KVM de `./scripts/test_model_invocation_kvm.sh`.
- `plan-capacity-worker-a.json` e `plan-capacity-worker-b.json`: corrida de duas invocações com duas vagas técnicas e limite comercial trial 1.

Limitações explícitas:

- ainda não há checkout, webhook/renovação comercial auditada, upgrade/downgrade, interface visual da conta, contagem de projetos ativos nem cotas específicas de mídia/mensagens/integrações;
- os identificadores de provedor são sintéticos e nenhum preço real foi anunciado/cobrado;
- a contagem de simultaneidade considera execução running, não trabalho apenas pendente na fila;
- F30 permanece aberta.
