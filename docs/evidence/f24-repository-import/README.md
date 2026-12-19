# Evidência sanitizada · importação de repositório autorizado em F24

Data da rodada: 19 de dezembro de 2026.

Comando executado:

```text
./scripts/test_project_repository_import.sh
```

Resultado do comando: aprovado, com PostgreSQL real, `/dev/kvm`, Firecracker/Jailer reais, orquestrador nativo e mock HTTP local explicitamente identificado do endpoint GitHub. Não houve fallback para execução no host.

## Resultado operacional da rodada

| Prova | Resultado observado |
| --- | --- |
| revisão exata `1111111111111111111111111111111111111111` | tarball baixado pelo servidor, normalizado e executado na microVM |
| digest normalizado dos dois downloads com ordem/metadados diferentes | `ae7bee48d7ce52c9a238ef6ff80334fb43842bdbdb7e7fca0f63d203770da14c` em ambos |
| tamanho do pacote normalizado | 3.072 bytes |
| execução KVM real | `processed=true`, `outcome=completed`, `exit_code=0`, `timed_out=false`, `boot_config_ms=53`, `total_ms=1846`, `microvm_id` igual à execução e `destroyed_at=1797684433` |
| repetição idempotente da admissão | mesma execução retornada; nenhum pacote, trabalho ou custo duplicado |
| custo durante preparação | zero unidades antes do efeito |
| custo final | 1 lançamento de 1 unidade, somente na execução concluída |
| cancelamento de execução `queued` | trabalho `project.test_run` cancelado antes da reivindicação e reserva liberada |
| cancelamento durante download | trabalho de preparação ficou `cancelled` após 1 tentativa; nenhum pacote, trabalho de microVM ou custo |
| instalação suspensa durante download | `failed` com `installation_not_active`, sem pacote/microVM/custo |
| repositório renomeado durante download | `failed` com `repository_prepare_policy_changed`, sem pacote/microVM/custo |
| tarball contendo symlink | `failed` com `repository_archive_invalid`, sem pacote/microVM/custo |
| revisão ausente no provedor | `failed` com `repository_archive_unavailable`, sem pacote/microVM/custo |
| credencial | endpoint mock confirmou autenticação de aplicativo, escopo `contents: read`, `Authorization` somente na chamada da API e ausência de `Authorization` na transferência pós-redirect; o token não é persistido nem enviado ao convidado |
| isolamento de espaço | outro espaço recebeu 404 na execução e não leu `project_execution_package_sources` sob RLS |
| preparação morta/esgotada | reconciliada como `repository_prepare_worker_exhausted`, sem pacote/microVM/custo |
| fonte com formato executável único | rejeitada na admissão com `invalid_execution_package_source`, antes de qualquer intenção |

## Trilha resumida observada

| Estado final | Quantidade na rodada | Significado |
| --- | ---: | --- |
| `completed` | 1 | única execução que chegou à microVM |
| `cancelled` | 2 | uma fila pendente e uma preparação em download canceladas antes do efeito |
| `failed` | 6 | revogação, mudança de alvo, preparação morta, symlink, revisão ausente e redirecionamento inválido antes do efeito |

A auditoria de `preparation` conteve decisão `allowed` apenas nas duas execuções que receberam pacote normalizado; as seis falhas anteriores ao efeito ficaram `denied` com o motivo técnico correspondente. Todas as reservas que não chegaram ao efeito terminaram `released`; somente a reserva da execução concluída terminou `settled`.

## Escopo e limite da prova

O mock local implementa os endpoints HTTP usados pelo servidor, valida os cabeçalhos e retorna tarballs sintéticos controlados. Ele não é uma instalação GitHub externa real. A implementação de produção usa o `api_base` configurado, JWT RS256 do aplicativo e token de instalação com escopo `contents: read`; a homologação contra uma instalação GitHub real continua pendente junto com o restante da issue #25. Os tarballs desta fatia são pequenos e compatíveis com os limites explícitos de 1 MiB, 64 entradas e caminhos confinados.
