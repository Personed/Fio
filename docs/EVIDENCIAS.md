# Evidências por revisão

## Contrato implementado

F26 possui uma primeira camada operacional de armazenamento e apresentação de evidências. O PostgreSQL guarda somente metadados, manifestos, asserções, digest, estado e tokens curtos; os bytes dos artefatos ficam fora do banco, em objetos privados no diretório configurado por `FIO_EVIDENCE_DIR`. Cada objeto usa caminho derivado de IDs internos, arquivo com permissão `0600` e diretórios `0700` quando criados em sistema Unix. Nenhum byte de artefato é serializado na listagem.

O manifesto vincula um objetivo a critério, repositórios, revisão base, revisão da árvore, ambiente, nome do teste, digest do teste, resultado (`passed`, `failed` ou `blocked`), saída resumida, origem, relógio, asserções e retenção. A interface mostra teste falho como falha e objeto expirado/indisponível como indisponível; não afirma que vídeo ou arquivo continua acessível. Nesta fatia a criação é manual/API controlada; a geração automática por F17/F24 continua pendente.

## Sanitização e limites

- Texto ou JSON de cliente é reescrito antes do armazenamento, removendo chaves privadas, tokens, segredos nomeados, emails e números com formato de telefone, sem apagar datas ISO ou versões técnicas que não sejam telefone. O relatório de sanitização fica no metadado, sem copiar o valor removido. Campos publicáveis do manifesto — ambiente, nome do teste, saída resumida, asserções e detalhes textuais do ambiente — passam pela mesma remoção antes de persistir; o hash de idempotência continua ligado ao pedido original exato.
- Original técnico textual é separado como `technical_original`, permanece de uso interno e é bloqueado quando contém segredo reconhecível.
- PNG/WebP/MP4/WebM técnico tem assinatura binária validada e fica restrito ao uso interno, porque esta fatia não faz inspeção de quadros/pixels.
- Mídia binária destinada ao cliente é bloqueada enquanto não houver sanitização visual/áudio comprovada. O bloqueio ocorre antes de gravar os bytes.
- Limites iniciais: 2 MiB por objeto, 20 objetos por manifesto, retenção de 1 a 365 dias, tipos MIME fixos e links de 60 segundos a 1 hora.
- Reenvio idempotente com a mesma chave retorna o objeto/manifest original; mesma chave com conteúdo diferente retorna conflito. Criações simultâneas são serializadas por trava transacional de idempotência e convergem para um único objeto. Se a intenção ficou `pending` por queda entre gravação e ativação, a repetição do mesmo conteúdo regrava o objeto e conclui a ativação sem criar segundo artefato.

## Links, checksum e retenção

A criação de link exige sessão e CSRF. A leitura exige sessão autenticada no mesmo espaço, token curto válido, objeto ativo, retenção vigente e checksum igual ao manifesto. A política RLS impede consulta cruzada mesmo quando UUID e token são conhecidos por outro espaço. A resposta usa `Cache-Control: private, no-store`. Divergência de checksum coloca o objeto em quarentena e não serve os bytes.

O agendamento de retenção é persistido na mesma transação da intenção do objeto como trabalho durável `evidence_retention`. O worker primeiro expira `pending`, `active` e `quarantined`, depois remove os bytes e só então marca `deleted_at_unix`. Falha temporária de remoção volta para a fila e é repetida; arquivo já ausente é sucesso idempotente. A listagem também executa expiração lógica preguiçosa como defesa adicional quando encontra objeto vencido, sem marcar remoção física que não aconteceu. Não há processo ou conexão permanente por assinante; o worker é compartilhado e usa a fila PostgreSQL existente.

## Rotas

- `POST/GET /v1/goals/{goal_id}/evidence-manifests`
- `POST /v1/evidence-manifests/{manifest_id}/objects`
- `POST /v1/evidence-objects/{object_id}/links`
- `GET /v1/evidence-objects/{object_id}/content?token=...`

## Importação validada da prova V29

`./scripts/test_evidence_v29_import.sh` usa a demonstração sintética F55/V29 versionada em `docs/evidence/f55-v29/` e a persiste pela API real em PostgreSQL isolado. A prova cria um objetivo e um manifesto por critério C1–C4, usando o digest da fixture `scripts/fixtures/v29_offline.js` como digest do teste e os digests dos manifestos base/candidata como revisões. Cada manifesto recebe artefatos relacionados com separação de classe: assertions e descrição textual entram como mídia textual de cliente sanitizada; screenshots PNG e vídeos WebM ficam como originais técnicos internos até existir sanitização binária. O teste confere digest/tamanho/estado de cada objeto, repetição idempotente de manifesto e objeto, listagem por objetivo, disponibilidade, link curto interno com `Cache-Control: private, no-store`, igualdade byte a byte do vídeo técnico de conflito e recusa de criação/leitura em outro espaço.

Essa validação aproxima F26 de V29 sem afirmar automação: a execução Firecracker ainda não chama essa API sozinha, e o token do link é usado apenas no processo de teste, sem ser persistido em evidência pública.

## Limitações desta fatia

- O backend de objetos é o filesystem local do nó de controle configurado; ainda não existe abstração comprovada para objeto externo replicado, restauração/backup de mídia ou operação multi-nó.
- Não há sanitização de vídeo/imagem para publicação ao cliente; esses artefatos são bloqueados para `client_media` até existir redação visual/áudio auditável.
- Links curtos são internos ao espaço autenticado. A projeção pública/privada de cliente de F49 ainda não consome esses objetos.
- Não há superseding automático de manifesto por nova revisão, importação automática de relatórios de execução nem associação automática ao SHA validado por F24/F55; já existe prova manual/API da importação dos artefatos V29.
- O relógio usado é o relógio do servidor de controle; ainda não há carimbo de tempo externo.

## Prova sintética

`./scripts/test_evidence_storage.sh` cria banco PostgreSQL isolado e comprova: manifesto idempotente, teste falho explícito, sanitização de mídia textual de cliente, bloqueio de segredo em original técnico, bloqueio de imagem destinada ao cliente, aceite restrito de imagem técnica, limite de tamanho e quantidade, conflito idempotente, acesso cruzado negado, URL expirada, checksum divergente com quarentena, remoção durável pelo worker, convergência de criação concorrente, recuperação de intenção pendente e listagem sem alegação de disponibilidade. Os dados são sintéticos e o fluxo não é homologação externa.
