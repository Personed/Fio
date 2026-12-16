# Evidência F14 — custos por objetivo

Escopo: disputa de saldo, reserva do pior caso, liquidação única, recibo tardio/incerto, ajuste compensatório imutável, cobertura externa, limite do espaço, pausa de novas despesas e apresentação de saldo na interface.

Ambiente: PostgreSQL local real em banco efêmero, API Axum e Vite locais, provedores em modo de teste e dados sintéticos. Nenhum provedor pago ou cobrança real foi usado.

Comandos/verificações: `./scripts/test_cost_flow.sh`, `just check`, `just test`, `just e2e` e navegação real gravada pelo agente de testes.

Resultados centrais:

- dez pedidos concorrentes de 30 contra teto 100 produziram exatamente três autorizações e sete recusas;
- liquidação repetida e cinco liquidações concorrentes com o mesmo recibo convergiram para um único lançamento;
- timeout virou `uncertain`, não pôde ser liberado sem reconciliação e depois foi liquidado por recibo tardio;
- liquidação de ciclo anterior permaneceu fora do uso do ciclo atual;
- crédito compensatório não alterou o débito original e tentativa de mutação direta foi rejeitada pelo banco;
- custo coberto externamente ficou visível sem debitar o objetivo;
- a interface mostrou `20 usado · 40 reservado · 40 disponível` no objetivo e `20 usado · 47 reservado · 9933 disponível de 10000` no espaço, sem overflow em 360/1440 px.

Arquivos: `custos-interface.mp4`, `custos-principal.png`, `custos-responsivo.png` e `resumo-backend.json`.

Limitações: o limite inicial do espaço ainda é uma configuração local (`FIO_DEFAULT_WORKSPACE_COST_LIMIT`, padrão 10000), pois planos/assinaturas serão versionados em F30. Os tipos de operação estão modelados, mas serviços pagos reais ainda não consomem estas reservas; essa integração ocorre nas tarefas dependentes. Não houve homologação com cobrança externa.
