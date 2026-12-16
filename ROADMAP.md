# Plano de entrega do Fio

[Issue central](https://github.com/Personed/Fio/issues/1) · [Marcos no GitHub](https://github.com/Personed/Fio/milestones) · [Produto](PRD.md) · [SDD](SDD.md) · [Instruções](AGENTS.md) · [Validação](docs/VALIDACAO.md)

**Comece em [#2](https://github.com/Personed/Fio/issues/2).** São 64 tarefas, das quais 63 P0 compõem o caminho até a liberação e a revisão de sete dias. Só F47 · [#48](https://github.com/Personed/Fio/issues/48) é P2. A issue central organiza o plano e não entra nessa contagem. Acompanhe andamento, decisões e provas nas issues. A numeração Fxx é estável e não define a ordem técnica.

## Como executar

As tabelas estão em ordem de dependência. Uma tarefa pode avançar quando suas dependências explícitas estiverem satisfeitas. O marco agrupa o resultado e não impede trabalho independente. Se faltar credencial ou KVM, continue nos contratos portáteis e nas demais tarefas elegíveis, mantendo a prova real identificada como pendente. Não reduza o critério de lançamento para compensar uma integração indisponível.

- **Base.** Após F01, domínio e persistência podem avançar em paralelo. F06 mede o controle e uma VM mínima. O ensaio de capacidade não precisa esperar o orquestrador final.
- **Leitura.** F48 e F49 entram antes da primeira prova de F13. A pessoa cola o pedido, confirma o vínculo e vê uma resposta privada sem gasto de modelo.
- **Agente.** F23 passa para M2. F50 prepara a microVM do agente antes da primeira inferência real de F15. A leitura de CodeRabbit em F46 entra em M2 e o pedido de revisão em F54 entra em M3.
- **Código.** F24 isola os trabalhos de projeto. F27 avalia a árvore candidata antes de F25 escrever o PR. Depois do PR, F27 exige revisão, checks e provas da versão remota antes de liberar a demonstração.
- **Clientes.** F45 integra o WhatsApp ao piloto. Provar primeiro o caminho manual de F48 e a projeção privada de F49. O portal de F58 e o aceite de F59 ficam disponíveis para clientes externos sem a expansão de equipe.
- **Venda.** O catálogo pode avançar com as permissões e reservas. A viabilidade inclui a jornada completa e o custo das tentativas. F64 precede a auditoria final de F41 e o piloto F42.

## Marcos

| Marco | Prioridade | Tarefas | Resultado esperado |
| --- | --- | --- | --- |
| [M0 · Base enxuta](https://github.com/Personed/Fio/milestone/1) | P0 | 6 | Subir o serviço e PostgreSQL nativos, provar separação entre contas e medir o custo do controle e de uma microVM. |
| [M1 · Primeiro objetivo](https://github.com/Personed/Fio/milestone/2) | P0 | 9 | Colar um pedido, conferir critérios e acompanhar PRs e checks com a aba fechada. O retorno ao cliente é um rascunho privado. |
| [M2 · Agente e continuidade](https://github.com/Personed/Fio/milestone/3) | P0 | 15 | Executar o agente em Firecracker, lembrar decisões, confrontar o diff com o plano e consultar a revisão do CodeRabbit por commit. |
| [M3 · Execução verificável](https://github.com/Personed/Fio/milestone/4) | P0 | 17 | Reproduzir e corrigir o problema, abrir rascunho e demonstrar a versão ao cliente. Receber áudio, obter aceite ou retomar o caso pelo mesmo histórico. |
| [M4 · Planos e assinaturas](https://github.com/Personed/Fio/milestone/5) | P0 | 6 | Exercitar assinatura em teste e medir o custo completo por entrega aceita, incluindo mídia, revisão e comunicação. |
| [M5 · Piloto e lançamento](https://github.com/Personed/Fio/milestone/6) | P0 | 10 | Validar o percurso em contas de teste, ensaiar recuperação, medir o piloto e acompanhar o lançamento autorizado por sete dias. |
| [M6 · Expansão](https://github.com/Personed/Fio/milestone/7) | P2 | 1 | Investigar colaboração entre vários membros do espaço mantendo um agente. O cliente do portal já é atendido em M3. |

## Demonstrações que orientam a implementação

| Tarefa | Prova de saída |
| --- | --- |
| F13 · [#14](https://github.com/Personed/Fio/issues/14) | Pedido colado, dois PRs, evento real com a aba fechada, cobertura por critério e rascunho privado. |
| F22 · [#23](https://github.com/Personed/Fio/issues/23) | Política, memória, revisão própria, integração com CodeRabbit e retomada sem troca de modelo. |
| F29 · [#30](https://github.com/Personed/Fio/issues/30) | Falha reproduzida, provas antes e depois, microVMs descartadas e único PR de teste em rascunho. |
| F59 · [#60](https://github.com/Personed/Fio/issues/60) | Cliente verificado aceita ou reabre a mesma entrega. Resposta de uma versão anterior não autoriza a nova. |
| F63 · [#64](https://github.com/Personed/Fio/issues/64) | Mensagem autorizada, recibos reconciliados e versão apresentada em portal restrito. |
| F35 · [#36](https://github.com/Personed/Fio/issues/36) | Assinatura em homologação e custos de sucesso, falha, comunicação e retrabalho conciliados. |
| F64 · [#65](https://github.com/Personed/Fio/issues/65) | Áudio até aceite e reabertura com integração real, duas contas, versão observada e reversão. |
| F42 · [#43](https://github.com/Personed/Fio/issues/43) | Comparação com trabalho anterior, custos e resultados do piloto com profissionais. |
| F44 · [#45](https://github.com/Personed/Fio/issues/45) | Decisão de liberar ou adiar, implantação controlada do Fio, revisão após 24 horas e sete dias. |

## Dependências por tarefa

Na coluna de cenários, cada tarefa comprova a sua parte do teste. O percurso completo é repetido na homologação. Rxx remete ao [PRD](PRD.md). Vxx remete à [matriz de validação](docs/VALIDACAO.md).

### M0 · Base enxuta

| Código | Issue | Requisito | Cenários | Depende de |
| --- | --- | --- | --- | --- |
| F01 | [#2 Inicializar Rust, web, CI e ambiente sem Docker com um cenário reproduzível](https://github.com/Personed/Fio/issues/2) | R01 | V01, V24 | Início |
| F02 | [#3 Persistir contas, projetos e objetivos com isolamento por espaço](https://github.com/Personed/Fio/issues/3) | R02 | V01, V02, V22 | [#2](https://github.com/Personed/Fio/issues/2) |
| F03 | [#4 Criar login, sessão e espaço pessoal](https://github.com/Personed/Fio/issues/4) | R02 | V02, V32 | [#3](https://github.com/Personed/Fio/issues/3) |
| F04 | [#5 Entregar fila durável, agenda e caixa de saída transacional](https://github.com/Personed/Fio/issues/5) | R03 | V03, V37 | [#3](https://github.com/Personed/Fio/issues/3) |
| F05 | [#6 Modelar estados independentes da entrega, do aceite e da publicação](https://github.com/Personed/Fio/issues/6) | R04 | V03, V23, V33 | [#2](https://github.com/Personed/Fio/issues/2) |
| F06 | [#7 Medir controle e PostgreSQL em 1 e 2 GiB e o custo separado de Firecracker](https://github.com/Personed/Fio/issues/7) | R05 | V04, V24 | [#3](https://github.com/Personed/Fio/issues/3), [#5](https://github.com/Personed/Fio/issues/5) |

### M1 · Primeiro objetivo

| Código | Issue | Requisito | Cenários | Depende de |
| --- | --- | --- | --- | --- |
| F07 | [#8 Conectar uma GitHub App aos repositórios escolhidos](https://github.com/Personed/Fio/issues/8) | R06 | V05, V22 | [#4](https://github.com/Personed/Fio/issues/4) |
| F08 | [#9 Receber webhooks do GitHub e recuperar eventos ausentes](https://github.com/Personed/Fio/issues/9) | R06 | V03, V05, V26, V34 | [#5](https://github.com/Personed/Fio/issues/5), [#8](https://github.com/Personed/Fio/issues/8) |
| F09 | [#10 Relacionar issues, PRs, revisões, checks e fontes por projeto](https://github.com/Personed/Fio/issues/10) | R07 | V05, V22, V25 | [#8](https://github.com/Personed/Fio/issues/8), [#9](https://github.com/Personed/Fio/issues/9) |
| F10 | [#11 Criar objetivos versionados e condições de retomada](https://github.com/Personed/Fio/issues/11) | R04 | V06, V22 | [#3](https://github.com/Personed/Fio/issues/3), [#5](https://github.com/Personed/Fio/issues/5), [#6](https://github.com/Personed/Fio/issues/6) |
| F11 | [#12 Retomar um objetivo com um check do GitHub](https://github.com/Personed/Fio/issues/12) | R03 | V03, V06, V30 | [#9](https://github.com/Personed/Fio/issues/9), [#10](https://github.com/Personed/Fio/issues/10), [#11](https://github.com/Personed/Fio/issues/11) |
| F12 | [#13 Entregar a primeira experiência de Conversa, Projetos e Decisões](https://github.com/Personed/Fio/issues/13) | R08 | V06, V20, V23 | [#4](https://github.com/Personed/Fio/issues/4), [#10](https://github.com/Personed/Fio/issues/10), [#11](https://github.com/Personed/Fio/issues/11) |
| F48 | [#49 Vincular pedido, cliente, critérios e múltiplos PRs à mesma entrega](https://github.com/Personed/Fio/issues/49) | R26 | V22 | [#10](https://github.com/Personed/Fio/issues/10), [#11](https://github.com/Personed/Fio/issues/11) |
| F49 | [#50 Mostrar um bloco de entrega atualizado na conversa e uma resposta privada](https://github.com/Personed/Fio/issues/50) | R27 | V23 | [#13](https://github.com/Personed/Fio/issues/13), [#49](https://github.com/Personed/Fio/issues/49) |
| F13 | [#14 Validar do pedido colado ao rascunho privado com GitHub real](https://github.com/Personed/Fio/issues/14) | R09 | V06, V22, V23 | [#12](https://github.com/Personed/Fio/issues/12), [#13](https://github.com/Personed/Fio/issues/13), [#50](https://github.com/Personed/Fio/issues/50) |

### M2 · Agente e continuidade

| Código | Issue | Requisito | Cenários | Depende de |
| --- | --- | --- | --- | --- |
| F14 | [#15 Reservar, liquidar e reconciliar custos por objetivo](https://github.com/Personed/Fio/issues/15) | R10 | V07, V36, V37 | [#3](https://github.com/Personed/Fio/issues/3), [#5](https://github.com/Personed/Fio/issues/5), [#11](https://github.com/Personed/Fio/issues/11) |
| F16 | [#17 Implementar memória rastreável por projeto e decisão](https://github.com/Personed/Fio/issues/17) | R12 | V09, V25, V34 | [#3](https://github.com/Personed/Fio/issues/3), [#10](https://github.com/Personed/Fio/issues/10), [#11](https://github.com/Personed/Fio/issues/11) |
| F18 | [#19 Centralizar políticas de ferramentas e permissões revogáveis](https://github.com/Personed/Fio/issues/19) | R13 | V02, V08, V10, V37 | [#4](https://github.com/Personed/Fio/issues/4), [#8](https://github.com/Personed/Fio/issues/8), [#11](https://github.com/Personed/Fio/issues/11), [#15](https://github.com/Personed/Fio/issues/15) |
| F23 | [#24 Definir o contrato entre controle, orquestrador e microVM Firecracker](https://github.com/Personed/Fio/issues/24) | R16 | V12, V24 | [#15](https://github.com/Personed/Fio/issues/15), [#19](https://github.com/Personed/Fio/issues/19) |
| F50 | [#51 Executar o agente ativo em Firecracker e liberar a microVM ao aguardar](https://github.com/Personed/Fio/issues/51) | R28 | V12, V24 | [#7](https://github.com/Personed/Fio/issues/7), [#24](https://github.com/Personed/Fio/issues/24) |
| F15 | [#16 Integrar um modelo substituível com saída estruturada](https://github.com/Personed/Fio/issues/16) | R11 | V08, V24, V36 | [#15](https://github.com/Personed/Fio/issues/15), [#51](https://github.com/Personed/Fio/issues/51) |
| F17 | [#18 Converter uma conversa em plano e próximo passo](https://github.com/Personed/Fio/issues/18) | R11 | V08, V22, V25 | [#6](https://github.com/Personed/Fio/issues/6), [#12](https://github.com/Personed/Fio/issues/12), [#16](https://github.com/Personed/Fio/issues/16), [#17](https://github.com/Personed/Fio/issues/17), [#49](https://github.com/Personed/Fio/issues/49), [#50](https://github.com/Personed/Fio/issues/50) |
| F19 | [#20 Entregar decisões humanas com validade, custo e impacto](https://github.com/Personed/Fio/issues/20) | R13 | V10, V33, V37 | [#13](https://github.com/Personed/Fio/issues/13), [#18](https://github.com/Personed/Fio/issues/18), [#19](https://github.com/Personed/Fio/issues/19) |
| F20 | [#21 Retomar entregas entre projetos sem perder a escolha do dono](https://github.com/Personed/Fio/issues/21) | R14 | V09, V11, V34 | [#12](https://github.com/Personed/Fio/issues/12), [#17](https://github.com/Personed/Fio/issues/17), [#20](https://github.com/Personed/Fio/issues/20) |
| F21 | [#22 Priorizar entregas e agrupar rotinas, alertas e resumos por projeto](https://github.com/Personed/Fio/issues/22) | R15 | V03, V11, V23 | [#5](https://github.com/Personed/Fio/issues/5), [#13](https://github.com/Personed/Fio/issues/13), [#18](https://github.com/Personed/Fio/issues/18), [#20](https://github.com/Personed/Fio/issues/20) |
| F46 | [#47 Integrar CodeRabbit via MCP com permissões de leitura por projeto](https://github.com/Personed/Fio/issues/47) | R25 | V08, V26, V28 | [#10](https://github.com/Personed/Fio/issues/10), [#15](https://github.com/Personed/Fio/issues/15), [#19](https://github.com/Personed/Fio/issues/19) |
| F51 | [#52 Conferir mudanças de humanos e do Devin contra PRD, SDD e decisões](https://github.com/Personed/Fio/issues/52) | R29 | V09, V23, V25 | [#18](https://github.com/Personed/Fio/issues/18), [#19](https://github.com/Personed/Fio/issues/19), [#49](https://github.com/Personed/Fio/issues/49), [#50](https://github.com/Personed/Fio/issues/50) |
| F52 | [#53 Ler o estado real da revisão do CodeRabbit para cada commit](https://github.com/Personed/Fio/issues/53) | R30 | V05, V26 | [#10](https://github.com/Personed/Fio/issues/10), [#47](https://github.com/Personed/Fio/issues/47), [#49](https://github.com/Personed/Fio/issues/49) |
| F53 | [#54 Construir a revisão própria do Fio e acompanhar cada apontamento](https://github.com/Personed/Fio/issues/54) | R31 | V25, V26, V27 | [#17](https://github.com/Personed/Fio/issues/17), [#20](https://github.com/Personed/Fio/issues/20), [#52](https://github.com/Personed/Fio/issues/52), [#53](https://github.com/Personed/Fio/issues/53) |
| F22 | [#23 Medir continuidade, precisão e custo do agente](https://github.com/Personed/Fio/issues/23) | R09 | V08, V09, V10, V11, V25, V26, V27 | [#14](https://github.com/Personed/Fio/issues/14), [#18](https://github.com/Personed/Fio/issues/18), [#19](https://github.com/Personed/Fio/issues/19), [#20](https://github.com/Personed/Fio/issues/20), [#21](https://github.com/Personed/Fio/issues/21), [#22](https://github.com/Personed/Fio/issues/22), [#54](https://github.com/Personed/Fio/issues/54) |

### M3 · Execução verificável

| Código | Issue | Requisito | Cenários | Depende de |
| --- | --- | --- | --- | --- |
| F24 | [#25 Executar builds e testes de projeto em microVMs Firecracker descartáveis](https://github.com/Personed/Fio/issues/25) | R16 | V12, V24, V29 | [#24](https://github.com/Personed/Fio/issues/24), [#51](https://github.com/Personed/Fio/issues/51) |
| F26 | [#27 Guardar e apresentar evidências por revisão](https://github.com/Personed/Fio/issues/27) | R18 | V02, V13, V29, V30 | [#3](https://github.com/Personed/Fio/issues/3), [#13](https://github.com/Personed/Fio/issues/13), [#24](https://github.com/Personed/Fio/issues/24) |
| F55 | [#56 Gravar testes Playwright antes e depois em duas sessões isoladas](https://github.com/Personed/Fio/issues/56) | R33 | V12, V13, V29 | [#25](https://github.com/Personed/Fio/issues/25), [#27](https://github.com/Personed/Fio/issues/27), [#49](https://github.com/Personed/Fio/issues/49) |
| F56 | [#57 Validar e reutilizar provas de CI e CodeRabbit Verify](https://github.com/Personed/Fio/issues/57) | R34 | V13, V26, V30 | [#27](https://github.com/Personed/Fio/issues/27), [#49](https://github.com/Personed/Fio/issues/49), [#53](https://github.com/Personed/Fio/issues/53) |
| F27 | [#28 Confrontar critérios, revisões e provas antes do PR e da demonstração](https://github.com/Personed/Fio/issues/28) | R18 | V13, V25, V26, V27, V29, V30 | [#10](https://github.com/Personed/Fio/issues/10), [#25](https://github.com/Personed/Fio/issues/25), [#27](https://github.com/Personed/Fio/issues/27), [#54](https://github.com/Personed/Fio/issues/54), [#56](https://github.com/Personed/Fio/issues/56), [#57](https://github.com/Personed/Fio/issues/57) |
| F28 | [#29 Implementar ciclo limitado de correção e reteste](https://github.com/Personed/Fio/issues/29) | R19 | V13, V14, V27, V29 | [#18](https://github.com/Personed/Fio/issues/18), [#20](https://github.com/Personed/Fio/issues/20), [#25](https://github.com/Personed/Fio/issues/25), [#28](https://github.com/Personed/Fio/issues/28) |
| F25 | [#26 Preparar branch, commit e pull request em rascunho](https://github.com/Personed/Fio/issues/26) | R17 | V14, V28 | [#8](https://github.com/Personed/Fio/issues/8), [#19](https://github.com/Personed/Fio/issues/19), [#20](https://github.com/Personed/Fio/issues/20), [#24](https://github.com/Personed/Fio/issues/24), [#25](https://github.com/Personed/Fio/issues/25), [#28](https://github.com/Personed/Fio/issues/28) |
| F54 | [#55 Solicitar uma revisão do CodeRabbit com autorização e reconciliação](https://github.com/Personed/Fio/issues/55) | R32 | V07, V10, V28 | [#20](https://github.com/Personed/Fio/issues/20), [#53](https://github.com/Personed/Fio/issues/53), [#54](https://github.com/Personed/Fio/issues/54) |
| F29 | [#30 Provar a entrega de ponta a ponta até o PR com Firecracker real](https://github.com/Personed/Fio/issues/30) | R09 | V12, V13, V14, V28, V29, V30 | [#23](https://github.com/Personed/Fio/issues/23), [#26](https://github.com/Personed/Fio/issues/26), [#28](https://github.com/Personed/Fio/issues/28), [#29](https://github.com/Personed/Fio/issues/29), [#55](https://github.com/Personed/Fio/issues/55) |
| F57 | [#58 Preparar uma demonstração privada em linguagem do cliente](https://github.com/Personed/Fio/issues/58) | R35 | V13, V20, V31 | [#28](https://github.com/Personed/Fio/issues/28), [#50](https://github.com/Personed/Fio/issues/50), [#56](https://github.com/Personed/Fio/issues/56) |
| F58 | [#59 Proteger o portal de demonstração por cliente e versão](https://github.com/Personed/Fio/issues/59) | R36 | V02, V18, V20, V32 | [#4](https://github.com/Personed/Fio/issues/4), [#19](https://github.com/Personed/Fio/issues/19), [#58](https://github.com/Personed/Fio/issues/58) |
| F59 | [#60 Registrar aceite ou reabrir a entrega com o relato do cliente](https://github.com/Personed/Fio/issues/60) | R37 | V03, V10, V33 | [#20](https://github.com/Personed/Fio/issues/20), [#59](https://github.com/Personed/Fio/issues/59) |
| F60 | [#61 Conciliar a versão implantada e os retornos devidos por cliente](https://github.com/Personed/Fio/issues/61) | R38 | V11, V33, V34 | [#10](https://github.com/Personed/Fio/issues/10), [#21](https://github.com/Personed/Fio/issues/21), [#22](https://github.com/Personed/Fio/issues/22), [#60](https://github.com/Personed/Fio/issues/60) |
| F45 | [#46 Conectar WhatsApp e entregar consultas e alertas do responsável](https://github.com/Personed/Fio/issues/46) | R25 | V03, V10, V35, V37 | [#19](https://github.com/Personed/Fio/issues/19), [#20](https://github.com/Personed/Fio/issues/20), [#22](https://github.com/Personed/Fio/issues/22), [#50](https://github.com/Personed/Fio/issues/50) |
| F61 | [#62 Receber textos e áudios do WhatsApp e identificar o pedido](https://github.com/Personed/Fio/issues/62) | R39 | V02, V03, V18, V35 | [#46](https://github.com/Personed/Fio/issues/46), [#49](https://github.com/Personed/Fio/issues/49) |
| F62 | [#63 Transcrever o áudio e confirmar o combinado com o responsável](https://github.com/Personed/Fio/issues/63) | R40 | V07, V08, V18, V36 | [#18](https://github.com/Personed/Fio/issues/18), [#20](https://github.com/Personed/Fio/issues/20), [#51](https://github.com/Personed/Fio/issues/51), [#62](https://github.com/Personed/Fio/issues/62) |
| F63 | [#64 Autorizar o envio da prévia pelo WhatsApp e reconciliar recibos](https://github.com/Personed/Fio/issues/64) | R41 | V03, V07, V10, V37 | [#20](https://github.com/Personed/Fio/issues/20), [#46](https://github.com/Personed/Fio/issues/46), [#58](https://github.com/Personed/Fio/issues/58), [#59](https://github.com/Personed/Fio/issues/59), [#60](https://github.com/Personed/Fio/issues/60), [#61](https://github.com/Personed/Fio/issues/61), [#62](https://github.com/Personed/Fio/issues/62) |

### M4 · Planos e assinaturas

| Código | Issue | Requisito | Cenários | Depende de |
| --- | --- | --- | --- | --- |
| F30 | [#31 Versionar planos, preços, franquias e direitos de uso](https://github.com/Personed/Fio/issues/31) | R20 | V15, V16, V37 | [#4](https://github.com/Personed/Fio/issues/4), [#15](https://github.com/Personed/Fio/issues/15), [#19](https://github.com/Personed/Fio/issues/19) |
| F31 | [#32 Contratar uma assinatura e gerenciar a conta em modo de teste](https://github.com/Personed/Fio/issues/32) | R20 | V15, V21 | [#4](https://github.com/Personed/Fio/issues/4), [#13](https://github.com/Personed/Fio/issues/13), [#31](https://github.com/Personed/Fio/issues/31) |
| F32 | [#33 Sincronizar assinatura por webhook e reconciliação](https://github.com/Personed/Fio/issues/33) | R21 | V15, V16 | [#5](https://github.com/Personed/Fio/issues/5), [#31](https://github.com/Personed/Fio/issues/31), [#32](https://github.com/Personed/Fio/issues/32) |
| F33 | [#34 Aplicar cotas e mostrar consumo em tempo útil](https://github.com/Personed/Fio/issues/34) | R10 | V07, V16, V36, V37 | [#15](https://github.com/Personed/Fio/issues/15), [#22](https://github.com/Personed/Fio/issues/22), [#31](https://github.com/Personed/Fio/issues/31), [#33](https://github.com/Personed/Fio/issues/33) |
| F34 | [#35 Tratar troca de plano, inadimplência e cancelamento](https://github.com/Personed/Fio/issues/35) | R21 | V16, V32, V37 | [#20](https://github.com/Personed/Fio/issues/20), [#32](https://github.com/Personed/Fio/issues/32), [#33](https://github.com/Personed/Fio/issues/33), [#34](https://github.com/Personed/Fio/issues/34) |
| F35 | [#36 Validar a jornada de assinatura e a margem por plano](https://github.com/Personed/Fio/issues/36) | R22 | V07, V15, V16, V38 | [#7](https://github.com/Personed/Fio/issues/7), [#30](https://github.com/Personed/Fio/issues/30), [#33](https://github.com/Personed/Fio/issues/33), [#34](https://github.com/Personed/Fio/issues/34), [#35](https://github.com/Personed/Fio/issues/35), [#63](https://github.com/Personed/Fio/issues/63), [#64](https://github.com/Personed/Fio/issues/64) |

### M5 · Piloto e lançamento

| Código | Issue | Requisito | Cenários | Depende de |
| --- | --- | --- | --- | --- |
| F36 | [#37 Observar saúde, atrasos e custos sem expor conteúdo](https://github.com/Personed/Fio/issues/37) | R23 | V17, V36, V37 | [#5](https://github.com/Personed/Fio/issues/5), [#15](https://github.com/Personed/Fio/issues/15), [#30](https://github.com/Personed/Fio/issues/30), [#33](https://github.com/Personed/Fio/issues/33), [#63](https://github.com/Personed/Fio/issues/63), [#64](https://github.com/Personed/Fio/issues/64) |
| F37 | [#38 Ensaiar backup, restauração e retomada sem duplicações](https://github.com/Personed/Fio/issues/38) | R23 | V17, V18, V32, V37 | [#5](https://github.com/Personed/Fio/issues/5), [#27](https://github.com/Personed/Fio/issues/27), [#33](https://github.com/Personed/Fio/issues/33), [#60](https://github.com/Personed/Fio/issues/60), [#64](https://github.com/Personed/Fio/issues/64) |
| F38 | [#39 Implementar exportação, retenção, desconexão e exclusão](https://github.com/Personed/Fio/issues/39) | R23 | V18, V32, V36 | [#4](https://github.com/Personed/Fio/issues/4), [#17](https://github.com/Personed/Fio/issues/17), [#27](https://github.com/Personed/Fio/issues/27), [#35](https://github.com/Personed/Fio/issues/35), [#60](https://github.com/Personed/Fio/issues/60), [#63](https://github.com/Personed/Fio/issues/63) |
| F39 | [#40 Automatizar homologação, implantação gradual e reversão sem Docker](https://github.com/Personed/Fio/issues/40) | R23 | V17, V19, V24 | [#2](https://github.com/Personed/Fio/issues/2), [#5](https://github.com/Personed/Fio/issues/5), [#25](https://github.com/Personed/Fio/issues/25), [#37](https://github.com/Personed/Fio/issues/37), [#38](https://github.com/Personed/Fio/issues/38) |
| F40 | [#41 Revalidar capacidade, degradação e custo com Firecracker, áudio e vídeo](https://github.com/Personed/Fio/issues/41) | R05 | V04, V19, V24, V38 | [#7](https://github.com/Personed/Fio/issues/7), [#30](https://github.com/Personed/Fio/issues/30), [#36](https://github.com/Personed/Fio/issues/36), [#37](https://github.com/Personed/Fio/issues/37), [#40](https://github.com/Personed/Fio/issues/40) |
| F64 | [#65 Homologar do áudio ao aceite, à reabertura e à confirmação de versão](https://github.com/Personed/Fio/issues/65) | R42 | V29, V33, V34, V35, V36, V37, V38, V39 | [#30](https://github.com/Personed/Fio/issues/30), [#36](https://github.com/Personed/Fio/issues/36), [#40](https://github.com/Personed/Fio/issues/40), [#61](https://github.com/Personed/Fio/issues/61), [#63](https://github.com/Personed/Fio/issues/63), [#64](https://github.com/Personed/Fio/issues/64) |
| F41 | [#42 Auditar jornadas, permissões e acessibilidade antes do piloto](https://github.com/Personed/Fio/issues/42) | R24 | V02, V18, V20, V32, V38, V39 | [#23](https://github.com/Personed/Fio/issues/23), [#30](https://github.com/Personed/Fio/issues/30), [#35](https://github.com/Personed/Fio/issues/35), [#39](https://github.com/Personed/Fio/issues/39), [#40](https://github.com/Personed/Fio/issues/40), [#65](https://github.com/Personed/Fio/issues/65) |
| F42 | [#43 Conduzir piloto fechado e definir oferta comercial](https://github.com/Personed/Fio/issues/43) | R22 | V21, V38, V39, V40 | [#36](https://github.com/Personed/Fio/issues/36), [#41](https://github.com/Personed/Fio/issues/41), [#42](https://github.com/Personed/Fio/issues/42) |
| F43 | [#44 Preparar aquisição, ajuda e operação do primeiro cliente pago](https://github.com/Personed/Fio/issues/44) | R24 | V20, V21, V38 | [#35](https://github.com/Personed/Fio/issues/35), [#39](https://github.com/Personed/Fio/issues/39), [#43](https://github.com/Personed/Fio/issues/43) |
| F44 | [#45 Liberar a versão paga, acompanhar sete dias e programar a análise de renovação](https://github.com/Personed/Fio/issues/45) | R24 | V19, V21, V38, V39, V40 | [#38](https://github.com/Personed/Fio/issues/38), [#40](https://github.com/Personed/Fio/issues/40), [#41](https://github.com/Personed/Fio/issues/41), [#42](https://github.com/Personed/Fio/issues/42), [#43](https://github.com/Personed/Fio/issues/43), [#44](https://github.com/Personed/Fio/issues/44), [#65](https://github.com/Personed/Fio/issues/65) |

### M6 · Expansão

| Código | Issue | Requisito | Cenários | Depende de |
| --- | --- | --- | --- | --- |
| F47 | [#48 Validar plano de equipe com uma identidade por espaço](https://github.com/Personed/Fio/issues/48) | R25 | V02, V09, V32 | [#45](https://github.com/Personed/Fio/issues/45) |

## Encerramento

Consolidar na [issue central](https://github.com/Personed/Fio/issues/1) a situação das 63 tarefas P0, os 40 cenários, o relatório de [#65](https://github.com/Personed/Fio/issues/65), as evidências operacionais, a decisão de lançamento e a revisão de sete dias de [#45](https://github.com/Personed/Fio/issues/45). Se houver adiamento, preservar bloqueios, responsáveis e próximas provas. A primeira renovação real será medida no ciclo elegível, separadamente da estabilização. O estado da pesquisa [#48](https://github.com/Personed/Fio/issues/48) não altera a conclusão do piloto.
