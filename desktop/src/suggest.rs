//! O preenchimento automático do editor: o que sugerir para a palavra que está sendo escrita.
//! As funções dos jogos vêm de `assets/words.txt`, tirado dos scripts de WaW, BO1 e BO2 por `tools/words.py`.
use crate::theme;
use eframe::egui::Color32;
use rustyrar_core::cod::fastfile::Game;
use rustyrar_core::cod::lang::tr;
use rustyrar_core::{CancelToken, gsc, read_entry};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

/// Mais que isso ninguém lê: escrever mais uma letra ajuda mais.
const MOST: usize = 60;
/// Quantos scripts do pacote são lidos para sugerir as funções deles.
const SCRIPTS: usize = 600;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum What {
    Keyword,
    Block,
    Function,
    Field,
    Name,
    File,
}

impl What {
    pub fn mark(self) -> (&'static str, Color32) {
        let p = theme::now();
        match self {
            Self::Keyword => ("#", p.pink),
            Self::Block => ("{}", p.pink),
            Self::Function => ("ƒ", p.cyan),
            Self::Field => ("•", p.amber),
            Self::Name => ("ab", p.muted),
            Self::File => ("\\", p.green),
        }
    }
}

#[derive(Clone, Debug)]
pub struct Item {
    pub label: String,
    /// O que entra no lugar da palavra, e quantas letras dele ficam antes do cursor.
    pub insert: String,
    pub caret: usize,
    pub what: What,
    /// Os parâmetros da função, ou de onde ela vem.
    pub detail: String,
}

#[derive(Debug)]
pub struct Found {
    /// Onde a palavra começa, em bytes.
    pub start: usize,
    pub items: Vec<Item>,
}

/// Uma função escrita em algum script.
#[derive(Clone, Debug, PartialEq)]
pub struct Function {
    name: String,
    params: String,
    /// O script, como em `maps\mp\_utility`.
    path: String,
}

/// O que se sabe dos scripts do pacote, ou da pasta.
#[derive(Default)]
pub struct Own {
    functions: Vec<Function>,
    paths: Vec<String>,
}

impl Own {
    /// Passa a valer o que está escrito num script agora.
    pub fn learn(&mut self, path: &str, text: &str) {
        let path = script_path(path);
        self.functions.retain(|f| !f.path.eq_ignore_ascii_case(&path));
        self.functions.extend(functions(text, &path));
        if path.contains('\\') && !self.paths.iter().any(|p| p.eq_ignore_ascii_case(&path)) {
            self.paths.push(path);
        }
    }
}

/// As funções dos scripts de um pacote, ou de uma pasta do disco. Todos os textos abertos de lá usam as mesmas.
pub struct Scripts {
    pub home: PathBuf,
    /// Os do servidor, ou os do cliente.
    pub client: bool,
    /// A versão do pacote que foi lida, ou que está sendo.
    pub version: Option<PathBuf>,
    pub busy: bool,
    pub own: Own,
}

/// Onde o texto está.
pub struct Place<'a> {
    pub path: &'a str,
    pub game: Option<Game>,
    pub own: &'a Own,
}

// ---- o que os jogos têm ----

struct Known {
    name: &'static str,
    /// Um bit para cada jogo e lado: WaW, BO1 e BO2, servidor e cliente.
    mask: u8,
    rank: u8,
    params: &'static str,
    /// Vazio nas funções do próprio jogo.
    path: &'static str,
    /// Não recebe nada entre os parênteses.
    bare: bool,
}

#[derive(Default)]
struct Words {
    functions: Vec<Known>,
    fields: Vec<Known>,
    paths: Vec<Known>,
    others: HashMap<&'static str, Vec<Known>>,
}

fn words() -> &'static Words {
    static ALL: OnceLock<Words> = OnceLock::new();
    ALL.get_or_init(|| {
        let mut w = Words::default();
        let (mut part, mut of) = ("", "");
        for line in include_str!("../assets/words.txt").lines() {
            let mut cells = line.split('|');
            let name = cells.next().unwrap_or_default();
            if name.starts_with('@') {
                part = name;
                of = cells.next().unwrap_or_default();
                if part != "@s" {
                    continue;
                }
            }
            let mut number = || cells.next().and_then(|c| c.parse().ok()).unwrap_or_default();
            let (mask, rank) = (number(), number());
            let last = cells.next().unwrap_or_default();
            let mut k = Known { name, mask, rank, params: "", path: "", bare: last.contains('0') };
            match part {
                "@b" => w.functions.push(k),
                "@f" => w.fields.push(k),
                "@s" if name == part => w.paths.push(Known { name: of, ..k }),
                "@s" => {
                    (k.params, k.path, k.bare) = (last, of, last.is_empty());
                    w.functions.push(k);
                }
                _ => w.others.entry(of).or_default().push(k),
            }
        }
        w
    })
}

