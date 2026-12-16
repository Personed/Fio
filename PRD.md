# Fio · Requisitos do produto

**Versão 0.2 · 16 de dezembro de 2026 · Planejamento do piloto SaaS**

[Plano de execução](ROADMAP.md) · [Arquitetura](SDD.md) · [Desenvolvimento](AGENTS.md) · [Assinaturas](docs/ASSINATURAS.md) · [Validação](docs/VALIDACAO.md)

## A entrega que o cliente pediu

Uma pessoa mantém vários projetos de software, recebe relatos de clientes pelo WhatsApp e acompanha contribuições de pessoas e ferramentas como Devin. Ela precisa saber se o que foi combinado funciona na versão certa e quem ainda espera uma resposta. O Fio acompanha esse trabalho até a demonstração e registra o retorno de cada cliente.

O primeiro público são desenvolvedores independentes e pequenas software houses. Há um responsável por espaço no piloto, um agente e uma conversa interna. Um mesmo responsável pode atender vários clientes. Cada destinatário externo recebe apenas a prévia autorizada para ele. Pode responder sem abrir uma conta no GitHub ou contratar o Fio.

Uma **entrega** é o objetivo versionado que reúne o pedido, os critérios, as fontes, os limites, as decisões e as provas. Pode cobrir parte de uma issue ou envolver várias issues, PRs e repositórios. A mesma correção pode atender vários clientes. Cada entrega conserva seus próprios dados, compromissos, aceites e confirmações de implantação. Objetivos internos, como acompanhar um check, continuam possíveis sem cliente ou portal.

### Do pedido ao retorno

1. **Registrar.** O dono cola um relato na web. Com o canal habilitado, o Fio também recebe texto ou áudio, confirma o contato, propõe o projeto e permite corrigir a transcrição. Ambiguidade fica com o responsável.
2. **Combinar.** Mostrar resultado esperado, critérios editáveis, versão, fontes, destinatário, política de revisão, modelo escolhido pelo dono, teto e autonomia. Um áudio não concede autorização para gastar ou publicar.
3. **Acompanhar.** Associar PRs por critério. Comparar mudanças de pessoas e automações com PRD, SDD, regras do projeto e decisões anteriores. Indicar a origem de cada conclusão e o que ainda falta provar.
4. **Revisar.** Usar análise própria e, quando conectado, CodeRabbit. Manter autores, achados e resoluções separados. Uma revisão pulada ou ausente aparece mesmo se outra ferramenta tiver aprovado o PR.
5. **Corrigir.** Dentro do escopo autorizado, reproduzir a falha, aplicar alteração limitada em ambiente isolado e retestar. Apresentar diff e PR em rascunho. O serviço pode acompanhar um PR de terceiros sem escrever nele.
6. **Demonstrar.** Conferir a revisão efetiva do PR e as provas obrigatórias. O responsável vê resultado técnico, custo, pendências e o antes e depois. Revisa a mensagem exata, a mídia, o ambiente e o destinatário antes de aprovar um envio.
7. **Ouvir o cliente.** A prévia restrita oferece “Está como pedi” e “Ainda acontece”. A primeira resposta registra o aceite daquela versão. A segunda retoma a mesma entrega, preservando provas, limites e histórico. Um novo relato após o aceite também pode reabri-la.
8. **Confirmar a versão.** O responsável publica por seu fluxo normal. O Fio observa a implantação autorizada e prepara retornos individualizados. Se a versão for revertida, invalida confirmações pendentes e avisa o dono.

### O que cada pessoa pode ver e decidir

| Pessoa | Informações disponíveis | Ações |
| --- | --- | --- |
| Responsável | Todas as entregas do seu espaço, fontes permitidas, custo, evidências e decisões | Definir escopo e modelo, contestar um achado, pausar, delegar correção, revisar e autorizar um envio |
| Cliente verificado | Só a prévia destinada a ele, com versão, ambiente, explicação e mídia saneada | Aceitar a versão apresentada ou descrever o problema persistente |
| Contribuidor no GitHub | O que as permissões do próprio repositório permitem | Trabalhar em PRs sem obter acesso automático à conversa ou aos dados do cliente |

## Experiência de uso

| Área interna | Pergunta que resolve | Comportamento |
| --- | --- | --- |
| Conversa | O que ficou combinado? | Um bloco por entrega atualiza critérios, provas e próxima ação no lugar. O usuário corrige a interpretação e pode interromper a execução |
| Projetos | O que avançou e quem aguarda retorno? | Mostrar cliente, projeto, revisões, dependências, riscos, última sincronização, próximos passos e responsável |
| Decisões | O que depende de mim? | Reunir exceções, conflitos de escopo, custo, destinatário e consentimento. Apresentar alternativas e efeitos da recusa |

