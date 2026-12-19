set shell := ["bash", "-euo", "pipefail", "-c"]

setup:
    cp -n .env.example .env 2>/dev/null || true
    ./scripts/dev_postgres.sh
    cd web && npm ci

dev:
    ./scripts/dev_postgres.sh
    cargo run -p fio-server

orchestrator:
    cargo run -p fio-orchestrator

check:
    cargo fmt --all -- --check
    cargo clippy --workspace --all-targets -- -D warnings
    cd web && npm run lint
    cd web && npm run typecheck

test:
    cargo test --workspace
    ./scripts/test_db_isolation.sh
    ./scripts/test_auth_flow.sh
    ./scripts/test_github_app_flow.sh
    ./scripts/test_goal_flow.sh
    ./scripts/test_cost_flow.sh
    ./scripts/test_memory_flow.sh
    ./scripts/test_tool_policy_flow.sh
    ./scripts/test_delivery_links.sh
    ./scripts/test_delivery_projection.sh
    ./scripts/test_model_invocation_api.sh
    ./scripts/test_agent_routines.sh
    ./scripts/test_evidence_storage.sh
    ./scripts/test_evidence_v29_import.sh
    ./scripts/test_plan_catalog.sh
    ./scripts/test_v16_commercial_journey.sh
    ./scripts/test_plan_projects.sh
    ./scripts/test_plan_messages.sh
    cd web && npm run build

e2e:
    ./scripts/e2e_smoke.sh

bench-small:
    ./scripts/bench_small.sh

bench-firecracker:
    ./scripts/bench_firecracker.sh

bench-project-runtime:
    ./scripts/bench_project_runtime_fleet.sh

bench-capacity-smoke:
    BENCH_ROUNDS=1 BENCH_PROFILES=1024 BENCH_SKIP_SEED=true BENCH_REST_SECONDS=2 BENCH_LOAD_SECONDS=5 BENCH_BURST_SECONDS=2 BENCH_RECOVERY_SECONDS=2 ./scripts/bench_control_capacity.sh

bench-capacity:
    ./scripts/bench_control_capacity.sh

test-delivery-links:
    ./scripts/test_delivery_links.sh

test-delivery-projection:
    ./scripts/test_delivery_projection.sh

test-model-invocation-api:
    ./scripts/test_model_invocation_api.sh

test-model-invocation-kvm:
    ./scripts/test_model_invocation_kvm.sh

test-goal-plan:
    ./scripts/test_goal_plan_flow.sh

test-agent-routines:
    ./scripts/test_agent_routines.sh

test-evidence:
    ./scripts/test_evidence_storage.sh

test-evidence-v29:
    ./scripts/test_evidence_v29_import.sh

test-plan-catalog:
    ./scripts/test_plan_catalog.sh

test-v16-commercial-journey:
    ./scripts/test_v16_commercial_journey.sh

test-plan-projects:
    ./scripts/test_plan_projects.sh

test-kvm:
    ./scripts/test_kvm_agent.sh
    ./scripts/test_kvm_project.sh
    ./scripts/test_model_invocation_kvm.sh
    ./scripts/test_project_execution_integration.sh
    ./scripts/test_project_remote_executor.sh
    ./scripts/test_project_repository_import.sh
    ./scripts/test_goal_plan_flow.sh
