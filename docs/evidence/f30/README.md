# Evidência sanitizada F30 — catálogo e contrato de plano

Escopo comprovado nesta fatia, em PostgreSQL real e modo de teste:

- catálogo `trial`, `solo` e `pro` legível antes de cobrança, com moeda, periodicidade, identificador de provedor de teste, projetos, simultaneidade, unidades, minutos, retenção, mensagens, integrações, ferramentas e conversão;
- cópia imutável do contrato no período, digest SHA-256, recusa de reescrita de catálogo/contrato, ciclo de vida controlado e preservação de versão antiga;
- parâmetros `plan_key`, `included_units` e `concurrent_operations` enviados pelo cliente ignorados, sem concessão de Pro;
- inferência trial admitida; segunda inferência bloqueada antes de enfileirar quando já existe operação running no limite 1;
- nova inferência admitida depois que a operação running sai do estado ativo, sem troca de plano;
- período vencido não renova silenciosamente nem enfileira custo, mas permanece no histórico/exportação;
- estado `read_only` mantém leitura e bloqueia inferência e reserva manual de custo antes do efeito;
- papel da aplicação sem escrita no catálogo; trial v1 retirada/v2 ativa não reescreve contrato antigo, enquanto período criado depois usa v2;
- operação onerosa sem convite não cria avaliação; a CLI administrativa emite convite com operador/motivo e somente hash no banco, convite válido cria período de 7 dias, repetição no mesmo espaço é reconciliada, reuso cruzado/versão retirada é conflito, convite expirado é recusado e o papel da aplicação não emite convites;
- worker Firecracker/KVM reverifica o contrato antes da execução e falha antes de criar microVM/custo quando o período vira somente leitura;
- com duas vagas técnicas livres, o plano trial manteve apenas uma execução running; a segunda voltou à fila sem custo e foi processada depois.

Arquivos:

- `plan-catalog.json`: saída resumida de `./scripts/test_plan_catalog.sh`, incluindo emissão administrativa auditada, versão antiga preservada e novo período na versão ativa.
- `worker-plan-readonly.json`: saída do worker `--once` na prova KVM de `./scripts/test_model_invocation_kvm.sh`.
- `plan-capacity-worker-a.json` e `plan-capacity-worker-b.json`: corrida de duas invocações com duas vagas técnicas e limite comercial trial 1.

Limitações explícitas:

- ainda não há emissão administrativa auditada, checkout, webhook/renovação comercial auditada, upgrade/downgrade, portal/ações comerciais nem cotas operacionais específicas de mensagens/integrações;
- os identificadores de provedor são sintéticos e nenhum preço real foi anunciado/cobrado;
- a contagem de simultaneidade considera execução running, não trabalho apenas pendente na fila;
- F30 permanece aberta.

## Projetos na franquia

`plan-projects.json` é a saída sanitizada de `./scripts/test_plan_projects.sh` em PostgreSQL real com GitHub App em modo teste. A instalação sintética concede dois repositórios a um espaço sem período comercial: `octo-org/alpha` fica `included` e `octo-org/beta` fica `plan_limited`. O objetivo no projeto incluído retorna 201; o objetivo no excedente retorna 403. Repetir a sincronização não duplica projetos. Depois que o único projeto incluído é arquivado e um período expirado é registrado, uma segunda instalação com `octo-org/gamma` também fica `plan_limited`, comprovando que período vencido não abre nova franquia.

`plan-projects-browser.json` consolida a validação adversarial em navegador real sobre a mesma árvore: alpha permaneceu utilizável, beta ficou textualmente fora da franquia, o cartão de beta não tinha elemento acionável, a opção beta do seletor ficou desabilitada, teclado/foco funcionaram, 360 px não teve overflow, não houve erro crítico de console e um objetivo sintético foi criado pela UI somente em alpha.

## Conta e catálogo visíveis

`account-plan-browser.json` consolida validação adversarial em navegador real do menu Conta. Foram cobertos estado sem período, trial vigente inserido conforme migração, uso/contrato/datas em pt-BR, comparação trial/Solo/Pro sem preço inventado, ausência de botão falso de contratação, teclado/foco, desktop, zoom 125%, 360 px e console sem erro crítico.