Conta, assinatura e preferências ficam no menu da conta. Na conversa, deixar o escopo ativo visível antes de uma ação. O portal externo é separado das três áreas. A interface usa componentes do produto, linguagem pt-BR localizável, movimento reduzido, teclado, foco visível e descrições de mídia. Exibir carregamento, erro, acesso expirado, estado vazio e conexão interrompida. Nenhuma informação essencial depende apenas da cor.

## Caso de aceite do piloto

> “Mudei o orçamento sem sinal. Quando voltei, o valor tinha sumido. Outra pessoa também estava editando.”

O Fio pergunta qual regra usar quando duas pessoas mudam o mesmo campo. O dono escolhe mostrar o conflito e deixar uma pessoa decidir. Essa escolha vale para a entrega atual. Um PR que salva apenas a última gravação diverge do combinado mesmo com CI verde.

| Critério | Exercício | Prova mínima |
| --- | --- | --- |
| C1 · Persistência offline | Mudar R$ 850 para R$ 920, fechar e reabrir sem rede | Asserção de R$ 920 após reabrir e demonstração |
| C2 · Reconexão | Repetir o envio e a confirmação | Uma única mutação efetiva observada no servidor |
| C3 · Campos diferentes | Duas sessões alteram valor e prazo em paralelo | Ambas convergem para os dois valores esperados |
| C4 · Mesmo campo | Alterar o valor nas duas sessões | Conflito visível e escolha explícita refletida nas duas sessões |

São dados sintéticos para o piloto. Os [casos de validação](docs/VALIDACAO.md) distinguem os recortes históricos das simulações. Se apenas C1 e C2 forem comprovados, o Fio apresenta “2 de 4 critérios comprovados” e explica C3 e C4. Não calcula um percentual geral de maturidade a partir de commits ou linhas.

### Quatro perguntas independentes

| Pergunta | Condição observável |
| --- | --- |
| Posso preparar o PR? | Caso reproduzido, árvore candidata testada e ação de escrita em rascunho autorizada |
| Posso demonstrar a entrega? | Critérios obrigatórios, revisão prevista, achados impeditivos tratados e mídia válida para a combinação atual de versões |
| O cliente aceitou? | Resposta autenticada da pessoa certa sobre a versão apresentada. Recebimento e leitura da mensagem não bastam |
| Está em produção? | Fonte de implantação confiável confirma versão, ambiente e destinatário. Um merge ou aceite isolado não confirma publicação |

Uma alteração de código ou de critério conserva o histórico, invalida as provas incompatíveis e retira de circulação prévias desatualizadas. Uma versão já aceita continua identificável. A próxima precisa de novo aceite se for apresentada ao cliente.

## Continuidade entre projetos

Considere dois repositórios fictícios, Aplicativo e Motor. O novo Motor oferece busca, mas o Aplicativo perde o histórico depois de reiniciar. A versão estável mantém o histórico. O Fio vincula a falha à revisão testada e pergunta se o beta pode sair sem a busca. A escolha vale para aquela entrega.

| Escolha | Efeito imediato | Quando a correção do Motor chega |
| --- | --- | --- |
| Aguardar a correção | Manter o beta em espera e acompanhar o sinal no Motor | Retestar o fluxo no Aplicativo e preparar a entrega com busca se a prova passar |
| Usar a versão estável | Validar a estável e preparar o beta sem busca | Conferir a correção, manter o beta atual e registrar a busca para o próximo |

Reiniciar o servidor, receber o mesmo sinal duas vezes ou ter um check verde de outra revisão não pode alterar a escolha. Um terceiro projeto sem vínculo não recebe conteúdo desses dois. O valor específico do Fio é preservar a decisão quando os fatos mudarem.

## Requisitos verificáveis

A tabela associa o comportamento esperado às tarefas estáveis do [roteiro](ROADMAP.md). R25 também cobre a pesquisa opcional F47. Todos os demais itens pertencem ao piloto ou à liberação paga.

### Fundação, autonomia e SaaS

