#!/usr/bin/env bash
set -euo pipefail

cd "$(dirname "$0")/.."
mkdir -p reports
rev="$(git rev-parse --short HEAD 2>/dev/null || echo unknown)"
out="reports/bench-small-${rev}.txt"
{
  echo "Fio · ensaio preliminar de ambiente pequeno"
  echo "revisão: ${rev}"
  echo "data: $(date -u +%Y-%m-%dT%H:%M:%SZ)"
  echo "memória visível: $(free -m | awk '/Mem:/ {print $2 " MiB"}')"
  echo "cargo: $(cargo --version)"
  echo "node: $(node --version 2>/dev/null || echo indisponível)"
  echo "postgres: $(psql --version 2>/dev/null || echo indisponível)"
  echo "kvm: $(if [[ -e /dev/kvm ]]; then echo disponível; else echo indisponível; fi)"
  echo "firecracker: $(firecracker --version 2>/dev/null | head -1 || echo indisponível)"
  echo
  echo "Este relatório é apenas o ponto de partida reproduzível de F01. O ensaio completo de 1 e 2 GiB pertence a F06."
} > "$out"
cat "$out"
