# ADR 0039: retenção contratual após encerramento comercial

## Status

Aceito em modo teste para a fatia F34 de retenção por classe de dado. Não implementa a exclusão completa de F38 nem fecha F34 isoladamente.

## Contexto

Cancelamento, encerramento e retirada de prévias já bloqueiam novas despesas ou acessos sem apagar dados. Faltava tornar explícita e comprovada a fronteira de retenção: quais bytes expiram, quais registros permanecem e por que cancelamento não é um pedido de exclusão.

## Decisão

1. Cancelamento ou encerramento nunca é tratado como pedido de exclusão. A Conta informa essa separação e não apresenta um botão falso de exclusão enquanto o fluxo completo de F38 não existe.
2. Bytes de evidência seguem o `expires_at_unix` fixado quando o objeto foi criado. Mudança de plano, cancelamento ou encerramento não estende nem reduz retroativamente esse prazo. Depois da expiração, o trabalho durável existente remove os bytes mesmo quando a assinatura está encerrada.
3. Manifestos, projetos, objetivos, clientes, contatos, entregas, decisões, conversas e demais histórico operacional permanecem preservados até um processo explícito de exclusão. Essa preservação não autoriza nova despesa paga.
4. Trilhas comerciais, contratos, períodos, ajustes, eventos e consentimentos permanecem imutáveis e auditáveis. Estorno, cancelamento e retirada de prévia não apagam essa trilha.
5. Sessões de prévia, checkout, portal e tokens curtos são capacidades de acesso: expiram ou são revogadas sem expor segredo e sem excluir a entrega ou o histórico relacionado. Arquivos já recebidos externamente não são recolhidos.
6. `/v1/account/plan` expõe `retention_policy` com esquema versionado e contagens operacionais dos objetos de evidência. A interface usa esses dados para explicar a política sem inventar uma ação de exclusão indisponível.

## Alternativas consideradas

- Apagar dados no encerramento: rejeitada porque viola leitura, histórico, exportação e trilha financeira exigidos.
- Recalcular retroativamente a expiração pelo plano atual: rejeitada porque a retenção pertence ao contrato vigente quando o objeto foi aceito.
- Manter bytes de evidência para sempre após encerramento: rejeitada porque reter além do prazo contratado também viola a política.
- Executar purga automática ao cancelar: rejeitada porque o critério exige separar cancelamento de pedido de exclusão.
- Mostrar um botão de exclusão sem executor completo: rejeitado como funcionalidade fictícia.

## Consequências

- A prova em PostgreSQL real cria um objeto antes do encerramento, verifica leitura/link após o encerramento e comprova que o trabalho durável remove os bytes depois da expiração, sem nova assinatura.
- A prova ainda manipula diretamente o prazo em banco porque o relógio formal de teste exigido por F34/V16 não existe; essa lacuna continua aberta e não deve ser tratada como substituída.
- Mapeamento completo de dados, exportação, revogação de integrações, exclusão seletiva, exceções de retenção, backup e impedimento de ressurreição permanecem em F38/F37.
- Se o trabalho de retenção falhar, a fila durável repete; monitoramento de fila morta e restauração de backup continuam fora desta fatia.

## Reversão

A reversão operacional é ocultar a seção informativa e deixar de expor `retention_policy`; não se deve apagar trilhas, reescrever expirações já gravadas nem restaurar bytes já removidos. Mudanças futuras de política exigem nova versão de esquema e evidência.
