set shell := ["bash", "-euo", "pipefail", "-c"]

setup:
    cp -n .env.example .env 2>/dev/null || true
    ./scripts/dev_postgres.sh
    cd web && npm ci

dev:
    ./scripts/dev_postgres.sh
    cargo run -p fio-server

check:
    cargo fmt --all -- --check
    cargo clippy --workspace --all-targets -- -D warnings
    cd web && npm run lint
    cd web && npm run typecheck

test:
    cargo test --workspace
    ./scripts/test_db_isolation.sh
    ./scripts/test_auth_flow.sh
    cd web && npm run build

e2e:
    ./scripts/e2e_smoke.sh

bench-small:
    ./scripts/bench_small.sh

bench-firecracker:
    ./scripts/bench_firecracker.sh

test-kvm:
    ./scripts/bench_firecracker.sh
