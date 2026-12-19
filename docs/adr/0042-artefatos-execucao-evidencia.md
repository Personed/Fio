# ADR 0042: transferir artefatos da microVM para evidência sanitizada sem compartilhar filesystem do executor

## Estado

Aceito em modo teste na fatia operacional de F24/F26.

## Contexto

A execução `project.test_run` já transporta os artefatos confinados para o orquestrador com digest e limites, mas inicialmente persistia apenas metadados no resultado. Isso impedia a geração automática de evidência F26. O executor não pode depender do filesystem do servidor central, porque a separação física dos nós é um objetivo arquitetural; também não pode simplesmente copiar bytes para o armazenamento final sem sanitização e sem recuperação depois de falha.

## Decisão

1. O orquestrador grava os bytes transportados em `project_execution_artifact_staging`, sob RLS e na mesma transação que conclui a execução, liquida o custo e enfileira `project_artifact_import`. Essa tabela é uma fila de transferência durável e interna, não o armazenamento final de evidências.
2. Um worker do servidor central importa os bytes. Ele cria um manifesto F26 determinístico por execução, usando a retenção do contrato do período que autorizou a execução, mesmo que a assinatura já tenha mudado ou terminado quando a importação ocorrer.
3. Cada artefato tem digest conferido, caminho normalizado, formato inferido por extensão/conteúdo UTF-8 e sanitização obrigatória. Artefatos técnicos aceitos ficam como `technical_original`/`restricted_original`; formatos não suportados, inválidos ou com segredo forte são rejeitados de forma explícita e não viram objeto de evidência.
4. O objeto final é gravado no filesystem controlado pelo servidor e ativado somente depois da escrita e do digest. Quando a importação termina — importada ou rejeitada — os bytes temporários são removidos da fila de transferência. O resultado da execução passa a apontar manifesto, objetos, contagens e rejeições.
5. As chaves de manifesto, objeto e job são determinísticas. Falhas transitórias de banco ou filesystem repetem o job sem duplicar evidência; inconsistências de idempotência ficam isoladas para investigação em vez de serem reescritas.

## Alternativas consideradas

- **Gravar diretamente no filesystem de evidências pelo orquestrador.** Rejeitado porque acopla o nó executor ao armazenamento do servidor e impede a separação física pretendida.
- **Manter os bytes finais no PostgreSQL.** Rejeitado porque o contrato de F26 é armazenamento de bytes controlado pelo servidor fora do banco.
- **Importar sincronamente antes de concluir a execução.** Rejeitado porque a escrita em filesystem não participa da transação PostgreSQL e transformaria uma falha operacional de importação em incerteza desnecessária sobre um teste já medido e cobrado.
- **Criar endpoint interno autenticado para upload.** Rejeitado nesta fatia porque exigiria nova credencial servidor-orquestrador; a fila transacional existente já preserva intenção antes do efeito e funciona com executor fisicamente separado.

## Medições e verificação esperada

`./scripts/test_project_execution_integration.sh` deve comprovar em PostgreSQL e KVM reais que:

- `result.json` sai da microVM, é importado automaticamente, aparece em manifesto `kvm`/`firecracker-kvm` na consulta F26 do objetivo e existe no filesystem com o mesmo SHA-256;
- artefato sintético com segredo é bloqueado, não vira objeto, tem seus bytes temporários limpos e aparece como rejeição visível no resultado;
- repetição da execução não cria segundo job de execução, segunda importação ou segundo débito;
- cancelamento, recuperação de queda e isolamento por espaço continuam íntegros.

## Limite desta fatia

A importação ainda cobre somente os formatos `json`, texto UTF-8, PNG/WebP e MP4/WebM. Caminhos aninhados são codificados em um nome de arquivo seguro e determinístico. A intenção pode carregar `criterion_key` validado na revisão vigente; sem esse vínculo, objetivos com vários critérios usam a chave genérica `project_execution` para não atribuir prova ao critério errado. Artefatos binários arbitrários e mídia segura para cliente continuam sem sanitização automática. Se um job morrer por falha persistente de infraestrutura antes da classificação, a fila interna pode reter bytes brutos para recuperação operacional; essa situação é exceção auditável e precisa de reprocessamento ou limpeza operacional, não descarte silencioso. Importação real de repositório, manifesto completo de dependências autorizadas e separação física medida do executor continuam pendentes.

## Reversão

A migração é aditiva. Para reverter a operação, deixar de enfileirar `project_artifact_import` em nova revisão e preservar manifestos, objetos, rejeições e trilhas já gravados. A fila interna pode ser drenada antes da reversão; evidências ativadas e custos históricos não são apagados.
