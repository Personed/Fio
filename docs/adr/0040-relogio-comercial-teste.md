# ADR 0040 — Relógio comercial de teste por espaço

## Contexto

F34 e V16 exigem provar mudança no meio do ciclo, reversão de cancelamento, projetos excedentes e falha de renovação com recuperação. As primeiras provas ainda alteravam datas operacionais diretamente no banco para simular a passagem do tempo. Isso mistura preparação de fixture com efeito do produto e pode esconder uma divergência entre portal, enforcement e histórico. Ao mesmo tempo, o relógio não pode virar uma capacidade de produção nem reescrever contratos, períodos ou eventos já confirmados.

## Decisão

1. A data comercial efetiva passa a ser calculada por `fio_commercial_date()`. Sem override ela é `CURRENT_DATE`; com override ela é a data congelada do espaço autenticado na transação.
2. O override existe somente em modo de teste autenticado e exige dono do espaço, CSRF, confirmação, motivo e chave de idempotência. A capacidade fica em `/v1/account/commercial-test-clock` e retorna 404 fora do modo de teste.
3. O relógio é por espaço e só avança. Retrocesso é rejeitado para não criar viagem temporal incompatível com trilhas imutáveis. A primeira chamada congela a data comercial mesmo quando escolhe o dia corrente.
4. Cada avanço grava um evento imutável com data anterior, nova data, motivo, operador e chave. A repetição exata reconcilia sem efeito novo; a mesma chave com outra data ou motivo é conflito. O estado corrente só pode corresponder a um evento auditado e não retrocede. RLS separa os espaços.
5. A data virtual governa vigência de períodos, enforcement de execução, conversão de avaliação, reversão de cancelamento, encerramento e projeção de períodos futuros. Conta e portal recebem o estado temporal `scheduled/current/expired` calculado nessa mesma data para não apresentar período vencido como vigente. Ela não reescreve `period_start`, `period_end`, datas de cancelamento, contratos, cobranças, eventos ou estornos já persistidos.
6. Tempos operacionais curtos — expiração de checkout, consentimento, sessões, tokens, leases e retenção de bytes em Unix timestamp — continuam usando o relógio real. O relógio comercial não é um relógio universal de segurança nem altera validade criptográfica ou credenciais.
7. Fluxos que precisam de um estado histórico inicial ainda podem criar fixtures já históricas com datas passadas explícitas. O que não deve mais ocorrer na prova F34/V16 é mudar uma linha comercial vigente para fingir que o tempo passou; nesse caso o teste avança o relógio formal.

## Alternativas consideradas

- Manter atualizações diretas de `period_start`, `cancel_effective_date` e datas de eventos: mais simples, porém reescreve histórico e não prova que o produto reage à passagem real do tempo.
- Relógio global do servidor: facilitaria cenários ponta a ponta, mas contaminaria espaços independentes e corridas do catálogo de teste.
- Substituir todos os usos de `now()` e timestamps Unix: amplo demais para esta fatia e perigoso, porque validade de credenciais, sessões e leases precisa permanecer ligada ao tempo real.
- Relógio bidirecional: permitiria repetir cenários no mesmo espaço, mas contraria a monotonicidade das trilhas comerciais. A alternativa é criar outro espaço de teste.

## Consequências

- Provas de ciclo comercial deixam de depender de mutação retroativa em registros vigentes e passam a observar o mesmo input de tempo usado por API, portal e enforcement.
- Overrides são auditáveis, isolados e explícitos, mas continuam sendo uma capacidade de teste. Nenhum provedor externo, valor ou concessão é criado pelo avanço do relógio.
- Como a data é por transação/espaço, workers precisam manter `app.workspace_id` no contexto; sem contexto a função usa `CURRENT_DATE` por compatibilidade.
- Retenção de bytes e expiração de credenciais continuam exigindo espera real ou fixture operacional específica. Um relógio universal de teste pode ser avaliado separadamente se houver necessidade medida.

## Reversão

Remover a capacidade exige apagar o endpoint e ignorar os overrides. Como períodos e trilhas comerciais não são reescritos pelo relógio, bancos de teste continuam consistentes; bancos descartáveis podem simplesmente ser recriados. Eventos do relógio não devem ser apagados em um banco preservado.
