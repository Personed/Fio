# Evidência F21 — priorização, rotinas e notificações determinísticas

## Escopo comprovado nesta fatia

- Ordenação tipada por dependência bloqueante, prioridade declarada, prazo e idade, com alternância entre projetos para reduzir inanição.
- Fila global com teto de dois elegíveis por espaço por lote e alternância por última reivindicação, evitando monopólio seriado de uma conta.
- Limite simultâneo do espaço aplicado transacionalmente na ativação de planos; a terceira ativação sintética foi recusada com `simultaneous_limit_reached`.
- Admission control global inicial do executor por travas advisory PostgreSQL: com uma vaga, duas invocações concorrentes produziram uma execução e um reenfileiramento antes do efeito/custo; a segunda concluiu após liberação.
- Preferências de fuso, horário local, quietude, limite e pausa total.
- Rotinas locais versionadas em fila durável, com criação idempotente, pausa, retomada, silêncio, reagendamento e retomada após queda.
- Rotinas por evento persistido para alteração/espera de objetivo, decisão solicitada e dependência liberada, sem job em repouso e com coalescimento de gerações antigas.
- Resumos/alertas internos determinísticos deduplicados por causa e revisão; nenhuma inferência nova foi criada pela rotina. O resumo cobre vários projetos, mudança relevante, risco de prazo, pedido de decisão, espera externa sem progresso/fonte desatualizada e retorno devido por cliente.
- Interface em Projetos/Decisões para ordem, preferências, rotinas e notificações.

## Comandos

- `cargo test -p fio-server agent_routines`
- `./scripts/test_agent_routines.sh`
- `./scripts/test_model_invocation_kvm.sh`
- `just check`
- navegador real com backend Rust, PostgreSQL local, Vite e dados sintéticos; ver `ui-evidence.json`.

Os fixtures de plano usados para provar o limite simultâneo foram inseridos diretamente em PostgreSQL para isolar a regra de admissão. Eles não substituem a prova de inferência/plano de F17 e não são apresentados como execução real de modelo. Para o relógio simulado, somente `created_at` da espera externa foi recuado 13 horas; o objetivo de terceiros e o retorno de cliente entraram em `waiting_event` por `wait_condition` real da API.

## Resultados

- `teste-fluxo.txt`: integração backend passou com ordering, enforcement, resumo multi-projeto, deduplicação, zero inferências novas, risco de prazo, pedido de decisão, pendência externa sem progresso, retorno devido por cliente, quietude, silêncio, pausas, fuso, mudança relevante com contagem revisada, queda e isolamento.
- `fila-justica.txt`: contratos de fila passaram em banco vazio e pré-existente, incluindo distribuição entre espaços e prova serial de que um espaço ainda não servido vence após a conclusão do espaço anterior.
- `ordem-deterministica.webp`: ordem visível em Projetos.
- `rotina-ui-criada.webp` e `rotina-ui-silenciada.webp`: rotina real criada e silenciada pela interface.
- `edicao-preservada-6s.webp`: edição não salva preservada durante atualização incremental após correção.
- `erro-fuso-legivel.webp` e `erro-silencio-legivel.webp`: validação legível.
- `preferencias-salvas-validas.webp` e `preferencias-finais.txt`: preferência válida persistida.
- `mobile-360-sem-overflow.webp` e `mobile-360.json`: sem overflow horizontal em 360 px após correção.
- `foco-teclado.webp`, `tema-escuro.webp`, `xss-check.json`, `ui-console.txt`: foco, tema escuro, XSS como texto e console sem erro crítico.
- `ui-reteste.mp4`: gravação comprimida do reteste em navegador real após as correções de formulário e overflow.
- `ui-reteste-animado.webp`: versão animada curta usada como evidência visual no PR.
- `evento-formulario.webp`, `evento-aguardando.webp`, `evento-notificacao.webp`: rotina por evento criada pela UI, repouso sem job e notificação após alteração persistida do objetivo.
- `evento-local-sem-event-key.webp`: rotina local sem `event_key` indevida.
- `evento-silenciada.webp`, `evento-mobile-360.webp`, `evento-mobile-dark.webp`, `evento-foco.webp`, `evento-xss-texto.webp`, `evento-*.json`, `evento-console.txt`: reteste de silêncio, mobile, tema, foco, injeção e console.
- `evento-resposta-pos-correcao.json` e `evento-espera-resposta.json`: após o achado de higiene da UI, a criação por evento persiste `local_time=null` em vez do horário oculto; a rotina de espera também fica sem job em repouso.
- `evento-decisao-*.json` e `evento-dependencia-*.json`: cobertura do catálogo inicial completo; `decision_requested` reagiu à criação idempotente de decisão de envio sem repetir job na repetição, e `dependency_released` reagiu à prova GitHub sintética sem repetir efeito/job em redelivery distinto. Rotinas por evento também foram criadas nos tipos `pending_third_party` (`goal_waiting`) e `client_followup` (`decision_requested`), com um job por evento e retorno ao repouso.
- `evento-aguardando-pos-correcao.webp`, `evento-notificacao-pos-correcao.webp`, `evento-mobile-pos-correcao.webp`, `evento-higiene-*.txt`, `ui-evento-final-evidence.json`, `ui-evento-final.mp4` e `ui-evento-final-animado.webp`: reteste final em navegador real confirmando `local_time=null`, ausência de job inicial, reação ao objetivo e 360 px sem overflow.
- `admission-teste.txt`, `admission-worker-*.json` e `admission-resumo.json`: prova KVM real de capacity admission; um worker executou e destruiu a microVM, o concorrente retornou `executor_capacity_wait` sem custo/efeito e a segunda invocação concluiu depois com as duas reservas liquidadas uma única vez.
- `ui-evento.mp4` e `ui-evento-animado.webp`: gravação do reteste de rotinas por evento.

## Limites de escopo posteriores

- Eventos adicionais de entrega, fonte, cliente e executor podem ampliar o catálogo em tarefas dessas integrações, mas o critério desta issue está coberto pelos gatilhos persistidos de objetivo, decisão e dependência.
- Medição de memória/categorias de microVM e admission control de execuções de projeto/mídia pertencem à capacidade do executor em F23/F24/F55, não ao agendamento funcional desta issue.
- Notificações são internas ao espaço; envio externo consentido por WhatsApp/email pertence às integrações de canal e não é critério oculto desta issue.
- A sinalização de fonte desatualizada é determinística para espera externa antiga; análise semântica/modelo segue proibida como consulta periódica nesta rotina.
