# Evidência sanitizada F24 · operação durável em fila/KVM

Data UTC da coleta: 2026-12-19. Dados exclusivamente sintéticos. Comandos: `./scripts/test_project_execution_integration.sh` e `./scripts/test_tool_policy_flow.sh` em Linux com `/dev/kvm`, Firecracker/Jailer locais, PostgreSQL real e rootfs Node 22 fixada.

## Resultados principais

- A execução autorizada ficou inicialmente `queued/pending`, sem microVM associada e sem lançamento de custo. Um `criterion_key` válido ficou vinculado à intenção; chave inexistente ou não textual foi recusada antes da fila com `invalid_execution_criterion` e zero execução persistida.
- O orquestrador separado executou o pacote Node digestado em microVM Firecracker/KVM exclusiva, com rede bloqueada, artefato `result.json` confinado, digest de saída/artefato e recibo de destruição. Duas execuções disputaram o limite de simultaneidade do plano: uma executou e a outra foi reenfileirada antes do efeito, completando depois sem exceder o plano.
- Os bytes dos artefatos saíram da microVM por fila interna durável e transacional. O servidor importou `result.json` como evidência técnica F26 vinculada ao critério `c1`, com origem KVM/ambiente Firecracker, retenção do contrato original e bytes no armazenamento de objetos. O artefato sintético `secret.txt` foi rejeitado antes do armazenamento por segredo detectado. Ao final não restaram bytes no staging PostgreSQL nem objeto de evidência para o artefato rejeitado.
- O custo foi liquidado uma única vez (`1` crédito sintético por execução concluída) e a repetição idempotente não criou segunda microVM, job ou débito. A consulta autenticada de manifestos listou um objeto ativo por execução, sem expor o artefato rejeitado.
- O cancelamento de uma execução ainda pendente foi idempotente, marcou job/execução como cancelados, liberou a reserva sem custo e gravou auditoria `cancelled_before_execution`. Uma execução `running` recebeu cancelamento pelo dono: a instância homônima foi destruída e o resultado ficou incerto com reserva incerta, sem custo. Outra execução `running` com lease vencida simulou queda do worker: virou incerta, sem custo/repetição automática, e o resíduo homônimo do jail foi removido.
- A consulta por outro espaço retornou 404. A prova de política separada confirmou revogação antes do efeito e ausência de jobs para execuções negadas.

## Arquivos

- `teste-integracao.txt`: saída final da prova ponta a ponta.
- `worker-sucesso.json`: retorno operacional sanitizado do worker.
- `worker-cancelamento.json`: confirmação sanitizada de destruição dirigida da microVM em execução.
- `resumo.json`: execuções, reservas, uso, auditoria, staging sem bytes remanescentes, manifestos e objetos extraídos do PostgreSQL sintético.

## Limites

Não há importação real de repositório, manifesto de dependências autorizadas do projeto, pipelines com vários comandos nem cancelamento cooperativo de microVM já iniciada. Controle e executor foram executados no mesmo nó de desenvolvimento; separação física/capacidade medida continua pendente. A importação automática cobre somente os formatos e visibilidades do ADR 0042; mídia segura para cliente e binários arbitrários continuam sem sanitização automática.
