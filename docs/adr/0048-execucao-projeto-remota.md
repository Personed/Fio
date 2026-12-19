# ADR 0048: canal controle/executor remoto para execução de projeto

## Estado

Aceito em modo teste na primeira fatia de separação física controle/executor de F24/F50/R16.

## Contexto

A execução direta de projeto já usava microVM Firecracker/KVM exclusiva, mas o processo orquestrador consultava o PostgreSQL, conhecia o segredo de controle e executava KVM no mesmo plano operacional. O contrato-alvo exige que o nó KVM não tenha acesso direto ao banco nem credenciais de clientes. Manter essa topologia impediria separar fisicamente controle e capacidade, ampliaria o impacto de comprometimento do nó e dificultaria medir/operar executores independentes.

A separação não pode transferir autorização, custo ou sanitização para o executor. O plano de controle precisa continuar responsável por intenção durável, admissão, concessão, reserva, reconciliação e evidências, enquanto o nó remoto executa somente trabalho já autorizado e digestado.

## Decisão

1. O binário operacional passa a ter dois modos explícitos para esta fatia. `--control-bridge` é um componente do plano de controle: conecta ao PostgreSQL, autentica nós e expõe endpoints internos `POST /internal/executor/project/{heartbeat,claim,state,complete}`. `--remote-project-once` e `--remote-project-executor` são o nó KVM: não abrem conexão com PostgreSQL e só falam com a ponte por HTTP autenticado.
2. O nó envia heartbeat com identidade, slots, versões de Firecracker/Jailer e SHA-256 real de kernel/rootfs. O inventário é persistido em `executor_nodes`. A ponte exige heartbeat recente e limita reivindicações simultâneas pelo número de slots do nó; leases vencidos não ocupam capacidade, enquanto leases ainda vigentes ocupam de forma conservadora.
3. Ao reivindicar `project.test_run`, o controle usa a fila durável existente e revalida execução, projeto, objetivo, concessão, política, reserva, simultaneidade e contrato comercial. Na mesma transação em que a execução passa a `running`, ele grava `executor_project_leases` imutável sob RLS com snapshot da execução, contrato de trabalho, digest e vencimento da credencial. Não há transação aberta durante a execução remota.
4. O controle monta o `WorkRequest` com os digests inventariados, emite `WorkCredential` operacional de curta duração e envia ao nó somente o necessário: UUID de operação, digest opaco do espaço, contrato, comandos, dependências declaradas, pacote autorizado e credencial daquela operação. O segredo de controle permanece na ponte. O nó recebe apenas o segredo distinto do canal interno; a ponte recusa inicialização se os dois segredos forem iguais e o modo executor recusa inicialização se `FIO_CONTROL_SECRET` estiver presente em seu ambiente.
5. O nó valida localmente preflight KVM, dependências da rootfs, digest real de kernel/rootfs/pacote e contrato antes de executar. Um lock exclusivo do workdir impede dois executores locais de interpretar microVMs ativas um do outro como órfãs; a concorrência desta fatia ocorre entre nós/workdirs, não dentro do mesmo workdir. Cada execução continua em microVM Firecracker/KVM exclusiva e descartável, com rede bloqueada por padrão. O nó consulta o estado de cancelamento pela ponte e destrói a microVM homônima quando cancelamento é registrado.
6. A conclusão leva resultado, tempos, destruição e tar de artefatos para a ponte. O controle confere lease/geração/nó, digest e vencimento da credencial, autenticação HMAC do resultado, limites e assinaturas dos artefatos antes de persistir. A condição `before_effect` é derivada no controle do tipo terminal, não da palavra do executor. Artefatos são revalidados do tar recebido, entram no staging transacional existente e passam pela sanitização/importação central de evidências. Custo e transição terminal continuam liquidados uma única vez pelo controle.
7. Repetição de conclusão é reconciliada: se o trabalho já está `done`, a entrega repetida da mesma geração/credencial retorna `already_reconciled` sem nova cobrança, novo artifact import ou mudança funcional. Se o worker remoto morre, outro nó/processo limpa órfãos locais ao iniciar; quando o lease expira, o controle não repete automaticamente uma execução que já estava `running`, preservando resultado incerto e reserva incerta para reconciliação.
8. Nesta fatia o canal usa credencial Bearer interna de pelo menos 32 bytes, bind explícito e comparação em tempo constante. O ambiente de teste usa loopback sem TLS; a implantação real precisa colocar esse canal em rede privada com TLS terminado/autenticado pela plataforma. Nonce/anti-replay de transporte, credenciais distintas por nó, rotação operacional e inventário assinado ficam para a fatia de produção.

