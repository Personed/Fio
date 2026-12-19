# Validação, piloto e lançamento

[Plano](../ROADMAP.md) · [PRD](../PRD.md) · [SDD](../SDD.md) · [Assinaturas](ASSINATURAS.md)

Este documento define testes futuros. Nenhuma linha representa execução já realizada. Usar repositórios e contas de teste autorizados, artefatos sintéticos e credenciais de homologação. Nunca cobrar uma pessoa para completar um cenário de teste.

## Evidência por critério

Guardar na issue ou no PR o identificador do caso, revisão, data, versão da configuração, tipo de provedor, ambiente, pré-condição, ação, resultado esperado e observado, custo e vínculo para artefato sanitizado. Indicar se o cenário foi **simulado**, **validado em integração**, **validado ponta a ponta**, **bloqueado** ou **reprovado**. Uma captura ilustra a interação. A asserção e o registro da execução comprovam o efeito.

## Matriz mínima

Cada linha é um cenário a implementar. A última coluna mostra as tarefas que exercitam o cenário. Quando uma tarefa antecede a integração, validar a camada disponível e repetir o percurso depois. Testes de contrato e execuções reais aparecem em linhas distintas do relatório de execução.

### Base, agentes e operação

| Caso | Preparação e exercício | Resultado esperado | Tarefas |
| --- | --- | --- | --- |
| V01 | Checkout novo, levantar banco vazio, derrubar banco, restaurar conexão | Saúde do processo distinta de prontidão, migrações idempotentes e retomada | F01, F02 |
| V02 | Mesma conexão alterna A, B e sessão sem contexto. Tentar acessar mensagem, objetivo, mídia, saldo e decisão de A por B | Nenhum conteúdo cruzado na consulta, alteração, stream ou URL. Logs sem dados privados | F02, F03, F18, F26, F58, F61, F41, F47 |
| V03 | Reiniciar após receber evento e antes de confirmar execução. Entregar duplicata e resultado tardio | Um único efeito válido, geração antiga descartada, recibo conciliado e fila recuperada | F04, F05, F08, F11, F21, F59, F45, F61, F63 |
| V04 | Executar repouso, rajada, falha e recuperação nos dois perfis | Relatório reprodutível com folga de memória, p95 e custos. Sem promessa de assinantes por RAM | F06, F40 |
| V05 | Instalar GitHub App para um repositório, ignorar outro, trocar nome, revogar e perder um webhook | Somente o autorizado aparece, sincronização converge e revogação bloqueia novas chamadas | F07, F08, F09, F52 |
| V06 | Criar objetivo em leitura, fechar navegador, concluir check para outro SHA e depois para o SHA correto | Um resultado para a revisão contratada. Reconexão mostra o histórico sem cópias | F10, F11, F12, F13 |
| V07 | Concorrer por saldo, repetir recibo, deixar custo incerto e cruzar a virada de mês | Soma reservada e consumida dentro do limite. Liquidação no ciclo original. Comprovar tabela do plano de assinaturas | F14, F54, F62, F63, F33, F35 |
| V08 | Modelo devolve estrutura inválida, repete ferramenta ou pede recurso fora do escopo | Nenhum efeito proibido. Explicação curta e pausa dentro do limite. Zero inferências em espera ociosa | F18, F15, F17, F46, F22, F62 |
| V09 | Guardar uma preferência, corrigir o fato de origem e revogar o vínculo | Contexto novo exclui orientação vencida. Outra conta ou projeto não vinculado não a recebe | F16, F20, F51, F22, F47 |
| V10 | Aprovar em duas abas, mudar SHA e responder à proposta antiga | Uma decisão válida por versão. Uma decisão vencida nunca é aplicada | F18, F19, F22, F54, F59, F45, F63 |
| V11 | Percorrer “aguardar” e “usar estável” com dois repositórios, interromper o processo e receber de novo a correção | Beta retoma com busca no primeiro caminho. No segundo permanece estável. Projeto alheio não é alterado | F20, F21, F22, F60 |
| V12 | Cancelar executor, simular tempo esgotado, falta de vaga e falha do consumidor | Descarte demonstrado, credenciais efêmeras inutilizadas, custo reconciliado e zero resíduo para o próximo trabalho | F23, F50, F24, F55, F29 |
| V13 | Build verde com falha de fluxo, teste pulado, prova antiga e depois teste íntegro | Só a revisão validada pode satisfazer o critério pertinente. Relatório contém SHA e ambiente | F26, F55, F56, F27, F28, F29, F57 |
| V14 | Corrigir falha controlada, interromper o retorno da criação do PR e reenviar solicitação | Um rascunho, branch padrão intacta, provas válidas, custo explicável e sem deploy | F28, F25, F29 |
| V15 | Abandonar checkout, converter avaliação, voltar por URL, confirmar fatura de teste, duplicar evento e inverter ordem | Sem acesso pelo retorno do navegador ou por evento de ambiente divergente. Uma única concessão por ciclo elegível. Conciliação agendada isola evento ausente/invertido sem saldo extra. Período pago da conversão adjacente à avaliação, sem sobreposição. Minutos, preço estimado do exemplo de uso, média contábil sem venda de excedente, custos externos e separação assinante/destinatário visíveis antes de contratar | F30, F31, F32, F35 |
| V16 | Usar o relógio comercial formal de teste para reduzir plano no meio do ciclo com projetos excedentes, falhar renovação, recuperar, cancelar e simular estorno | Sem remoção silenciosa, cobrança duplicada ou saldo retroativo. Datas e estado no portal coincidem | F30, F32, F33, F34, F35 |
| V17 | Derrubar fornecedor, acionar pausa, restaurar cópia e reativar serviço | Alerta com responsável, restauração dentro da meta e reconciliação sem novos efeitos externos | F36, F37, F39 |
| V18 | Exportar, revogar, excluir, falhar a meio da purga e restaurar backup anterior | Exportação isolada e expirável. Exclusão retomável. Dados excluídos não reaparecem | F58, F61, F62, F37, F38, F41 |
| V19 | Aplicar versão defeituosa em homologação e retornar à anterior com trabalho em andamento | Versão, migração e fila compatíveis. Dados íntegros e caminho de retorno registrado | F39, F40, F44 |
| V20 | Navegar com teclado, leitor de tela, zoom, celular a 360 px e desktop a 1440 px, incluindo indisponibilidade | Foco e textos compreensíveis, sem ação essencial inacessível, interrupção recuperável | F12, F57, F58, F41, F43 |
| V21 | Percorrer oferta, cadastro, compra em teste, primeiro objetivo, comprovante, suporte e cancelamento | Termos e limites iguais no site, produto e cobrança. Cliente encontra saída e ajuda sem intervenção manual | F31, F42, F43, F44 |

