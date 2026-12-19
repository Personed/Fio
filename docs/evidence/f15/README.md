# Evidência sanitizada F15 · adaptador de modelo mediado

Data UTC da coleta: 2026-12-16. Comando principal: `./scripts/test_kvm_agent.sh reports/kvm-model-final2`. Ambiente: Linux com `/dev/kvm`, Firecracker/Jailer v1.18.0, provedor de teste determinístico, sem Docker, sem chamada externa e sem dados reais.

## Resultados

- O convidado dentro da microVM pediu inferência pelo vsock; o controle executou o adaptador fora do convidado e devolveu um plano validado.
- O recibo sanitizado contém modelo `modelo-teste-v1`, versão de preço `precos-teste-2026-12-16`, uso determinístico de 120 unidades de entrada e 30 de saída, custo estimado de 1 unidade mínima USD, digests e latência, sem prompt/resposta em claro.
- A proposta autenticada do convidado foi `read_first` com dois passos propostos.
- `wrong_model`, `invalid_json`, `truncated` e `unavailable` foram rejeitados pelo intermediário antes de qualquer efeito.
- A microVM foi destruída nos caminhos de sucesso e falha; restauração, concorrência, inatividade, reconciliação de órfão e ausência de KVM permaneceram válidas na mesma campanha.

`summary.json` preserva os resultados e razões curtas das falhas. Logs completos do kernel não são versionados porque não acrescentam prova e poderiam misturar ruído operacional.

## Limitação

Não houve homologação com provedor real. O adaptador compatível com Chat Completions por HTTPS está implementado, mas continua pendente de credencial e modelo escolhidos pelo usuário. A persistência em banco/fila/ledger foi acrescentada e está evidenciada em `LEDGER.md`.
