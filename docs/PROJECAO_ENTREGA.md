# Projeção versionada da entrega

F49 expõe uma projeção tipada e versionada da entrega para a Conversa. O endpoint `GET /v1/goals/{goal_id}/delivery-projection` é restrito ao responsável autenticado no espaço e responde somente JSON estruturado; HTML, scripts e ações arbitrárias não fazem parte do contrato.

## Esquema

A versão atual é `schema_version=1` e inclui:

- título, estado, situação, versão, revisão e cursor opaco;
- critérios com situação, prova, resumo e referências já autorizadas;
- custo interno agregado por orçamento, uso, reserva e disponibilidade;
- bloqueio, próxima ação e comandos tipados somente de transição (`pause`, `resume`, `cancel`) com a versão esperada;
- fontes versionadas com chave, tipo, versão, origem e presença de digest;
- resumo técnico, prévia privada determinística e alternativa textual.

O cliente informa `client_schema_version=1`. Se o servidor indicar `client_outdated` ou um schema não suportado, a interface descarta os componentes ricos e exibe apenas a alternativa textual segura, sem botões de comando.

## Cursor e atualização

O cursor combina versão, revisão e fingerprints dos sinais/custos. Sinais recebem `seq` monotônico para desempatar eventos gravados na mesma transação ou no mesmo instante. Ao repetir `since_cursor` sem mudança, o servidor responde `changed=false`. Quando um check falha, um CI aprovado registra prova parcial ou um novo commit substitui a revisão, a versão/fingerprint muda e o próximo poll traz `changed=true`. A interface mantém um único bloco por objetivo, reconciliado por id, preservando rascunho e foco do composer.

## Prévia privada

A prévia usa `deterministic_template_v1`, não invoca modelo externo, não pode ser enviada em M1 (`send_allowed=false`) e não inclui repositório, SHA, logs, custos, nomes internos ou segredos. Ela informa situação e próxima etapa em linguagem simples, deixando claro que qualquer resposta será revisada antes de envio.

## Verificação

`just test-delivery-projection` cobre PostgreSQL real com falha de check, CI aprovado sem prova completa, novo commit tornando a prova desatualizada, cursor repetido/mudado, custos, fontes, comandos permitidos, negociação de schema e isolamento entre espaços. Evidências de navegador real estão em `docs/evidence/f49/`.

Limitações desta fatia: o cursor agrega o estado em consultas separadas após carregar a revisão do objetivo, portanto ainda não é uma projeção transacional única orientada por eventos; a inspeção de fontes existe apenas para membros autenticados do espaço; a fala foi validada com Orca real pelo texto enviado ao speech-dispatcher, mas a VM usou voz fallback `en-us` para conteúdo `pt-BR`; e ainda não há envio nem projeção pública para cliente externo.
