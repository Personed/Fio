# Evidência F17 — plano e próximo passo

Todos os dados são sintéticos. `teste-fluxo.txt` é a saída final de `./scripts/test_goal_plan_flow.sh` na revisão com extração de relato/transcrição confirmada, respostas estruturadas às perguntas essenciais, retomada automática por check nomeado, contexto autorizado de memória/fatos, ciclo multietapas e cursor por ação.

- `fio-plan-created.json`: rascunho com extração, ambiguidade, critérios, projetos, passos explícitos de reprodução/resultado/prova/transcrição e seis passos `observe/propose/validate/act/verify/wait` cujos alvos preservam a sequência autorizada.
- `fio-plan-patched.json` e `fio-plan-active.json`: edição para revisão 2 e ativação com cursor inicial `observe`.
- `fio-plan-worker-*.json`: workers separados processando inferência, passos do ciclo, espera, fronteira negada, política, repetição e expiração.
- `contexto-memoria-fatos.json` e `fio-plan-memory-*.json`: prova sanitizada de memória autorizada/fato do projeto no contexto, exclusão de memória privada/de cliente, ferramentas por passo e mudança de digest após correção autorizada da memória.
- `fio-plan-boundary-audit.json`: auditoria persistida de `act` com `project.test_run` negado antes do efeito por estar fora da fronteira somente leitura.
- `fio-plan-resume.json`: retomada explícita da espera sem nova inferência.
- `navegador-cursor-evidence.json` e `navegador-api-after-step*.json`: transições novas do cursor `observe → propose → validate → act → verify → wait → completed`, observadas imediatamente após cada worker.
- `navegador-cursor-propose.png`, `navegador-cursor-wait.png` e `navegador-cursor-completed.png`: cursor intermediário, espera sem inferência e conclusão na interface.
- `navegador-cursor-final-db.txt`: prova SQL sanitizada da espera sem inferência ociosa, seis passos concluídos e auditoria somente de `project.read` no caminho positivo.
- `navegador-contexto-evidence.json`, `navegador-contexto-*.png` e `navegador-contexto-final-db.txt`: contexto minimizado de memória/fatos aparecendo como texto no primeiro passo, memória privada fora do plano, instrução sintética tratada como dado e primeiro worker concluindo somente `project.read`.
- `evento-check-db.json`: prova SQL sanitizada da continuação automática: checks com SHA/nome divergentes foram persistidos sem retomar; sucesso exato marcou `event_resume`, criou exatamente um job para o passo seguinte mesmo com entrega repetida e redelivery distinto, e concluiu; falha bloqueou o passo, pausou o plano e deixou zero jobs pendentes.
- `navegador-evento-evidence.json`, `navegador-evento-api-final.json` e `navegador-evento-final-db.txt`: reteste focado em navegador real da mesma continuação.
- `navegador-evento-espera.png`, `navegador-evento-cursor.png` e `navegador-evento-sucesso.png`: espera antes do webhook, cursor avançando sem clique manual e plano concluído com `event_resume` visível como texto.
- `navegador-evento-falha.png`: plano pausado com motivo humano após check falho.
- `navegador-evento-check.mp4`: vídeo comprimido e sintético do percurso em navegador real.
- `perguntas-amb-active.json`, `perguntas-faltantes-created.json`, `perguntas-faltantes-active.json` e `perguntas-erro-*.json`: prova backend das respostas tipadas, `resolved_extraction`, usuário respondedor, perguntas somente para critério/prazo ausentes e recusa de resposta ausente, parcial ou de chave desconhecida.
- `repeticao-organica.json`, `repeticao-organica-worker.json`, `repeticao-organica-lock.txt` e `repeticao-organica-crash.*`: worker real travado após reivindicar, morto com SIGKILL sem saída/progresso, lease real expirado, mesmo job reivindicado com `attempts=2`, bloqueio antes de leitura e zero auditoria de ferramenta.
- `resposta-repetitiva.json` e `resposta-repetitiva-worker.json`: resposta do modelo com dois passos semanticamente repetidos foi recusada como `invalid_plan`, sem plano, sem job de passo e com reserva incerta preservada; detalhe operacional/kernel fica redigido.
- `navegador-resposta-repetitiva-*`: navegador real mostrou a mensagem segura em pt-BR, não expôs marcador/kernel/log/provedor, não ofereceu rascunho, manteve retentativa dependente de clique explícito, preservou HTML como texto e não teve overflow em 360 px.
- `navegador-reproducao-evidence.json`, `navegador-reproducao-dom-*.json`, `navegador-reproducao-final-db.txt`, `navegador-reproducao-db-steps.txt` e `navegador-reproducao-*.webp`: navegador real com worker KVM mostrou os campos novos de reprodução/transcrição como texto, HTML da hipótese escapado, passos exatos nos destinos editáveis de `observe/propose/validate/act/verify`, bug observado separado de hipótese, erro contextual de pergunta vazia, ativação após resposta e 360 px sem overflow.
- `navegador-reproducao.mp4`: vídeo comprimido e sintético do fluxo de extração de reprodução/transcrição.
- `navegador-perguntas-evidence.json`, `navegador-perguntas-final-db.txt` e `navegador-perguntas-dom-injecao.json`: perguntas essenciais individuais, bloqueio com campo vazio/parcial, respostas persistidas com usuário e HTML digitado permanecendo texto escapado.
- `navegador-perguntas-vazia.png`, `navegador-perguntas-campos.png`, `navegador-perguntas-injecao.png` e `navegador-perguntas-execucao.png`: erro contextual, campos separados, injeção como texto e respostas tipadas na execução.
- `navegador-perguntas.mp4`: vídeo comprimido e sintético do fluxo de respostas estruturadas.
- `navegador-erro-unico-evidence.json`, `navegador-erro-unico-dom.json`, `navegador-erro-unico.png` e `navegador-erro-unico-ativado.png`: reteste da correção de duplicidade visual, com uma única mensagem contextual em rascunho e ativação após resposta.
- `navegador-erro-unico.mp4`: vídeo comprimido do reteste da mensagem única.
- `navegador-inicial.json`: primeira exploração adversarial da interface, com falhas encontradas e posteriormente corrigidas.
- `navegador-fluxo-passos.png` e `navegador-responsivo-temas.png`: fluxo visual principal e responsividade/temas da primeira fatia.
- `navegador-reteste.json`, `navegador-erro-contraste.png` e `navegador-novo-rascunho.png`: reteste após correções de custo, erro contextual, contraste e novo rascunho.
- `navegador-reteste-db.json`: prova SQL sanitizada de que o segundo rascunho usou a nova inferência.
- `navegador-interrompido-job-cancelado.png`, `navegador-project-read-concluido.png` e `navegador-novo-rascunho-cancelado.png`: interrupção com cancelamento imediato do trabalho pendente, retomada por novo job e cancelamento terminal.

A inferência usou microVM Firecracker/KVM real e adaptador determinístico. A navegação usou Chrome real, PostgreSQL real, API Rust em 4100 e interface Vite em 4300 com proxy, arquitetura documentada de desenvolvimento. O reteste do cursor usou banco novo `fio_plan_cursor_ui` e artefatos novos. Não há provedor externo, credenciais, cookies, dados pessoais nem homologação comercial nesta evidência. O vídeo bruto permanece fora do repositório; `navegador-evento-check.mp4`, `navegador-perguntas.mp4`, `navegador-erro-unico.mp4`, `navegador-resposta-repetitiva.mp4` e `navegador-reproducao.mp4` são versões comprimidas sem áudio e com dados sintéticos.
