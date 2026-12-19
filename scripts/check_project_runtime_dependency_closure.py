#!/usr/bin/env python3
import re
import subprocess
import sys
from pathlib import Path

if len(sys.argv) != 3:
    raise SystemExit("uso: check_project_runtime_dependency_closure.py MANIFESTO TSV DIR_DEBS")

manifest = Path(sys.argv[1])
deb_dir = Path(sys.argv[2])
packages = {}
for line in manifest.read_text().splitlines():
    if not line.strip() or line.startswith("#"):
        continue
    package, version, file_name, _sha, _bytes = line.split("\t")
    packages[package] = (version, deb_dir / file_name)

version_operators = {
    ">=": "ge",
    "<=": "le",
    "=": "eq",
    ">>": "gt",
    "<<": "lt",
    ">": "gt",
    "<": "lt",
}
dependency_pattern = re.compile(
    r"^\s*([A-Za-z0-9+._:-]+)(?:\s*\[[^]]+\])?(?:\s*\((>=|<=|=|>>|<<|>|<)\s*([^)]+)\))?\s*$"
)

def control_field(deb_path, field):
    result = subprocess.run(
        ["dpkg-deb", "-f", str(deb_path), field],
        check=True,
        stdout=subprocess.PIPE,
        stderr=subprocess.DEVNULL,
        text=True,
    )
    return result.stdout.replace("\n", " ").strip()

def version_satisfies(version, operator, required):
    mapped = version_operators[operator]
    return subprocess.run(
        ["dpkg", "--compare-versions", version, mapped, required],
        stdout=subprocess.DEVNULL,
        stderr=subprocess.DEVNULL,
    ).returncode == 0

missing = []
for package, (_version, deb_path) in sorted(packages.items()):
    depends = ", ".join(
        field
        for field in (
            control_field(deb_path, "Pre-Depends"),
            control_field(deb_path, "Depends"),
        )
        if field
    )
    if not depends:
        continue
    for group in depends.split(","):
        alternatives = []
        for alternative in group.split("|"):
            match = dependency_pattern.match(alternative)
            if not match:
                missing.append((package, alternative.strip(), "forma de dependência não reconhecida"))
                continue
            name, operator, required = match.groups()
            alternatives.append((name, operator, required))
        satisfied = False
        for name, operator, required in alternatives:
            if name not in packages:
                continue
            if operator is None or version_satisfies(packages[name][0], operator, required):
                satisfied = True
                break
        if not satisfied:
            missing.append((package, group.strip(), "dependência ausente ou versão insuficiente"))

if missing:
    for package, dependency, reason in missing:
        print(f"{package}: {dependency}: {reason}", file=sys.stderr)
    raise SystemExit(1)
print(f"closure de dependências de sistema validada: {len(packages)} pacotes")
