# ADR 0013: ativação da avaliação por convite controlado

## Contexto

A avaliação trial não deve ser concedida automaticamente por parâmetro do cliente ou pela primeira operação onerosa. Ao mesmo tempo, o piloto ainda não tem checkout nem portal operacional para provisionar uma avaliação controlada.

## Decisão

- `plan_activation_invites` guarda somente hash SHA-256 do token, plano/versão do catálogo, validade, duração e consumo. O token bruto nunca é persistido.
- A emissão inicial é operação privilegiada no banco em modo de teste; não há endpoint público de emissão nem cobrança real. No piloto, o operador gera 32 bytes aleatórios em hexadecimal fora do banco, entrega o token por canal autorizado e grava somente seu hash; o token bruto não vai para SQL, logs, métricas ou evidências.
- `POST /v1/account/trial-invitations/accept` exige sessão e CSRF. O token é o identificador lógico da operação: repetir o mesmo token no mesmo espaço reconcilia a ativação já persistida, enquanto uso em outro espaço falha.
- Consumo do convite e inserção do período acontecem na mesma transação. Uma trava advisory por espaço serializa ativações concorrentes; a atualização condicional do convite impede consumo duplo entre espaços.
- A versão do catálogo precisa continuar ativa no momento da ativação. Convite expirado ou de versão retirada falha sem criar período e sem consumir o convite.
- O servidor não cria mais período trial por preguiça. Um espaço sem convite/checkout permanece sem direito de execução onerosa.
- A tabela é global porque antecede a escolha do espaço. O papel da aplicação só lê o convite e atualiza as três colunas de consumo; emissão e remoção continuam privilegiadas.
- A interface da conta aceita o código somente quando não há nenhum período histórico, mascara o token e não inventa preço/checkout.

## Consequências e reversão

A migração `0034_plan_activation_invites.sql` é aditiva. Para retornar antes de uso real, basta remover endpoint e tabela; depois de uso real, preservar convites/consumos como auditoria e desligar apenas novas ativações. Períodos já copiados permanecem imutáveis. Ainda faltam emissão administrativa auditada, checkout, portal, renovação e upgrade/downgrade.