const KEYWORDS: [&str; 18] = ["break", "case", "childthread", "continue", "default", "do", "false", "game", "level", "return", "self", "thread", "true", "undefined", "wait", "waittillframeend", "anim", "in"];

/// Blocos prontos. `$` é onde o cursor fica.
const BLOCKS: [(&str, &str); 11] = [
    ("if", "if ( $ )\n{\n\t\n}"),
    ("else", "else\n{\n\t$\n}"),
    ("else if", "else if ( $ )\n{\n\t\n}"),
    ("for", "for ( i = 0; i < $; i++ )\n{\n\t\n}"),
    ("foreach", "foreach ( $ in  )\n{\n\t\n}"),
    ("while", "while ( $ )\n{\n\t\n}"),
    ("switch", "switch ( $ )\n{\n\tcase :\n\t\tbreak;\n}"),
    ("waittill", "waittill( \"$\" )"),
    ("waittillmatch", "waittillmatch( \"$\" )"),
    ("notify", "notify( \"$\" )"),
    ("endon", "endon( \"$\" )"),
];

const LUA: [&str; 22] = [
    "and", "break", "do", "else", "elseif", "end", "false", "for", "function", "if", "in", "local", "nil", "not", "or", "pairs", "repeat", "require", "return", "then", "true", "while",
];
const STR: [&str; 9] = ["VERSION", "CONFIG", "FILENOTES", "REFERENCE", "NOTES", "FLAGS", "LANG_ENGLISH", "LANG_PORTUGUESE", "ENDMARKER"];
const ARENA: [&str; 7] = ["map", "longname", "gametype", "mapimage", "description", "bots", "fraglimit"];

// ---- o que o texto tem ----

fn is_word(c: u8) -> bool {
    c == b'_' || c.is_ascii_alphanumeric() || c >= 0x80
}

/// As palavras do texto, e o que há em volta do cursor.
#[derive(Default)]
struct Scan<'a> {
    names: HashMap<&'a str, (What, usize)>,
    /// O cursor está num comentário, ou entre aspas.
    comment: bool,
    quoted: bool,
}

fn scan(text: &str, at: usize, script: bool, slashes: bool, strings: bool) -> Scan<'_> {
    let b = text.as_bytes();
    let mut s = Scan::default();
    let mut i = 0;
    while i < b.len() {
        let from = i;
        match b[i] {
            b'/' if slashes && b.get(i + 1) == Some(&b'/') => {
                i = text[i..].find('\n').map_or(b.len(), |x| i + x);
                s.comment |= from < at && at <= i;
            }
            b'/' if slashes && b.get(i + 1) == Some(&b'*') => {
                i = text[i + 2..].find("*/").map_or(b.len(), |x| i + x + 4);
                s.comment |= from < at && at < i;
            }
            b'"' if !strings => {
                i += 1;
                while i < b.len() && b[i] != b'"' && b[i] != b'\n' {
                    i += if b[i] == b'\\' && b.get(i + 1).is_some_and(|&c| c != b'\n') { 2 } else { 1 };
                }
                let closed = b.get(i) == Some(&b'"');
                i = (i + usize::from(closed)).min(b.len());
                s.quoted |= from < at && (at < i || at == i && !closed);
            }
            c if is_word(c) => {
                while i < b.len() && is_word(b[i]) {
                    i += 1;
                }
                // A palavra que está sendo escrita não sugere a si mesma.
                if from < at && at <= i || b[from].is_ascii_digit() || i - from < 2 {
                    continue;
                }
                let next = b[i..].iter().find(|c| !matches!(c, b' ' | b'\t')).copied().unwrap_or_default();
                let before = b[..from].last().copied().unwrap_or_default();
                if script && (before == b'\\' || next == b'\\' || before == b'#') {
                    continue;
                }
                let what = match (script, before, next) {
                    (true, _, b'(') => What::Function,
                    (true, b'.', _) => What::Field,
                    _ => What::Name,
                };
                let e = s.names.entry(&text[from..i]).or_insert((what, 0));
                e.1 += 1;
            }
            _ => i += 1,
        }
    }
    s
}

