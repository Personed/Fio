# Evidência F17 — plano e próximo passo

Todos os dados são sintéticos. `teste-fluxo.txt` é a saída final de `./scripts/test_goal_plan_flow.sh` na revisão que introduziu o ciclo multietapas e o cursor por ação.

- `fio-plan-created.json`: rascunho com extração, ambiguidade, critérios, projetos e seis passos `observe/propose/validate/act/verify/wait`.
- `fio-plan-patched.json` e `fio-plan-active.json`: edição para revisão 2 e ativação com cursor inicial `observe`.
- `fio-plan-worker-*.json`: workers separados processando inferência, passos do ciclo, espera, fronteira negada, política, repetição e expiração.
- `fio-plan-boundary-audit.json`: auditoria persistida de `act` com `project.test_run` negado antes do efeito por estar fora da fronteira somente leitura.
- `fio-plan-resume.json`: retomada explícita da espera sem nova inferência.
- `navegador-cursor-evidence.json` e `navegador-api-after-step*.json`: transições novas do cursor `observe → propose → validate → act → verify → wait → completed`, observadas imediatamente após cada worker.
- `navegador-cursor-propose.png`, `navegador-cursor-wait.png` e `navegador-cursor-completed.png`: cursor intermediário, espera sem inferência e conclusão na interface.
- `navegador-cursor-final-db.txt`: prova SQL sanitizada da espera sem inferência ociosa, seis passos concluídos e auditoria somente de `project.read` no caminho positivo.
- `navegador-inicial.json`: primeira exploração adversarial da interface, com falhas encontradas e posteriormente corrigidas.
- `navegador-fluxo-passos.png` e `navegador-responsivo-temas.png`: fluxo visual principal e responsividade/temas da primeira fatia.
- `navegador-reteste.json`, `navegador-erro-contraste.png` e `navegador-novo-rascunho.png`: reteste após correções de custo, erro contextual, contraste e novo rascunho.
- `navegador-reteste-db.json`: prova SQL sanitizada de que o segundo rascunho usou a nova inferência.
- `navegador-interrompido-job-cancelado.png`, `navegador-project-read-concluido.png` e `navegador-novo-rascunho-cancelado.png`: interrupção com cancelamento imediato do trabalho pendente, retomada por novo job e cancelamento terminal.

A inferência usou microVM Firecracker/KVM real e adaptador determinístico. A navegação usou Chrome real, PostgreSQL real, API Rust em 4100 e interface Vite em 4300 com proxy, arquitetura documentada de desenvolvimento. O reteste do cursor usou banco novo `fio_plan_cursor_ui` e artefatos novos. Não há provedor externo, credenciais, cookies, dados pessoais nem homologação comercial nesta evidência. Os vídeos brutos permanecem fora do repositório.
