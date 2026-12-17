# Evidência F20 — primeira fatia de dependências entre objetivos

Escopo: vínculos explícitos entre objetivos do mesmo espaço, escopo de fatos, condição de liberação, prevenção de ciclos, retomada por prova compatível, remoção por acesso revogado e caminhos iniciais `wait_fix`/`use_stable`. Não cobre interface visual, avaliação retroativa nem propagação por clientes.

## Comando e ambiente

`./scripts/test_goal_dependencies.sh` passou em PostgreSQL real `fio_goal_dependency_test`, com três projetos sintéticos (`motor`, `aplicativo`, `alheio`) e webhook GitHub sintético. Houve queda abrupta (`kill -9`) e reinício real do servidor antes do evento repetido.

## Comprovações

- `vinculo-criado.json` e `vinculo-repetido.json`: vínculo contém revisão esperada, condição `proven`/exata, escopo `github.check_run`+projeto, modo e vetor de revisão; repetição retorna o mesmo vínculo.
- `conflito.json`: mesma chave com modo diferente retorna 409.
- `ciclo.json` e `corrida-a.status`/`corrida-b.status`: self/ciclo explícito são recusados e duas arestas reversas simultâneas convergem para um único vínculo.
- `eventos-lista.json`: API lista vínculo e evento `released` com `model_invocations: 0` e vetor de revisão.
- `vinculo-segundo-dependente.json` e `estado-final.txt`: dois dependentes elegíveis foram retomados independentemente pela mesma prova, sem transferir mensagens, decisões ou permissões.
- `estado-final.txt`: dependente `wait_fix` ficou `ready:2`; dependente com revisão vencida permaneceu esperando e teve evento `rejected`; `use_stable` ficou `ready:2` no momento da escolha e depois registrou `correction_registered` sem nova mudança; projeto alheio permaneceu `waiting_event:1`; vínculos afetados pela revogação ficaram `removed`, enquanto o vínculo independente permaneceu `active`.
- `vinculo-revogavel.json` e `revogado-lista.json`: remoção durável após webhook de repositório removido, evento `removed` idempotente e ausência de `released` quando prova posterior chegou.
- `teste-fluxo.txt`: saída consolidada do teste.

## Limitações

Prova usa webhook GitHub sintético autorizado, não homologação externa. Não há UI nem integração com planos/ações do agente nesta fatia. A continuação completa da correção comum entre clientes permanece aberta na issue #21.
