# Evidência sanitizada · separação controle/executor remoto de projeto

Data da rodada: 19 de dezembro de 2026.

Comando executado:

```text
./scripts/test_project_remote_executor.sh
```

Resultado do comando: aprovado, com PostgreSQL real, ponte de controle, processo executor separado, `/dev/kvm`, Firecracker/Jailer reais e microVM exclusiva descartável. Não houve fallback para execução no host. O processo executor foi iniciado com `DATABASE_URL` deliberadamente inválida e sem `FIO_CONTROL_SECRET`; concluiu o trabalho por canal remoto, demonstrando ausência de dependência de conexão direta ao banco e do segredo de controle.

## Resultado operacional da rodada

| Prova | Resultado observado |
| --- | --- |
| execução remota bem-sucedida | `processed=true`, `accepted=true`, `outcome=completed`, `exit_code=0`, `timed_out=false`, `database_url_used=false` |
| identidade da microVM | `microvm_id` igual ao UUID da operação e recibo `destroyed_at_epoch_seconds=1797689705` |
| boot/tempo da microVM | `boot_config_ms=57`, `channel_ms=1707`, `total_ms=1803` |
| saída confinada | `remote-ok` com digest SHA-256 e sem truncamento |
| artefato remoto | `result.json` de 25 bytes retornou em tar digestado e foi importado pelo pipeline central de evidências |
| importação central do artefato | `artifact_import.state=completed`, 1 objeto importado, 0 pendente, 0 rejeitado |
| inventário do executor | `remote-node-a`, contrato 3, 1 slot efetivo, digests SHA-256 válidos de kernel/rootfs persistidos |
| capacidade | com uma execução vigente, nova reivindicação remota retornou `capacity_wait`; lease vencido não bloqueou a recuperação |
| leases operacionais | 3 leases imutáveis, 3 execuções distintas e 3 digests de credenciais distintos |
| repetição de conclusão | segunda entrega retornou `already_reconciled`; nenhuma cobrança, execução ou importação duplicada |
| custo | 1 lançamento de 1 unidade somente na execução concluída; cancelamento e crash ficaram com `charge_amount=0` |
| cancelamento em execução | terminal `uncertain:cancelled_during_execution`, reserva `uncertain`, sem custo automático e sem microVM residual |
| crash do worker remoto | processo morto com microVM em execução; novo processo limpou 1 órfão, marcou `uncertain:worker_interrupted_execution_uncertain`, manteve reserva incerta e não repetiu automaticamente |
| RLS das leases | papel da aplicação sem contexto do espaço leu 0 lease |
| canal sem credencial | reivindicação sem Bearer retornou HTTP 401 |
| fila residual | nenhum trabalho `project.test_run` permaneceu `pending`/`running` ao final |
| resíduo Firecracker/Jailer | nenhum diretório das execuções permaneceu no workdir do executor |

## Estados finais observados

| Estado final da execução | Quantidade | Significado |
| --- | ---: | --- |
| `completed` | 1 | única execução que concluiu dentro da microVM e liquidou custo |
| `uncertain` | 2 | cancelamento após possível efeito e crash após início; ambos sem repetição/cobrança automática |

## Escopo e limite da prova

A prova usa dois processos na mesma máquina de desenvolvimento. Ela comprova protocolo remoto, ausência funcional de acesso ao banco no executor, isolamento KVM, reconciliação e sanitização central. Ainda não é homologação em dois hosts físicos. O canal usa credencial Bearer interna em loopback no teste; implantação real exige rede privada com TLS terminado/autenticado pela plataforma. mTLS, nonce persistente, credenciais distintas por nó, rotação de credenciais, inventário assinado, múltiplos nós concorrentes, supervisor com múltiplas microVMs por nó/workdir e separação de inferência/plano continuam pendentes antes de fechar F24/F50.
