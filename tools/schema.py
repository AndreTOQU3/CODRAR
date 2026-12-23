#!/usr/bin/env python3
"""Gera os esquemas de zona (WaW, BO1 e BO2) a partir do código do OpenAssetTools (GPL-3.0).

Lê os cabeçalhos src/Common/Game/<jogo>/<jogo>_Assets.h e os comandos src/ZoneCode/Game/<jogo>,
calcula tamanhos e posições como o jogo de 32 bits e grava um JSON por jogo.

Uso: python tools/schema.py <pasta src do OpenAssetTools> <pasta de saída>
"""
import json, os, re, sys

BASE = {
    "char": (1, "i1"), "signed char": (1, "i1"), "unsigned char": (1, "u1"), "bool": (1, "b1"), "_BYTE": (1, "u1"),
    "short": (2, "i2"), "unsigned short": (2, "u2"), "wchar_t": (2, "u2"), "int": (4, "i4"), "unsigned int": (4, "u4"),
    "long": (4, "i4"), "unsigned long": (4, "u4"), "__int64": (8, "i8"), "unsigned __int64": (8, "u8"),
    "long long": (8, "i8"), "unsigned long long": (8, "u8"), "float": (4, "f4"), "double": (8, "f8"), "void": (0, "v"),
    "int8_t": (1, "i1"), "uint8_t": (1, "u1"), "int16_t": (2, "i2"), "uint16_t": (2, "u2"), "int32_t": (4, "i4"),
    "uint32_t": (4, "u4"), "int64_t": (8, "i8"), "uint64_t": (8, "u8"), "size_t": (4, "u4"),
}
WORDS = {"unsigned", "signed", "char", "short", "int", "long", "__int64", "float", "double", "bool", "void"}
up = lambda v, a: v if a <= 1 else (v + a - 1) // a * a


def preprocess(text):
    text = re.sub(r"//[^\n]*", "", re.sub(r"/\*.*?\*/", " ", text, flags=re.S))
    out, keep = [], [True]
    for line in text.split("\n"):
        s = line.strip()
        if s.startswith("#"):
            if s.startswith("#pragma pack"):
                out.append("@pack " + ("pop" if "pop" in s else re.search(r"(\d+)\s*\)", s)[1]) + " ")
            elif s.startswith("#ifndef"):
                keep.append(keep[-1] and "__zonecodegenerator" not in s)
            elif s.startswith("#if"):
                keep.append(keep[-1] and "__zonecodegenerator" in s)
            elif s.startswith("#else"):
                keep[-1] = keep[-2] and not keep[-1]
            elif s.startswith("#endif"):
                keep.pop()
            continue
        if keep[-1]:
            out.append(line)
    text = "\n".join(out)
    text = re.sub(r"\bgcc_align(32|64)?\s*\(\d+\)", " ", text)
    text = re.sub(r"\b(type|tdef)_align64\s*\(\d+\)", " ", text)
    return re.sub(r"\b(type|tdef)_align(32)?\s*\((\d+)\)", r" alignas(\3) ", text)


TOKEN = re.compile(r"\s*(@pack \w+|0[xX][0-9a-fA-F]+|\d+\.\d+f?|\d+|[A-Za-z_]\w*|::|<<|>>|&&|\|\||==|!=|<=|>=|\.\.\.|\"[^\"]*\"|.)", re.S)
tokenize = lambda t: [x for x in TOKEN.findall(t.rstrip()) if x.strip()]


class Type:
    """Estrutura, união, enum, tipo básico ou apelido."""

    def __init__(s, kind, name):
        s.kind, s.name, s.members, s.align, s.forced, s.size = kind, name, [], 0, False, None
        s.block = s.alloc = s.asset = None
        s.order, s.leaf, s.pack, s.ptr_reuse, s.values, s.decl, s.busy = None, None, 1 << 30, False, {}, None, False

    def real(s):
        while s.kind == "typedef":
            s = s.decl.type
        return s


class Decl:
    def __init__(s, type, mods, bits=None):
        s.type, s.mods, s.bits, s.size = type, mods, bits, None