## Escolha explícita da franquia

`project-choice-browser.json` e `project-choice-browser-retest.json` consolidam duas rodadas adversariais em navegador real. A primeira encontrou erro de franquia cheia fora da área visível; a implementação foi corrigida para renderizar o `role=alert` dentro do cartão. A segunda confirmou visibilidade sem rolagem, remoção com confirmação/cancelamento, inclusão após vaga livre, persistência após reload/sync, desktop, 360 px e console sem erro crítico. `./scripts/test_plan_projects.sh` também cobre capacidade cheia, liberação idempotente, disputa simultânea beta/delta com exatamente uma inclusão, troca de autorização para novos objetivos e conflito de chave.

## Ativação trial por convite

`trial-invite-browser.json` e `trial-invite-browser-retest.json` consolidam navegador real em espaços sintéticos. A primeira rodada cobriu formulário somente sem histórico, token mascarado, erro local visível, ativação/reload, repetição idempotente, reuso recusado no segundo espaço, autenticação/CSRF, desktop, 360 px e console. Ela apontou ambiguidade porque o intervalo mostrava 7 dias sem texto literal; a correção passou no reteste com `Avaliação controlada v1 · avaliação · 7 dias · até 25/12/2026`. O token bruto não aparece nos artefatos.

## Franquia de retenção de mídia

`../f26/resultado-backend.json` passa a incluir `retention_limit_error=plan_media_retention_exceeded`: em trial com franquia de 3 dias, manifesto novo pedindo 4 dias é recusado antes de persistir; manifesto de 1 dia e a expiração durável existente continuam funcionando. A prova V29 usa 3 dias no mesmo teto trial.

## Franquia explícita de integrações

`integration-franchise.json` registra classificação de excedente, `integration_plan_capacity` e disputa simultânea `[200,409]`. `integration-franchise-browser.json` registra navegador real com erro local, confirmação, degradação de dependentes, não promoção, reload, desktop e 360 px. `integration-franchise-focus-retest.json` registra a correção de foco por teclado em integração e projeto.

## Franquia operacional de mensagens

`message-quota.json` registra corrida de autorizações `[200,409]`, erro `plan_message_quota_exceeded`, exatamente duas intenções com `message_unit_key` e trial sem ferramenta. `message-quota-browser.json` registra reteste de navegador real após correção de erro/foco local em formulário/cartão, sem persistência indevida, com 360 px e console limpos.

## Conversão operacional de minutos

`execution-conversion-kvm.json` consolida a prova KVM da inferência do agente de `./scripts/test_model_invocation_kvm.sh`: execução bem-sucedida grava `execution_ms` real, um crédito de execução na tarifa sintética e um único débito combinado de dois créditos (modelo + microVM), enquanto autorização expirada, `read_only`, simultaneidade e ausência de KVM não produzem custo. `execution-conversion-browser.json`, `execution-conversion-desktop.png` e `execution-conversion-mobile-360.png` mostram a fórmula visível no menu Conta em desktop e 360 px: créditos por minuto iniciado, arredondamento uma vez por operação e minutos como a mesma franquia, não segundo saldo.

## Mudança programada de plano

`plan-change-backend.json` consolida `./scripts/test_plan_catalog.sh`: upgrade Solo→Pro com corrida de duas criações convergindo para uma linha e replay idempotente, valor antigo rejeitado sem período, aplicação auditada na renovação HMAC, downgrade Pro→Solo, falha de pagamento antes da recuperação sem aplicar a mudança, cancelamento da agenda impedindo aplicação com o preço alvo e permitindo renovação pelos termos atuais, downgrade com quatro projetos exigindo seleção explícita para o teto de três, teto futuro aplicado imediatamente a novas inclusões, imutabilidade dos termos e da linha terminal, recusa de exclusão auditável e cancelamento automático da agenda ao cancelar a assinatura. `plan-change-browser.json` e as capturas `plan-change-*.png` cobrem confirmação com preço/data/sem prorrateio, manter sem efeito, persistência após reload, cancelamento da agenda, desktop e 360 px.
