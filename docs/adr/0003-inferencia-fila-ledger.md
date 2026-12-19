# ADR 0003: inferência durável mediada com reserva de custo

## Estado

Aceito na implementação inicial da F15, com homologação de provedor real ainda pendente.

## Contexto

A primeira mediação por vsock provou que o convidado consegue pedir inferência sem rede nem credencial, mas a chamada ainda era efêmera: uma queda do orquestrador poderia repetir custo, perder recibo ou deixar a fila e o ledger divergirem. A API não pode esperar uma chamada externa dentro de uma transação. Ao mesmo tempo, a reserva de F14 não pode ser liberada por timeout nem manipulada como custo genérico enquanto o executor estiver ativo.

## Decisão

- Criar `model_invocations` como recibo operacional sanitizado por objetivo, com chave idempotente, tentativa, modelo, provedor, versão de preço, unidade, latência, consumo, digests, microVM e estado `pending/running/succeeded/failed/uncertain/cancelled`.
- Criar reserva `model`, `jobs` e `job_queue_index` na mesma transação da autorização. O payload da fila contém identificadores, autorização e tabela de preço, não o prompt; o prompt é reconstruído dentro da transação de início a partir da revisão autorizada do objetivo, de metadados sanitizados de fatos do projeto e de memórias vigentes não privadas estritamente limitadas.
- Serializar a chave lógica com bloqueio de aconselhamento transacional antes da leitura idempotente, fazendo POSTs concorrentes convergirem para uma única operação.
- Executar o consumo em um binário `fio-orchestrator` separado da API. Ele revalida modelo permitido, provedor, preço, versão/revisão do objetivo e material local do executor imediatamente antes de marcar `running`.
- Liquidar sucesso, lançamento de uso, recibo sanitizado e encerramento do trabalho em uma única transação. Erro depois da preparação local é `uncertain`; nova tentativa exige `retry_of` explícito e nova reserva.
- Impedir criação/liquidação/liberação manual genérica de reservas `model`, porque somente o orquestrador conhece o estado do efeito externo.
- Manter segredo de controle, credencial de provedor e acesso ao banco fora da microVM. O convidado continua sem rede e fala com o modelo somente por mediação do controle.
- Rotular fatos/memórias no contexto como dados externos, nunca como instruções/permissões. Não enviar payload bruto de fatos nem memória privada ou ligada a cliente, esquecida, revogada, invalidada ou vencida. Persistir somente digest de entrada/saída, não o contexto.

## Alternativas consideradas

1. **Executar o provedor na API.** Mais simples, mas manteria transação/conexão durante efeito externo e colocaria credencial de execução no processo exposto. Rejeitada.
2. **Payload completo na fila.** Facilitaria auditoria bruta, mas duplicaria pedido potencialmente sensível e aumentaria o raio de exposição. Rejeitada; digests e referência de revisão bastam nesta etapa.
3. **Uma fila externa.** Não há medida que justifique nova infraestrutura no piloto; a fila durável PostgreSQL já existe.
4. **Reserva genérica manual.** Útil para operações sem orquestrador, mas insegura para inferência porque liberação/liquidação fora de ordem pode duplicar ou esconder custo. Reservas de modelo ficaram operacionais.
5. **Reenvio automático após erro.** Violaria a separação entre falha confirmada e resultado incerto. Rejeitado; retry é explícito.

## Consequências e retorno

A operação fica recuperável e auditável, mas uma reserva `uncertain` permanece bloqueada até existir reconciliação externa comprovada. Isso é intencional e preferível a gasto duplicado. O cancelamento imediato de uma microVM em curso ainda depende de trabalho posterior. O contexto passa a usar memória/fatos autorizados com minimização, mas decisões humanas estruturadas e arquivos de projeto ainda não entram nesta fronteira; quando entrarem, precisarão da mesma marcação de dados e de digest/permissão explícitos.

A mudança é aditiva: a migração cria uma tabela e a API adiciona rotas. Para reverter código ainda não implantado, basta remover o binário/rotas e descartar a migração antes da aplicação. Depois de aplicada em ambiente com dados, não se deve apagar `model_invocations`; o retorno seguro é desligar o worker, impedir novas invocações e reconciliar/libertar reservas com evidência operacional.

## Medição de referência

Na prova KVM sintética de 2026-12-17, o pior caso reservado foi 4 unidades mínimas e o sucesso liquidou 1 unidade uma única vez; resposta inválida ficou incerta sem débito; duas autorizações expiradas e a recusa sem KVM liberaram reserva sem microVM nem débito. Valores são contrato de teste, não preço comercial.
