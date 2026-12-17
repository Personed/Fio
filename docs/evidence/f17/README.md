# Evidência F17 — plano e próximo passo

Todos os dados são sintéticos. `teste-fluxo.txt` é a saída final de `./scripts/test_goal_plan_flow.sh`.

- `fio-plan-created.json`: rascunho com extração, ambiguidade, critérios, projetos e passos.
- `fio-plan-patched.json` e `fio-plan-active.json`: edição para revisão 2 e ativação com cursor.
- `fio-plan-worker-*.json`: workers separados processando inferência, primeiro passo, espera e expiração.
- `fio-plan-resume.json`: retomada explícita da espera sem nova inferência.

A inferência usou microVM Firecracker/KVM real e adaptador determinístico. Não há provedor externo, credenciais, dados pessoais nem homologação comercial nesta evidência.
