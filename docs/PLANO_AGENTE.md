# Plano editável e próximo passo

## Fronteira implementada

A inferência validada de F15 agora preserva somente o plano estruturado tipado — não prompt, raciocínio ou resposta bruta. A API converte uma inferência concluída em um rascunho de plano por objetivo. O rascunho contém extração determinística do pedido, critérios, teto de custo, projetos, dependências declaradas, hipóteses de causa e ambiguidades que exigem decisão humana.

O plano é versionado. Edição exige `expected_revision`, valida novamente o esquema e as ferramentas conhecidas, grava uma revisão imutável e substitui os passos correntes na mesma transação. A ativação exige reconhecer perguntas essenciais, aplica limites de duração/repetição, cria cursor e enfileira apenas o primeiro passo.

O orquestrador executa `agent.plan_step` sem chamar modelo. Nesta fatia, `project.read` é a única ferramenta executável e é somente leitura no banco do espaço. `act` ou ferramenta fora dessa fronteira bloqueia o passo e pausa o plano. `wait` grava a espera e não cria inferência ociosa; `/resume` encerra a espera explicitamente e continua ou completa o plano. Cada trabalho revalida revisão do plano e versão do objetivo antes de qualquer efeito.

## Atomicidade e retomada

- Criação usa bloqueio de aconselhamento transacional e chave idempotente única por espaço.
- Passo, cursor, próximo trabalho e conclusão do trabalho atual mudam em uma única transação.
- Um worker que cai depois de um passo não deixa inferência residente; um novo worker consome o próximo trabalho persistido.
- Resultado de lease antigo é descartado pela geração da fila.
- Alteração da versão do objetivo antes do efeito bloqueia o passo e pausa o plano.

## Limitações conhecidas

Esta é uma primeira fatia de F17. Ainda faltam a superfície visual editável, extração assistida mais completa, perguntas interativas essenciais, espera ligada automaticamente a eventos, políticas para ações de escrita, medição de repetição sem avanço em todos os ciclos e homologação com provedor/GitHub real. O adaptador dos testes é determinístico; não há homologação externa.

## Evidência

`./scripts/test_goal_plan_flow.sh` cria banco e objetivo sintéticos, executa inferência real em microVM Firecracker/KVM, cria/edita/ativa plano, processa passos em workers separados, comprova espera sem nova inferência, retomada explícita, expiração por mudança do objetivo e isolamento de outro espaço. Artefatos sanitizados ficam em `docs/evidence/f17/`.
