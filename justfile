set dotenv-load
set shell := ["bash", "-euo", "pipefail", "-c"]

export SCORCHO_LOG_FORMAT := env("SCORCHO_LOG_FORMAT", "pretty")

compose := "docker compose -f deploy/compose.dev.yaml"

default:
    @just --list

# Start local Postgres and wait until it accepts connections
db:
    {{compose}} up -d --wait postgres

# Install web dependencies if missing
web-deps:
    [ -d web/node_modules ] || (cd web && npm ci)

# Postgres, then API, worker and web (Ctrl-C stops all three)
dev: db web-deps
    trap 'kill 0' EXIT; \
    cargo run -p scorcho-api & \
    cargo run -p scorcho-worker & \
    (cd web && npm run dev) & \
    wait

# Rust tests (web tests arrive with the frontend issues)
test:
    cargo test --workspace

# Everything CI checks except deny, audit and gitleaks
check: web-deps
    cargo fmt --all --check
    cargo clippy --workspace --all-targets -- -D warnings
    cd web && npm run typecheck
    cd web && npm run lint

fmt:
    cargo fmt --all