/// As funções escritas num script: o nome no começo da linha, os parâmetros e a chave.
fn functions(text: &str, path: &str) -> Vec<Function> {
    let mut out = Vec::new();
    let mut at = 0;
    for line in text.split_inclusive('\n') {
        let start = at;
        at += line.len();
        let size = line.bytes().take_while(|&c| is_word(c)).count();
        if size == 0 || line.as_bytes()[0].is_ascii_digit() {
            continue;
        }
        let rest = &text[start + size..];
        let Some(open) = rest.trim_start_matches([' ', '\t']).strip_prefix('(') else { continue };
        let Some((params, body)) = open.split_once(')') else { continue };
        if params.len() > 400 || params.contains(['(', ';', '{', '"']) || !body.trim_start().starts_with('{') && !after_comment(body).starts_with('{') {
            continue;
        }
        let params = params.split(',').map(str::trim).filter(|p| !p.is_empty()).collect::<Vec<_>>().join(", ");
        out.push(Function { name: line[..size].to_owned(), params, path: path.to_owned() });
    }
    out
}

/// O texto depois de um comentário de uma linha, como em `main() // começo`.
fn after_comment(text: &str) -> &str {
    let t = text.trim_start();
    if t.starts_with("//") { t.split_once('\n').map_or("", |x| x.1.trim_start()) } else { t }
}

/// Os scripts trazidos com `#include`.
fn includes(text: &str) -> HashSet<String> {
    text.lines()
        .filter_map(|l| l.trim_start().strip_prefix("#include"))
        .map(|l| l.split(';').next().unwrap_or_default().trim().replace('/', "\\").to_lowercase())
        .collect()
}

/// O caminho de um script como os outros o chamam: sem a extensão e com barras invertidas. Fora de um pacote, só o nome.
fn script_path(path: &str) -> String {
    if Path::new(path).is_absolute() {
        return Path::new(path).file_stem().unwrap_or_default().to_string_lossy().into_owned();
    }
    let path = path.replace('/', "\\");
    let path = path.strip_prefix("script\\").or(path.strip_prefix("rawfile\\")).unwrap_or(&path);
    path.rsplit_once('.').map_or(path, |x| x.0).to_owned()
}

/// Lê os scripts do pacote, ou da pasta do disco, para sugerir as funções deles.
/// Um script do servidor não chama os do cliente (`client`), nem o contrário.
pub fn read(file: &Path, password: Option<&str>, entries: Option<Vec<String>>, client: bool) -> Own {
    let mut own = Own::default();
    let fits = |name: &str| name.rsplit_once('.').is_some_and(|x| x.1.eq_ignore_ascii_case(if client { "csc" } else { "gsc" }));
    let entries = entries.map(|e| e.into_iter().filter(|e| fits(e)).collect::<Vec<_>>());
    let texts: Vec<(String, Vec<u8>)> = match entries {
        Some(entries) => {
            own.paths = entries.iter().map(|e| script_path(e)).collect();
            entries.into_iter().take(SCRIPTS).filter_map(|e| Some((script_path(&e), read_entry(file, &e, password, 1 << 19).ok()?.0))).collect()
        }
        None => {
            let files = file.parent().and_then(|d| std::fs::read_dir(d).ok()).into_iter().flatten().flatten().map(|e| e.path());
            let scripts = files.filter(|p| fits(&p.to_string_lossy()));
            scripts.take(SCRIPTS).filter_map(|p| Some((p.file_stem()?.to_string_lossy().into_owned(), std::fs::read(&p).ok().filter(|d| d.len() < 1 << 19)?))).collect()
        }
    };
    let (compiled, plain): (Vec<_>, Vec<_>) = texts.into_iter().partition(|t| gsc::is_compiled(&t.1));
    for (path, data) in plain {
        own.functions.extend(functions(&String::from_utf8_lossy(&data), &path));
    }
    if !compiled.is_empty() {
        let (paths, data): (Vec<_>, Vec<_>) = compiled.into_iter().map(|(p, d)| (p, (client, d))).unzip();
        for (path, source) in paths.iter().zip(gsc::decompile_all(&data, &CancelToken::new()).unwrap_or_default()) {
            if let Ok(source) = source {
                own.functions.extend(functions(&String::from_utf8_lossy(&source), path));
            }
        }
    }
    own
}

