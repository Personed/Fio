# Evidência F20 — dependências entre objetivos

Escopo: vínculos explícitos entre objetivos do mesmo espaço, escopo de fatos, condição de liberação, prevenção de ciclos, retomada por prova compatível, remoção por acesso revogado, interface do dono e caminhos `wait_fix`/`use_stable`. Cobre integração transacional com passos `wait` de planos ativos em ambos os modos e injeção automática da espera em rascunho novo antes do primeiro efeito e recusa de ativação quando ela é removida. A correção comum atualiza os objetivos/compromissos de entrega elegíveis ligados a clientes distintos, sem transferir cliente, mensagem, decisão ou concessão entre eles. Reteste funcional da correção, preparação completa da entrega posterior e reconciliação de implantação/retornos devidos pertencem a F28/F60 e não são critérios ocultos desta issue.

## Comando e ambiente

`./scripts/test_goal_dependencies.sh` passou em PostgreSQL real `fio_goal_dependency_test`, com três projetos sintéticos (`motor`, `aplicativo`, `alheio`) e webhook GitHub sintético. Houve queda abrupta (`kill -9`) e reinício real do servidor antes do evento repetido. Os clientes são sintéticos `example.test`.

## Comprovações

- `vinculo-criado.json` e `vinculo-repetido.json`: vínculo contém revisão esperada, condição `proven`/exata, escopo `github.check_run`+projeto, modo e vetor de revisão; repetição retorna o mesmo vínculo.
- `conflito.json`: mesma chave com modo diferente retorna 409.
- `ciclo.json` e `corrida-a.status`/`corrida-b.status`: self/ciclo explícito são recusados e duas arestas reversas simultâneas convergem para um único vínculo.
- `eventos-lista.json`: API lista vínculo e evento `released` com `model_invocations: 0` e vetor de revisão.
- `cliente-a.json`, `cliente-b.json`, `vinculo-segundo-dependente.json` e `estado-final.txt`: três dependentes elegíveis foram retomados independentemente pela mesma prova; dois deles estavam ligados a clientes/destinatários distintos e a verificação cruzada confirmou zero cliente trocado, mensagem, decisão humana ou concessão criada/transferida.
- `estado-final.txt`: dependente `wait_fix` ficou `ready:2`; dependente com revisão vencida permaneceu esperando e teve evento `rejected`; `use_stable` ficou `ready:2` no momento da escolha e depois registrou `correction_registered` sem nova mudança; projeto alheio permaneceu `waiting_event:1`; vínculos afetados pela revogação ficaram `removed`, enquanto o vínculo independente permaneceu `active`.
- `vinculo-revogavel.json` e `revogado-lista.json`: remoção durável após webhook de repositório removido, evento `removed` idempotente e ausência de `released` quando prova posterior chegou.
- `retroativo-vinculo.json`, `retroativo-predecessor.json` e `retroativo-dependente.json`: prova GitHub persistida antes do vínculo foi avaliada na criação da dependência; o dependente saiu de `waiting_event` para `ready:2` com um único evento `released`, sem segundo webhook.
- `teste-fluxo.txt`: saída consolidada do teste.


## Interface em navegador real

- `ui-wait-fix-reload.webp`: dependência `wait_fix` criada pela interface colocou objetivo pronto em `waiting_event:2`; vínculo/evento persistiram após reload.
- `ui-use-stable.webp`: dependência `use_stable` em objetivo já esperando gerou `choice_applied`, saiu da espera uma vez e preservou versão.
- `ui-ciclo-erro-especifico.webp` e `ui-mobile-ciclo-erro.webp`: ciclo pela interface foi recusado sem efeito e a mensagem identificou a causa específica.
- `ui-mobile-dependencias.webp`, `ui-mobile-teclado-foco.webp`, `ui-mobile-dark.webp`: viewport 360 px sem overflow, foco de teclado visível e tema escuro legível.
- `ui-evidence.json`, `ui-retest-ciclo.json`, `ui-console.txt`, `ui-retest-console.txt`: consolidação do agente de testes, evidência do reteste e console sem erros críticos. HTML digitado permaneceu texto e não executou.

## Limitações

Prova usa webhook GitHub sintético autorizado, não homologação externa. Os dois repositórios do cenário são registros de teste `motor` e `aplicativo`, suficientes para exercitar a fronteira desta issue porque a integração GitHub normaliza o mesmo evento `check_run`; autenticidade/revogação real de provedor seguem nas integrações externas. A continuação enfileirada executa o próximo passo persistido, mas o reteste funcional completo e a preparação da entrega posterior são escopo de F28/F60, não desta issue.
