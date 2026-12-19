# Assinaturas, consumo e margem

[PRD](../PRD.md) · [SDD](../SDD.md) · [Plano de execução](../ROADMAP.md)

O responsável assina um espaço com limites compreensíveis. Cada cliente atendido pode avaliar uma prévia destinada a ele sem contratar o Fio ou ocupar um assento. A oferta precisa permitir prever custo, interromper uso e cancelar sem surpresa. O primeiro experimento comercial usa uma assinatura mensal por espaço pessoal e uma moeda por contrato. Stripe Billing, Checkout e portal hospedado são a referência inicial de integração em modo de teste. A decisão final de fornecedor e moeda é comercial.

## Primeira implementação F30 em modo teste

A migração `0030_plan_catalog.sql` cria catálogo global versionado e adiciona contrato imutável/digestado aos períodos de uso. As hipóteses `trial`, `solo` e `pro` já existem em modo teste, sem preço anunciado nem cobrança real. O servidor ignora parâmetros de plano enviados pelo cliente, não renova silenciosamente período vencido, bloqueia nova inferência ou reserva manual quando o estado não permite execução e bloqueia inferência quando já há operação running no limite do plano. O orquestrador reverifica o direito antes de marcar execução: somente leitura falha antes do efeito e libera a reserva; simultaneidade ocupada volta para a fila sem custo. `GET /v1/account/plan` expõe catálogo, contrato, uso, histórico e suporte/exportação em leitura. Ver [ADR 0008](adr/0008-catalogo-planos.md).

A migração `0031_project_plan_state.sql` passa a aplicar `active_projects` na admissão de repositórios sincronizados. O primeiro projeto entra na franquia trial restritiva inicial; excedentes ficam `plan_limited`, visíveis e preservados, mas não aceitam novo objetivo/vínculo. Um período vencido não admite novos projetos como incluídos. Ver [ADR 0009](adr/0009-limite-projetos-plano.md).

A migração `0032_plan_catalog_versioning.sql` garante no máximo uma versão ativa por plano, limita o ciclo de vida a transições controladas, restringe o catálogo a leitura pelo papel da aplicação e faz novos períodos usarem a versão ativa vigente sem reescrever contratos antigos. Ver [ADR 0010](adr/0010-versionamento-operacional-planos.md).

O período trial começa na data de ativação e encerra em 7 dias, sem renovação automática; o resumo de custos usa o período iniciado mais recente para não inventar limite mensal quando há histórico. Ver [ADR 0012](adr/0012-duracao-avaliacao-trial.md).

A migração `0034_plan_activation_invites.sql` substitui a concessão preguiçosa por ativação controlada: o menu Conta aceita um convite trial mascarado somente em espaço sem histórico, o servidor grava apenas hash do token, consome o convite e cria o período de 7 dias atomicamente, reconcilia repetição no mesmo espaço e recusa token inválido/expirado, reuso em outro espaço ou versão retirada. Não há endpoint público de emissão nem cobrança real. Ver [ADR 0013](adr/0013-ativacao-trial-por-convite.md).

A migração `0033_project_plan_selection.sql` adiciona escolha explícita da franquia: projetos excedentes podem ser incluídos somente depois que o responsável remove outro projeto, com auditoria, idempotência e bloqueio de disputa simultânea. A sincronização preserva a escolha e não promove/rebaixa automaticamente. Ver [ADR 0011](adr/0011-escolha-explicita-projetos-franquia.md).

O menu Conta já consulta `/v1/account/plan` e mostra, em modo teste, período vigente/ausente, uso, digest do contrato, histórico, exportação textual e comparação das hipóteses ativas com moeda, periodicidade, projetos, simultaneidade, unidades, minutos, retenção, mensagens e integrações. Não há preço anunciado nem botão de contratação/alteração.

A retenção de mídia de novas evidências agora é enforcement real do plano: trial não aceita mais de 3 dias por API e o servidor não reduz/concede silenciosamente. Ver [ADR 0014](adr/0014-retencao-midia-por-plano.md).

A franquia de integrações agora tem classificação e escolha explícita: excedentes permanecem visíveis como fora do plano, inclusão respeita `integration_units`, exclusão exige confirmação e dependentes não são promovidos automaticamente. Ver [ADR 0015](adr/0015-franquia-integracoes.md).

`message_units` agora é enforcement real no envio autorizado em modo teste: o contrato precisa incluir a ferramenta, a aprovação reverifica o plano antes do efeito, cada intenção durável conta uma unidade no período e disputas simultâneas não excedem a franquia. Rascunho/recusa/repetição/recibo não consomem nova mensagem. Ver [ADR 0016](adr/0016-franquia-mensagens.md).

