# ADR 0008 — Catálogo versionado e contrato imutável de plano

## Status

Aceito para a primeira fatia de F30, em modo de teste e sem cobrança real.

## Contexto

F30 exige limites comerciais auditáveis sem permitir que parâmetros do cliente ampliem o próprio acesso. O ledger F14 já reserva e liquida custo por período, mas não sabia qual contrato comercial autorizava uma operação. A fila e o executor precisam falhar fechado ou esperar antes do efeito quando a assinatura não permite nova execução.

## Decisão

1. Manter um catálogo global versionado em `plan_catalog_versions`. Cada versão registra moeda, periodicidade, identificador de provedor em modo teste, projetos ativos, operações simultâneas, unidades incluídas, minutos equivalentes, retenção, mensagens, integrações, ferramentas incluídas e conversão. Os termos de uma versão são imutáveis; mudança comercial exige nova versão. O estado de ciclo de vida pode mudar para retirar uma versão de novos contratos.
2. Reutilizar `usage_periods` como histórico de períodos. Cada período guarda `plan_key`, `catalog_version`, estado de acesso e uma cópia imutável/digestada do contrato aplicado. O limite corrente de consumo pode receber ajuste operacional compatível com F14, mas a cópia do contrato não é reescrita.
3. Provisionar a hipótese `trial` por preguiça somente quando o espaço ainda não tem nenhum período. A existência de período vencido ou futuro não cria renovação silenciosa; uma renovação real precisará de evento comercial auditado. As hipóteses `solo` e `pro` ficam no catálogo. Nenhum preço real é anunciado e os identificadores de provedor são valores de teste.
4. Verificar no servidor, antes de enfileirar inferência ou criar reserva manual de custo, se o período está vigente e se o estado permite execução. Para inferência, exigir também `model.inference` e ausência de operação running além da simultaneidade. Parâmetros de plano enviados pelo cliente são ignorados.
5. Reverificar no orquestrador dentro da transação que marca a invocação como running. Se o contrato virou somente leitura, o trabalho falha antes do efeito, libera a reserva e não cria microVM/custo. Se apenas a simultaneidade estiver ocupada, o trabalho volta para a fila sem efeito.
6. Expor `GET /v1/account/plan` com catálogo, contrato, uso, histórico e suporte/exportação em modo leitura. Não há endpoint de concessão pelo cliente.

## Consequências

- A cópia do contrato sobrevive a mudanças posteriores do catálogo e pode ser exportada sem reescrever histórico.
- Operações pendentes não consomem simultaneidade; somente execução ativa consome. Isso evita transformar fila durável em trabalho permanente por assinante.
- A verificação é serializada pela linha do período para evitar corrida de admissão no mesmo espaço.
- A primeira fatia não implementa checkout, webhook, renovação comercial auditada, upgrade/downgrade, contagem de projetos, cotas de mídia/mensagens/integrações nem interface visual da conta. F30 permanece aberta.
- Períodos existentes recebem cópia trial por migração como compatibilidade de ambiente de desenvolvimento; não há dados de produção nem cobrança real nesta fase.

## Reversão

Antes de uso real, reverter a migração e remover a verificação restaura o comportamento anterior. Depois de dados reais, não apagar períodos: desligar novas execuções, preservar contratos/uso para auditoria e exportação, e migrar assinaturas para uma nova tabela equivalente com cópia dos mesmos digests.