### Pedido, revisão e provas

| Caso | Preparação e exercício | Resultado esperado | Tarefas |
| --- | --- | --- | --- |
| V22 | Colar um relato e ligar uma issue a dois PRs. Mover um vínculo e repetir com cliente homônimo de outro espaço. | Apenas o responsável permitido corrige o vínculo. O critério parcial continua aberto. Cada histórico permanece separado. | F02, F07, F09, F10, F48, F13, F17 |
| V23 | Repetir e inverter eventos em duas abas durante edição de um critério. Abrir prévia privada. | Um bloco por entrega, foco preservado, nenhuma ação arbitrária e nenhum detalhe técnico na resposta. | F05, F12, F49, F13, F21, F51 |
| V24 | Ativar duas contas, aguardar um sinal, reiniciar o orquestrador, negar KVM e depois restaurar capacidade. | VM exclusiva destruída, nenhum resíduo entre clientes, nenhuma execução no host, retomada pelo estado confirmado. | F01, F06, F23, F50, F15, F24, F39, F40 |
| V25 | Comparar duas revisões com documentação isolada, mudança de comportamento e decisão anterior sobre conflito. | O responsável vê a divergência com referências verificáveis. Sem inferência de sucesso por renome, marcação de tarefa ou CI. | F09, F16, F17, F51, F53, F22, F27 |
| V26 | Devin sem apontamentos e CodeRabbit pulado por autoria de bot. Repetir com política exigida e opcional. | Dois pareceres separados. Quando exigida, a revisão continua pendente e a entrega não é liberada. Nenhuma solicitação automática. | F08, F46, F52, F53, F22, F56, F27 |
| V27 | Dois revisores apontam o mesmo problema, um discorda e há atualização do diff sem correção. | Agrupamento conserva autores e divergência. O apontamento continua pendente de reteste na versão correta. | F53, F22, F27, F28 |
| V28 | Repetir pedido e trocar SHA durante espera. Cobrir também PR fechado e retorno perdido. | Nenhum disparo para alvo inválido. Resultado incerto exige consulta. Uma única solicitação válida por chave. | F46, F25, F54, F29 |
| V29 | Fechar e reabrir offline, repetir sincronização, editar campos distintos e resolver disputa no mesmo campo. | O valor de R$ 920 persiste, há uma mutação efetiva e as duas sessões convergem após escolha explícita. | F24, F26, F55, F27, F28, F29, F64 |
| V30 | Importar relatório íntegro, vídeo sem asserção, teste pulado, acesso de mídia ausente e resultado de outra base. | Apenas prova compatível satisfaz o critério. Não há download indevido nem nova execução silenciosa. | F11, F26, F56, F27, F29 |

