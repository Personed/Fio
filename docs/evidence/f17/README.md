# Evidência F17 — plano e próximo passo

Todos os dados são sintéticos. `teste-fluxo.txt` é a saída final de `./scripts/test_goal_plan_flow.sh`.

- `fio-plan-created.json`: rascunho com extração, ambiguidade, critérios, projetos e passos.
- `fio-plan-patched.json` e `fio-plan-active.json`: edição para revisão 2 e ativação com cursor.
- `fio-plan-worker-*.json`: workers separados processando inferência, primeiro passo, espera e expiração.
- `fio-plan-resume.json`: retomada explícita da espera sem nova inferência.
- `navegador-inicial.json`: primeira exploração adversarial da interface, com falhas encontradas e posteriormente corrigidas.
- `navegador-fluxo-passos.png` e `navegador-responsivo-temas.png`: fluxo visual principal e responsividade/temas.
- `navegador-reteste.json`, `navegador-erro-contraste.png` e `navegador-novo-rascunho.png`: reteste após correções de custo, erro contextual, contraste e novo rascunho.
- `navegador-reteste-db.json`: prova SQL sanitizada de que o segundo rascunho usou a nova inferência.

A inferência usou microVM Firecracker/KVM real e adaptador determinístico. A navegação usou Chrome real, PostgreSQL real, API Rust em 4100 e interface Vite em 4300 com proxy, arquitetura documentada de desenvolvimento. Não há provedor externo, credenciais, cookies, dados pessoais nem homologação comercial nesta evidência.