/// O jogo de um arquivo solto, pela pasta em que ele está.
pub fn game_of(file: &Path) -> Option<Game> {
    if let Ok(g) = rustyrar_core::cod::fastfile::detect(file) {
        return Some(g);
    }
    let path = file.to_string_lossy().to_lowercase().replace('/', "\\");
    [("t4", Game::WorldAtWar), ("t5", Game::BlackOps), ("t6", Game::BlackOps2)].into_iter().find(|(t, _)| path.contains(&format!("\\{t}\\"))).map(|x| x.1)
}

// ---- a escolha ----

/// Quanto o nome combina com o que foi escrito. Quanto menor, melhor.
fn fit(name: &str, typed: &str) -> Option<u8> {
    if typed.is_empty() {
        return Some(1);
    }
    let (n, t) = (name.as_bytes(), typed.as_bytes());
    let same = |i: usize| n.len() >= i + t.len() && n[i..i + t.len()].eq_ignore_ascii_case(t);
    if same(0) {
        return Some(0);
    }
    // `_zm_x` também aparece com `zm`.
    let begins = |i: usize| i > 0 && n[i].is_ascii_alphanumeric() && (!n[i - 1].is_ascii_alphanumeric() || n[i].is_ascii_uppercase() && n[i - 1].is_ascii_lowercase());
    if t.len() >= 2 && (1..n.len()).any(|i| begins(i) && same(i)) {
        return Some(1);
    }
    if t.len() >= 2 {
        // As iniciais: `gea` acha GetEntArray, e `wnf` acha wait_network_frame.
        let mut starts = (0..n.len()).filter(|&i| i == 0 && n[i].is_ascii_alphanumeric() || begins(i)).map(|i| n[i]);
        if t.iter().all(|c| starts.next().is_some_and(|s| s.eq_ignore_ascii_case(c))) {
            return Some(2);
        }
    }
    (t.len() >= 3 && (1..n.len()).any(same)).then_some(3)
}

/// As sugestões que combinam, sem repetir nomes, da melhor para a pior.
struct Pile<'a> {
    typed: &'a str,
    best: HashMap<String, ((u8, u8, u8), Item)>,
}

impl Pile<'_> {
    /// `far` afasta o que é menos provável, e `rank` vai de 0 a 9 com o uso nos scripts dos jogos.
    fn add(&mut self, name: &str, far: u8, rank: u8, make: impl FnOnce() -> Item) {
        let Some(f) = fit(name, self.typed) else { return };
        let key = (f, far, 9 - rank.min(9));
        let slot = name.to_lowercase();
        if self.best.get(&slot).is_none_or(|b| key < b.0) {
            self.best.insert(slot, (key, make()));
        }
    }

    fn plain(&mut self, name: &str, far: u8, rank: u8, what: What) {
        self.add(name, far, rank, || Item { label: name.to_owned(), insert: name.to_owned(), caret: name.chars().count(), what, detail: String::new() });
    }

    fn done(self) -> Vec<Item> {
        let mut all: Vec<_> = self.best.into_iter().collect();
        all.sort_by(|a, b| (a.1.0, a.0.len(), &a.0).cmp(&(b.1.0, b.0.len(), &b.0)));
        all.truncate(MOST);
        all.into_iter().map(|x| x.1.1).collect()
    }
}

/// Um bloco pronto, com o recuo da linha em que ele entra.
fn block(body: &str, indent: &str, unit: &str) -> (String, usize) {
    let text = body.replace('\n', &format!("\n{indent}")).replace('\t', unit);
    let caret = text.split('$').next().unwrap_or_default().chars().count();
    (text.replacen('$', "", 1), caret)
}

