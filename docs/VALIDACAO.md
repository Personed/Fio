# Validação, piloto e lançamento

[Plano](../ROADMAP.md) · [PRD](../PRD.md) · [SDD](../SDD.md) · [Assinaturas](ASSINATURAS.md)

Este documento define testes futuros. Nenhuma linha representa execução já realizada. Usar repositórios e contas de teste autorizados, artefatos sintéticos e credenciais de homologação. Nunca cobrar uma pessoa para completar um cenário de teste.

## Evidência por critério

Guardar na issue ou no PR o identificador do caso, revisão, data, versão da configuração, tipo de provedor, ambiente, pré-condição, ação, resultado esperado e observado, custo e vínculo para artefato sanitizado. Indicar se o cenário foi **simulado**, **validado em integração**, **validado ponta a ponta**, **bloqueado** ou **reprovado**. Uma captura ilustra a interação. A asserção e o registro da execução comprovam o efeito.

## Matriz mínima

| Caso | Preparação e exercício | Resultado que permite avançar | Tarefas |
| --- | --- | --- | --- |
| V01 | Checkout novo, levantar banco vazio, derrubar banco, restaurar conexão | Saúde do processo distinta de prontidão, migrações idempotentes e retomada | F01–F02 |
| V02 | Mesma conexão alterna A, B e sessão sem contexto. Tentar acessar mensagem, objetivo, mídia, saldo e decisão de A por B | Nenhum conteúdo cruzado na consulta, alteração, stream ou URL. Logs sem dados privados | F02–F03, F26, F41 |
| V03 | Reiniciar após receber evento e antes de confirmar execução. Entregar duplicata e resultado tardio | Um único efeito válido, geração antiga descartada, recibo conciliado e fila recuperada | F04–F05 |
| V04 | Executar repouso, rajada, falha e recuperação nos dois perfis, incluindo criação, concorrência e destruição de microVMs Firecracker | Relatório reprodutível com folga de memória, p95, custo por execução e falta de fallback ao host. Sem promessa de assinantes por RAM | F06, F40 |
| V05 | Instalar GitHub App para um repositório, ignorar outro, trocar nome, revogar e perder um webhook | Somente o autorizado aparece, sincronização converge e revogação bloqueia novas chamadas | F07–F09 |
| V06 | Criar objetivo em leitura, fechar navegador, concluir check para outro SHA e depois para o SHA correto | Um resultado para a revisão contratada. Reconexão mostra o histórico sem cópias | F10–F13 |
| V07 | Concorrer por saldo, repetir recibo, deixar custo incerto e cruzar a virada de mês | Soma reservada e consumida dentro do limite. Liquidação no ciclo original. Comprovar tabela do plano de assinaturas | F14, F33 |
| V08 | Modelo devolve estrutura inválida, repete ferramenta ou pede recurso fora do escopo | Nenhum efeito proibido. Explicação curta e pausa dentro do limite. Zero inferências em espera ociosa | F15, F17–F18, F22 |
| V09 | Guardar uma preferência, corrigir o fato de origem e revogar o vínculo | Contexto novo exclui orientação vencida. Outra conta ou projeto não vinculado não a recebe | F16, F20 |
| V10 | Aprovar em duas abas, mudar SHA e responder à proposta antiga | Uma decisão válida por versão. Uma decisão vencida nunca é aplicada | F19 |
| V11 | Percorrer “aguardar” e “usar estável” com dois repositórios, interromper o processo e receber de novo a correção | Beta retoma com busca no primeiro caminho. No segundo permanece estável. Projeto alheio não é alterado | F20–F22 |
| V12 | Cancelar microVM, simular tempo esgotado, falta de vaga, ausência de KVM e falha do consumidor | Bloqueio auditado sem fallback ao host, descarte demonstrado, credenciais efêmeras inutilizadas, custo reconciliado e zero resíduo para o próximo trabalho | F23–F24 |
| V13 | Build verde com falha de fluxo, teste pulado, prova antiga e depois teste íntegro | Só a revisão validada pode satisfazer o critério pertinente. Relatório contém SHA e ambiente | F26–F27 |
| V14 | Corrigir falha controlada em microVM Firecracker real, interromper o retorno da criação do PR e reenviar solicitação | Um rascunho, branch padrão intacta, provas válidas, recibo de destruição, custo explicável e sem deploy | F25, F28–F29 |
| V15 | Abandonar checkout, voltar por URL, confirmar fatura de teste, duplicar evento e inverter ordem | Sem acesso pelo retorno do navegador. Uma única concessão por ciclo elegível | F30–F32 |
| V16 | Reduzir plano com projetos excedentes, falhar renovação, recuperar, cancelar e simular estorno | Sem remoção silenciosa, cobrança duplicada ou saldo retroativo. Datas e estado no portal coincidem | F33–F35 |
| V17 | Derrubar fornecedor, acionar pausa, restaurar cópia e reativar serviço | Alerta com responsável, restauração dentro da meta e reconciliação sem novos efeitos externos | F36–F37 |
| V18 | Exportar, revogar, excluir, falhar a meio da purga e restaurar backup anterior | Exportação isolada e expirável. Exclusão retomável. Dados excluídos não reaparecem | F38 |
| V19 | Aplicar versão defeituosa em homologação sem Docker e retornar à anterior com trabalho e microVMs em andamento | Versão, migração, fila e reconciliação de microVMs compatíveis. Dados íntegros e caminho de retorno registrado | F39–F40 |
| V20 | Navegar com teclado, leitor de tela, zoom, celular a 360 px e desktop a 1440 px, incluindo indisponibilidade | Foco e textos compreensíveis, sem ação essencial inacessível, interrupção recuperável | F12, F41 |
| V21 | Percorrer oferta, cadastro, compra em teste, primeiro objetivo, comprovante, suporte e cancelamento | Termos e limites iguais no site, produto e cobrança. Cliente encontra saída e ajuda sem intervenção manual | F42–F44 |