A emissão de convites trial agora tem caminho operacional auditado: `fio-admin issue-trial-invite` exige credencial administrativa, operador e motivo, usa a versão ativa do catálogo, fixa 7 dias, mostra o token uma única vez e grava somente hash. Não há endpoint público de emissão. Ver [ADR 0017](adr/0017-emissao-administrativa-convites.md).

O espaço já pode associar um cliente de cobrança em modo teste com unicidade, validação de dono e sem cartão armazenado; isso é fundação para checkout, não concessão nem cobrança. Ver [ADR 0018](adr/0018-cliente-cobranca-teste.md).

O checkout de teste já persiste intenção idempotente com preço do servidor, comparação prévia, uma sessão aberta, retorno em processamento e nenhuma concessão antes de confirmação. O retorno atual é simulação explícita sem cobrança real, não um provedor externo. Ver [ADR 0019](adr/0019-checkout-teste.md).

A confirmação de checkout em modo teste já exige evento HMAC do provedor, persiste o evento antes do efeito e cria o período/contrato atomicamente somente após confirmação; redeliveries reconciliam sem duplicar assinatura. Enquanto upgrade/conversão não existir, período vigente ou checkout aberto bloqueia transições concorrentes. Ver [ADR 0020](adr/0020-confirmacao-checkout-teste.md).

A assinatura confirmada agora possui identidade recorrente separada do checkout. Renovação em modo teste exige evento HMAC, valor/moeda contratados e início contíguo; redelivery não duplica período e período futuro aparece como renovação agendada. Ver [ADR 0021](adr/0021-assinatura-renovacao-teste.md).

O cancelamento em modo teste já é auditado e exige confirmação do dono: impede novas renovações, preserva períodos confirmados até o fim e mantém histórico/leitura/exportação após o vencimento. Ver [ADR 0022](adr/0022-cancelamento-assinatura-teste.md).

Falha de renovação em modo teste move a assinatura para pagamento pendente sem conceder período novo. Uma renovação válida e contígua recupera a assinatura uma única vez; evento repetido ou período já confirmado não cria cobrança/período duplicado. Ver [ADR 0023](adr/0023-falha-pagamento-assinatura-teste.md).

Portal de cobrança em modo teste já existe com token curto gravado só como hash, expiração, revogação e vínculo exclusivo ao cliente que originou a sessão. O portal permite consultar períodos e cancelar renovação sem aceitar espaço/cliente forjado. Ver [ADR 0024](adr/0024-portal-cobranca-teste.md).

A conversão de minutos agora é enforcement operacional na inferência do agente: a duração real da microVM descartável é medida fora da fila/espera, convertida uma vez pela tarifa imutável copiada do contrato e liquidada em uma única entrada junto do modelo. A mesma medição ainda precisa ser ligada às execuções duráveis de projeto. Conversão desconhecida bloqueia a ação antes da reserva; não há segundo saldo de minutos. Ver [ADR 0025](adr/0025-minutos-execucao-creditos.md).

A mudança Solo/Pro em modo teste já fica agendada para o próximo ciclo, sem prorrateio imediato, com preço do servidor, idempotência, seleção explícita antes de downgrade e aplicação somente por renovação autenticada. A conversão de avaliação em modo teste já cria uma intenção imutável e, após confirmação HMAC, agenda o primeiro período pago para o fim da avaliação — ou para a data da confirmação se ela já tiver terminado — sem prorrateio nem sobreposição de franquias.

Os eventos de cobrança de teste agora declaram `environment` no esquema v2; o provedor `test-local` aceita somente `test` e divergência autenticada fica auditada sem concessão. Ver [ADR 0030](adr/0030-ambiente-webhook-cobranca-teste.md).

A conciliação comercial de teste agora é agendada na fila durável: o primeiro checkout cria a primeira execução e cada conciliação agenda a seguinte. Ela compara eventos, vínculos, assinaturas e períodos, registra achados imutáveis e isola inconsistência para revisão sem conceder período, saldo ou correção automática. Ver [ADR 0031](adr/0031-conciliacao-agendada-cobranca-teste.md).

A conta e a contratação agora distinguem explicitamente o assinante que paga pelo espaço do destinatário externo que avalia uma prévia. O pagador é o dono do espaço; o destinatário não vira membro, não precisa de assinatura e usa credencial de prévia independente da sessão do painel. Ver [ADR 0029](adr/0029-assinante-destinatario-previa.md). O portal completo da prévia continua pendente em F57–F59.

