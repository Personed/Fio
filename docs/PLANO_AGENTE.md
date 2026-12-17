# Plano editável e próximo passo

## Fronteira implementada

A inferência validada de F15 agora preserva somente o plano estruturado tipado — não prompt, raciocínio ou resposta bruta. A API converte uma inferência concluída em um rascunho de plano por objetivo. O rascunho contém extração determinística do pedido, critérios, teto de custo, projetos, dependências declaradas, hipóteses de causa e ambiguidades que exigem decisão humana. O adaptador determinístico usado nas provas gera um ciclo multietapas dependente do prompt quando o pedido contém relato `Observado:`: observar condições, propor separando bug/hipótese, validar resultado/critérios, agir apenas com leitura autorizada e verificar prova antes da espera humana. Isso é contrato de teste, não homologação de provedor real.

O plano é versionado. Edição exige `expected_revision`, valida novamente o esquema e as ferramentas conhecidas, grava uma revisão imutável e substitui os passos correntes na mesma transação. A ativação exige reconhecer perguntas essenciais, aplica limites de duração/repetição, cria cursor com a ação do próximo passo e enfileira apenas o primeiro passo.

O orquestrador executa `agent.plan_step` sem chamar modelo. Nesta fatia, `project.read` é a única ferramenta executável e continua sendo somente leitura no banco do espaço. `observe`, `validate`, `verify` e `act` podem usar essa ferramenta de leitura; assim o ciclo completo é exercido sem autorizar escrita. `act` sem ferramenta, com ferramenta fora dessa fronteira ou com ferramenta de escrita bloqueia e pausa o plano. `propose` registra proposta estruturada sem efeito; `wait` grava a espera e não cria inferência ociosa; `/resume` encerra a espera explicitamente e continua ou completa o plano. Cada trabalho revalida revisão do plano e versão do objetivo antes de qualquer efeito.

O plano ativo pode ser interrompido ou cancelado somente com motivo explícito. A interrupção pausa o plano e cancela trabalhos ainda pendentes na mesma transação. Um efeito já confirmado dentro da transação do worker não é desfeito; a pausa impede trabalho adicional. Trabalho atrasado/legado reivindicado enquanto o plano está inativo é descartado sem marcar erro no passo. A retomada manual revalida objetivo, revisão e ferramenta do passo. Se o trabalho anterior terminou sem efeito, ela cria um novo trabalho durável ligado ao anterior (`resume-after:<job>`), em vez de reabrir um estado terminal da fila. Cancelamento é terminal, cancela trabalhos pendentes e exige nova revisão/ativação para continuar a intenção.

## Atomicidade e retomada

- Criação usa bloqueio de aconselhamento transacional e chave idempotente única por espaço.
- Passo, cursor, próximo trabalho e conclusão do trabalho atual mudam em uma única transação.
- Um worker que cai depois de um passo não deixa inferência residente; um novo worker consome o próximo trabalho persistido.
- Resultado de lease antigo é descartado pela geração da fila.
- Interrupção/cancelamento e cancelamento de trabalhos pendentes são atômicos com a mudança de estado do plano.
- Retomada não reabre job `done`/`cancelled`; cria novo job com dedupe ligado ao trabalho anterior. Jobs de execução conservam tentativas somente quando executam de fato, não por pausa manual.
- Alteração da versão do objetivo antes do efeito bloqueia o passo e pausa o plano.
- O worker consulta o contador de reivindicações da fila antes do efeito. Quando ele excede o limite do plano, o passo é bloqueado sem executar leitura/ação.
- A ativação recusa ferramenta ausente/desabilitada e captura a revisão do registry de cada ferramenta usada pelo plano.
- `project.read` é revalidado no registry imediatamente antes do efeito. Ferramenta desabilitada/fora do piloto, revisão diferente da autorizada, projeto inativo ou instalação inativa bloqueiam o passo e gravam auditoria negada; leituras permitidas também gravam auditoria.

## Limitações conhecidas

Esta é uma fatia inicial de F17. A Conversa já permite gerar inferência com modelo explícito, criar rascunho, revisar extração/ambiguidades, editar intenção e passos, salvar revisão, ativar com limites, interromper/retomar/cancelar com motivo e retomar espera. Ainda faltam extração assistida mais completa, perguntas interativas essenciais, espera ligada automaticamente a eventos, políticas para ações de escrita, prova orgânica de respostas repetidas em todos os ciclos dinâmicos e homologação com provedor/GitHub real. O adaptador dos testes é determinístico; não há homologação externa. Durante desenvolvimento, a API segue em 4100 e a interface Vite em 4300 com proxy, conforme README; empacotamento de implantação é decisão posterior.

## Evidência

`./scripts/test_goal_plan_flow.sh` cria banco e objetivo sintéticos, executa inferência real em microVM Firecracker/KVM, cria/edita/ativa plano, processa passos em workers separados, comprova cursor nomeando a próxima ação e o ciclo observar/propor/validar/agir/verificar com `project.read` somente leitura, espera sem nova inferência, retomada explícita, interrupção com cancelamento imediato de trabalho pendente, descarte auditável de trabalho atrasado por injeção explícita, retomada criando novo job sem reabrir terminal, cancelamento antes do próximo efeito, expiração por mudança do objetivo, recusa de ativação com ferramenta desabilitada, bloqueio auditado por desabilitação/revisão de `project.read`, bloqueio auditado de `act` fora da fronteira somente leitura, corte quando o contador de reivindicações sem avanço excede o limite e isolamento de outro espaço. A navegação real complementar cobriu polling, edição/reload, erro contextual, conflito de revisão, injeção como texto, 360 px, tema claro/escuro, reduced motion, fluxo interromper/retomar/cancelar e criação de novo rascunho após cancelamento explícito. Artefatos sanitizados ficam em `docs/evidence/f17/`; os vídeos brutos permanecem fora do repositório.
