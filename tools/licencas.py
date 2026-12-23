#!/usr/bin/env python3
"""Gera `THIRD-PARTY.txt`: os avisos e as licenças de tudo o que vai dentro do CODRAR compilado.

Uso: python tools/licencas.py, na pasta do projeto. Rode de novo quando as dependências mudarem.
"""
import collections, hashlib, json, os, re, subprocess

TARGET = "x86_64-pc-windows-msvc"
HEAD = open("tools/licencas.txt", encoding="utf-8").read()

run = lambda *a: subprocess.run(["cargo", *a], check=True, capture_output=True, encoding="utf-8").stdout
# Só o que entra nos executáveis: sem dependências de teste nem de compilação.
tree = run("tree", "--workspace", "--locked", "-e", "normal", "--target", TARGET, "--prefix", "none", "--format", "{p}")
used = {tuple(line.split()[:2]) for line in tree.splitlines() if line.strip()}
packages = json.loads(run("metadata", "--locked", "--format-version", "1", "--filter-platform", TARGET))["packages"]
packages = sorted((p for p in packages if (p["name"], "v" + p["version"]) in used and p["source"]), key=lambda p: (p["name"], p["version"]))

texts, owners, missing = {}, collections.defaultdict(list), []
for p in packages:
    root = os.path.dirname(p["manifest_path"])
    found = 0
    for folder, dirs, files in os.walk(root):
        dirs[:] = [d for d in dirs if d not in ("tests", "examples", "benches", "target")]
        for f in sorted(files):
            if not re.match(r"(?i)^(licen[cs]e|copying|notice|unlicense|copyright|ofl|ufl)([-_.].*)?$", f) or f.lower().endswith((".rs", ".py")):
                continue
            text = open(os.path.join(folder, f), encoding="utf-8", errors="replace").read().replace("\r\n", "\n").strip()
            if len(text) < 40:
                continue
            key = hashlib.sha256(" ".join(text.split()).encode()).hexdigest()
            texts.setdefault(key, text)
            name = f"{p['name']} {p['version']}"
            if name not in owners[key]:
                owners[key].append(name)
            found += 1
    if not found:
        missing.append(p)

line = "=" * 100
out = [HEAD.rstrip(), "", line, "Rust crates / Bibliotecas Rust", line, ""]
for p in packages:
    out.append(f"{p['name']} {p['version']} ({p['license'] or 'see text'}) {p['repository'] or ''}".rstrip())
out += ["", "These crates do not ship a license file. Their authors and declared licenses:", ""]
out += [f"{p['name']} {p['version']}: {p['license']}; {', '.join(p['authors']) or 'see repository'}" for p in missing]
for key, names in sorted(owners.items(), key=lambda x: x[1][0]):
    out += ["", line, ", ".join(names), line, "", texts[key]]
open("THIRD-PARTY.txt", "w", encoding="utf-8", newline="\n").write("\n".join(out) + "\n")
print(len(packages), "crates;", len(texts), "textos; sem arquivo de licença:", ", ".join(f"{p['name']} ({p['license']})" for p in missing))
