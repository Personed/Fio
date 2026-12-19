# ADR 0006 — Dependências explícitas entre objetivos

## Contexto

F20 precisa retomar entregas entre projetos sem transferir fatos, mensagens, decisões ou permissões entre clientes/projetos. A continuidade não pode depender de inferência nova nem de heurística por nome de repositório. O dono precisa escolher explicitamente se o dependente aguarda correção ou usa a versão estável naquela entrega.

## Decisão

- Reutilizar a relação durável `dependencies`, ampliada por migração aditiva com `status`, `release_mode`, `release_condition`, `revision_vector`, versão e trilha `dependency_events` com RLS forçada.
- A API exige predecessor, dependente e critério no mesmo espaço. O critério precisa existir na revisão esperada do predecessor. O vínculo guarda escopo de fatos limitado a `signal_types` e `project_ids`, condição explícita `proven` na revisão exata e vetor de revisão do serviço/protocolo.
- A prevenção de ciclos usa caminhos ativos predecessor→dependente e criação serializada por espaço com lock transacional. Isso evita que duas requisições simultâneas criem arestas reversas sem enxergar uma à outra.
- `wait_fix` mantém o dependente em espera até prova compatível. Prova na revisão errada é rejeitada e registrada. Prova repetida não repete efeito.
- `wait_fix` registra a escolha do dono e, se o dependente estiver pronto e sem outra espera, coloca o objetivo em `waiting_event` com histórico. `use_stable` é uma escolha autenticada do dono ao criar o vínculo: se o dependente estiver esperando esse predecessor/critério, a escolha é aplicada uma vez, o objetivo sai da espera preservando a versão atual e a correção futura compatível é registrada para a próxima entrega sem mudar novamente o estado atual.
- A retomada atualiza somente o objetivo dependente elegível, na mesma transação da prova, sem chamada de modelo. Projeto sem vínculo não é alterado. Na criação do vínculo, sinais já persistidos para a revisão exata/critério são reavaliados transacionalmente; prova anterior compatível pode liberar sem exigir evento novo.
- Revogação de instalação/repositório marca vínculos ativos afetados como `removed`, incrementa versão e grava evento idempotente. O vínculo não é apagado; fatos posteriores não retomam o dependente. Vínculos que não tocam o projeto revogado permanecem ativos.

## Consequências

- A implementação cobre vínculos, prevenção de ciclos, idempotência, escopo de fatos, revisão exata, dois modos, continuidade após queda/reinício/repetição e remoção durável do vínculo quando o acesso ao projeto é revogado.
- A interface permite revisar vínculos/eventos e registrar a escolha do dono por predecessor/critério/modo. Passos `wait` de planos ativos com condição `goal_dependency` correspondente são retomados sem mudar a versão do objetivo.
- A mesma correção comum atualiza os objetivos/compromissos de entrega elegíveis ligados a clientes distintos de forma independente. Nenhuma mensagem, decisão ou permissão é transferida entre projetos ou clientes; retorno/implantação completos continuam em F60.
- O vetor registra serviço/protocolo, revisões dos objetivos e HEADs dos projetos predecessor/dependente conhecidos na criação do vínculo. Reteste funcional da correção e preparação completa da entrega posterior continuam em F28/F24.

## Alternativas consideradas

- Inferir dependências por nomes/relacionamentos de repositório: rejeitada porque amplificaria dados externos e poderia retomar projeto errado.
- Fila eventual desacoplada da prova: adiada porque a primeira fatia precisa de atomicidade e deduplicação simples; a trilha já está persistida se a orquestração futura precisar separar ingestão de efeito.