A comparação antes do checkout agora mostra também a estimativa de uso derivada pelo servidor: minutos incluídos, exemplo de 61 segundos virando 2 minutos/créditos com preço estimado dentro da franquia, média contábil estimada do minuto incluído quando há preço de teste, bloqueio de excedente e política de custos externos sem dupla cobrança. Essa média não é tarifa de excedente e o piloto não vende uso variável. Ver [ADR 0028](adr/0028-estimativa-uso-custos-externos.md). Ainda faltam conciliação financeira, provedor externo real, preços externos conhecidos por ferramenta e medição comercial das execuções duráveis de projeto. Esta seção não é uma oferta comercial.

## Hipóteses para simular, sem preço anunciado

| Limite de teste | Avaliação por convite | Solo | Pro |
| --- | --- | --- | --- |
| Projetos ativos | 1 | 3 | 10 |
| Operações simultâneas | 1 | 1 | 2 |
| Unidades por período | 30 no total | 300 por mês | 1.200 por mês |
| Retenção da mídia | 3 dias | 14 dias | 30 dias |
| Autonomia disponível | Acompanhar | Até propor | Até propor |
| Renovação | Não, encerra em 7 dias | Mensal | Mensal |

Números de ensaio para F30–F35. F42 pode alterá-los antes de qualquer venda. Operações simultâneas são trabalhos do mesmo agente, sujeitos a um limite global e aos recursos do executor. Todas as faixas mantêm isolamento, consentimento, exportação, visibilidade de custo e cancelamento. Limite de projetos ativos não autoriza apagar os demais.

No piloto não haverá excedente automático, recarga silenciosa, saldo negativo imposto ao cliente nem promessa de uso ilimitado. Mostrar preço total, periodicidade, data de renovação, uso incluído, exemplo de consumo, retenção, política de cancelamento e como buscar suporte antes do checkout. Fatura e acesso devem ser compreensíveis também após o cancelamento.

## Duas medidas diferentes

1. **Franquia do usuário.** Créditos inteiros com tabela de consumo versionada e visível. Para cada operação, publicar taxas por tokens de entrada e saída, segundos de execução e classes de ferramenta aplicáveis. Mostrar a estimativa e o teto antes de agir. Arredondar uma vez por operação segundo a regra publicada. Agrupar consumo fracionário internamente quando necessário.
2. **Custo do serviço.** Livro interno por fornecedor e operação com preços de entrada, saída, cache, execução, armazenamento e tráfego. Guardar valores em milionésimos da moeda com código de moeda e versão de tarifa. Faturas externas permanecem na unidade original. Conversão de moeda exige cotação, data e fonte explícitas. Não equiparar um crédito ao valor cobrado pelo fornecedor.

Sem tabela válida ou limite superior confiável, uma ação onerosa fica em espera. Os preços de modelo podem mudar. Uma mudança interna não reescreve o saldo nem o contrato vigente. Custos de falhas da plataforma ficam registrados para medir a margem, sem consumir franquia do usuário em duplicidade.

### Minutos, mensagens e integrações

Para o piloto, testar projetos ativos e uma franquia mensal em créditos. Mostrar a equivalência em minutos de execução para o perfil de VM selecionado, com a fórmula e as taxas visíveis. Minutos equivalentes são outra forma de exibir a mesma franquia. Não consumir dois saldos pelo mesmo serviço. O catálogo guarda a versão da conversão por perfil. Se um plano oferecer um pacote separado de minutos, usar primeiro esse pacote e só converter o restante com autorização prévia e teto conhecido.

| Operação | Unidade e atribuição | Como evitar ambiguidade |
| --- | --- | --- |
| Agente e trabalho de projeto | Segundos por VM e perfil, convertidos uma vez pela tarifa contratada | Repouso, espera por webhook e tempo em fila não consomem minutos de execução |
| Planejamento e transcrição | Tokens de entrada e saída ou duração de áudio pelo fornecedor | Exigir consentimento, estimativa e limite antes do uso. Registrar correção manual sem nova cobrança |
| CodeRabbit e Verify | Diferenciar conta da equipe e custo contratado pelo Fio | Exibir custo externo conhecido e origem do pagamento. Nunca debitar créditos internos por um serviço cobrado diretamente do cliente sem uma tarifa própria explicitamente contratada |
| Objetos e transferência | Bytes, tempo de retenção e tráfego autorizado | Separar original e derivado. Evitar duplicação por repetição de manifesto |
| WhatsApp | Mensagem e categoria de uso conforme tabela vigente | Conciliar ID remoto e recibos. Tentativas de transporte e confirmação de leitura não são novos envios |

