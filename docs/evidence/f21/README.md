# Evidência F21 — priorização, rotinas e notificações determinísticas

## Escopo comprovado nesta fatia

- Ordenação tipada por dependência bloqueante, prioridade declarada, prazo e idade, com alternância entre projetos para reduzir inanição.
- Limite simultâneo do espaço aplicado transacionalmente na ativação de planos; a terceira ativação sintética foi recusada com `simultaneous_limit_reached`.
- Preferências de fuso, horário local, quietude, limite e pausa total.
- Rotinas locais versionadas em fila durável, com criação idempotente, pausa, retomada, silêncio, reagendamento e retomada após queda.
- Resumos/alertas internos determinísticos deduplicados por causa e revisão; nenhuma inferência nova foi criada pela rotina.
- Interface em Projetos/Decisões para ordem, preferências, rotinas e notificações.

## Comandos

- `cargo test -p fio-server agent_routines`
- `./scripts/test_agent_routines.sh`
- `just check`
- navegador real com backend Rust, PostgreSQL local, Vite e dados sintéticos; ver `ui-evidence.json`.

Os fixtures de plano usados para provar o limite simultâneo foram inseridos diretamente em PostgreSQL para isolar a regra de admissão. Eles não substituem a prova de inferência/plano de F17 e não são apresentados como execução real de modelo.

## Resultados

- `teste-fluxo.txt`: integração backend passou com ordering, enforcement, deduplicação, zero inferências novas, quietude, silêncio, pausas, fuso, mudança relevante, queda e isolamento.
- `ordem-deterministica.webp`: ordem visível em Projetos.
- `rotina-ui-criada.webp` e `rotina-ui-silenciada.webp`: rotina real criada e silenciada pela interface.
- `edicao-preservada-6s.webp`: edição não salva preservada durante atualização incremental após correção.
- `erro-fuso-legivel.webp` e `erro-silencio-legivel.webp`: validação legível.
- `preferencias-salvas-validas.webp` e `preferencias-finais.txt`: preferência válida persistida.
- `mobile-360-sem-overflow.webp` e `mobile-360.json`: sem overflow horizontal em 360 px após correção.
- `foco-teclado.webp`, `tema-escuro.webp`, `xss-check.json`, `ui-console.txt`: foco, tema escuro, XSS como texto e console sem erro crítico.
- `ui-reteste.mp4`: gravação comprimida do reteste em navegador real após as correções de formulário e overflow.
- `ui-reteste-animado.webp`: versão animada curta usada como evidência visual no PR.

## Limitações que permanecem em F21

- Rotinas por evento ainda não estão implementadas; somente horário local nesta fatia.
- A proteção contra inanição é dentro do espaço/projetos; justiça global entre contas ainda exige instrumentação do escalonador/executor.
- O limite simultâneo é enforcement na ativação de planos, não ainda admission control completo do executor Firecracker.
- Notificações são internas ao espaço; não há envio externo, WhatsApp/email ou preferência de consentimento de canal nesta fatia.
- Fonte desatualizada é detectada apenas para espera externa antiga; análise semântica e resumo completo multi-projeto continuam abertos.
