# ADR 0044: executar pipelines sequenciais de projeto na mesma microVM descartável

## Estado

Aceito em modo teste na fatia F24/R16 de pipelines operacionais.

## Contexto

A execução operacional de projeto aceitava somente um comando por microVM. Fluxos reais de build/teste costumam exigir preparação, execução e consolidação em sequência, compartilhando arquivos intermediários. Criar uma microVM por comando impediria esse compartilhamento sem um mecanismo adicional de transferência e inflaria boot/custo. Encadear comandos em shell dentro de um único script esconderia do contrato quais comandos foram autorizados e impediria resultados separados. Executar a composição no host é proibido pela fronteira Firecracker.

## Decisão

1. O pacote de `project.test_run` pode declarar `commands`, uma pipeline sequencial de até quatro comandos. Os campos legados `entry_name`/`command_args` continuam representando o primeiro comando para compatibilidade de leitura e idempotência. Quando `commands` está presente, o primeiro comando precisa coincidir com esses campos; se `command_args` legado for omitido, o servidor materializa o valor do primeiro comando na representação persistida. A API rejeita pipeline vazia, mais de quatro comandos, entrada inválida, argumentos individuais/agregados excessivos e formato `executable` com mais de um comando.
2. A migração 0059 é aditiva e preenche `commands` das intenções antigas a partir do comando único já persistido. O pacote continua imutável sob RLS; correção exige nova intenção idempotente, nunca edição. Novas intenções usam hash canônico com a pipeline; uma repetição de intenção anterior sem `commands` também é comparada ao hash legado sem esse campo para não falsificar conflito na transição.
3. `WorkRequest` passa à versão 3 e cada comando declara `package_entry` confinada, além de programa/argumentos/diretório. Isso fixa no contrato qual entrada do pacote digestado pertence a cada passo. O protocolo convidado de projeto passa à versão 5 e transporte/resultado deixam de pressupor comando único.
4. O convidado extrai o pacote uma única vez em `/work`, executa os comandos em ordem na mesma microVM e para na primeira saída não zero, erro de execução ou timeout. Os comandos compartilham somente o disco efêmero da execução; nada é montado do host e a microVM continua exclusiva/descartável. Não há shell, paralelismo, condicionais ou continuação implícita.
5. Cada comando grava stdout/stderr próprios e retorna índice, entrada, código, timeout, digests, truncamento e duração. O HMAC do resultado cobre os metadados/digests de todos os comandos executados. O host confere sequência, entradas, limites, digests, HMAC e coerência do resultado agregado antes de persistir. O resultado agregado aponta o comando que determinou o resultado — primeira falha/timeout ou último sucesso — apenas para compatibilidade operacional.
6. O tempo de parede é total da pipeline, não um orçamento novo por comando. Entre comandos, o convidado mede CPU consumida por processos filhos já encerrados e reduz o teto repassado ao próximo comando. Os limites de memória/processos/disco/rede e o cgroup da microVM permanecem os mesmos. Artefatos são coletados uma única vez ao final, somente de `/work/out`, e seguem o transporte/sanitização do ADR 0042.
7. A cobrança continua por execução de microVM medida, não por comando. Fila, simultaneidade do plano, cancelamento pendente/em execução, recuperação de queda, idempotência e reconciliação de custo não mudam de semântica.

## Alternativas consideradas

- **Uma microVM por comando.** Rejeitado nesta fatia porque impede compartilhamento natural de arquivos intermediários e multiplica boot/custo sem necessidade medida.
- **Executar shell ou um script compositor opaco.** Rejeitado porque esconde comandos do contrato, facilita bypass de validação e não produz resultado separado por comando.
- **Continuar após falha por padrão.** Rejeitado porque tornaria o resultado dependente de política implícita; a parada na primeira falha é determinística e mais segura.
- **Persistir apenas saída concatenada.** Rejeitado porque mistura fluxos e impede auditoria/depuração por passo; a concatenação continua existindo apenas como resumo agregado de compatibilidade.

## Medições e verificação esperada

`./scripts/test_kvm_project.sh` deve comprovar em KVM real que `prepare.js` grava estado efêmero, `test.js` o consome, `report.js` produz artefato final, os três comandos retornam resultados separados e a pipeline de falha para no segundo comando sem executar o terceiro e a pipeline de prazo aplica o tempo de parede total em vez de reiniciar o prazo por comando.

`./scripts/test_project_execution_integration.sh` deve comprovar em PostgreSQL/Firecracker/KVM reais que a API aceita e persiste a pipeline, rejeita pipeline divergente/excedente sem criar execução, executa três comandos com estado efêmero compartilhado, preserva resultados separados na resposta, importa artefatos finais em F26, mantém custo único por execução e preserva simultaneidade/cancelamento/recuperação.

## Limite desta fatia

A pipeline é somente sequencial e para na primeira falha/timeout. Não há comandos paralelos, condicionais, retomada de passo intermediário, cache de etapas, manifesto de dependências arbitrárias do projeto ou separação física do executor; a importação autorizada inicial de repositório foi complementada pelo ADR 0047. O orçamento de CPU agregado usa consumo de filhos encerrados reportado pelo sistema e continua complementado pelo cgroup da microVM; não é um contador contábil perfeito de todos os descendentes maliciosos. Artefatos continuam limitados aos formatos/visibilidades do ADR 0042.

## Reversão

A migração é aditiva e não reescreve resultados históricos. Para reverter, deixar de aceitar `commands` com mais de um item e voltar o orquestrador à versão anterior em nova revisão, sem apagar pacotes, execuções, recibos ou custos já persistidos. Pipelines já concluídas permanecem como evidência histórica.
