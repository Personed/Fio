# Evidência sanitizada F31

`billing-customer-browser.json` registra navegador real associando cliente de cobrança em modo teste: botão por teclado, estado após sucesso/reload, ausência de cartão, desktop/360 px e console limpos.

`checkout-session-browser.json` registra navegador real do checkout de teste: preços antes de contratar, criação/retorno com foco e visibilidade, processamento sem concessão, reload, desktop/360 px e console limpos.
`checkout-completion-browser.json` registra navegador real do processamento sem acesso, confirmação HMAC pelo shell, plano Solo ativo após reload, contrato visível, ausência de cartão e bloqueio de novos checkouts com período vigente.
`subscription-renewal-browser.json` registra navegador real da assinatura ativa, renovação HMAC agendada para o período seguinte, linha futura sem indicação de vigência, checkout oculto e layout desktop/360px.
`subscription-cancel-browser.json` registra navegador real do cancelamento confirmado, preservação de períodos pagos, renovação agendada, reload e layouts. `subscription-cancel-keyboard.json` registra abertura da confirmação exclusivamente por teclado, foco visível e “manter renovação” sem mutação.
`payment-failure-browser.json` registra navegador real de falha HMAC, pagamento pendente sem novo período, recuperação por renovação contígua, renovação agendada, foco de teclado, desktop/360px e console limpo.
`billing-portal-browser.json` registra portal real de teste: preparo pela Conta, assinatura/período, confirmação por teclado, manter sem mutação, cancelamento preservando período e revogação inicial. `billing-portal-expiry-retest.json` registra o reteste sem erro crítico de console após revogação, com token redigido.