class Member:
    def __init__(s, name, decl):
        s.name, s.decl, s.offset, s.bit = name, decl, 0, 0
        s.string = s.script = s.reuse = False
        s.cond = s.block = s.alloc = s.ref = s.leaf = None


class Ptr:
    def __init__(s):
        s.count, s.by_index = None, {}


class Arr:
    def __init__(s, n):
        s.n, s.dyn_size, s.dyn_count = n, None, None


class Header:
    def __init__(s, text):
        s.t, s.p, s.types, s.consts, s.enum_of, s.pack = tokenize(preprocess(text)), 0, {}, {}, {}, [1 << 30]
        for n, (size, f) in BASE.items():
            t = s.types[n] = Type("base", n)
            t.size, t.align, t.fmt = size, max(size, 1), f
        while s.p < len(s.t):
            s.item()

    def peek(s, k=0):
        return s.t[s.p + k] if s.p + k < len(s.t) else ""

    def next(s, want=None):
        v = s.t[s.p]
        s.p += 1
        if want and v != want:
            raise SyntaxError(f"esperava {want}, veio {v}: {' '.join(s.t[s.p - 12:s.p + 6])}")
        return v

    def aligned(s):
        if s.peek() != "alignas":
            return None
        s.next(); s.next("(")
        n = int(s.next())
        s.next(")")
        return n

    def item(s):
        w = s.peek()
        if w.startswith("@pack"):
            s.next()
            s.pack.pop() if w.endswith("pop") else s.pack.append(int(w.split()[1]))
        elif w in (";", "}"):
            s.next()
        elif w == "namespace":
            s.next(); s.next(); s.next("{")
        elif w == "enum":
            s.enum(); s.next(";")
        elif w in ("struct", "union"):
            s.record(); s.next(";")
        elif w == "typedef":
            s.next()
            al = s.aligned()
            t = s.typename()
            name, mods = s.declarator()
            s.next(";")
            d = s.types[name] = Type("typedef", name)
            d.decl = Decl(t, mods)
            if al:
                d.align, d.forced = al, True
        else:
            raise SyntaxError(f"não entendi: {' '.join(s.t[s.p:s.p + 12])}")

    def enum(s):
        s.next("enum")
        name = s.next() if s.peek() not in ("{", ":") else f"enum@{s.p}"
        base = s.types["int"]
        if s.peek() == ":":
            s.next()
            base = s.typename()
        t = s.types[name] = Type("enum", name)
        t.base = base.real()
        s.next("{")
        v = -1
        while s.peek() != "}":
            n = s.next()
            v += 1
            if s.peek() == "=":
                s.next()
                v = Expr(s, lambda path, idx: s.consts[path]).parse()
                v = fold(v)
            s.consts[n] = v
            s.enum_of[n] = t
            t.values.setdefault(v, n)
            if s.peek() == ",":
                s.next()
        s.next("}")
        return t

    def record(s):
        kind = s.next()
        al = s.aligned()
        name = s.next() if s.peek() not in ("{", ":") else f"{kind}@{s.p}"
        old = s.types.get(name)
        t = old if old else Type(kind, name)
        s.types[name] = t
        if s.peek() == ";":
            return t
        if al:
            t.align, t.forced = al, True
        t.pack = s.pack[-1]
        if s.peek() == ":":
            s.next()
            if s.peek() == "public":
                s.next()
            t.members += [Member(m.name, Decl(m.decl.type, m.decl.mods, m.decl.bits)) for m in s.types[s.next()].members]
        s.next("{")
        while s.peek() != "}":
            if s.peek() in ("struct", "union") and (s.peek(1) == "{" or s.peek(2) == "{" or s.peek(1) == "alignas" or s.peek(2) == ":"):
                inner = s.record()
                n = s.next() if s.peek() != ";" else ""
                mods = []
                while s.peek() == "[":
                    s.next(); mods.append(Arr(int(s.next(), 0))); s.next("]")
                t.members.append(Member(n, Decl(inner, mods)))
                s.next(";")
                continue
            if s.peek() == "enum":
                s.enum(); s.next(";")
                continue
            mal = s.aligned()
            mt = s.typename()
            n, mods = s.declarator()
            bits = None
            if s.peek() == ":":
                s.next()
                bits = int(s.next(), 0)
            s.next(";")
            m = Member(n, Decl(mt, mods, bits))
            m.override = mal
            t.members.append(m)
        s.next("}")
        return t

    def typename(s):
        words = []
        while s.peek() in ("const", "struct", "union", "enum", "volatile"):
            s.next()
        while s.peek() in WORDS:
            words.append(s.next())
            while s.peek() == "const":
                s.next()
        if words:
            n = " ".join(words)
            n = {"unsigned": "unsigned int", "long int": "long", "short int": "short", "unsigned long int": "unsigned long"}.get(n, n)
        else:
            n = s.next()
            while s.peek() == "::":
                s.next()
                n = s.next()
        while s.peek() == "const":
            s.next()
        if n not in s.types:
            raise SyntaxError(f"tipo desconhecido {n}: {' '.join(s.t[s.p - 8:s.p + 6])}")
        return s.types[n]

    def declarator(s):
        """Devolve o nome e os modificadores de fora para dentro."""
        ptrs = 0
        while s.peek() in ("*", "const"):
            ptrs += s.next() == "*"
        if s.peek() == "(":
            s.next()
            name, inner = s.declarator()
            s.next(")")
        else:
            name, inner = s.next(), []
        tail = []
        while s.peek() == "[":
            s.next()
            tail.append(Arr(int(fold(Expr(s, lambda p, i: s.consts[p]).parse()))))
            s.next("]")
        return name, inner + tail + [Ptr() for _ in range(ptrs)]


