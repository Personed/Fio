# Evidência sanitizada F15 · fila, ledger e KVM

Data UTC da coleta: 2026-12-17. Dados exclusivamente sintéticos. Comandos: `./scripts/test_model_invocation_api.sh` e `./scripts/test_model_invocation_kvm.sh` em Linux com `/dev/kvm`, Firecracker/Jailer v1.18.0, PostgreSQL 14 real e provedor determinístico.

## Resultados principais

- API criou invocação pendente, reserva `model` de 4 unidades mínimas no pior caso, trabalho durável e payload sem prompt duplicado; enquanto a fila permaneceu em espera, a invocação ficou `pending`, `microvm_id` nulo e zero entrada/quantidade de custo de modelo. Repetição retornou a mesma invocação, oito POSTs concorrentes convergiram para o mesmo ID, troca de payload com a mesma chave deu 409, modelo fora da lista deu 409 e outro espaço não viu registros.
- O endpoint manual genérico de liberação recusou a reserva operacional de modelo com `system_managed_reservation`.
- Worker executou a inferência dentro de microVM Firecracker descartada. Sucesso persistiu `status=succeeded`, latência, 120/30 tokens, custo estimado 1, digests de 64 caracteres, microVM e proposta curta; a fila ficou `done` e houve exatamente um débito de 1.
- Resposta inválida controlada ficou `uncertain:invalid_plan`, sem débito e com reserva `uncertain`. Uma nova tentativa explícita (`retry_of`) executou como `attempt=2`, usou outra microVM e terminou com dois débitos totais de 1 cada.
- Mudança da lista de modelos e mudança da versão do objetivo expiraram autorizações antes do efeito; essas reservas foram liberadas sem débito e sem microVM. Com `FIO_KVM_PATH=/dev/null`, o trabalho falhou antes do efeito como `executor_unavailable`, sem microVM, sem fallback e sem débito.
- Não há prompt, resposta bruta do modelo ou credencial nos arquivos. IDs e digests são de execução sintética.

## Arquivos

- `teste-api.txt`: saída do teste de API/fila/idempotência/isolamento.
- `teste-kvm.txt`: saída da campanha KVM.
- `invocacoes-kvm.json`: recibos persistidos sanitizados.
- `reservas-kvm.json`: conciliação de reservas/uso.
- `worker-*.json`: resultados operacionais das execuções, rejeições e recusa sem KVM.

Limitações: provedor externo real ainda não homologado; cancelamento imediato de microVM em execução ainda não existe; o nó executor continua precisando de separação física/capacidade medida. O teste de expiração por objetivo alterou `goals.version` diretamente no banco sintético para simular uma edição concorrente, sem representar um fluxo de usuário completo.