A conta que paga pelo espaço e o contato que recebe uma demonstração são papéis distintos. Aumentar o limite, mudar o plano ou pedir revisão onerosa exige a permissão adequada do responsável. Cliente do portal não inicia gasto por meio de um aceite ou relato.

## Reserva antes do trabalho

Calcular o saldo disponível como créditos concedidos mais ajustes líquidos menos liquidações e reservas em aberto. Aplicar também o teto remanescente do objetivo. Uma ação é elegível se o maior consumo possível couber nos dois e no teto interno de custo do serviço. A verificação vale para o somatório dos projetos.

Exemplo de teste com **100** unidades no período e **50** no objetivo A.

| Evento | Reservado no espaço | Consumido no espaço | Disponível no espaço | Disponível em A |
| --- | --- | --- | --- | --- |
| Início | 0 | 0 | 100 | 50 |
| Reservar 30 em A | 30 | 0 | 70 | 20 |
| Recusar outra reserva de 25 em A | 30 | 0 | 70 | 20 |
| Reservar 60 em B, cujo teto permite | 90 | 0 | 10 | 20 |
| A confirma uso de 18 e devolve 12 | 60 | 18 | 22 | 32 |
| Repetir o recibo de A | 60 | 18 | 22 | 32 |
| B expira sem confirmação do provedor | 60 | 18 | 22 | 32 |
| B confirma que não iniciou | 0 | 18 | 82 | 32 |

O vencimento do lease do trabalhador não prova ausência de gasto. Manter a reserva incerta até consulta ou revisão auditada. Se um fornecedor cobrar além do teto contratado, registrar a diferença como incidente do serviço e suspender a operação. A reserva original permanece como limite máximo de débito do cliente.

## Ciclo comercial do piloto

| Situação | Como tratar |
| --- | --- |
| Checkout criado ou retorno de sucesso no navegador | Estado pendente. Identificador de preço escolhido pelo servidor. Nenhum crédito pelo redirecionamento |
| Fatura elegível paga e assinatura ativa | Conferir ambiente, cliente, preço, fatura, ciclo e vigência atuais. Criar uma concessão base por assinatura e período |
| Conversão de avaliação | Confirmar a cobrança de teste uma vez no checkout. Preservar a avaliação até o fim e iniciar o período pago adjacente a ela; se ela já tiver terminado, iniciar na confirmação. Não prorratear nem sobrepor franquias |
| Renovação | Abrir novo período uma vez. Não acumular sobra. Reservas já despachadas liquidam no período original |
| Renovação atrasada | Manter o acesso já pago até o fim da vigência. Após ela, suspender novas despesas, oferecer regularização, histórico e exportação |
| Mudança de plano | No piloto entra no próximo ciclo, sem prorrateio imediato. Informar data e limites. Se houver projetos excedentes, permitir selecionar os ativos e manter os demais pausados |
| Cancelamento normal | Suspender renovação e confirmar data final. Permitir reversão auditada antes do fim quando confirmada, restaurando o estado anterior sem reescrever períodos; mudança agendada cancelada não volta sozinha. Ao término interromper novos trabalhos pagos. Encerramento terminal informado pelo provedor é único, auditado, não reabre e bloqueia novas despesas pagas a partir da data efetiva sem apagar dados. Voltar a contratar exige revalidação explícita, temporária e de uso único seguida de novo checkout; períodos preservados de uma assinatura encerrada não bloqueiam a nova franquia, mas permanecem imutáveis e seus custos e envios tarifados ficam separados por assinatura. O dono pode retirar acesso a sessões de prévia com confirmação auditada, idempotente e sem apagar entregas, evidências ou histórico; a retirada não é exclusão nem recolhe arquivos já recebidos |
| Estorno ou contestação | Conciliar com a cobrança comprovada do período, impedir efeito repetido e limitar o acumulado ao valor pago. Ajustes são imutáveis, com motivo, não criam crédito ou saldo retroativo de consumo e, isoladamente, não alteram franquia; cancelamento/encerramento governam o acesso |
| Evento perdido, duplicado ou invertido | Consultar estado oficial e vigência. Um evento antigo não concede saldo atual nem reabre período encerrado |
| Exclusão da conta | Confirmar encerramento da renovação, revogar acessos, permitir exportação conforme política, purgar dados e registrar exceções justificadas |

Cancelamento não é pedido de exclusão. Bytes de evidência seguem a data de expiração gravada quando foram aceitos, sem extensão ou redução retroativa por mudança/cancelamento do plano; o trabalho durável remove esses bytes após o prazo mesmo sem assinatura ativa. Manifestos, projetos, objetivos, clientes, entregas, períodos, contratos, ajustes e demais histórico operacional/comercial permanecem preservados até um processo explícito de exclusão. Prévias e sessões curtas expiram ou são revogadas como capacidades de acesso, sem apagar a entrega nem recolher arquivos já recebidos. Ver [ADR 0039](adr/0039-retencao-contratual-encerramento.md).

