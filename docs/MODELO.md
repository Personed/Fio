# Adaptador de modelo e mediação pelo controle

Este documento descreve a primeira implementação da F15. O objetivo é permitir inferência estruturada sem conceder rede, credencial de provedor ou autoridade de execução ao convidado.

## Contrato do adaptador

`crates/model` define:

- `ModelRequest`: operação, modelo explicitamente selecionado, entrada limitada, limite de saída, timeout e tabela de preço versionada;
- `ModelAdapter`: provedor determinístico de teste e provedor compatível com Chat Completions por HTTPS configurável;
- `invoke_model`: validação de entrada, timeout, cancelamento por token, recusa de troca silenciosa de modelo, recusa de saída truncada e produção de recibo sanitizado;
- `ModelInvocation`: uso, latência, estimativa em unidades monetárias inteiras, moeda, versão de preço, IDs e digests de entrada/saída;
- `validate_plan_json`: esquema v1 de plano com `intent`, `steps`, `tool`, `target`, `expected_revision`, `max_units`, `required_evidence` e `wait_condition`.

O conteúdo bruto da entrada e da saída não aparece no recibo. Tarifas são inteiras em micro-unidades mínimas por milhão de unidades de uso, com unidade esperada (`token` no ambiente atual) conferida contra o provedor; divergência ou consumo reportado acima do teto do contrato invalida a resposta. A estimativa arredonda o total agregado para cima na unidade monetária mínima. Erros de provedor preservam status, quantidade de bytes e digest do corpo, sem copiar texto que possa conter dados sensíveis. O plano validado não é executado automaticamente: ferramentas, alvos e revisões continuam sendo dados até a política autorizar uma ação.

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

## Fila, invocações e ledger

A segunda fatia liga o adaptador à operação durável sem executar provedor no processo de API:

1. `POST /v1/goals/{goal_id}/model-invocations` valida sessão, CSRF, estado/orçamento do objetivo, modelo permitido e preço versionado do controle.
2. Na mesma transação, após bloqueio de aconselhamento transacional por espaço/chave, são criados a reserva `model`, o trabalho `agent.model_inference`, o índice global mínimo da fila e a linha `model_invocations`; requisições concorrentes com a mesma chave convergem para a mesma operação. O payload da fila não duplica o pedido/prompt. No início do efeito, o worker deriva a revisão autorizada do objetivo e acrescenta contexto minimizado: metadados de até três fatos atuais do projeto, até dois trechos curtos de fontes `file/document/audio` da revisão exata com digest declarado, até duas decisões humanas vigentes sem vínculo de cliente e até duas memórias vigentes não privadas ligadas ao objetivo/projeto. Fatos não incluem payload bruto; fontes removidas da revisão ou sem digest ficam fora; decisões revogadas/vencidas/ligadas a cliente ficam fora; memória privada ou ligada a cliente, esquecida, revogada, invalidada ou vencida fica fora.
3. O binário `fio-orchestrator`, executado em nó com `/dev/kvm` e privilégio de jailer, reivindica o trabalho, revalida modelo/provedor/preço/versão do objetivo imediatamente antes do efeito e executa o agente em microVM descartável. Mudança de configuração ou do objetivo expira a autorização antes do efeito e libera a reserva.
4. O recibo sanitizado grava modelo, versão de preço, latência, unidades, custo estimado, digests, microVM, tempo real de execução e proposta curta. A liquidação da franquia combina uma única vez o custo do modelo e os créditos convertidos da microVM conforme a conversão imutável copiada do contrato; não há um segundo saldo de minutos. Prompt, memória e resposta em claro não são persistidos nessa tabela. O digest da entrada muda quando a memória autorizada é corrigida, permitindo distinguir contextos sem armazenar o conteúdo.
5. Sucesso liquida a reserva e grava um `usage_entries` imutável com recibo estável na mesma transação em que a fila é encerrada. Erro depois do início externo marca a invocação e a reserva como `uncertain`; nunca libera por timeout. Uma nova tentativa exige novo `idempotency_key` e `retry_of`, incrementando `attempt` e criando nova reserva autorizada.
6. Reservas de modelo são operacionais: os endpoints manuais genéricos de liquidação/liberação as recusam para evitar reconciliação fora do orquestrador.

A lista de modelos permitidos vem de `FIO_MODEL_ALLOWED_MODELS`; o usuário escolhe explicitamente entre eles e qualquer mudança de configuração antes da execução expira o trabalho. O adaptador `openai-compatible` é configurado por `FIO_MODEL_BASE_URL`/`FIO_MODEL_API_KEY` no orquestrador, nunca no convidado. `FIO_CONTROL_SECRET` precisa ter ao menos 32 bytes e permanece fora da microVM.

## Pendências

- Recuperar e verificar integralmente arquivos/anexos em repositório ou mídia real; a inclusão atual usa trechos curtos declarados em fontes versionadas e já alimenta o plano F17;
- Integrar cancelamento imediato de uma microVM já iniciada, além dos limites atuais de tempo/inatividade;
- Separar fisicamente o nó executor do controle e medir capacidade/custo;
- Homologar um provedor real escolhido pelo usuário com credencial autorizada;
- Reconciliar recibos tardios de provedores reais por identificador externo quando o provedor os oferecer.