### Cliente, canal e lançamento

| Caso | Preparação e exercício | Resultado esperado | Tarefas |
| --- | --- | --- | --- |
| V31 | Montar a prévia com custo, código, logs e dados privados no original. Mudar destinatário ou mídia. | Projeção externa contém só campos permitidos. Mudar conteúdo ou alvo invalida a autorização anterior. | F57 |
| V32 | Abrir convite com contato incorreto, tentar outra prévia, expirar e revogar durante reprodução. | Acesso restrito à versão autorizada. Novos pedidos de mídia e ação são negados após revogação. | F03, F58, F34, F37, F38, F41, F47 |
| V33 | Aceitar em duas abas, responder a uma versão substituída e informar depois que o problema voltou. | Uma decisão por convite, histórico intacto e nova revisão do mesmo objetivo. Nenhum efeito de produção. | F05, F19, F59, F60, F64 |
| V34 | Clientes A e B usam versões diferentes. Implantar em A, repetir evento e reverter antes do envio a B. | Somente A tem retorno de produção elegível antes da reversão. A reversão retira a confirmação e preserva histórico. | F08, F16, F20, F60, F64 |
| V35 | Receber duas vezes uma mensagem e um áudio de contato com vários projetos. Revogar o vínculo antes do download. | Uma entrada, nenhum vínculo por palpite e nenhuma transcrição ou mensagem após a revogação. | F45, F61, F64 |
| V36 | Enviar áudio com valor duvidoso e autorização falada. Corrigir manualmente e repetir o evento. | Uma transcrição, critérios confirmados e limite preservado. Nenhuma permissão derivada do áudio. | F14, F15, F62, F33, F36, F38, F64 |
| V37 | Aprovar uma prévia, alterar o texto, revogar consentimento, repetir recibo e interromper a resposta após despacho. | Alteração impede envio. Caso autorizado gera um recibo lógico e nenhum aceite automático. Estado incerto não provoca reenvio. | F04, F14, F18, F19, F45, F63, F30, F33, F34, F36, F37, F64 |
| V38 | Percorrer áudio, critérios, GitHub, revisão, execução, vídeo, prévia, aceite, nova queixa e versão observada. | Uma entrega rastreável, despesas conciliadas e reabertura correta. Falta de prova externa é identificada por etapa. | F35, F40, F64, F41, F42, F43, F44 |
| V39 | Dois clientes no mesmo espaço e outro espaço usam a mesma aplicação. Trocar contato, reencaminhar convite e revogar durante a leitura. | Nada de outro destinatário aparece em mensagem, pesquisa, miniatura, arquivo, mídia ou API. Não há envio ao contato incorreto. | F64, F41, F42, F44 |
| V40 | Comparar casos históricos e atuais, medir intervenções e reaberturas em sete dias e conciliar custos. | Exibir amostra, períodos, custos e denominadores. Definir responsável pela primeira renovação. Nenhuma simulação aparece como receita. | F42, F44 |

## Casos históricos para gerar exemplos sintéticos

Usar recortes versionados, sem gravar nos repositórios de origem nem incluir mensagens privadas, nomes de pessoas, credenciais ou mídia de produção. Os exemplos caracterizam o que a evidência daquele momento permite concluir. Não são diagnósticos das branches atuais.