/// O que sugerir para a palavra antes de `at`, em bytes. `forced` é quando a pessoa pediu com Ctrl+Espaço.
pub fn find(text: &str, at: usize, place: &Place, forced: bool) -> Option<Found> {
    let b = text.as_bytes();
    if !forced && b.get(at).copied().is_some_and(is_word) {
        return None;
    }
    let ext = place.path.rsplit(['/', '\\']).next().and_then(|n| n.rsplit_once('.')).map_or(String::new(), |x| x.1.to_lowercase());
    let script = matches!(ext.as_str(), "gsc" | "csc");
    let start = at - b[..at].iter().rev().take_while(|&&c| is_word(c)).count();
    let typed = &text[start..at];
    if typed.as_bytes().first().is_some_and(u8::is_ascii_digit) {
        return None;
    }
    let s = scan(text, at, script, script || !matches!(ext.as_str(), "json" | "txt" | "csv" | "xml" | "ini" | "lua" | ""), !script);
    if s.comment || script && s.quoted {
        return None;
    }
    let game = place.game.map_or(0xff, |g| match g {
        Game::WorldAtWar => 0b11,
        Game::BlackOps => 0b1100,
        Game::BlackOps2 => 0b11_0000,
    });
    if script {
        return find_script(text, (start, at), &s, place, game, ext == "csc", forced);
    }
    if typed.len() < if matches!(ext.as_str(), "txt" | "csv" | "") { 2 } else { 1 } && !forced {
        return None;
    }
    let mut pile = Pile { typed, best: HashMap::new() };
    for (name, (_, count)) in &s.names {
        pile.plain(name, 0, 3 + count.ilog2().min(6) as u8, What::Name);
    }
    let fixed: &[&str] = match ext.as_str() {
        "lua" => &LUA,
        "json" => &["true", "false", "null"],
        "str" => &STR,
        "arena" => &ARENA,
        _ => &[],
    };
    fixed.iter().for_each(|w| pile.plain(w, 0, 9, What::Keyword));
    for k in words().others.get(ext.as_str()).into_iter().flatten().filter(|k| k.mask & game != 0) {
        pile.plain(k.name, 1, k.rank, What::Keyword);
    }
    finish(pile, start, typed)
}

/// Uma sugestão só, igual ao que já está escrito, não ajuda em nada.
fn finish(pile: Pile, start: usize, typed: &str) -> Option<Found> {
    let items = pile.done();
    let useless = items.is_empty() || items.len() == 1 && items[0].insert == typed;
    (!useless).then_some(Found { start, items })
}

