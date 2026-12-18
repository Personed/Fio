# ADR 0010: versionamento operacional do catálogo de planos

## Contexto

A primeira fatia de F30 copiava contratos por período, mas novos períodos ainda usavam a versão 1 por padrão. Além disso, o papel da aplicação herdava escrita ampla em tabelas novas e não havia garantia de uma única versão ativa por plano.

## Decisão

- `fio_app` conserva apenas leitura do catálogo; inserir versões e transicionar ciclo de vida exige papel de migração/administração controlada.
- Os termos comerciais permanecem imutáveis. `draft → active/retired` e `active → retired` são as únicas transições permitidas; uma versão retirada não volta a ativa.
- Um índice parcial garante no máximo uma versão ativa por `plan_key`.
- Quando um período novo omite `catalog_version`, o trigger do contrato escolhe a versão ativa mais recente no momento da concessão e trava a linha do catálogo até a cópia, evitando corrida com retirada. Como PostgreSQL exige privilégio de escrita para locks de linha, o trigger de cópia é `SECURITY DEFINER` com `search_path` fixo e não executa SQL dinâmico nem altera o catálogo; o papel da aplicação continua sem INSERT/UPDATE/DELETE. Períodos já copiados não são reescritos e continuam apontando para a versão antiga, mesmo retirada.
- Conversão e política de custo externo ficam dentro da cópia digestada do contrato; despesa externa permanece visível e nunca é debitada novamente como consumo do espaço.

## Consequências e reversão

A migração `0032_plan_catalog_versioning.sql` é aditiva e não altera contratos já copiados. Antes de uso real, a reversão pode remover o índice/restrições; depois de uso real, preservar todas as versões e contratos para auditoria. Ainda faltam fluxo comercial que crie novas versões por interface segura, upgrade/downgrade, renovação por webhook e conciliação financeira.
