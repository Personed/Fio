# Evidência F12 — primeira experiência

Escopo: onboarding, escolha de projeto, criação guiada com critério visível, conversa persistente, Projetos, Decisões, reconexão incremental, logout e responsividade.

Ambiente: PostgreSQL local real em banco efêmero, API Axum `127.0.0.1:4100`, Vite `127.0.0.1:4300`, `FIO_AUTH_TEST_MODE=true`, `FIO_GITHUB_TEST_MODE=true`, dados sintéticos (`octo-org/alpha`, `octo-org/beta`). Nenhuma credencial ou conta real foi usada.

Comandos/verificações automatizadas na revisão do PR: `./scripts/test_goal_flow.sh`, `./scripts/test_auth_flow.sh`, `just check`, `just test`, `just e2e` e navegação real gravada pelo agente de testes.

Resultados observados:

- `fluxo-completo.mp4`: fluxo principal inicial com login sintético, concessão de repositório, critério antes de ativar, criação de objetivo, pausa/retomada, queda e reconexão da API, 360 px e 1440 px.
- `regressao-interface.mp4`: regressão após correções, incluindo duas mensagens criadas no mesmo segundo entregues uma única vez por `since_seq`, login local sintético por um clique quando configurado e separação entre serviço pronto e sessão revogada.
- `fluxo-principal.png` e `responsivo-360-1440.png`: recortes compostos das evidências acima.

Limitações: a gravação usa modo determinístico de provedores; não é homologação com GitHub real. O backend de teste exige explicitamente modo de teste e não executa ações externas. A interface ainda não implementa modelo, execução Firecracker nem prévia externa do cliente; essas partes permanecem nas tarefas dependentes.
