# Contrato controle ↔ orquestrador ↔ microVM

Este documento fixa a versão 3 do contrato implementado em `crates/firecracker/src/contract.rs`. Ele separa três planos:

1. **Controle Rust**: sessões, autorização, custos, fila, estado durável e reconciliação. Nunca executa código de cliente e nunca envia credenciais permanentes ao executor.
2. **Orquestrador Rust no nó KVM**: confere disponibilidade, digest de kernel/rootfs, capacidade e ciclo de vida Firecracker/Jailer. Não tem acesso direto ao banco nem credenciais de clientes.
3. **Convidado descartável**: recebe somente o pacote autorizado, canal curto e comandos permitidos. Não recebe token de banco, segredo da plataforma, credencial permanente ou acesso ao host.

Não existe fallback para execução de código de cliente no host. Se KVM, Firecracker, imagem ou capacidade faltar, a operação fica bloqueada/desconhecida com reconciliação.

## Pedido versionado

`WorkRequest` usa `contract_version = 3` e contém:

- `operation_id` UUID e `operation_key` estável;
- `workspace_opaque`, sempre digest opaco, nunca o UUID interno do espaço;
- tipo separado `agent_runtime`, `project_code` ou `media_job`;
- `revision_set_digest` e `input_package_digest`;
- digest SHA-256 de kernel e rootfs;
- lista fechada de comandos com programa, entrada confinada de pacote quando aplicável, argumentos, diretório e nomes de variáveis permitidas — sem valores secretos;
- limites de vCPU, RAM, disco, processos, tempo total, inatividade e bytes de saída;
- rede negada por padrão e canais de controle explícitos;
- política de artefatos permitidos;
- restauração somente por estado lógico digestado, nunca por snapshot de memória de outro trabalho;
- emissão e vencimento.

A serialização de assinatura é JSON canônico com chaves ordenadas. Digitais têm 64 caracteres hexadecimais. Pedido vencido, versão divergente, limite ausente, imagem sem digest ou variável com nome de segredo/token é recusado antes do aceite.

No contrato v3, o transporte inicial de código de projeto não exige que todo o payload caiba no quadro de contexto. O contexto declara `payload_digest`, `payload_bytes` e `protocol_version = 5`; o controle envia chunks ordenados de até 16 KiB por vsock até 1 MiB. O convidado rejeita sequência divergente, tamanho excedente e digest final divergente antes de executar. Isso amplia pacotes sem abrir rede, montar diretório do host ou persistir resíduo. O formato `tar_static` aceita somente diretórios e arquivos regulares sem links, com até 64 entradas, caminhos confinados sem absoluto/`..`, checksum tar válido e conteúdo total dentro do teto digestado. Dependências assim ficam fixadas pelo digest do pacote autorizado; fontes externas/gerenciadores ainda exigem política própria.

Na versão 5, uma execução pode conter uma pipeline sequencial de até quatro comandos. Cada comando do `WorkRequest` precisa declarar `package_entry` relativa e confinada; para `tar_static`/executável o programa é a entrada confinada e para `node22_script` o programa é `runtime:node22`, com a entrada `.js`/`.mjs` executada pelo Node 22 fixado na rootfs. O diretório é `/work`, argumentos são tipados/limitados e nenhum shell ou variável de ambiente controlada pelo cliente é usado. O convidado extrai uma única vez o pacote digestado, executa os comandos em ordem compartilhando somente o disco efêmero da execução e para na primeira saída não zero, erro de execução ou timeout. Não há continuação implícita, paralelismo nem comandos condicionais. O tempo de parede é total da pipeline; o orçamento de CPU restante é recalculado entre comandos a partir do consumo de processos filhos já encerrados. Cada comando retorna índice, entrada, código, timeout, saídas limitadas, digests, truncamento e duração. O resultado agregado preserva compatibilidade operacional: aponta o comando que determinou o resultado — a primeira falha/timeout ou o último comando bem-sucedido — sem substituir os resultados separados. Variáveis de runtime são somente valores fixos da plataforma, não segredos nem dados do cliente.

Dependências de navegador/teste são pré-instaladas por versão e digest; bibliotecas de sistema vêm de snapshot Ubuntu assinado e pacotes `.deb` fixados por versão/SHA-256, nunca do estado variável do builder. Arquivos produzidos pelos comandos somente em `/work/out` podem retornar como artefatos ao final da pipeline: o convidado monta tar sem compressão, rejeita links/tipos especiais/caminhos inseguros, limita quantidade e bytes, envia chunks ordenados de até 16 KiB e autentica digest/quantidade/tamanho no resultado HMAC, que também cobre os digests/metadados dos comandos executados. O host valida novamente o tar antes de disponibilizar arquivos, confere a sequência de comandos contra o contrato e não confia em stdout como manifesto. Execuções de navegador que ultrapassam cinco segundos precisam de teto de inatividade compatível com o teto máximo da execução; o encerramento por inatividade não pode matar uma execução ativa dentro do prazo contratado.