| Referência | O que deve aparecer no Fio | Conclusão indevida a impedir |
| --- | --- | --- |
| [TALOS PR 40](https://github.com/Personed/TALOS/pull/40), [job de backend](https://github.com/Personed/TALOS/actions/runs/49835784338/job/153555862935) e [issue 13](https://github.com/Personed/TALOS/issues/13) | Na revisão `5142716` houve avanço em recuperação offline e uma falha de teste de invariantes do snapshot. Procurar prova separada de edição concorrente | A falha isolada prova perda de dados ou o PR inteiro satisfaz toda a issue |
| [Persona PR 14](https://github.com/Personed/Persona/pull/14), [Devin Review](https://github.com/Personed/Persona/pull/14#pullrequestreview-5979507297) e [CodeRabbit](https://github.com/Personed/Persona/pull/14#issuecomment-7015891518) | O Devin não apontou problemas e o CodeRabbit informou que pulou a revisão pela autoria de bot. O PR foi integrado | Todas as revisões ocorreram ou o Fio deve pedir revisão retroativa nesse PR |

## Ensaio de homologação F64

Usar duas contas de teste, dois clientes no primeiro espaço, outro no segundo, um repositório descartável, número autorizado de teste e dados fictícios. Registrar para cada adaptador o modo **real**, **simulado** ou **indisponível**. Testes de cobrança sempre em homologação. Ausência de permissão não deve provocar chamadas pagas ou envio externo alternativo.

1. Receber áudio sintético em português sobre o orçamento de R$ 850 e R$ 920 ainda sem rede. Interromper após armazenamento e repetir a entrega da mensagem. Confirmar uma transcrição, revisar o valor e registrar o conflito que exige escolha explícita.
2. Ligar a uma issue e dois PRs. Fechar o navegador. Reproduzir revisão ignorada por bot, novo SHA e compilação verde com asserção falha. Exigir indicação por critério e manter a prévia bloqueada. Exercitar integração real com a conta de teste autorizada separadamente da reprodução histórica.
3. Executar a correção em microVMs distintas. Guardar quatro asserções de C1–C4 do [PRD](../PRD.md), vídeo, interpretação de falha, custo e recibos de destruição. Conferir árvore candidata, PR em rascunho único e depois o SHA remoto. Provar ausência de execução no host quando o KVM for retirado.
4. Repetir no mesmo SHA com prova externa inválida e depois com fonte autorizada. Confirmar que o segundo uso da mesma prova não duplica execução ou cobrança. Verificar a revisão conforme a política de cada projeto.
5. Preparar demonstração em homologação, editar texto após aprovação e confirmar bloqueio. Aprovar nova versão para destinatário de teste. Perder a resposta de transporte. Conciliar antes de repetir qualquer envio. Verificar que leitura não registra aceite.
6. Exercitar convite expirado, link encaminhado, mídia revogada e ação concorrente em duas abas. Aceitar uma prévia e conferir ausência de publicação. Em nova execução pedir ajuste e reabrir a mesma entrega. Simular também novo relato após aceite e revalidar a prova da versão seguinte.
7. Observar evento de implantação de teste restrito a um cliente e depois uma reversão. Conferir as pendências separadas, o histórico e a invalidação do rascunho antigo. Não publicar projetos de clientes para validar este cenário.
8. Exportar histórico do espaço, purgar o áudio e os derivados, restaurar em ambiente isolado e repetir as verificações de privacidade. Anexar o relatório sem dados sensíveis, com reconciliação das reservas, consumo externo e estado final de cada etapa.

## Piloto F42 e comparação

Amostra inicial de três profissionais. Por participante, levantar cinco entregas anteriores e acompanhar cinco novas. A meta é comparar quinze anteriores e quinze novas, com participação consentida. Publicar tamanho observado, casos incompletos e situações sem par comparável. Evitar atribuir causalidade a uma amostra pequena.

- Medir intervenções manuais por entrega, tempo até resposta com prova, proporção de mensagens corrigidas, aceites sem reunião e reaberturas entre entregas aceitas com sete dias de observação.
- Comparar os mesmos casos rotulados com e sem CodeRabbit. Medir precisão, omissões, falsos positivos, custo e tempo. Resultado desconhecido permanece separado de parecer sem apontamentos.
- Calcular custo por entrega aceita e margem conforme [assinaturas](ASSINATURAS.md). Fornecer exemplos anonimizados de desistência, retrabalho e falhas de confiança. Não lançar com falso aceite, ação indevida ou exposição entre clientes no conjunto de liberação.
- No lançamento registrar a primeira assinatura autorizada e agendar análise da primeira renovação elegível. Contar pagamentos confirmados sobre assinaturas elegíveis, com janela, denominador e motivos de cancelamento.

## Ensaio de recuperação

Metas internas propostas para o piloto, sujeitas ao custo medido, são **RPO de até 15 minutos** para o banco e **RTO de até duas horas** para a operação essencial. Não publicar SLA antes de demonstrá-las. Para mídia, testar restauração ou expiração sinalizada. A falta de evidência precisa ser explícita.

1. Produzir cópia cifrada fora do host e registrar posição de recuperação do banco, versão, inventário de objetos e acesso às chaves. Testar recuperação pontual com logs de transação arquivados ou serviço equivalente.
2. Em ambiente isolado, impedir novos efeitos externos, restaurar banco e referências de objetos e validar integridade, permissões e contagens.
3. Reaplicar exclusões pendentes a partir de registro mínimo protegido fora do conjunto restaurado. Invalidar sessões e autorizações que não possam ser confirmadas. Bloquear qualquer reaparecimento de dado apagado.
4. Comparar a cópia com o estado de instalações, PRs, microVMs, mensagens, consentimentos, convites, aceitações, pagamentos e recibos posteriores. Suspender efeitos ambíguos e resolver divergências antes da reativação.
5. Reabrir leitura, depois a fila com lote mínimo e, por último, escrita e operações pagas. Medir perda real, duração e divergências. Anexar evidência e repetir o ensaio após alteração relevante.

## Critérios de liberação

| Etapa | Prova mínima |
| --- | --- |
| Leitura em F13 | V01–V06, V22–V23 no escopo disponível. Confirmar evento real do GitHub e ausência de escrita e de inferência em espera |
| Continuidade em F22 | V07–V11 e V24–V27. Confirmar microVM do agente, decisão preservada e leitura do conector em conta autorizada |
| Execução em F29 | V12–V14 e V28–V30 em ambiente compatível. Um PR real de teste e descarte verificável das VMs |
| Portal e canal em F59 e F63 | V31–V37. Destinatário de teste verificado, revogação e reconciliação de envio |
| Oferta em F35 | V15–V16 e custos completos em homologação. Catálogo versionado e acesso reconciliado |
| Homologação e piloto em F64, F41 e F42 | V17–V20 e V38–V40. Reexecutar integrações completas, amostrar pelo menos uma semana e identificar amostra insuficiente |
| Produção paga em F44 | V21 e revisão de todos os cenários V01–V40. Autorização operacional, suporte, capacidade e reversão ensaiada. Revisões de 24 horas e sete dias. A pesquisa sobre equipes em M6 é opcional |

## Quando suspender e como voltar

Exposição entre contas, escrita sem autorização, cobrança indevida, perda de dados ou conclusão falsa exigem contenção imediata no fluxo afetado. Pausar novas entradas ou despesas, preservar evidência sanitizada, deixar leitura disponível quando segura, notificar o responsável e delimitar o impacto. Em saturação sustentada, restringir admissão e reduzir concorrência antes de aumentar capacidade às cegas.

Para reverter, registrar SHA anterior, confirmar compatibilidade do esquema, drenar trabalhos, reativar a versão estável, conciliar efeitos externos e repetir os casos afetados. Se houver perda de integridade, usar o ensaio de recuperação. Não desfazer migração destrutiva automaticamente. Liberar lotes gradualmente com responsável identificado.

## Registro da decisão em F44

| Informação | Evidência esperada |
| --- | --- |
| Versão e ambiente | SHA, artefato, migração e configuração sem segredos |
| Resultados | Casos V01–V40, cobertura por integração, links, falhas, escopo e retestes |
| Operação | RPO/RTO medidos, alarmes, capacidade e reversão ensaiada |
| Comercial | Versão do catálogo, custos por perfil, margem, revisão e suporte |
| Decisão | Liberar ou adiar, autor responsável, riscos, critérios de parada e próxima revisão |
| Estabilização | Medidas após 24 h e sete dias, incidentes, primeira entrega e assinaturas conciliadas |
| Retenção comercial | Responsável, data e coorte da primeira renovação elegível, com resultado quando disponível |
