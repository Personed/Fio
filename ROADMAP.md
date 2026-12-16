# Plano de entrega do Fio

[Issue central](https://github.com/Personed/Fio/issues/1) · [Marcos no GitHub](https://github.com/Personed/Fio/milestones) · [Produto](PRD.md) · [SDD](SDD.md) · [Execução Firecracker](docs/adr/0002-execucao-firecracker-kvm.md) · [Guia de trabalho](AGENTS.md)

Este é o mapa de dependências da primeira versão. **Estado, discussões e evidências ficam nas issues.** Os códigos Fxx são estáveis mesmo que uma issue seja substituída. A primeira tarefa é [#2](https://github.com/Personed/Fio/issues/2). As primeiras 44 entregas compõem o caminho até o lançamento e a revisão de sete dias. As três últimas são experimentos independentes de expansão.

**Restrição arquitetural prioritária:** todo o produto e o desenvolvimento funcionam sem Docker, Docker Compose, Docker Engine ou Kubernetes. O runtime ativo do agente e o código dos projetos executam somente em microVMs Firecracker/KVM exclusivas e descartáveis. Não existe fallback para código de cliente no host. Essa restrição altera especialmente F01, F06, F23–F29, F39 e F40.

## Ordem de entrega

| Marco | Tarefas | Saída verificável |
| --- | --- | --- |
| [M0 · Base enxuta](https://github.com/Personed/Fio/milestone/1) | F01–F06 | Subir a aplicação, comprovar isolamento entre contas e medir o custo do serviço e do banco em uma máquina pequena. |
| [M1 · Primeiro objetivo](https://github.com/Personed/Fio/milestone/2) | F07–F13 | Conectar um repositório em leitura, acompanhar um objetivo na web e retomá-lo com um evento real do GitHub. |
| [M2 · Agente e continuidade](https://github.com/Personed/Fio/milestone/3) | F14–F22 | Interpretar objetivos com orçamento, preservar decisões e retomar uma entrega que depende de outro projeto. |
| [M3 · Execução verificável](https://github.com/Personed/Fio/milestone/4) | F23–F29 | Executar código de forma isolada, testar a mudança e abrir um PR em rascunho com evidências da revisão correta. |
| [M4 · Planos e assinaturas](https://github.com/Personed/Fio/milestone/5) | F30–F35 | Validar assinatura, cotas, cancelamento e reconciliação com pagamentos em ambiente de teste. |
| [M5 · Piloto e lançamento](https://github.com/Personed/Fio/milestone/6) | F36–F44 | Ensaiar restauração e reversão, medir custos e validar o fluxo completo antes de liberar o SaaS pago. |
| [M6 · Expansão](https://github.com/Personed/Fio/milestone/7) | F45–F47 | Avaliar novos canais e integrações após o lançamento, mantendo uma identidade e uma política de acesso por espaço. |

## Como avançar

Comece por F01. Depois, o modelo de estados F05 pode avançar enquanto F02 define a persistência. A fila F04 e a autenticação F03 convergem no primeiro fluxo em leitura. O ensaio F06 mede a infraestrutura cedo e F40 o repete com todos os componentes.

O marco agrupa um resultado. As dependências explícitas determinam a ordem técnica. Por exemplo, a modelagem comercial F30 pode avançar com F14 e F18 prontos, enquanto o executor ainda está em desenvolvimento. A prova econômica F35 depende da entrega real F29. Não confundir uma dependência satisfeita por simulador com integração validada.

| Demonstração | Prova de saída |
| --- | --- |
| [#14](https://github.com/Personed/Fio/issues/14) · Primeiro objetivo | Check recebido com a interface fechada, revisão conferida e histórico atualizado uma vez |
| [#23](https://github.com/Personed/Fio/issues/23) · Continuidade | Os dois caminhos entre projetos são reproduzíveis, com regras de orçamento e permissão preservadas |
| [#30](https://github.com/Personed/Fio/issues/30) · Beta técnico | Correção executada em ambiente isolado e PR de teste com prova da mesma árvore |
| [#36](https://github.com/Personed/Fio/issues/36) · Assinatura | Cobrança em teste conciliada e margem calculada por perfil de consumo |
| [#45](https://github.com/Personed/Fio/issues/45) · Lançamento | Evidências, liberação controlada, revisão operacional e acompanhamento após sete dias |

## Dependências por tarefa

A coluna de requisito remete à matriz do [PRD](PRD.md). A ausência de data é intencional até conhecer equipe e capacidade. P0 pertence ao caminho do piloto pago. P2 depende da demanda após o lançamento.

### M0 · Base enxuta

| Código | Issue | Requisito | Depende de |
| --- | --- | --- | --- |
| F01 | [#2 Inicializar Rust, web, CI e ambiente sem Docker com um cenário reproduzível](https://github.com/Personed/Fio/issues/2) | R01 | Início |
| F02 | [#3 Persistir contas, projetos e objetivos com isolamento por espaço](https://github.com/Personed/Fio/issues/3) | R02 | [#2](https://github.com/Personed/Fio/issues/2) |
| F03 | [#4 Criar login, sessão e espaço pessoal](https://github.com/Personed/Fio/issues/4) | R02 | [#3](https://github.com/Personed/Fio/issues/3) |
| F04 | [#5 Entregar fila durável, agenda e caixa de saída transacional](https://github.com/Personed/Fio/issues/5) | R03 | [#3](https://github.com/Personed/Fio/issues/3) |
| F05 | [#6 Definir a máquina de estados e o histórico de cada objetivo](https://github.com/Personed/Fio/issues/6) | R04 | [#2](https://github.com/Personed/Fio/issues/2) |
| F06 | [#7 Medir serviço, PostgreSQL e microVMs Firecracker em 1 e 2 GB de RAM](https://github.com/Personed/Fio/issues/7) | R05 | [#3](https://github.com/Personed/Fio/issues/3), [#5](https://github.com/Personed/Fio/issues/5) |

### M1 · Primeiro objetivo

| Código | Issue | Requisito | Depende de |
| --- | --- | --- | --- |
| F07 | [#8 Conectar uma GitHub App aos repositórios escolhidos](https://github.com/Personed/Fio/issues/8) | R06 | [#4](https://github.com/Personed/Fio/issues/4) |
| F08 | [#9 Receber webhooks do GitHub e recuperar eventos ausentes](https://github.com/Personed/Fio/issues/9) | R06 | [#5](https://github.com/Personed/Fio/issues/5), [#8](https://github.com/Personed/Fio/issues/8) |
| F09 | [#10 Construir a visão verificável de um projeto](https://github.com/Personed/Fio/issues/10) | R07 | [#8](https://github.com/Personed/Fio/issues/8), [#9](https://github.com/Personed/Fio/issues/9) |
| F10 | [#11 Criar objetivos versionados e condições de retomada](https://github.com/Personed/Fio/issues/11) | R04 | [#3](https://github.com/Personed/Fio/issues/3), [#5](https://github.com/Personed/Fio/issues/5), [#6](https://github.com/Personed/Fio/issues/6) |
| F11 | [#12 Retomar um objetivo com um check do GitHub](https://github.com/Personed/Fio/issues/12) | R03 | [#9](https://github.com/Personed/Fio/issues/9), [#10](https://github.com/Personed/Fio/issues/10), [#11](https://github.com/Personed/Fio/issues/11) |
| F12 | [#13 Entregar a primeira experiência de Conversa, Projetos e Decisões](https://github.com/Personed/Fio/issues/13) | R08 | [#4](https://github.com/Personed/Fio/issues/4), [#10](https://github.com/Personed/Fio/issues/10), [#11](https://github.com/Personed/Fio/issues/11) |
| F13 | [#14 Validar o primeiro percurso completo em leitura](https://github.com/Personed/Fio/issues/14) | R09 | [#12](https://github.com/Personed/Fio/issues/12), [#13](https://github.com/Personed/Fio/issues/13) |

### M2 · Agente e continuidade

| Código | Issue | Requisito | Depende de |
| --- | --- | --- | --- |
| F14 | [#15 Reservar, liquidar e reconciliar custos por objetivo](https://github.com/Personed/Fio/issues/15) | R10 | [#3](https://github.com/Personed/Fio/issues/3), [#5](https://github.com/Personed/Fio/issues/5), [#11](https://github.com/Personed/Fio/issues/11) |
| F15 | [#16 Integrar um modelo substituível com saída estruturada](https://github.com/Personed/Fio/issues/16) | R11 | [#15](https://github.com/Personed/Fio/issues/15) |
| F16 | [#17 Implementar memória rastreável por projeto e decisão](https://github.com/Personed/Fio/issues/17) | R12 | [#3](https://github.com/Personed/Fio/issues/3), [#10](https://github.com/Personed/Fio/issues/10), [#11](https://github.com/Personed/Fio/issues/11) |
| F17 | [#18 Converter uma conversa em plano e próximo passo](https://github.com/Personed/Fio/issues/18) | R11 | [#6](https://github.com/Personed/Fio/issues/6), [#12](https://github.com/Personed/Fio/issues/12), [#16](https://github.com/Personed/Fio/issues/16), [#17](https://github.com/Personed/Fio/issues/17) |
| F18 | [#19 Centralizar políticas de ferramentas e permissões revogáveis](https://github.com/Personed/Fio/issues/19) | R13 | [#4](https://github.com/Personed/Fio/issues/4), [#8](https://github.com/Personed/Fio/issues/8), [#11](https://github.com/Personed/Fio/issues/11), [#15](https://github.com/Personed/Fio/issues/15) |
| F19 | [#20 Entregar decisões humanas com validade, custo e impacto](https://github.com/Personed/Fio/issues/20) | R13 | [#13](https://github.com/Personed/Fio/issues/13), [#18](https://github.com/Personed/Fio/issues/18), [#19](https://github.com/Personed/Fio/issues/19) |
| F20 | [#21 Retomar entregas entre projetos sem perder a escolha do dono](https://github.com/Personed/Fio/issues/21) | R14 | [#12](https://github.com/Personed/Fio/issues/12), [#17](https://github.com/Personed/Fio/issues/17), [#20](https://github.com/Personed/Fio/issues/20) |
| F21 | [#22 Priorizar trabalho e agrupar notificações úteis](https://github.com/Personed/Fio/issues/22) | R15 | [#5](https://github.com/Personed/Fio/issues/5), [#13](https://github.com/Personed/Fio/issues/13), [#18](https://github.com/Personed/Fio/issues/18), [#20](https://github.com/Personed/Fio/issues/20) |
| F22 | [#23 Medir continuidade, precisão e custo do agente](https://github.com/Personed/Fio/issues/23) | R09 | [#14](https://github.com/Personed/Fio/issues/14), [#18](https://github.com/Personed/Fio/issues/18), [#19](https://github.com/Personed/Fio/issues/19), [#20](https://github.com/Personed/Fio/issues/20), [#21](https://github.com/Personed/Fio/issues/21), [#22](https://github.com/Personed/Fio/issues/22) |

### M3 · Execução verificável

| Código | Issue | Requisito | Depende de |
| --- | --- | --- | --- |
| F23 | [#24 Definir o contrato entre agente, orquestrador e microVM Firecracker](https://github.com/Personed/Fio/issues/24) | R16 | [#15](https://github.com/Personed/Fio/issues/15), [#19](https://github.com/Personed/Fio/issues/19) |
| F24 | [#25 Executar builds e testes em microVMs Firecracker exclusivas](https://github.com/Personed/Fio/issues/25) | R16 | [#24](https://github.com/Personed/Fio/issues/24) |
| F25 | [#26 Preparar branch, commit e pull request em rascunho](https://github.com/Personed/Fio/issues/26) | R17 | [#8](https://github.com/Personed/Fio/issues/8), [#19](https://github.com/Personed/Fio/issues/19), [#20](https://github.com/Personed/Fio/issues/20), [#24](https://github.com/Personed/Fio/issues/24) |
| F26 | [#27 Guardar e apresentar evidências por revisão](https://github.com/Personed/Fio/issues/27) | R18 | [#3](https://github.com/Personed/Fio/issues/3), [#13](https://github.com/Personed/Fio/issues/13), [#24](https://github.com/Personed/Fio/issues/24) |
| F27 | [#28 Comparar a prova de execução com os critérios da entrega](https://github.com/Personed/Fio/issues/28) | R18 | [#10](https://github.com/Personed/Fio/issues/10), [#25](https://github.com/Personed/Fio/issues/25), [#27](https://github.com/Personed/Fio/issues/27) |
| F28 | [#29 Implementar ciclo limitado de correção e reteste](https://github.com/Personed/Fio/issues/29) | R19 | [#18](https://github.com/Personed/Fio/issues/18), [#20](https://github.com/Personed/Fio/issues/20), [#25](https://github.com/Personed/Fio/issues/25), [#28](https://github.com/Personed/Fio/issues/28) |
| F29 | [#30 Provar a entrega de ponta a ponta até o PR com Firecracker real](https://github.com/Personed/Fio/issues/30) | R09 | [#23](https://github.com/Personed/Fio/issues/23), [#26](https://github.com/Personed/Fio/issues/26), [#28](https://github.com/Personed/Fio/issues/28), [#29](https://github.com/Personed/Fio/issues/29) |

### M4 · Planos e assinaturas

| Código | Issue | Requisito | Depende de |
| --- | --- | --- | --- |
| F30 | [#31 Versionar planos, preços, franquias e direitos de uso](https://github.com/Personed/Fio/issues/31) | R20 | [#4](https://github.com/Personed/Fio/issues/4), [#15](https://github.com/Personed/Fio/issues/15), [#19](https://github.com/Personed/Fio/issues/19) |
| F31 | [#32 Contratar uma assinatura e gerenciar a conta em modo de teste](https://github.com/Personed/Fio/issues/32) | R20 | [#4](https://github.com/Personed/Fio/issues/4), [#13](https://github.com/Personed/Fio/issues/13), [#31](https://github.com/Personed/Fio/issues/31) |
| F32 | [#33 Sincronizar assinatura por webhook e reconciliação](https://github.com/Personed/Fio/issues/33) | R21 | [#5](https://github.com/Personed/Fio/issues/5), [#31](https://github.com/Personed/Fio/issues/31), [#32](https://github.com/Personed/Fio/issues/32) |
| F33 | [#34 Aplicar cotas e mostrar consumo em tempo útil](https://github.com/Personed/Fio/issues/34) | R10 | [#15](https://github.com/Personed/Fio/issues/15), [#22](https://github.com/Personed/Fio/issues/22), [#31](https://github.com/Personed/Fio/issues/31), [#33](https://github.com/Personed/Fio/issues/33) |
| F34 | [#35 Tratar troca de plano, inadimplência e cancelamento](https://github.com/Personed/Fio/issues/35) | R21 | [#20](https://github.com/Personed/Fio/issues/20), [#32](https://github.com/Personed/Fio/issues/32), [#33](https://github.com/Personed/Fio/issues/33), [#34](https://github.com/Personed/Fio/issues/34) |
| F35 | [#36 Validar a jornada de assinatura e a margem por plano](https://github.com/Personed/Fio/issues/36) | R22 | [#7](https://github.com/Personed/Fio/issues/7), [#30](https://github.com/Personed/Fio/issues/30), [#33](https://github.com/Personed/Fio/issues/33), [#34](https://github.com/Personed/Fio/issues/34), [#35](https://github.com/Personed/Fio/issues/35) |

### M5 · Piloto e lançamento

| Código | Issue | Requisito | Depende de |
| --- | --- | --- | --- |
| F36 | [#37 Observar saúde, atrasos e custos sem expor conteúdo](https://github.com/Personed/Fio/issues/37) | R23 | [#5](https://github.com/Personed/Fio/issues/5), [#15](https://github.com/Personed/Fio/issues/15), [#30](https://github.com/Personed/Fio/issues/30), [#33](https://github.com/Personed/Fio/issues/33) |
| F37 | [#38 Ensaiar backup, restauração e retomada sem duplicações](https://github.com/Personed/Fio/issues/38) | R23 | [#5](https://github.com/Personed/Fio/issues/5), [#27](https://github.com/Personed/Fio/issues/27), [#33](https://github.com/Personed/Fio/issues/33) |
| F38 | [#39 Implementar exportação, retenção, desconexão e exclusão](https://github.com/Personed/Fio/issues/39) | R23 | [#4](https://github.com/Personed/Fio/issues/4), [#17](https://github.com/Personed/Fio/issues/17), [#27](https://github.com/Personed/Fio/issues/27), [#35](https://github.com/Personed/Fio/issues/35) |
| F39 | [#40 Automatizar homologação, implantação gradual e reversão sem Docker](https://github.com/Personed/Fio/issues/40) | R23 | [#2](https://github.com/Personed/Fio/issues/2), [#5](https://github.com/Personed/Fio/issues/5), [#25](https://github.com/Personed/Fio/issues/25), [#37](https://github.com/Personed/Fio/issues/37), [#38](https://github.com/Personed/Fio/issues/38) |
| F40 | [#41 Revalidar capacidade, concorrência, microVMs e degradação com a carga completa](https://github.com/Personed/Fio/issues/41) | R05 | [#7](https://github.com/Personed/Fio/issues/7), [#30](https://github.com/Personed/Fio/issues/30), [#36](https://github.com/Personed/Fio/issues/36), [#37](https://github.com/Personed/Fio/issues/37), [#40](https://github.com/Personed/Fio/issues/40) |
| F41 | [#42 Auditar jornadas, permissões e acessibilidade antes do piloto](https://github.com/Personed/Fio/issues/42) | R24 | [#23](https://github.com/Personed/Fio/issues/23), [#30](https://github.com/Personed/Fio/issues/30), [#35](https://github.com/Personed/Fio/issues/35), [#39](https://github.com/Personed/Fio/issues/39), [#40](https://github.com/Personed/Fio/issues/40) |
| F42 | [#43 Conduzir piloto fechado e definir oferta comercial](https://github.com/Personed/Fio/issues/43) | R22 | [#36](https://github.com/Personed/Fio/issues/36), [#41](https://github.com/Personed/Fio/issues/41), [#42](https://github.com/Personed/Fio/issues/42) |
| F43 | [#44 Preparar aquisição, ajuda e operação do primeiro cliente pago](https://github.com/Personed/Fio/issues/44) | R24 | [#35](https://github.com/Personed/Fio/issues/35), [#39](https://github.com/Personed/Fio/issues/39), [#43](https://github.com/Personed/Fio/issues/43) |
| F44 | [#45 Liberar a primeira versão paga e acompanhar a estabilização](https://github.com/Personed/Fio/issues/45) | R24 | [#38](https://github.com/Personed/Fio/issues/38), [#40](https://github.com/Personed/Fio/issues/40), [#41](https://github.com/Personed/Fio/issues/41), [#42](https://github.com/Personed/Fio/issues/42), [#43](https://github.com/Personed/Fio/issues/43), [#44](https://github.com/Personed/Fio/issues/44) |

### M6 · Expansão

| Código | Issue | Requisito | Depende de |
| --- | --- | --- | --- |
| F45 | [#46 Levar alertas e consultas ao WhatsApp por adesão](https://github.com/Personed/Fio/issues/46) | R25 | [#45](https://github.com/Personed/Fio/issues/45) |
| F46 | [#47 Avaliar ferramentas MCP com permissões por projeto](https://github.com/Personed/Fio/issues/47) | R25 | [#45](https://github.com/Personed/Fio/issues/45) |
| F47 | [#48 Validar plano de equipe com uma identidade por espaço](https://github.com/Personed/Fio/issues/48) | R25 | [#45](https://github.com/Personed/Fio/issues/45) |

## Condição de encerramento

Fechar cada tarefa somente após demonstrar seus critérios na revisão entregue. Para a issue central, consolidar a decisão e os resultados de F44 no [roteiro de validação](docs/VALIDACAO.md). M6 não impede o encerramento de M5. Novas demandas precisam indicar qual resultado pretendem melhorar e como medir o efeito.
