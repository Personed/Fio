# ADR 0008 — Evidências em objetos privados fora do PostgreSQL

## Contexto

F26 exige evidência por revisão sem armazenar vídeo ou log volumoso no PostgreSQL. Ao mesmo tempo, o produto precisa provar isolamento, impedir publicação de segredos/dados pessoais e mostrar indisponibilidade sem fingir que uma mídia expirada continua acessível.

## Decisão

1. PostgreSQL guarda manifestos, metadados, asserções, digest, estado, permissões e tokens curtos. Bytes ficam em objetos privados no backend `FIO_EVIDENCE_DIR`, nunca embutidos no banco ou na listagem.
2. O manifesto é separado do objeto. Original técnico e mídia de cliente são classes distintas; classe, formato, MIME, digest e relatório de sanitização são persistidos. Metadados publicáveis do manifesto são sanitizados antes da persistência; o hash de idempotência usa o pedido original exato para detectar repetição divergente.
3. Sanitização automatizada inicial é conservadora: texto/JSON de cliente é reescrito com remoção; original técnico textual com segredo é bloqueado; binário técnico só entra como interno após validação de assinatura; binário de cliente é recusado até existir sanitização visual/áudio comprovada.
4. Links são gerados somente após autorização do espaço e exigem sessão no mesmo espaço mais token curto. O token é armazenado como digest. O conteúdo é lido somente depois de validar expiração, estado e checksum.
5. A retenção usa trabalho durável PostgreSQL agendado na mesma transação do objeto, sem Redis nem processo por assinante. A expiração lógica antecede a remoção física; `deleted_at_unix` é gravado somente após remoção idempotente bem-sucedida, com retry em falha temporária.
6. Esta é uma implementação de filesystem privado do nó de controle, não um serviço externo de objetos. Ela evita dependência pesada e custo durante o piloto, mas não resolve replicação multi-nó.

## Alternativas consideradas

- Guardar bytes em `bytea`/JSON no PostgreSQL: rejeitado por amplificar backup, replicação, memória e risco de exposição transversal.
- Usar objeto externo gerenciado desde o início: adiado porque exige conta/custo e configuração; será necessário para implantação multi-nó ou restauração completa.
- Servir URL assinada sem sessão: rejeitado nesta fatia porque aumenta o impacto de vazamento de link; a projeção de cliente deverá ter contrato próprio.
- Sanitizar binário com biblioteca pesada imediatamente: adiado porque exigirá pipeline isolado, validação de quadros/áudio e provas específicas.

## Consequências e reversão

- Consultas de listagem continuam pequenas e o banco preserva auditoria/metadados mesmo após remoção do objeto.
- Um checksum alterado impede leitura e coloca quarentena; não há reparo silencioso.
- A intenção `pending` é recuperável por repetição idempotente: o servidor regrava o mesmo digest e ativa o objeto sem duplicar artefato.
- Falha do worker de retenção pode atrasar remoção física. A listagem executa expiração lógica preguiçosa como defesa adicional e a fila repete a remoção, mas isso não substitui monitoramento futuro de fila morta.
- Antes de dados reais, a reversão é remover rotas/worker e não aplicar a migração. Depois de dados reais, preservar manifestos/metadados, bloquear novos uploads e expirar objetos antes de desligar o backend.

## Limitações registradas

Ainda faltam backend de objetos replicado, sanitização de mídia binária para cliente, integração automática com execuções F17/F24, projeção de evidências na experiência do cliente, superseding por revisão e prova de restauração/desastre.
