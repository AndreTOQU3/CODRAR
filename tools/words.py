"""Gera `desktop/assets/words.txt`, as funções e palavras que o editor sugere.

Uso: python tools/words.py <pasta>
A pasta tem os textos extraídos dos jogos, em `t4` (WaW), `t5` (BO1) e `t6` (BO2, já descompilados), cada um no
caminho que tem no jogo: `t4/maps/_utility.gsc`.

O arquivo tem quatro partes. `@b`: funções do próprio jogo, `nome|máscara|uso|marcas`. `@s|caminho|máscara|uso`: um
script e as funções dele que outros chamam, `nome|máscara|uso|parâmetros`. `@f`: campos. `@w|extensão`: palavras dos
outros tipos de texto. A máscara tem um bit para cada jogo e lado, na ordem de BITS, e o uso vai de 0 a 9. Marcas: `m`
é chamada numa entidade e `0` não recebe nada.
"""
import collections, math, os, re, sys

BITS = {('t4', 'gsc'): 1, ('t4', 'csc'): 2, ('t5', 'gsc'): 4, ('t5', 'csc'): 8, ('t6', 'gsc'): 16, ('t6', 'csc'): 32}
# Palavras da linguagem: o editor já as conhece.
KEYWORDS = set('if else while for foreach in do switch case default break continue return wait waittill waittillmatch waittillframeend notify endon thread childthread self level game anim true false undefined using_animtree'.split())
# Nomes que o descompilador inventa.
MADE_UP = re.compile(r'^_?(id|hash|func|var|namespace|method)_[0-9a-f]+$|^[a-z]$')
# Scripts de um mapa ou modelo só, que ninguém chama de fora.
SKIP = re.compile(r'^(aitype|character|xmodelalias|mptype|codescripts\\character)|createart|createfx|_fx$|_anim$|\\animtrees')
NOISE = re.compile(r'/\*.*?\*/|//[^\n]*|/#|#/|"(?:\\.|[^"\\\n])*"', re.S)
# Extensão: em quantos arquivos a palavra precisa aparecer, e quantas ficam.
OTHERS = {'cfg': (3, 900), 'menu': (6, 500), 'vision': (5, 200), 'shock': (4, 150), 'sun': (2, 60)}

root = sys.argv[1]
counts = lambda: collections.defaultdict(collections.Counter)
calls, fields, uses, spelling, written, words, shown = counts(), counts(), counts(), counts(), counts(), counts(), counts()
defined = collections.defaultdict(list)
total, method, bare = collections.Counter(), collections.Counter(), collections.Counter()
paths, games = set(), collections.Counter()


def script(path, bit, text, old):
    path = path.rsplit('.', 1)[0].replace('/', '\\')
    paths.add(path)
    for n, p in {m[1].lower(): ' '.join(m[2].split()) for m in re.finditer(r'^([A-Za-z_]\w*)\s*\(([^()]*)\)\s*\{', text, re.M)}.items():
        defined[n].append((path, bit, p))
    seen = set()
    for m in re.finditer(r'\b([A-Za-z_]\w*)\s*\((\s*\))?', text):
        n = m[1].lower()
        seen.add(n)
        total[n] += 1
        bare[n] += bool(m[2])
        # No BO2 os nomes são todos em minúsculas.
        if old:
            spelling[n][m[1]] += 1
        near = text[max(0, m.start(1) - 24):m.start(1)]
        owner = re.sub(r'\b(thread|childthread)\s*$', '', near).rstrip()
        if re.search(r'[\w\])]$', owner) and not re.search(r'\b(return|else|case|in)$', owner) and '\n' not in near[len(owner):]:
            method[n] += 1
    for n in seen - KEYWORDS:
        calls[n][bit] += 1
    found = re.findall(r'\.([A-Za-z_]\w*)', text)
    for n in found:
        written[n.lower()][n] += 1
    for n in {n.lower() for n in found}:
        fields[n][bit] += 1
    included = {x.lower().replace('/', '\\') for x in re.findall(r'#include\s+([\w\\/]+)', text)}
    for p in included | {x.lower() for x in re.findall(r'(\w+(?:\\\w+)+)\s*::', text)}:
        uses[p][bit] += 1