## Ensaio de recuperação

Metas internas propostas para o piloto, sujeitas ao custo medido, são **RPO de até 15 minutos** para o banco e **RTO de até duas horas** para a operação essencial. Não publicar SLA antes de demonstrá-las. Para mídia, testar restauração ou expiração sinalizada. A falta de evidência precisa ser explícita.

1. Produzir cópia cifrada fora do host e registrar posição de recuperação do banco, versão, inventário de objetos e acesso às chaves. Testar recuperação pontual com logs de transação arquivados ou serviço equivalente.
2. Em ambiente isolado, impedir novos efeitos externos, restaurar banco e referências de objetos e validar integridade, permissões e contagens.
3. Reaplicar exclusões pendentes a partir de registro mínimo protegido fora do conjunto restaurado. Invalidar sessões e autorizações que não possam ser confirmadas. Bloquear qualquer reaparecimento de dado apagado.
4. Comparar a cópia com o estado de instalações, PRs, provedores de execução, pagamentos e recibos posteriores. Suspender efeitos ambíguos e resolver divergências antes da reativação.
5. Reabrir leitura, depois a fila com lote mínimo e, por último, escrita e operações pagas. Medir perda real, duração e divergências. Anexar evidência e repetir o ensaio após alteração relevante.

## Critérios de liberação

- **Leitura inicial.** V01–V06 no escopo disponível. F13 requer integração de teste real, mesmo se o CI usar simulações.
- **Continuidade.** V07–V11, inclusive retomada sem inferência em repouso. Validar separadamente os testes posteriores de cobrança quando a integração existir.
- **Beta técnico.** V12–V14 com microVM Firecracker real, KVM disponível e repositório descartável. Falhas conhecidas classificadas e reproduzíveis. Ausência de KVM deve bloquear o trabalho, nunca executá-lo no host.
- **Oferta em homologação.** V15–V16 com provedor em modo de teste, catálogo versionado, análise de custo e portal.
- **Piloto fechado.** V17–V20, todos os casos anteriores aplicáveis reexecutados, plano de suporte e limites de participação. Medir pelo menos uma semana de uso ou registrar que a amostra ainda é insuficiente para decidir.
- **Produção paga.** V21, capacidade aprovada, oferta revisada, privacidade, suporte, plantão, reversão e autorização da operação. Começar com lote restrito. Acompanhar 24 horas e sete dias antes de encerrar F44. M6 é opcional.

## Quando suspender e como voltar

Exposição entre contas, escrita sem autorização, cobrança indevida, perda de dados ou conclusão falsa exigem contenção imediata no fluxo afetado. Pausar novas entradas ou despesas, preservar evidência sanitizada, deixar leitura disponível quando segura, notificar o responsável e delimitar o impacto. Em saturação sustentada, restringir admissão e reduzir concorrência antes de aumentar capacidade às cegas.

Para reverter, registrar SHA anterior, confirmar compatibilidade do esquema, drenar trabalhos, reativar a versão estável, conciliar efeitos externos e repetir os casos afetados. Se houver perda de integridade, usar o ensaio de recuperação. Não desfazer migração destrutiva automaticamente. Liberar lotes gradualmente com responsável identificado.

## Registro da decisão em F44

| Informação | Evidência esperada |
| --- | --- |
| Versão e ambiente | SHA, artefato, migração e configuração sem segredos |
| Resultados | Casos V01–V21, links, falhas, escopo e retestes |
| Operação | RPO/RTO medidos, alarmes, capacidade e reversão ensaiada |
| Comercial | Versão do catálogo, custos por perfil, margem, revisão e suporte |
| Decisão | Liberar ou adiar, autor responsável, riscos, critérios de parada e próxima revisão |
| Estabilização | Medidas após 24 h e sete dias, incidentes, primeira entrega e assinaturas conciliadas |