## Credencial e canal

`issue_credential` gera `WorkCredential` com operação, geração de lease, vencimento curto e token HMAC-SHA256 sobre o pedido canônico. O segredo de controle não entra no convidado. O token prova somente aquela operação/geração e expira; não é credencial de plataforma nem autoriza outro trabalho.

A conversa operacional entre controle e orquestrador deve autenticar esse token e registrar aceite, início, cancelamento ou perda. O convidado nunca recebe o segredo usado para verificar o canal. Resultados usam recibo separado assinado no plano de execução e verificado antes de alterar estado. `ContractSupervisor::with_secrets` separa a chave de admissão da chave de recibos; ambas ficam fora da microVM e podem ser rotacionadas independentemente.

## Estados e recibos

Estados modelados: `accepted`, `running`, `finished`, `cancelled` e `unknown`.

- `accepted`: pedido válido e único foi entregue ao orquestrador;
- `running`: orquestrador confirmou início na geração atual;
- `finished`: recibo íntegro e assinado foi aceito;
- `cancelled`: cancelamento confirmado; resultado tardio é rejeitado sem alterar estado;
- `unknown`: queda ou cancelamento incerto; precisa reconciliar antes de repetir.

`ExecutionReceipt` contém versão, operação, geração, consumo medido, digest de saída, instantes e autenticação. O supervisor consulta por `operation_id`, aceita repetição bit a bit como duplicata ignorada e rejeita recibo alterado, geração antiga, versão incompatível ou chegada após cancelamento. Um recibo tardio íntegro da geração cancelada é preservado em `late_receipts` para reconciliação de consumo, mas retorna `LateResult` e não reabre o efeito funcional cancelado.

## Ligação com Firecracker

`microvm_spec_from_work` valida novamente os digests dos arquivos reais e converte limites para `MicroVmSpec`; `validate_input_package_digest` faz o mesmo para o pacote de entrada antes de disponibilizá-lo. O UUID interno do espaço é passado separadamente pelo controle e não aparece no pedido do convidado. A política concreta atual continua com rede Firecracker desabilitada; canais autorizados precisam ser implementados por mecanismo explícito antes de qualquer acesso externo.

O ciclo real de boot, cgroup, jailer, inatividade, cancelamento e descarte permanece no orquestrador de `lib.rs`. O agente convidado inicial e execuções isoladas de projeto já existem.

## Canal remoto implementado para `project.test_run`

A primeira separação operacional usa uma ponte de controle (`--control-bridge`) e um nó de projeto (`--remote-project-once` ou `--remote-project-executor`). A ponte permanece no plano de controle: conecta ao PostgreSQL, revalida intenção, política, concessão, reserva e simultaneidade, persiste lease imutável por geração, emite a credencial operacional e reconcilia custo/evidência. O nó KVM não abre conexão com o banco. Ele registra inventário/digests, reivindica somente `project.test_run`, valida imagens/pacote/contrato localmente, executa a microVM exclusiva, consulta cancelamento e devolve resultado/artefatos à ponte.

O canal interno é autenticado por credencial de canal distinta do segredo de controle. O modo executor recusa inicialização se `FIO_CONTROL_SECRET` estiver presente em seu ambiente; o nó nunca recebe esse segredo, credenciais de clientes ou acesso direto ao banco. O convidado continua sem esses segredos e sem rede por padrão. A repetição de conclusão da mesma geração/credencial reconcilia como duplicata; queda depois do início preserva resultado incerto em vez de repetir automaticamente.

Esta é uma fatia parcial: inferência de modelo e passos de plano ainda usam o caminho direto legado. A prova local usa processos separados na mesma máquina; homologação em hosts físicos distintos, TLS/mTLS operacional, anti-replay por nonce, credenciais distintas por nó, rotação e inventário assinado permanecem obrigatórios antes do fechamento de F50/F24.

## Simulador de contrato

`FakeExecutor` é somente teste de contrato. Ele registra aceites/cancelamentos e pode simular atraso, queda antes do aceite e cancelamento sem resposta. O simulador não executa código, não substitui KVM e não pode ser usado como prova de isolamento ou homologação.