OPS = [["||"], ["&&"], ["|"], ["^"], ["&"], ["==", "!="], ["<", ">", "<=", ">="], ["<<", ">>"], ["+", "-"], ["*", "/", "%"]]
FN = {
    "||": lambda a, b: int(bool(a or b)), "&&": lambda a, b: int(bool(a and b)), "|": lambda a, b: a | b, "^": lambda a, b: a ^ b,
    "&": lambda a, b: a & b, "==": lambda a, b: int(a == b), "!=": lambda a, b: int(a != b), "<": lambda a, b: int(a < b),
    ">": lambda a, b: int(a > b), "<=": lambda a, b: int(a <= b), ">=": lambda a, b: int(a >= b), "<<": lambda a, b: a << b,
    ">>": lambda a, b: a >> b, "+": lambda a, b: a + b, "-": lambda a, b: a - b, "*": lambda a, b: a * b, "/": lambda a, b: a // b,
    "%": lambda a, b: a % b,
}


def fold(e):
    if isinstance(e, list) and e[0] in FN:
        a, b = fold(e[1]), fold(e[2])
        return FN[e[0]](a, b) if isinstance(a, int) and isinstance(b, int) else [e[0], a, b]
    return e


class Expr:
    def __init__(s, src, resolve):
        s.s, s.resolve = src, resolve

    def parse(s, level=0):
        if level == len(OPS):
            return s.unary()
        a = s.parse(level + 1)
        while s.s.peek() in OPS[level]:
            op = s.s.next()
            a = [op, a, s.parse(level + 1)]
        return a

    def unary(s):
        w = s.s.next()
        if w == "(":
            e = s.parse()
            s.s.next(")")
            return e
        if w == "!":
            return ["==", s.unary(), 0]
        if w == "-":
            return ["-", 0, s.unary()]
        if re.match(r"\d", w):
            return int(w, 0)
        path = [w]
        while s.s.peek() == "::":
            s.s.next()
            path.append(s.s.next())
        idx = []
        while s.s.peek() == "[":
            s.s.next()
            idx.append(s.parse())
            s.s.next("]")
        return s.resolve("::".join(path), idx)


