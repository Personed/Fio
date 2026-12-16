# Evidência sanitizada F50 · runtime inicial em KVM

Data UTC da coleta: 2026-12-16. Comando: `./scripts/test_kvm_agent.sh reports/kvm-agent-final2`. Ambiente: Linux com `/dev/kvm`, Firecracker/Jailer locais, PostgreSQL não utilizado nesta prova, sem Docker e sem dados reais.

## Resultados principais

- Boot/configuração da microVM única: 81 ms; canal: 1297 ms; total com destruição: 1408 ms.
- Duas microVMs sucessivas para o mesmo espaço: `distinct_microvms=true`, `second_restored=true`.
- Duas microVMs concorrentes em espaços distintos: `distinct_microvms=true`.
- Cancelamento imediato: 113 ms com recibo de destruição.
- MicroVM sem canal removida por inatividade: `true`.
- Órfão intencional reconciliado: 1 recurso.
- `/dev/null` como KVM foi rejeitado antes da criação; não houve fallback no host.

## Inventário

- Firecracker v1.18.0
- Jailer v1.18.0
- kernel convidado `vmlinux-6.18.65`
- rootfs mínima SHA-256 `40c576742e63a93f3d4de05154e5424530543ae4c8b232e6fffe1e593254a86e`
- agente convidado SHA-256 `eb0d4558ff501d35d5a88bfbe310db4f0a5ebc3212b3cd7c7f05f47709a58473`

## Limitações

Proposta determinística, sem inferência de modelo, sem integração ao banco/fila/objetivos, sem nó executor separado e sem recibo completo de consumo/custo. Na disputa de duas microVMs, uma partida teve cerca de 5 s de contenção de orquestração; isso precisa ser investigado/medido nas frentes de capacidade, sem invalidar o isolamento observado. Os JSONs preservam IDs aleatórios de operações/microVMs apenas para correlação e não contêm segredos nem dados pessoais.
