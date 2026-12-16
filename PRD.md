# Fio · Requisitos do produto

**Versão 0.1 · 16 de dezembro de 2026 · Planejamento do piloto SaaS**  
[Plano e issues](ROADMAP.md) · [Arquitetura](SDD.md) · [Assinaturas](docs/ASSINATURAS.md) · [Validação](docs/VALIDACAO.md)

## A promessa

Delegue uma entrega uma vez. O Fio acompanha o que precisa mudar, retoma o trabalho quando a dependência se resolve e mostra a prova do resultado. Você decide quando houver uma escolha real sobre escopo, custo ou permissão.

O primeiro cliente é uma pessoa que mantém vários projetos de software. Hoje ela lê os mesmos checks, lembra de reabrir tarefas paradas e leva informações de um repositório a outro. Esperamos reduzir essas intervenções preservando o controle sobre o código e a conta. A primeira versão comercial oferece um espaço pessoal por assinante. O serviço atende vários espaços isolados.

## Uma experiência com três áreas

| Área | Pergunta do usuário | Ações essenciais |
| --- | --- | --- |
| Conversa | O que quero delegar? | Definir o resultado, corrigir a interpretação, escolher modelo, custo e autonomia, acompanhar e interromper |
| Projetos | O que avançou e o que está parado? | Conectar, priorizar, vincular objetivos, conferir fonte e revisão, pausar ou retomar |
| Decisões | O que precisa de mim agora? | Ver alternativas e impacto, escolher, adiar, recusar ou rever uma regra |

Plano, consumo, exportação, privacidade e preferências ficam na conta. A conversa mantém uma identidade e indica quais projetos participam de cada pedido. Mudar de projeto preserva a conversa e limita as fontes permitidas. Use textos curtos, navegação por teclado, foco visível, estados vazio, carregando, offline, bloqueado e concluído. Nunca usar apenas cor para diferenciar sucesso, risco e falha.

## Jornada do primeiro dia

1. Entrar com GitHub, escolher um repositório e conferir as permissões concedidas.
2. Pedir “acompanhe a validação deste PR e avise quando o teste de instalação passar”. Em M1 o formulário guiado coleta o check e a revisão. Em M2 a conversa faz a mesma coisa em linguagem natural.
3. Conferir a interpretação. O cartão apresenta **entrega, prova esperada, permissões, prazo e teto**. O agente esclarece ambiguidades relevantes antes de ativar.
4. Fechar o navegador. Em espera, o serviço guarda uma condição e uma data de revisão. Não gasta com inferência em segundo plano.
5. Receber o resultado com link da execução, revisão e horário. Se o teste falhar, o Fio explica o bloqueio. Se houver permissão, tenta corrigi-lo dentro do limite e apresenta um PR em rascunho.
6. Abrir o histórico, conferir custo e pausar o objetivo, mudar seu escopo ou desconectar o repositório.

### Exemplo de objetivo aceito

> Prepare o beta do aplicativo. Valide a instalação em um ambiente limpo e a reabertura de uma conversa. Você pode abrir um PR em rascunho. Use até 30 unidades do meu saldo. Se precisar mudar a entrega, me consulte. Não publique.

| Campo persistido | Interpretação |
| --- | --- |
| Resultado | Rascunho de PR com os dois testes funcionais aprovados para a mesma revisão |
| Escopo | Apenas o repositório concedido e a dependência de leitura selecionada |
| Limite efetivo | Menor entre o teto restante do objetivo e o saldo disponível do período |
| Interrupção | Mudança de escopo, falta de permissão ou saldo, falha sem progresso, decisão vencida |
| Prova | SHA, ambiente, relatório e evidência visual quando o fluxo tem interface |

O prazo permanece em aberto quando a pessoa não o informar. Uma unidade do exemplo é uma hipótese de interface. A conversão em uso precisa estar definida antes da venda.

## O cenário que distingue o Fio

Considere dois repositórios fictícios, Aplicativo e Motor. O novo Motor oferece busca, mas o Aplicativo perde o histórico depois de reiniciar. A versão estável mantém o histórico. O Fio vincula a falha à revisão testada e pergunta se o beta pode sair sem a busca. A escolha vale para aquela entrega.

| Escolha | Efeito imediato | Quando a correção do Motor chega |
| --- | --- | --- |
| Aguardar a correção | Manter o beta em espera e acompanhar o sinal no Motor | Retestar o fluxo no Aplicativo e preparar a entrega com busca se a prova passar |
| Usar a versão estável | Validar a estável e preparar o beta sem busca | Conferir a correção, manter o beta atual e registrar a busca para o próximo |

Reiniciar o servidor, receber o mesmo sinal duas vezes ou ter um check verde de outra revisão não pode alterar a escolha. Um terceiro projeto sem vínculo não recebe conteúdo desses dois. O valor específico do Fio é preservar a decisão quando os fatos mudarem.

## Requisitos verificáveis

Os identificadores abaixo ligam o comportamento esperado às [issues](ROADMAP.md). P0 é necessário para lançar, P1 cobre melhorias planejadas e P2 identifica expansão condicionada à demanda.