| ID | Resultado exigido | Tarefas |
| --- | --- | --- |
| R01 | Um checkout limpo reproduz o fluxo portátil com PostgreSQL nativo, sem Docker. Simulações e provas em KVM são identificadas separadamente. | F01 |
| R02 | Conteúdo, busca, sessões, fila, mídia e links respeitam o espaço e o destinatário, inclusive após revogação e reuso de conexão. | F02, F03 |
| R03 | Uma confirmação durável sobrevive a reinício. Duplicatas não produzem novo efeito. Espera ociosa gera zero inferências. | F04, F11 |
| R04 | Um objetivo pode ser criado, corrigido, priorizado, pausado, retomado e cancelado. Toda espera tem motivo e condição de saída. | F05, F10 |
| R05 | Escolher capacidade usando medições reprodutíveis de carga e recuperação. Não prometer escala com base em cadastros. | F06, F40 |
| R06 | O usuário concede e revoga repositórios. Eventos válidos e reconciliação mantêm o estado sincronizado. | F07, F08 |
| R07 | Cada projeto mostra fatos, origem, revisão, próximo passo e atualidade. Dado ausente permanece desconhecido. | F09 |
| R08 | A experiência funciona em celular e desktop com apenas as três áreas principais. Reconectar não duplica mensagens. | F12 |
| R09 | O fluxo e o agente são avaliados com cenários controlados e integrações autorizadas, com resultados separados. | F13, F22, F29 |
| R10 | Antes de uma operação paga existe reserva suficiente. O usuário vê saldo, reservado, uso e motivo de bloqueio. | F14, F33 |
| R11 | O modelo escolhido converte uma conversa em proposta editável. Só o serviço pode autorizar efeitos. | F15, F17 |
| R12 | Fatos e preferências têm origem, alcance, validade e correção. Uma decisão pontual não vira regra permanente automaticamente. | F16 |
| R13 | Ação sensível exige permissão compatível com a revisão atual. Aprovação expirada ou revogada não tem efeito. | F18, F19 |
| R14 | Uma dependência entre projetos do mesmo espaço acorda os objetivos certos, com as escolhas anteriores preservadas. | F20 |
| R15 | O agente avança trabalho elegível, agrupa alertas, respeita silêncio e avisa sobre risco ou perda de sinal. | F21 |
| R16 | Código de projetos e agente ativo usam microVMs Firecracker/KVM exclusivas e descartáveis, separadas por execução e finalidade. Sem execução alternativa no host. | F23, F24 |
| R17 | Uma alteração autorizada produz branch e PR em rascunho auditáveis. Uma repetição não gera outro PR. | F25 |
| R18 | Cada conclusão aponta para prova da revisão correta. Falha funcional, prova antiga ou ausente impedem sucesso. | F26, F27 |
| R19 | Um ciclo limitado de correção tenta, retesta e para explicitamente quando faltar progresso, saldo ou permissão. | F28 |
| R20 | A pessoa conhece preço, franquia, renovação e efeitos do cancelamento antes da compra. Acesso depende de pagamento confirmado. | F30, F31 |
| R21 | Renovação, mudança de plano, falha, atraso, estorno e cancelamento não duplicam créditos nem deixam acesso indevido. | F32, F34 |
| R22 | A viabilidade de cada plano é testada com custos observados e limites revisáveis antes da venda. | F35, F42 |
| R23 | A operação detecta falhas, protege dados, restaura backups e permite exportação, exclusão e reversão de versão. | F36, F37, F38, F39 |
| R24 | Piloto e lançamento têm evidências de uso, custo, suporte, acessibilidade, testes e decisão explícita de liberação. | F41, F43, F44 |
| R25 | WhatsApp e MCP respeitam identidade, consentimento, ações permitidas e gasto do espaço. Consulta do dono exige vínculo verificado. Expansão de equipe depende de validação posterior. | F46, F45, F47 |

### Pedido, análise e revisão

| ID | Resultado exigido | Tarefas |
| --- | --- | --- |
| R26 | Cada entrega admite pedido colado, cliente opcional, projeto autorizado e vínculos por critério a várias issues, PRs e versões. Corrigir um vínculo preserva o histórico. | F48 |
| R27 | Um bloco interativo atualizado por versão mostra pendências, fontes e ações permitidas. A projeção destinada ao cliente omite dados internos. | F49 |
| R28 | O runtime ativo do agente roda somente em Firecracker/KVM. Esperar custa zero inferências e não mantém VM dedicada. Sem KVM, o controle preserva o pedido e indica o motivo. | F50 |
| R29 | O Fio confronta o diff com critérios e fontes versionadas. Explica cobertura parcial, regressão e desvio de escopo sem inferir progresso pelo volume de mudanças. | F51 |
| R30 | A política de revisão é visível por projeto e entrega. Um parecer ignorado, indisponível ou de outra revisão não satisfaz exigência de CodeRabbit. | F52 |
| R31 | O revisor próprio correlaciona diff, testes e decisões. Cada apontamento tem origem, localização, impacto, tratamento e nova verificação. | F53 |
| R32 | Solicitar revisão é um efeito independente e autorizado para PR aberto elegível. Mudança de SHA, recusa ou resultado incerto impedem novo despacho automático. | F54 |

### Teste, demonstração e cliente