for i, game in enumerate(('t4', 't5', 't6')):
    for folder, _, files in os.walk(os.path.join(root, game)):
        for file in files:
            ext = file.rsplit('.', 1)[-1].lower()
            full = os.path.join(folder, file)
            if (game, ext) in BITS:
                text = NOISE.sub(lambda m: '""' if m[0][0] == '"' else ' ', open(full, encoding='latin-1').read())
                script(os.path.relpath(full, os.path.join(root, game)).replace(os.sep, '/').lower(), BITS[game, ext], text, game != 't6')
            elif ext in OTHERS:
                found = re.findall(r'[A-Za-z_]\w{2,}', NOISE.sub(' ', open(full, encoding='latin-1').read()))
                for w in found:
                    shown[w.lower()][w] += 1
                for w in {w.lower() for w in found}:
                    words[ext][w] += 1
                    games[ext, w] |= 3 << 2 * i

most = lambda c: c.most_common(1)[0][0]
name = lambda n: most(spelling[n]) if spelling[n] else n
rank = lambda n: min(9, int(math.log2(max(1, n))))
size = lambda c: sum(c.values())
out = ['@b']
for n in sorted((n for n in calls if n not in defined and size(calls[n]) >= 2 and not MADE_UP.match(n)), key=lambda n: (-size(calls[n]), n)):
    marks = ('m' if method[n] * 2 > total[n] else '') + ('0' if bare[n] >= .95 * total[n] else '')
    out.append(f'{name(n)}|{sum(calls[n])}|{rank(size(calls[n]))}|{marks}')

scripts = collections.defaultdict(dict)
for n, places in defined.items():
    if MADE_UP.match(n) or n in ('main', 'init', 'precache'):
        continue
    for path, bit, params in places:
        if not SKIP.search(path) and uses[path][bit] and calls[n][bit] >= 3:
            mask, used = scripts[path].get((n, params), (0, 0))
            scripts[path][n, params] = (mask | bit, max(used, calls[n][bit]))
for path in sorted(sorted(scripts), key=lambda p: -size(uses[p])):
    mask = sum(b for b in uses[path] if uses[path][b])
    for m, _ in scripts[path].values():
        mask |= m
    out.append(f'@s|{path}|{mask}|{rank(size(uses[path]))}')
    out += [f'{name(n)}|{m}|{rank(used)}|{params}' for (n, params), (m, used) in sorted(scripts[path].items(), key=lambda x: (-x[1][1], x[0]))]
for path in sorted(p for p in paths if p not in scripts and size(uses[p]) >= 3 and not SKIP.search(p)):
    out.append(f'@s|{path}|{sum(b for b in uses[path] if uses[path][b])}|{rank(size(uses[path]))}')

out.append('@f')
for n in sorted((n for n in fields if size(fields[n]) >= 8 and not MADE_UP.match(n)), key=lambda n: (-size(fields[n]), n))[:1500]:
    out.append(f'{most(written[n])}|{sum(fields[n])}|{rank(size(fields[n]))}')
for ext, (least, limit) in OTHERS.items():
    out.append(f'@w|{ext}')
    fit = (w for w, c in words[ext].items() if c >= least and not re.match(r'^(function\d+|t[456]_|.*_\d+$)', w))
    out += [f'{most(shown[w])}|{games[ext, w]}|{rank(words[ext][w])}' for w in sorted(fit, key=lambda w: (-words[ext][w], w))[:limit]]

to = os.path.join(os.path.dirname(os.path.dirname(os.path.abspath(__file__))), 'desktop', 'assets', 'words.txt')
open(sys.argv[2] if len(sys.argv) > 2 else to, 'w', encoding='utf-8', newline='\n').write('\n'.join(out) + '\n')
print(len(out), 'linhas')