| ID | Capacidade e critério essencial |
| --- | --- |
| R01 | Um checkout limpo reproduz o fluxo local com provedores simulados claramente identificados. |
| R02 | Cada pessoa acessa apenas os dados e objetos autorizados do seu espaço, inclusive após logout e reuso de conexão. |
| R03 | Uma confirmação durável sobrevive a reinício. Duplicatas não produzem novo efeito. Espera ociosa gera zero inferências. |
| R04 | Um objetivo pode ser criado, corrigido, priorizado, pausado, retomado e cancelado. Toda espera tem motivo e condição de saída. |
| R05 | Escolher capacidade usando medições reprodutíveis de carga e recuperação. Não prometer escala com base em cadastros. |
| R06 | O usuário concede e revoga repositórios. Eventos válidos e reconciliação mantêm o estado sincronizado. |
| R07 | Cada projeto mostra fatos, origem, revisão, próximo passo e atualidade. Dado ausente permanece desconhecido. |
| R08 | A experiência funciona em celular e desktop com apenas as três áreas principais. Reconectar não duplica mensagens. |
| R09 | O fluxo e o agente são avaliados com cenários controlados e integrações autorizadas, com resultados separados. |
| R10 | Antes de uma operação paga existe reserva suficiente. O usuário vê saldo, reservado, uso e motivo de bloqueio. |
| R11 | O modelo escolhido converte uma conversa em proposta editável. Só o serviço pode autorizar efeitos. |
| R12 | Fatos e preferências têm origem, alcance, validade e correção. Uma decisão pontual não vira regra permanente automaticamente. |
| R13 | Ação sensível exige permissão compatível com a revisão atual. Aprovação expirada ou revogada não tem efeito. |
| R14 | Uma dependência entre projetos do mesmo espaço acorda os objetivos certos, com as escolhas anteriores preservadas. |
| R15 | O agente avança trabalho elegível, agrupa alertas, respeita silêncio e avisa sobre risco ou perda de sinal. |
| R16 | Execução de código ocorre somente em microVM Firecracker/KVM exclusiva e descartável, com filesystem próprio, prazo, recursos limitados, cancelamento e descarte comprovado. Não há fallback para o host. |
| R17 | Uma alteração autorizada produz branch e PR em rascunho auditáveis. Uma repetição não gera outro PR. |
| R18 | Cada conclusão aponta para prova da revisão correta. Falha funcional, prova antiga ou ausente impedem sucesso. |
| R19 | Um ciclo limitado de correção tenta, retesta e para explicitamente quando faltar progresso, saldo ou permissão. |
| R20 | A pessoa conhece preço, franquia, renovação e efeitos do cancelamento antes da compra. Acesso depende de pagamento confirmado. |
| R21 | Renovação, mudança de plano, falha, atraso, estorno e cancelamento não duplicam créditos nem deixam acesso indevido. |
| R22 | A viabilidade de cada plano é testada com custos observados e limites revisáveis antes da venda. |
| R23 | A operação detecta falhas, protege dados, restaura backups e permite exportação, exclusão e reversão de versão. |
| R24 | Piloto e lançamento têm evidências de uso, custo, suporte, acessibilidade, testes e decisão explícita de liberação. |
| R25 | Integrações posteriores usam os mesmos limites de consentimento, identidade e gasto da web. |

## Níveis de autonomia

- **Acompanhar** é o padrão. Ler apenas fontes concedidas, atualizar o estado e notificar. A conta autoriza separadamente o envio de contexto relevante ao modelo.
- **Preparar** permite planejar, editar e testar em ambiente isolado com orçamento. A alteração fica privada.
- **Propor** permite escrever em branch dedicada e abrir rascunho quando repositório, ação e limites estiverem autorizados.

O usuário pode interromper novos passos a qualquer momento. O sistema sinaliza o que já saiu para um serviço externo e reconcilia o resultado. Não promete desfazer uma ação irreversível enviada. O piloto termina no rascunho. Merge, deploy em produção, publicação automática e gastos excedentes ficam fora.

## Entregas e limites

**Primeiro valor em M1.** Um objetivo em leitura é retomado por um evento real, mesmo com o navegador fechado. **Continuidade em M2.** A conversa passa a considerar vários projetos e decisões, com consumo limitado. **Beta funcional em M3.** O agente prova uma correção com testes, branch e rascunho. **M4 e M5.** Contratar, operar e cancelar com segurança, suporte e margem medida. M6 avalia canais adicionais.

Não fazem parte da primeira venda um editor de fluxos, agentes independentes por projeto, marketplace, orquestrador de equipes, kernel próprio de sistema operacional, vetores obrigatórios ou suporte universal a linguagens. Docker, Docker Compose, Docker Engine e Kubernetes também não fazem parte do produto. O piloto começa por um fluxo reproduzível em Linux com KVM e Firecracker. Outras plataformas exigem executores compatíveis e evidência própria. Se a virtualização estiver indisponível, a execução permanece bloqueada; nunca há fallback para código de cliente no host.

## Como saber se funciona

| Indicador | Definição e alvo inicial de validação |
| --- | --- |
| Ativação | Tempo entre login e primeiro objetivo ativo. Mediana até 10 min no piloto, com autorização disponível |
| Continuidade | Objetivos elegíveis retomados sem nova instrução sobre o total de sinais válidos. Meta inicial de 95% ou mais |
| Confiança | Nenhuma falsa conclusão, violação de orçamento, escrita sem permissão ou exposição entre contas no conjunto de liberação |
| Utilidade | Contar entregas com prova aceitas pelo usuário, intervenções por entrega e reaberturas em sete dias. Comparar com a primeira semana |
| Economia | Distribuição de custo por objetivo aceito e por espaço, incluindo falhas. Avaliar margem por plano e o cliente de uso intenso |

Metas são hipóteses do piloto. Publicar denominadores e amostra. Sem casos elegíveis, sinalizar falta de evidência. Preço, franquias, fornecedor final, data pública e nível de serviço dependem de validação. A [matriz de aceitação](docs/VALIDACAO.md) define o que impede o lançamento.