| ID | Resultado exigido | Tarefas |
| --- | --- | --- |
| R33 | A comparação antes e depois usa asserções, dados sintéticos e gravações ligadas à revisão. O caso de referência cobre quatro critérios de edição offline. | F55 |
| R34 | Somente fontes confiáveis e autorizadas podem fornecer provas reutilizáveis. Sem origem, versão, ambiente, asserção ou acesso, falta comprovação. | F56 |
| R35 | A prévia exibe apenas comportamento combinado, ambiente, versão e mídia aprovada. O responsável confere o texto e a comparação antes e depois. | F57 |
| R36 | O portal verifica o destinatário e a versão, expira e revoga sessões e mídia. Um link encaminhado por si só não concede acesso. | F58 |
| R37 | “Está como pedi” vale exclusivamente para a prévia apresentada. “Ainda acontece” retoma a mesma entrega preservando histórico, orçamento e controle de publicação. | F59 |
| R38 | O Fio observa a implantação independente do aceite. Só informa publicação quando ambiente, versão e resultado correspondem ao destinatário. Uma reversão atualiza a situação. | F60 |

### WhatsApp e homologação

| ID | Resultado exigido | Tarefas |
| --- | --- | --- |
| R39 | O ingresso pelo WhatsApp é verificado, deduplicado e vinculado ao cliente certo. Mídia permanece privada. Ambiguidade aguarda decisão do dono. | F61 |
| R40 | Um áudio pode originar transcrição revisável, critérios e identificação de ambiguidades. O responsável corrige a interpretação antes de ativar efeitos. | F62 |
| R41 | Somente a mensagem e a demonstração aprovadas para o contato atual podem sair. Resposta técnica ou leitura do WhatsApp não constitui aceite. | F63 |
| R42 | Uma execução rastreável em ambiente de teste liga pedido, escopo, revisão, correção, demonstração, retorno, versão observada e custo, com controle negativo em cada fronteira. | F64 |

## Níveis de autonomia

- **Acompanhar** é o padrão. Ler apenas fontes concedidas, atualizar o estado e notificar. A conta autoriza separadamente o envio de contexto relevante ao modelo.
- **Preparar** permite planejar, editar e testar em ambiente isolado com orçamento. A alteração fica privada.
- **Propor** permite escrever em branch dedicada e abrir rascunho quando repositório, ação e limites estiverem autorizados.


**Solicitar revisão e enviar ao cliente** são autorizações distintas, sempre limitadas a ação, versão, custo e destinatário. O responsável pode interromper novos passos a qualquer momento. O Fio concilia efeitos já enviados e sinaliza resultados incertos. O aceite externo nunca concede permissões internas.

## Recorte da primeira venda

M1 precisa funcionar com texto colado e GitHub em leitura. M2 adiciona modelo escolhido, memória, revisão própria e CodeRabbit conectado pela equipe. M3 inclui execução real em Linux, testes de navegador, correções em rascunho, prévia privada, WhatsApp e aceite. M4 e M5 cobrem assinatura, medição e piloto. M6 pesquisa colaboração entre membros internos.

A equipe pode operar sem contratar CodeRabbit se não exigir essa revisão. Se exigir, indisponibilidade mantém o critério pendente. O avanço do revisor próprio é medido com e sem integração. No piloto, o Fio não faz merge, deploy ou publicação de código de clientes, nem muda o modelo por conta própria. Não há editor de fluxos, marketplace, agentes autônomos por projeto ou suporte universal a plataformas.

## Como saber se funciona

| Indicador | Definição para o piloto |
| --- | --- |
| Ativação | Mediana até dez minutos entre login e primeira entrega em acompanhamento, com acesso disponível |
| Continuidade | Pelo menos 95% de objetivos elegíveis retomados sem nova instrução sobre sinais válidos. Registrar falhas e respectivas causas |
| Confiança | Zero conclusões falsas, gastos indevidos, ações não autorizadas ou exposições entre espaços e clientes no conjunto de liberação |
| Utilidade | Consultas manuais por entrega, tempo até a primeira resposta verificável, textos corrigidos, aceites sem reunião e reaberturas até sete dias |
| Revisão | Achados úteis, omissões, falsos positivos, retestes e custo por versão com e sem CodeRabbit, contra os mesmos casos rotulados |
| Economia | Custo total por entrega aceita e por espaço, margem no uso intenso e primeira renovação elegível efetivamente paga |

Amostra inicial proposta de três profissionais com cinco casos anteriores e cinco novos por pessoa. Exibir denominador, duração, desistências e incerteza. Amostra nula é inconclusiva. Metas, preços e franquias permanecem hipóteses até a [validação](docs/VALIDACAO.md).