## Alternativas consideradas

- **Manter o orquestrador remoto conectado diretamente ao PostgreSQL.** Rejeitado porque preservaria acesso direto ao banco no nó KVM e contradiz o contrato-alvo.
- **Colocar fila/custos no executor e apenas notificar o servidor.** Rejeitado porque autorização, cobrança e reconciliação deixariam o plano de controle, permitindo cobrança indevida ou evidência sem política.
- **Usar uma fila intermediária nova.** Rejeitado nesta fatia porque o PostgreSQL já é a fila durável autorizada; uma dependência adicional precisaria de medição e não eliminaria a necessidade do controle central.
- **Enviar somente referência ao pacote.** Rejeitado porque exigiria armazenamento compartilhado ou credencial de leitura no executor. O pacote autorizado é pequeno nesta fatia e viaja digestado pelo canal interno.
- **Esperar a separação completa de agente, planos e projetos em uma única entrega.** Rejeitado porque a fatia de `project.test_run` já prova a topologia sem bloquear o restante do roadmap; inferência de modelo e passos de plano continuam explicitamente no modo legado até suas próprias fatias.

## Origem e licença das dependências novas

Nenhum pacote externo novo foi incorporado ao workspace. `axum`, `reqwest`, `base64` e `libc` já estavam no lockfile por licenças permissivas e passaram a ser dependências diretas do binário `fio-orchestrator`. Nenhum código de terceiro foi copiado para o repositório.

## Medições e verificação esperada

`./scripts/test_project_remote_executor.sh` usa PostgreSQL real, ponte de controle, nó remoto em processo separado, Firecracker/Jailer e `/dev/kvm` reais. A prova deve demonstrar execução bem-sucedida com `DATABASE_URL` inválida no processo do executor, inventário persistido, credencial operacional emitida pelo controle, artefato importado pela sanitização central, cobrança única, repetição de conclusão `already_reconciled`, cancelamento com destruição sem custo indevido, crash do worker com limpeza de órfão e estado incerto sem repetição automática, RLS das leases e recusa 401 sem credencial do canal. O resultado operacional fica em `docs/evidence/f24-remote-executor/`.

## Limite desta fatia

Esta fatia cobre somente `project.test_run`. `agent.model_inference` e `agent.plan_step` ainda usam o caminho direto legado, que permanece disponível para compatibilidade/regressão e precisa ser removido ou isolado em fatias seguintes. A prova usa dois processos na mesma máquina de teste; ela comprova ausência de acesso ao banco e protocolo remoto, mas ainda não é homologação em dois hosts físicos. Não há mTLS, nonce persistente, credenciais distintas por nó, rotação de segredo, inventário assinado, múltiplos nós concorrentes em produção, supervisor com múltiplas microVMs por nó/workdir, spool durável de resultado no executor nem cobertura de inferência de modelo. Essas lacunas impedem fechar F24/F50.

## Reversão

A migração é aditiva: `executor_nodes` e `executor_project_leases` não alteram execuções antigas. Para reverter a operação remota, deixar de iniciar `--control-bridge`/executor remoto e drenar ou reconciliar leases abertos antes de voltar ao modo direto legado. Leases já gravados permanecem como trilha imutável sob RLS. Não há fallback para executar código de cliente no host.