class Schema:
    def __init__(s, src, game):
        s.game = game
        head = open(f"{src}/Common/Game/{game}/{game}_Assets.h", encoding="utf8").read()
        # XAnimParts e outros usam constantes deste cabeçalho.
        s.h = Header(head)
        s.types = s.h.types
        s.used = None
        s.assets, s.blocks = {}, {}
        s.structs = [t for t in s.types.values() if t.kind in ("struct", "union")]
        for t in s.structs:
            s.layout(t)
            t.order = list(t.members)
        for t in s.types.values():
            if t.members or t.kind in ("typedef", "enum"):
                s.layout(t)
        s.commands(f"{src}/ZoneCode/Game/{game}", f"{game}_Commands.txt")
        for t in s.structs:
            free = [m for m in t.order if m.cond is None and not s.member_leaf(m)] if t.kind == "union" else []
            if len(free) == 1:
                t.order.remove(free[0])
                t.order.append(free[0])
        s.names(open(f"{src}/Common/Game/{game}/{game}.h", encoding="utf8").read(), open(f"{src}/Common/Game/{game}/Game{game}.cpp", encoding="utf8").read())

    # Tamanho e alinhamento, com ponteiros de 4 bytes.
    def layout(s, t):
        if t.size is not None:
            return
        assert not t.busy, t.name
        t.busy = True
        if t.kind == "enum":
            t.size = t.base.size
            t.align = t.base.align
        elif t.kind == "typedef":
            s.layout(t.decl.type) if not s.has_ptr(t.decl) else None
            t.size = s.decl_size(t.decl)
            if not t.forced:
                t.align, t.forced = s.decl_align(t.decl)
        else:
            al = 0
            for m in t.members:
                if not s.has_ptr(m.decl):
                    s.layout(m.decl.type)
                m.decl.size = s.decl_size(m.decl)
                a, f = s.decl_align(m.decl)
                if getattr(m, "override", None):
                    a, f = m.override, True
                m.align, m.forced = a, f
                al = max(al, a)
            if not t.forced:
                t.align = al
            size = bit = 0
            for m in t.members:
                if t.kind == "union":
                    size = max(size, m.decl.size)
                elif m.decl.bits is not None:
                    m.offset, m.bit = size + bit // 8, bit % 8
                    bit += m.decl.bits
                else:
                    size += up(bit, 8) // 8
                    bit = 0
                    size = up(size, m.align if m.forced else min(m.align, t.pack))
                    m.offset = size
                    size += m.decl.size
            t.size = up(size + up(bit, 8) // 8, t.align)
        t.busy = False

    has_ptr = staticmethod(lambda d: any(isinstance(m, Ptr) for m in d.mods))

    def decl_align(s, d):
        if s.has_ptr(d):
            return 4, False
        return d.type.align, d.type.forced

    def decl_size(s, d, depth=0):
        mods = d.mods[depth:]
        size = 0
        if not mods or not isinstance(mods[-1], Ptr):
            s.layout(d.type)
            size = d.type.size
        for m in reversed(mods):
            size = 4 if isinstance(m, Ptr) else size * m.n
        return size

    # Comandos de carga.
    def commands(s, folder, file):
        text = open(f"{folder}/{file}", encoding="utf8").read()
        text = re.sub(r'#include "([^"]+)"', lambda m: open(f"{folder}/{m[1]}", encoding="utf8").read() + "\n", text)
        text = re.sub(r"//[^\n]*", "", text)
        if s.game == "T4":
            # Os mapas do WaW reservam 0x200 por célula, como nos outros dois jogos.
            text = text.replace("cellCount * 0x100", "cellCount * 0x200")
        s.t, s.p, s.use = tokenize(text), 0, None
        while s.p < len(s.t):
            w = s.next()
            if w == "use":
                s.use = s.types[s.path()].real()
            elif w in ("game", "wordsize"):
                s.next()
            elif w == "asset":
                t = s.types[s.path()].real()
                t.asset = s.next()
                s.assets[t.asset] = t
            elif w == "block":
                kind, n = s.next(), s.next()
                default = s.peek() == "default" and bool(s.next())
                s.blocks[n] = {"id": s.h.consts[n], "kind": kind, "default": default}
            elif w == "reorder":
                t = s.use if s.peek() == ":" else s.types[s.path()].real()
                s.next(":")
                first = None
                if s.peek() == "...":
                    s.next()
                    first = s.next()
                names = []
                while s.peek() != ";":
                    names.append(s.next())
                rest = [m for m in t.order if m.name not in names]
                new = [next(m for m in t.order if m.name == n) for n in names]
                at = 0
                if first:
                    at = next(i for i, m in enumerate(rest) if m.name == first) + 1
                t.order = rest[:at] + new + rest[at:]
            elif w == "set":
                s.set(s.next())
                if s.peek() != ";":
                    raise SyntaxError(f"sobrou {' '.join(s.t[s.p - 10:s.p + 5])}")
            else:
                raise SyntaxError(f"comando {w}: {' '.join(s.t[s.p - 5:s.p + 8])}")
            s.next(";") if s.peek() == ";" else None

    peek, next = Header.peek, Header.next

    def path(s):
        p = [s.next()]
        while s.peek() == "::":
            s.next()
            p.append(s.next())
        return "::".join(p)

    def chain(s, t, names):
        out = []
        for n in names:
            m = next((m for m in t.order or t.members if m.name == n), None) if t.kind in ("struct", "union") else None
            if m is None:
                return None
            out.append(m)
            t = m.decl.type.real()
        return out

    def lookup(s, path):
        names = path.split("::")
        if s.use:
            c = s.chain(s.use, names)
            if c:
                return s.use, c
        t = s.types.get(names[0])
        if t is None:
            raise SyntaxError(f"não achei {path}")
        c = s.chain(t.real(), names[1:])
        if c is None:
            raise SyntaxError(f"não achei {path}")
        return t.real(), c

    def expr(s, current=None):
        def resolve(path, idx):
            if path in s.h.consts:
                return s.h.consts[path]
            try:
                t, c = s.lookup(path)
            except SyntaxError:
                t, c = current, s.chain(current, path.split("::"))
                if c is None:
                    raise
            # Um ponteiro no meio do caminho separa duas posições.
            off = [0]
            for m in c:
                off[-1] += m.offset
                if s.has_ptr(m.decl) and m is not c[-1]:
                    off.append(0)
            last = c[-1]
            strides, size = [], last.decl.size
            for k, i in enumerate(idx):
                size //= last.decl.mods[k].n
                strides.append([i, size])
            e = ["v", t, off, last.decl.type.real(), last]
            for i, st in strides:
                if isinstance(i, int):
                    e[2][-1] += i * st
                else:
                    e.append([i, st])
            return e
        return fold(Expr(s, resolve).parse())

    def set(s, what):
        if what == "action":
            while s.peek() != ";":
                s.next()
            return
        if what == "block":
            a = s.path()
            if s.peek() == ";":
                s.use.block = a
                return
            t, c = s.lookup(a)
            n = s.next()
            if c:
                c[-1].block = n
            else:
                t.block = n
            return
        if what == "allocalign":
            t, c = s.lookup(s.path())
            e = s.expr(t)
            if c:
                c[-1].alloc = e
            else:
                t.alloc = e
            return
        depth = 0
        while s.peek() == "*":
            s.next()
            depth += 1
        t, c = s.lookup(s.path())
        m = c[-1]
        if what == "string":
            m.string = True
        elif what == "scriptstring":
            m.script = True
        elif what == "reusable":
            m.reuse = True
        elif what == "assetref":
            m.ref = s.next()
        elif what == "condition":
            if s.peek() in ("never", "always"):
                m.cond = int(s.next() == "always")
            else:
                m.cond = s.expr(t)
        elif what == "count":
            idx = []
            while s.peek() == "[":
                s.next()
                i = s.next()
                idx.append(int(i, 0) if i[0].isdigit() else s.h.consts[i])
                s.next("]")
            p = [x for x in m.decl.mods if isinstance(x, Ptr)][depth]
            e = s.expr(t)
            if idx:
                sizes = [x.n for x in m.decl.mods if isinstance(x, Arr)]
                k = 0
                for d, i in enumerate(idx):
                    mul = 1
                    for z in sizes[d + 1:]:
                        mul *= z
                    k += i * mul
                p.by_index[k] = e
            else:
                p.count = e
        elif what in ("arraysize", "arraycount"):
            a = next(x for x in m.decl.mods if isinstance(x, Arr))
            setattr(a, "dyn_size" if what == "arraysize" else "dyn_count", s.expr(t))
        else:
            raise SyntaxError(f"set {what}")

    # Folhas: estruturas que podem ser lidas de uma vez.
    def struct_leaf(s, t, seen=()):
        for m in t.order:
            if m.cond == 0:
                continue
            if m.string or m.script or any(isinstance(x, Ptr) and (x.count is None or x.count != 0) for x in m.decl.mods):
                return False
            if any(isinstance(x, Arr) and x.dyn_size is not None for x in m.decl.mods):
                return False
            r = m.decl.type.real()
            if r.kind in ("struct", "union") and r is not t and not s.struct_leaf(r):
                return False
        return True

    def member_leaf(s, m):
        r = m.decl.type.real()
        return not (m.string or m.script or any(isinstance(x, Ptr) for x in m.decl.mods)
                    or any(isinstance(x, Arr) and x.dyn_size is not None for x in m.decl.mods)
                    or (r.kind in ("struct", "union") and not s.struct_leaf(r)))

    def dynamic(s, t):
        """Primeiro membro com tamanho variável dentro da própria estrutura."""
        for m in t.order:
            if s.is_dynamic(m):
                return m
        return None

    def is_dynamic(s, m):
        if any(isinstance(x, Arr) and x.dyn_size is not None for x in m.decl.mods):
            return True
        r = m.decl.type.real()
        return not s.has_ptr(m.decl) and r.kind in ("struct", "union") and s.dynamic(r) is not None

    def names(s, head, game):
        s.name_of, s.single, ids = {}, {}, {}
        for a, n in re.findall(r"NAME_ACCESSOR\(\w+::(\w+), ([\w.]+)\)", head):
            s.name_of[a] = n.split(".")
        s.single = dict(re.findall(r'ACCESSOR_SINGLETON\(\w+::(\w+), "(\w+)"\)', head))
        listed = re.findall(r'"([a-z_]+)"', re.search(r"ASSET_TYPE_NAMES\[\]\{(.*?)\};", game, re.S)[1])
        order = re.findall(r"ASSET_TYPE_\w+", re.search(r"enum XAssetType\s*\{(.*?)\}", head, re.S)[1])
        for a, c in re.findall(r"using (Asset\w+) = Asset<(ASSET_TYPE_\w+),", head):
            ids[a] = order.index(c)
        s.kinds = [{"id": i, "kind": listed[i], "asset": a} for a, i in ids.items() if a in s.assets or a.startswith("AssetClipMap")]

    def build(s):
        index, order = {}, []

        def ref(t):
            t = t.real()
            if t not in index:
                index[t] = len(order)
                order.append(t)
            return index[t]

        def ex(e):
            if e is None or isinstance(e, int):
                return e
            if e[0] == "v":
                t = e[3]
                f = "u4" if s.has_ptr(e[4].decl) else t.base.fmt if t.kind == "enum" else t.fmt
                bits = [e[4].bit, e[4].decl.bits] if e[4].decl.bits else None
                return ["v", ref(e[1]), e[2], f, [[ex(i), st] for i, st in e[5:]], bits]
            return [e[0], ex(e[1]), ex(e[2])]

        hints = {}

        def hint(e):
            """Um campo comparado com constantes de um enum é mostrado com os nomes dele."""
            if isinstance(e, list) and e[0] != "v":
                hint(e[1]); hint(e[2])

        # Os nomes de enum vêm dos textos dos comandos, antes de virarem números.
        assets = [{"asset": a, "struct": ref(t), "name": s.name_of.get(a), "fixed": s.single.get(a)} for a, t in s.assets.items()]
        reuse = set()
        out = []
        i = 0
        enums, enum_index = [], {}

        def enum(t):
            if t.name not in enum_index:
                enum_index[t.name] = len(enums)
                enums.append({str(k): v for k, v in t.values.items()})
            return enum_index[t.name]

        while i < len(order):
            t = order[i]
            i += 1
            ms = []
            dyn = s.dynamic(t)
            for m in t.order:
                r = m.decl.type.real()
                mods = []
                for d, x in enumerate(m.decl.mods):
                    rest_ptr = any(isinstance(y, Ptr) for y in m.decl.mods[d + 1:])
                    size = s.decl_size(m.decl, d + 1) if (rest_ptr or d + 1 < len(m.decl.mods)) else m.decl.type.size or 0
                    if isinstance(x, Ptr):
                        mods.append({"p": ex(x.count), "by": {str(k): ex(v) for k, v in x.by_index.items()} or None, "s": size,
                                     "a": 4 if rest_ptr else m.decl.type.align})
                        if rest_ptr is False and d > 0 and m.reuse:
                            reuse.add(r)
                    else:
                        mods.append({"n": x.n, "ds": ex(x.dyn_size), "dc": ex(x.dyn_count), "s": size})
                inner = []
                td = m.decl.type
                while td.kind == "typedef":
                    inner += [x.n for x in td.decl.mods if isinstance(x, Arr)]
                    td = td.decl.type
                rec = r.kind in ("struct", "union")
                e = {"n": m.name, "o": m.offset, "s": m.decl.size, "mods": mods}
                e["t"] = {"r": ref(r)} if rec else {"e": enum(r), "f": r.base.fmt} if r.kind == "enum" else {"f": r.fmt}
                if inner:
                    e["t"]["n"] = inner
                    e["t"]["s"] = td.size
                if m.decl.bits:
                    e["bits"] = [m.bit, m.decl.bits]
                for k, v in (("str", m.string), ("scr", m.script), ("re", m.reuse), ("leaf", s.member_leaf(m)), ("dyn", s.is_dynamic(m))):
                    if v:
                        e[k] = True
                if m.cond is not None:
                    e["c"] = ex(m.cond)
                if m.block:
                    e["b"] = s.blocks[m.block]["id"]
                if m.alloc is not None:
                    e["al"] = ex(m.alloc)
                if m.ref:
                    e["ref"] = m.ref
                ms.append(e)
            pos = {id(m): k for k, m in enumerate(t.members)}
            shown = sorted(range(len(t.order)), key=lambda k: pos[id(t.order[k])])
            out.append({"n": t.name.split("@")[0], "u": t.kind == "union", "s": t.size, "a": t.align, "leaf": s.struct_leaf(t),
                        "asset": t.asset, "b": s.blocks[t.block]["id"] if t.block else None, "al": ex(t.alloc),
                        "d": next((k for k, m in enumerate(t.order) if m is dyn), None), "m": ms, "show": shown})
        for t in reuse:
            if t in index:
                out[index[t]]["pr"] = True
        bl = sorted(({"n": n, **b} for n, b in s.blocks.items()), key=lambda b: b["id"])
        return {"game": s.game, "blocks": bl, "assets": assets, "kinds": s.kinds, "enums": enums, "structs": out}


if __name__ == "__main__":
    for g in ("T4", "T5", "T6"):
        d = Schema(sys.argv[1], g).build()
        clean = lambda v: {k: clean(x) for k, x in v.items() if x is not None and x is not False} if isinstance(v, dict) else [clean(x) for x in v] if isinstance(v, list) else v
        p = os.path.join(sys.argv[2], g.lower() + ".json")
        open(p, "w", encoding="utf8", newline="\n").write(json.dumps(clean(d), separators=(",", ":")))
        print(g, len(d["structs"]), "estruturas", len(d["kinds"]), "tipos", os.path.getsize(p), "bytes")