fn find_script(text: &str, (start, at): (usize, usize), s: &Scan, place: &Place, game: u8, client: bool, forced: bool) -> Option<Found> {
    let w = words();
    let side = if client { 0b10_1010 } else { 0b01_0101 };
    let line = &text[text[..at].rfind('\n').map_or(0, |i| i + 1)..at];
    let indent: String = line.chars().take_while(|c| matches!(c, ' ' | '\t')).collect();
    let next = text[at..].trim_start_matches([' ', '\t']).chars().next().unwrap_or_default();
    let here = script_path(place.path).to_lowercase();
    let others = || place.own.paths.iter().filter(|p| !p.eq_ignore_ascii_case(&here));

    // Um caminho de script: `#include maps\mp\_ut` ou `maps\mp\_utility::`.
    let long = at - text[..at].bytes().rev().take_while(|&c| is_word(c) || c == b'\\' || c == b'/').count();
    let including = line.trim_start().starts_with("#include ");
    if including || text[long..start].contains('\\') {
        let typed = text[long..at].replace('/', "\\");
        let mut pile = Pile { typed: &typed, best: HashMap::new() };
        let tail = match next {
            ';' | ':' => "",
            _ if including => ";",
            _ => "::",
        };
        let mut add = |path: &str, far: u8, rank: u8| {
            let insert = format!("{path}{tail}");
            pile.add(path, far, rank, || Item { label: path.to_owned(), caret: insert.chars().count(), insert, what: What::File, detail: String::new() });
        };
        others().for_each(|p| add(p, 0, 9));
        w.paths.iter().filter(|k| k.mask & game & side != 0).for_each(|k| add(k.name, 1, k.rank));
        return finish(pile, long, &typed);
    }

    let typed = &text[start..at];
    let head = text[..start].trim_end_matches([' ', '\t']);
    // `#in` no começo da linha.
    if text[..start].ends_with('#') {
        let mut pile = Pile { typed, best: HashMap::new() };
        for (name, insert, caret) in [("include", "include ", 8), ("using_animtree", "using_animtree( \"\" );", 17)] {
            pile.add(name, 0, 9, || Item { label: format!("#{name}"), insert: insert.into(), caret, what: What::Keyword, detail: String::new() });
        }
        return (line.trim_start() == format!("#{typed}")).then(|| finish(pile, start, typed)).flatten();
    }
    let mut pile = Pile { typed, best: HashMap::new() };
    if head.ends_with('.') {
        // Um número com vírgula não tem campos.
        if head[..head.len() - 1].bytes().last().is_none_or(|c| !(is_word(c) || c == b']' || c == b')')) || head[..head.len() - 1].bytes().rev().take_while(|&c| is_word(c)).last().is_some_and(|c| c.is_ascii_digit()) {
            return None;
        }
        s.names.iter().filter(|n| n.1.0 == What::Field).for_each(|(n, (_, count))| pile.plain(n, 0, 3 + count.ilog2().min(6) as u8, What::Field));
        pile.plain("size", 0, 6, What::Field);
        w.fields.iter().filter(|k| k.mask & game != 0).for_each(|k| pile.plain(k.name, 1, k.rank, What::Field));
        return finish(pile, start, typed);
    }

    let lower = place.game == Some(Game::BlackOps2);
    let included = includes(text);
    // `::nome` sozinho é a função em si, e não uma chamada.
    let pointer = head.ends_with("::");
    let from = head.strip_suffix("::").map(|h| {
        let n = h.bytes().rev().take_while(|&c| is_word(c) || c == b'\\').count();
        h[h.len() - n..].to_lowercase()
    });
    let owner = from.filter(|f| !f.is_empty());
    let called = |name: &str, path: &str, params: Option<&str>, bare: bool| {
        // Uma função de outro script precisa do caminho dele, se ele não foi incluído.
        let near = path.is_empty() || owner.is_some() || path.eq_ignore_ascii_case(&here) || included.contains(&path.to_lowercase());
        let full = if near { name.to_owned() } else { format!("{path}::{name}") };
        let calls = next != '(' && (owner.is_some() || !pointer);
        let insert = if calls { format!("{full}()") } else { full };
        let caret = insert.chars().count() - usize::from(calls && !bare);
        let script = path.rsplit('\\').next().unwrap_or(path);
        let detail = match params {
            Some(p) if path.is_empty() || path.eq_ignore_ascii_case(&here) => format!("({p})"),
            Some(p) => format!("({p})  {script}"),
            None => String::new(),
        };
        Item { label: name.to_owned(), insert, caret, what: What::Function, detail }
    };
    let far = |path: &str| {
        let path = path.to_lowercase();
        if path.is_empty() || path == here || included.contains(&path) { 0 } else { 2 }
    };
    let mine = functions(text, &here);
    let known = mine.iter().map(|f| (f, 9)).chain(place.own.functions.iter().filter(|f| !f.path.eq_ignore_ascii_case(&here)).map(|f| (f, 5)));
    for (f, rank) in known.filter(|(f, _)| owner.as_ref().is_none_or(|o| f.path.eq_ignore_ascii_case(o))) {
        // A função que está sendo escrita agora.
        if f.name == typed && f.path == here && s.names.get(typed).is_none() {
            continue;
        }
        pile.add(&f.name, far(&f.path), rank, || called(&f.name, &f.path, Some(&f.params), f.params.is_empty()));
    }
    for k in &w.functions {
        let fits = match &owner {
            Some(o) => k.path == o,
            None => k.mask & game != 0 && (k.path.is_empty() || k.mask & side != 0),
        };
        if fits {
            let name = if lower { k.name.to_lowercase() } else { k.name.to_owned() };
            // A função do cliente num script do servidor vem por último.
            let away = far(k.path) + u8::from(k.mask & game & side == 0) * 2;
            pile.add(k.name, away, k.rank, || called(&name, k.path, (!k.path.is_empty()).then_some(k.params), k.bare));
        }
    }
    if pointer {
        return finish(pile, start, typed);
    }
    if typed.is_empty() && !forced {
        return None;
    }
    // No começo de uma função nova, só o texto dela.
    let unit = if text.contains("\n\t") || !text.contains("\n    ") { "\t" } else { "    " };
    for (name, body) in BLOCKS {
        if name == "foreach" && matches!(place.game, Some(Game::WorldAtWar | Game::BlackOps)) || next == '(' && body.contains('(') {
            continue;
        }
        let (insert, caret) = block(body, &indent, unit);
        pile.add(name, 0, 9, || Item { label: name.to_owned(), insert, caret, what: What::Block, detail: tr("bloco pronto", "snippet").to_owned() });
    }
    KEYWORDS.iter().for_each(|k| pile.plain(k, 0, 9, What::Keyword));
    for (name, (what, count)) in &s.names {
        let rank = 4 + count.ilog2().min(5) as u8;
        match what {
            What::Function => pile.add(name, 1, rank, || called(name, "", None, false)),
            What::Field => {}
            _ => pile.plain(name, 0, rank, What::Name),
        }
    }
    // Um caminho inteiro, para chamar uma função de lá.
    if typed.len() >= 3 && fit("maps clientscripts common_scripts animscripts", typed).is_some_and(|f| f < 2) {
        for p in others().map(|p| (p.as_str(), 9)).chain(w.paths.iter().filter(|k| k.mask & game & side != 0).map(|k| (k.name, k.rank))).filter(|p| fit(p.0, typed) == Some(0)) {
            let insert = format!("{}::", p.0);
            pile.add(p.0, 3, p.1, || Item { label: p.0.to_owned(), caret: insert.chars().count(), insert, what: What::File, detail: String::new() });
        }
    }
    finish(pile, start, typed)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// As sugestões para um texto em que `¦` é o cursor.
    fn at(text: &str, path: &str, game: Option<Game>, own: &Own, forced: bool) -> Vec<Item> {
        let at = text.find('¦').unwrap();
        find(&text.replace('¦', ""), at, &Place { path, game, own }, forced).map_or(vec![], |f| f.items)
    }

    #[test]
    fn sugere_o_que_cabe_em_cada_lugar() {
        let own = Own { functions: vec![Function { name: "minha_funcao".into(), params: "a, b".into(), path: r"scripts\zm\ajuda".into() }], paths: vec![r"scripts\zm\ajuda".into()] };
        let bo2 = |text: &str| at(text, "script/scripts/zm/x.gsc", Some(Game::BlackOps2), &own, false);
        let labels = |l: &[Item]| l.iter().map(|i| i.label.clone()).collect::<Vec<_>>();
        let of = |l: Vec<Item>, name: &str| l.iter().find(|i| i.label == name).cloned().unwrap_or_else(|| panic!("sem {name} em {:?}", labels(&l)));

        // As funções do jogo, com os parênteses e o cursor entre eles. No BO2 o código é todo em minúsculas.
        let i = of(bo2("main()\n{\n    x = getenta¦\n}"), "getentarray");
        assert_eq!((i.insert.as_str(), i.caret, i.what), ("getentarray()", 12, What::Function));
        let i = of(at("main()\n{\n\tx = getenta¦;", "rawfile/maps/x.gsc", Some(Game::WorldAtWar), &own, false), "GetEntArray");
        assert_eq!(i.insert, "GetEntArray()");
        assert_eq!(of(bo2("main()\n{\n    x = spawnstr¦\n}"), "spawnstruct").caret, 13);
        assert_eq!(of(bo2("main()\n{\n    x = getenta¦( a );\n}"), "getentarray").insert, "getentarray");
        assert_eq!(bo2("main()\n{\n    x = gea¦\n}")[0].label, "getentarray");

        // Uma função de outro script leva o caminho dele, a não ser que ele tenha sido incluído.
        let i = of(bo2("main()\n{\n    flag_wa¦\n}"), "flag_wait");
        assert!(i.insert == r"common_scripts\utility::flag_wait()" && i.caret == i.insert.len() - 1 && i.detail.contains("utility"), "{i:?}");
        assert_eq!(of(bo2("#include common_scripts\\utility;\nmain()\n{\n    flag_wa¦\n}"), "flag_wait").insert, "flag_wait()");
        let i = of(bo2("main()\n{\n    minh¦\n}"), "minha_funcao");
        assert_eq!((i.insert.as_str(), i.detail.as_str()), (r"scripts\zm\ajuda::minha_funcao()", "(a, b)  ajuda"));
        assert_eq!(of(bo2("main()\n{\n    scripts\\zm\\ajuda::m¦\n}"), "minha_funcao").insert, "minha_funcao()");
        assert_eq!(labels(&bo2("main()\n{\n    scripts\\zm\\ajuda::¦\n}")), ["minha_funcao"]);
        // `::nome` é a função em si, e não uma chamada.
        assert_eq!(of(bo2("outra( a )\n{\n}\n\nmain()\n{\n    thread x( ::out¦\n}"), "outra").insert, "outra");
        let i = of(bo2("outra( a, b )\n{\n}\n\nmain()\n{\n    out¦\n}"), "outra");
        assert_eq!((i.insert.as_str(), i.detail.as_str()), ("outra()", "(a, b)"));

        // Caminhos de scripts.
        let i = of(bo2("#include maps\\mp\\zombies\\_zm_ut¦"), r"maps\mp\zombies\_zm_utility");
        assert_eq!((i.insert.as_str(), i.what), (r"maps\mp\zombies\_zm_utility;", What::File));
        assert_eq!(of(bo2("main()\n{\n    maps\\mp\\_uti¦\n}"), r"maps\mp\_utility").insert, r"maps\mp\_utility::");
        assert_eq!(of(bo2("#include aju¦;"), r"scripts\zm\ajuda").insert, r"scripts\zm\ajuda");
        assert_eq!(of(bo2("#inc¦"), "#include").insert, "include ");

        // Campos, variáveis e blocos.
        let l = bo2("main()\n{\n    level.minha_rodada = 1;\n    level.m¦\n}");
        assert!(l[0].label == "minha_rodada" && l.iter().all(|i| i.what == What::Field), "{l:?}");
        assert!(labels(&bo2("main()\n{\n    a = level.¦\n}")).contains(&"size".to_owned()) && bo2("main()\n{\n    a = 1.¦\n}").is_empty());
        assert_eq!(bo2("main()\n{\n    jogador = self;\n    jog¦\n}")[0].label, "jogador");
        let i = of(bo2("main()\n{\n    if¦\n}"), "if");
        assert_eq!((i.insert.as_str(), i.caret), ("if (  )\n    {\n        \n    }", 5));
        assert!(labels(&bo2("main()\n{\n    fore¦\n}")).contains(&"foreach".into()));
        assert!(!labels(&at("main()\n{\n\tfore¦\n}", "a.gsc", Some(Game::WorldAtWar), &own, false)).contains(&"foreach".into()));

        // Nada em comentários, textos, números, no meio de uma palavra ou sem nada escrito, a não ser que a pessoa peça.
        for text in ["// geten¦", "/* geten¦ */", "main()\n{\n    x = \"geten¦\";\n}", "x = 1¦", "x = get¦entarray", "main()\n{\n    ¦\n}", "main()\n{\n    x = \"a\";¦\n}"] {
            assert!(bo2(text).is_empty(), "{text}");
        }
        assert!(!bo2("/* a */ geten¦").is_empty() && !bo2("x = \"a\" + geten¦").is_empty());
        assert!(!at("main()\n{\n    ¦\n}", "a.gsc", None, &own, true).is_empty());
        assert!(bo2("ção = 1;\n// é\nçã¦").iter().any(|i| i.label == "ção"));

        // Os outros tipos de texto.
        let other = |text: &str, name: &str| labels(&at(text, name, None, &Own::default(), false));
        assert!(other("r_glowB¦", "vision/a.vision").iter().any(|l| l.starts_with("r_glowBloom")));
        assert!(other("{\n  \"velocidade\": 1,\n  \"vel¦\"\n}", "a.json").contains(&"velocidade".into()));
        assert!(other("itemd¦", "ui/a.menu").contains(&"itemDef".into()) && other("REFE¦", "a.str") == ["REFERENCE"]);
        assert!(other("// it¦", "ui/a.menu").is_empty() && other("loc¦", "a.lua") == ["local"]);
    }

    #[test]
    fn acha_as_funcoes_de_um_script() {
        let text = "main()\r\n{\r\n\tx();\r\n}\r\n\r\nfaz( a,b ) // nota\r\n{\r\n}\r\nnada( 1 );\r\n  recuada()\r\n{}\r\nultima(){}";
        let f: Vec<(String, String)> = functions(text, "p").into_iter().map(|f| (f.name, f.params)).collect();
        assert_eq!(f, [("main", ""), ("faz", "a, b"), ("ultima", "")].map(|(a, b)| (a.to_owned(), b.to_owned())));
        assert_eq!((script_path("script/maps/mp/_a.gsc"), script_path("rawfile/maps/_b.gsc")), (r"maps\mp\_a".into(), r"maps\_b".into()));
        // Cortar o texto em qualquer lugar não pode derrubar o editor.
        let odd = "#include maps\\mp;\n// é\n/* ç\n*/ x = \"a\\\"é\\\n\"; f( 1.5, level.a ) \"sem fim \\";
        for name in ["a.gsc", "a.json", "a.menu", "a.txt", "a.lua"] {
            for end in (0..=odd.len()).filter(|&i| odd.is_char_boundary(i)) {
                find(&odd[..end], end, &Place { path: name, game: None, own: &Own::default() }, true);
                find(odd, end, &Place { path: name, game: None, own: &Own::default() }, true);
            }
        }
        assert!(words().functions.len() > 5000 && words().fields.len() > 900 && words().paths.len() > 500 && words().others.len() >= 4);
    }
}