Em homologação, a passagem do tempo comercial usa o relógio formal de teste por espaço. Ele é auditado, idempotente, monotônico e não reescreve períodos, cancelamentos, contratos ou eventos já confirmados; sem override, a data continua sendo a do servidor. A capacidade fica indisponível fora do modo de teste e não altera expiração real de sessões, tokens, consentimentos, leases ou retenção em timestamp Unix. Ver [ADR 0040](adr/0040-relogio-comercial-teste.md).

Contatos homônimos não definem titularidade: o roteamento usa somente o vínculo verificado da assinatura; campos desconhecidos com espaço, cliente ou contato são rejeitados; fatura reentregue após cancelamento não reabre períodos, custos ou envios.

Confirmar o corpo assinado do webhook antes de processar. O ID do evento evita repetição de transporte. Unicidade da fatura e da concessão base evita repetição financeira mesmo em dois eventos diferentes; no piloto o efeito é deduplicado por assinatura/período com valor historicamente comprovado antes da validação do estado atual. Não armazenar dados de cartão. Diferenciar credenciais, identificadores e eventos de homologação e produção. Nenhuma compra foi realizada neste planejamento.

## Viabilidade da venda

F35 produz simulação versionada e F42 substitui hipóteses pelos dados do piloto. Medir o custo das tentativas malsucedidas, armazenamento após ociosidade, pagamentos, suporte e contas em avaliação. Evitar contar uma taxa duas vezes.

Para um período e uma única moeda, usar `P` como preço bruto, `r` como fração das deduções proporcionais, `f` como custo fixo de transação por assinatura, `v` como custo variável de serviço por assinante, `F` como custo fixo mensal e `N` como assinantes pagantes. Calcular em cenários, sem assumir que todos consomem a média.

- Contribuição unitária antes da infraestrutura fixa é `C = P × (1 − r) − f − v`.
- Saldo operacional modelado é `N × C − F`. Com vários planos, somar as contribuições por plano antes de subtrair F uma vez.
- Havendo `C > 0`, o número de assinantes para equilíbrio no cenário homogêneo é `ceil(F / C)`. Se `C ≤ 0`, aumentar volume nas mesmas condições não paga a infraestrutura.
- Para meta de margem sobre o preço bruto `m`, testar `P ≥ (f + v + F/N) / (1 − r − m)` apenas se `N > 0` e `1 − r − m > 0`.

**Exemplo inteiramente fictício**, em unidades monetárias. Com P de 50, r de 10%, f de 1, v de 14 e F de 300, C é 30 e o equilíbrio ocorre em 10 pagantes. Se v subir para 39, C cai para 5 e serão necessários 60. Reduzir o custo fixo do banco ajuda, mas perder o controle das execuções pode inviabilizar a oferta mesmo em uma máquina barata.

Registrar cenários leve, mediano, intenso e franquia integral, além de concentração de uso simultâneo. Só habilitar preço após validar termos, tributação aplicável, fornecedores, margem desejada, acesso ao suporte e capacidade operacional. Este exemplo não é uma tabela de preços nem uma estimativa de demanda.

## Custo por entrega aceita

F35 consolida custos diretos e alocados, incluindo tentativas sem êxito, retranscrições autorizadas, revisão, mídia, mensagens, suporte e capacidade ociosa. Para a mesma coorte e período, dividir o custo observado das entregas acompanhadas pela quantidade distinta de entregas aceitas, identificadas por espaço, cliente e objetivo. Uma reabertura pode adicionar custo, sem criar outra entrega no denominador. Registrar em separado os aceites que permaneceram válidos por sete dias, casos internos sem cliente e períodos sem aceite. Sem denominador, informar amostra insuficiente.

Quando uma correção servir a várias entregas, alocar seu custo uma única vez segundo regra de rateio registrada. Distinguir custo do Fio e desembolso do titular em conta externa. F42 confronta as estimativas com uso do piloto. F44 registra primeira contratação autorizada, responsável e data para medir renovação paga e retenção da primeira coorte. Pagamento de teste e intenção de compra não contam como renovação.

## Referências para a implementação

- [Stripe · webhooks e ordenação dos eventos](https://docs.stripe.com/webhooks)
- [Stripe · eventos de assinatura e confirmação do acesso](https://docs.stripe.com/billing/subscriptions/webhooks)
