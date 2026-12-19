# ADR 0005: decisões humanas versionadas com aplicação única

## Contexto

F19 exige que uma escolha humana seja clara, limitada no tempo e aplicada somente ao alvo autorizado. `memory_decisions` guarda memória de decisões já aprovadas, mas não representa a decisão operacional pendente nem impede corrida entre duas abas. As políticas F18 autorizam ferramentas, porém não respondem se um plano pausado deve continuar, ser repetido ou cancelado.

## Decisão

Criar `human_decisions` como registro operacional durável, isolado por RLS. Na primeira fatia, o servidor materializa uma decisão de escopo quando encontra um passo `blocked` de plano `paused` ainda sem decisão. A linha contém alternativas controladas pelo servidor, recomendação, projetos afetados, evidência sanitizada, custo estimado, efeito da recusa, validade de 24 horas e digest do alvo.

O digest cobre versão/revisão do objetivo, orçamento, status/revisão do plano, tipo, tentativas e digests do alvo/condição do passo, erro que gerou a decisão, HEAD/status dos projetos ligados e estado/revisão das ferramentas autorizadas e concessões F18 compatíveis com o passo. Mudança de HEAD, redução de orçamento, alteração/revogação de ferramenta ou concessão, ou edição do plano invalida a resposta antes do efeito. O conteúdo completo do alvo não é copiado para a decisão.

Quando o digest muda e uma decisão substituta é materializada, qualquer decisão `pending`/`deferred` anterior para o mesmo passo é marcada `superseded` na mesma transação de reconciliação. Assim, no máximo uma decisão ativa existe por passo mesmo depois de mudança de HEAD, orçamento ou ferramenta.

A resposta exige sessão, CSRF, `expected_version`, decisão `pending`, validade vigente e digest atual. A linha é bloqueada com `FOR UPDATE`; duas abas convergem para uma única resposta. `approve` escolhe uma alternativa declarada e aplica o efeito na mesma transação; `retry_step` recria somente um job durável para o passo exato, `cancel_plan` cancela o plano e trabalhos pendentes, `hold_paused` não cria trabalho. `refuse` registra motivo sem efeito e `defer` adia por prazo limitado, com reabertura posterior. Eventos `created/approved/applied/refused/deferred/expired/superseded/reopened` formam a trilha.

## Consequências

- Nenhuma aprovação vira comando livre ou permissão ampla; somente os três efeitos declarados existem.
- A aplicação é atômica com a resposta e não pode ser repetida pelo mesmo registro.
- A decisão de escopo fica separada de aceite do cliente e de uma futura permissão de envio externo.
- Decisões `send` agora cobrem destinatário, texto exato, referências de mídia com digest, ambiente de teste, custo/reserva, validade, concorrência e outbox única; a aplicação significa intenção pendente, não despacho. Ainda não há provedor real, transporte binário de mídia, janela/consentimento de canal, preferência de silêncio, liquidação externa nem invalidação por concessões de clientes externas ou fora do escopo interno do passo. As demais lacunas permanecem abertas em F19.
