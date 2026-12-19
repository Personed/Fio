# ADR 0041: ligar execução de projeto à fila, política e custo sem host fallback

## Estado

Aceito em modo teste na fatia operacional inicial de F24/R12.

## Contexto

A execução Firecracker de projeto já provava isolamento, runtime fixado, artefatos confinados e descarte em exemplos diretos, mas não era uma operação do produto: não passava pela política de ferramentas, não ficava em fila durável, não revalidava concessão/plano antes do efeito e não reconciliava cobrança. Executar esse trabalho no consumidor do servidor central misturaria controle e executor, além de violar a fronteira operacional desejada.

## Decisão

1. Manter `project.test_run` como ferramenta tipada do registro existente. A admissão continua exigindo escopo, concessão delimitada e reserva `microvm`; o corpo da requisição passa a exigir formato contratado, entrada confinada, argumentos tipados e exatamente uma fonte de pacote. A fonte inicial foi conteúdo em base64; o ADR 0047 acrescenta tarball de repositório GitHub autorizado. O servidor calcula ou normaliza o digest, persiste intenção/pacote sob RLS e não executa o conteúdo.
2. Usar um tipo de fila separado, `project.test_run`, reivindicado somente pelo `fio-orchestrator`. O consumidor genérico do servidor continua limitado a ferramentas de controle e não disputa código de cliente.
3. Revalidar antes do efeito, no orquestrador: revisão da política, concessão, projeto/instalação, estado do objetivo, reserva, assinatura vigente, simultaneidade do plano considerando inferências e execuções de projeto sob lock transacional por espaço, conversão comercial de minutos e capacidade global de microVMs. Nesta etapa `project.test_run` é capacidade operacional central de qualquer plano com execução ativa; os limites comerciais vêm de simultaneidade, reserva e minutos, não de um complemento opcional. Mudança ou indisponibilidade recusa antes do efeito; ocupação temporária reenfileira sem custo.
4. Executar somente em microVM Firecracker/KVM exclusiva, com rootfs de runtime somente leitura, disco efêmero, rede negada por padrão, credencial curta, digest de pacote/kernel/rootfs e destruição obrigatória. Não há fallback para host em nenhum ambiente.
5. Persistir no resultado dados operacionais limitados: saída truncada, digests, artefatos por caminho/tamanho/hash, microVM, tempos, recibo de destruição, isolamento e cobrança. Os bytes dos artefatos seguem a transferência durável e a sanitização F26 descritas no ADR 0042; o PostgreSQL não é o armazenamento final de evidências.
6. Liquidar o débito uma única vez a partir da medição real da microVM e da conversão imutável do contrato comercial, limitado ao teto reservado. Falha comprovada antes do efeito libera a reserva; resultado incerto preserva a reserva para reconciliação e não é repetido automaticamente.
7. Permitir cancelamento idempotente enquanto o trabalho está pendente ou em execução. Pendente marca fila/execução como canceladas, grava auditoria e libera a reserva sem custo. Em execução grava somente uma intenção de cancelamento; o orquestrador a observa, destrói a instância homônima e reconcilia conservadoramente: se ainda não houve possibilidade de efeito, cancela e libera; se o código pôde executar ou a resposta se perdeu, marca incerto, preserva reserva e não cobra/repete automaticamente. Sucesso comprovado antes da interrupção continua sucesso, sem fingir cancelamento retroativo.
8. Vincular o ID da microVM à operação não nula. Quando uma execução `running` reaparece com lease vencida após queda do worker, não repetir o efeito: limpar somente a instância homônima validada pelo pid/cgroup, marcar execução e reserva como incertas, auditar e encerrar o job. Nenhum resíduo é reutilizado por outro trabalho.

## Alternativas consideradas

- **Executar no worker genérico do servidor.** Rejeitado porque aproxima código de cliente do controle e impede separação operacional do executor.
- **Criar uma API paralela de execução.** Rejeitado porque duplicaria concessão, auditoria, reserva e idempotência já tipados na política de ferramentas.
- **Guardar os bytes finais dos artefatos no PostgreSQL.** Rejeitado porque artefatos podem ser volumosos e pertencem ao armazenamento F26; o ADR 0042 permite apenas uma fila interna temporária de transferência, limpa após importação ou rejeição.
- **Cobrar valor fixo sem medir a microVM.** Rejeitado porque ignora a conversão de minutos e a reconciliação exigida.
- **Cancelar retroativamente uma execução já reivindicada.** Rejeitado porque esconderia incerteza; a interrupção em execução é melhor-esforço e conservadora, nunca uma reescrita de um sucesso ou efeito já comprovado.

## Medições e verificação esperada

`./scripts/test_project_execution_integration.sh` deve comprovar em PostgreSQL e KVM reais:

- fila pendente sem `microvm_id` e sem custo antes do worker;
- pacote Node digestado executado em microVM exclusiva com rootfs somente leitura, rede bloqueada, artefato confinado e recibo de destruição;
- concessão/reserva/plano revalidados, disputa de duas execuções serializada pelo limite do plano, custo único liquidado por execução e repetição idempotente sem segundo job/microVM/débito;
- cancelamento pendente sem microVM/custo, com reserva liberada, auditoria e repetição idempotente; cancelamento solicitado com execução `running`, destruição da instância e reconciliação sem custo indevido;
- recuperação conservadora de worker interrompido, com execução/reserva incertas, sem custo/repetição automática e remoção de resíduo da instância homônima;
- isolamento por espaço na consulta.

`./scripts/test_tool_policy_flow.sh` deve continuar comprovando que decisões negadas não criam jobs e que revogação antes do efeito é auditada sem executar código.

## Limite desta fatia

A importação de repositório foi complementada pelo ADR 0047 com limites explícitos de tarball pequeno. Dependências arbitrárias/`package-lock` do projeto e separação física/capacidade medida do nó executor continuam pendentes. A transferência de artefatos para F26 é complementada pelo ADR 0042.

## Reversão

A migração é aditiva. Para reverter a operação, deixar de aceitar `package` em `project.test_run` e remover o tipo de fila do orquestrador em nova revisão, preservando execuções, auditoria, reservas e lançamentos históricos. Não apagar pacotes, resultados ou custos já persistidos.
