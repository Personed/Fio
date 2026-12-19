# Adaptador de modelo e mediação pelo controle

Este documento descreve a primeira implementação da F15. O objetivo é permitir inferência estruturada sem conceder rede, credencial de provedor ou autoridade de execução ao convidado.

## Contrato do adaptador

`crates/model` define:

- `ModelRequest`: operação, modelo explicitamente selecionado, entrada limitada, limite de saída, timeout e tabela de preço versionada;
- `ModelAdapter`: provedor determinístico de teste e provedor compatível com Chat Completions por HTTPS configurável;
- `invoke_model`: validação de entrada, timeout, cancelamento por token, recusa de troca silenciosa de modelo, recusa de saída truncada e produção de recibo sanitizado;
- `ModelInvocation`: uso, latência, estimativa em unidades monetárias inteiras, moeda, versão de preço, IDs e digests de entrada/saída;
- `validate_plan_json`: esquema v1 de plano com `intent`, `steps`, `tool`, `target`, `expected_revision`, `max_units`, `required_evidence` e `wait_condition`.

O conteúdo bruto da entrada e da saída não aparece no recibo. Tarifas são inteiras em micro-unidades mínimas por milhão de unidades de uso; a estimativa arredonda o total agregado para cima na unidade monetária mínima. Erros de provedor preservam status, quantidade de bytes e digest do corpo, sem copiar texto que possa conter dados sensíveis. O plano validado não é executado automaticamente: ferramentas, alvos e revisões continuam sendo dados até a política autorizar uma ação.

## Mediação dentro da microVM

O convidado não tem rede. Quando precisa do modelo, ele envia um `GuestFrame::ModelRequest` pelo vsock exclusivo da microVM. O controle:

1. confere se o modelo pedido é exatamente o modelo selecionado no contexto;
2. aplica limites de entrada, saída, tempo, uma inferência por ciclo inicial e quantidade de quadros;
3. invoca o adaptador fora da microVM;
4. valida o plano JSON e as ferramentas conhecidas;
5. devolve somente o resultado validado ou encerra a execução com erro;
6. registra um recibo sanitizado sem prompt ou resposta em claro.

Assim, uma saída inválida, truncada, indisponível ou com modelo divergente não produz ação e a microVM é destruída. A implementação usa um provedor determinístico nos testes KVM. O adaptador real é configurável, mas ainda não foi homologado contra um provedor externo por falta de credencial autorizada.

## Prova local

- `cargo test -p fio-model`: cobre plano válido, ferramenta desconhecida, condição de espera inconsistente, troca silenciosa, saída truncada, saída acima do limite, entrada acima do limite, cancelamento, timeout, indisponibilidade, HTTPS obrigatório e erro do provedor sem vazar conteúdo.
- `just test-kvm`: em KVM real, executa o runtime dentro da microVM com o modelo determinístico mediado pelo controle e rejeita `wrong_model`, `invalid_json`, `truncated` e `unavailable` sem fallback.

## Pendências

- Persistir invocações e liquidar reservas F14;
- Montar contexto autorizado a partir de memória/fatos e registrar novas tentativas autorizadas;
- Integrar a execução à fila e ao estado dos objetivos;
- Homologar um provedor real escolhido pelo usuário com credencial autorizada;
- Separar fisicamente o nó executor do controle e medir capacidade/custo.
