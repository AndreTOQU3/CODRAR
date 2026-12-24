//! A verificação dos scripts de um mod: erros de escrita, e chamadas a scripts e funções que não existem.
//!
//! O que cada script tem e chama sai da tabela de um script compilado do BO2, ou do texto. O que os jogos têm vem de uma
//! lista guardada no programa, então a pasta do jogo não é necessária.
use std::collections::{BTreeSet, HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use codrar_formats::fastfile::Game;
use codrar_formats::{lang::tr, t, text};
use rayon::prelude::*;

use crate::RustyRarError;
use crate::change::extension;
use crate::library::Library;
use crate::progress::{CancelToken, ProgressTracker};

/// Uma chamada a uma função que não está no próprio script, ou uma citação dela.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct Call {
    /// O script que tem a função, como em `maps/mp/_utility`. Vazio quando a chamada não diz.
    pub from: String,
    pub name: String,
    /// Quantos valores ela recebe. Nada quando a função só é citada, como em `::nome`.
    pub args: Option<u8>,
    /// A linha do texto, a partir de 1. Um script compilado não diz.
    pub line: usize,
}

/// Um script, com os nomes em minúsculas.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Unit {
    pub includes: Vec<String>,
    /// As funções dele, com quantos parâmetros cada uma tem.
    pub functions: Vec<(String, u8)>,
    pub calls: Vec<Call>,
}

/// Como o jogo escreve o caminho de um script.
pub fn tidy(path: &str) -> String {
    let path = path.replace('\\', "/").to_ascii_lowercase();
    path.strip_suffix(".gsc").or(path.strip_suffix(".csc")).unwrap_or(&path).to_owned()
}

/// As tabelas de um script compilado do BO2.
pub fn compiled(b: &[u8]) -> Option<Unit> {
    if !crate::gsc::is_compiled(b) {
        return None;
    }
    let u16_at = |at: usize| Some(usize::from(u16::from_le_bytes(b.get(at..at + 2)?.try_into().ok()?)));
    let u32_at = |at: usize| Some(u32::from_le_bytes(b.get(at..at + 4)?.try_into().ok()?) as usize);
    let text = |at: usize| Some(String::from_utf8_lossy(b.get(at..)?.split(|&c| c == 0).next()?).into_owned());
    let mut unit = Unit::default();
    let includes = u32_at(0x0c)?;
    for i in 0..usize::from(*b.get(0x3c)?) {
        unit.includes.push(tidy(&text(u32_at(includes + i * 4)?)?));
    }
    let exports = u32_at(0x1c)?;
    for i in 0..u16_at(0x34)? {
        let at = exports + i * 12;
        unit.functions.push((text(u16_at(at + 8)?)?.to_ascii_lowercase(), *b.get(at + 10)?));
    }
    let mut at = u32_at(0x20)?;
    let mut calls = BTreeSet::new();
    for _ in 0..u16_at(0x36)? {
        let (name, from, places) = (text(u16_at(at)?)?, text(u16_at(at + 2)?)?, u16_at(at + 4)?);
        let (args, flags) = (*b.get(at + 6)?, *b.get(at + 7)?);
        // O tipo 1 é a citação de uma função, sem chamar.
        calls.insert(Call { from: tidy(&from), name: name.to_ascii_lowercase(), args: (flags & 0xf != 1).then_some(args), line: 0 });
        at += 8 + places * 4;
    }
    unit.calls = calls.into_iter().collect();
    Some(unit)
}

/// Palavras que vêm antes de um parêntese e não são funções.
const WORDS: [&str; 16] = ["if", "while", "for", "foreach", "switch", "return", "wait", "waittill", "waittillmatch", "notify", "endon", "thread", "childthread", "case", "in", "else"];

#[derive(Clone, Copy, PartialEq, Debug)]
enum Token<'a> {
    /// Uma palavra, ou um caminho como `maps\mp\_utility`.
    Word(&'a str),
    /// `::`
    Colons,
    /// `#include`, `#using_animtree`…
    Directive(&'a str),
    Mark(u8),
}

/// As partes do texto com a linha de cada uma, sem comentários, textos entre aspas nem blocos `/# #/`, que só valem para
/// quem desenvolve o jogo.
fn tokens(text: &str) -> Vec<(Token<'_>, usize)> {
    let b = text.as_bytes();
    let word = |c: u8| c == b'_' || c.is_ascii_alphanumeric() || c >= 0x80;
    let (mut out, mut i, mut line) = (Vec::new(), 0, 1);
    while i < b.len() {
        let from = i;
        let next = b.get(i + 1).copied().unwrap_or_default();
        let until = |end: &str| text.as_bytes()[from + 2..].windows(2).position(|w| w == end.as_bytes()).map_or(b.len(), |x| from + 2 + x + 2);
        match b[i] {
            b'/' if next == b'/' => i = b[i..].iter().position(|&c| c == b'\n').map_or(b.len(), |x| i + x),
            b'/' if next == b'*' => i = until("*/"),
            b'/' if next == b'#' => i = until("#/"),
            b'/' if next == b'@' => i = until("@/"),
            b'"' => {
                i += 1;
                while i < b.len() && b[i] != b'"' {
                    i += if b[i] == b'\\' { 2 } else { 1 };
                }
                i = (i + 1).min(b.len());
                out.push((Token::Mark(b'"'), line));
            }
            b'#' if next.is_ascii_alphabetic() => {
                i += 1;
                while i < b.len() && word(b[i]) {
                    i += 1;
                }
                out.push((Token::Directive(&text[from + 1..i]), line));
            }
            b':' if next == b':' => {
                i += 2;
                out.push((Token::Colons, line));
            }
            c if word(c) => {
                while i < b.len() && (word(b[i]) || matches!(b[i], b'\\' | b'/') && b.get(i + 1).is_some_and(|&c| word(c)) && b[i] == if b[i] == b'/' { path_so_far(&b[from..i]) } else { b'\\' }) {
                    i += 1;
                }
                out.push((Token::Word(&text[from..i]), line));
            }
            c => {
                i += 1;
                if !c.is_ascii_whitespace() {
                    out.push((Token::Mark(c), line));
                }
            }
        }
        line += b[from..i.min(b.len())].iter().filter(|&&c| c == b'\n').count();
    }
    out
}

/// Uma barra comum só faz parte de um caminho que já começou como um.
fn path_so_far(before: &[u8]) -> u8 {
    if before.contains(&b'\\') { b'/' } else { 0 }
}

/// Lê o texto de um script.
pub fn source(text: &str) -> Unit {
    let t = tokens(text);
    let at = |i: usize| t.get(i).map(|x| x.0);
    // Onde fecha o parêntese aberto em `i`, e quantos valores há dentro dele.
    let close = |i: usize| -> Option<(usize, u8)> {
        let (mut depth, mut commas) = (0usize, 0u8);
        for (j, x) in t.iter().enumerate().skip(i) {
            match x.0 {
                Token::Mark(b'(' | b'[') => depth += 1,
                Token::Mark(b')' | b']') => {
                    depth = depth.saturating_sub(1);
                    if depth == 0 {
                        return Some((j, if j == i + 1 { 0 } else { commas.saturating_add(1) }));
                    }
                }
                Token::Mark(b',') if depth == 1 => commas = commas.saturating_add(1),
                Token::Mark(b';' | b'{' | b'}') => return None,
                _ => {}
            }
        }
        None
    };
    let mut unit = Unit::default();
    let mut depth = 0usize;
    for i in 0..t.len() {
        match t[i].0 {
            Token::Mark(b'{') => depth += 1,
            Token::Mark(b'}') => depth = depth.saturating_sub(1),
            Token::Directive("include") => {
                // Com barras comuns, o caminho vem em pedaços.
                let mut path = String::new();
                for x in &t[i + 1..] {
                    match x.0 {
                        Token::Word(w) if path.is_empty() || path.ends_with('/') => path += w,
                        Token::Mark(b'/') => path.push('/'),
                        _ => break,
                    }
                }
                if !path.is_empty() {
                    unit.includes.push(tidy(&path));
                }
            }
            Token::Word(w) if at(i + 1) == Some(Token::Mark(b'(')) && depth == 0 && at(i.wrapping_sub(1)) != Some(Token::Colons) => {
                if let Some((_, params)) = close(i + 1).filter(|c| at(c.0 + 1) == Some(Token::Mark(b'{'))) {
                    unit.functions.push((w.to_ascii_lowercase(), params));
                }
            }
            Token::Word(w) if depth > 0 => {
                let called = at(i + 1) == Some(Token::Mark(b'('));
                let named = i > 0 && at(i - 1) == Some(Token::Colons);
                if !called && !named || WORDS.contains(&w.to_ascii_lowercase().as_str()) || w.as_bytes()[0].is_ascii_digit() || i > 0 && at(i - 1) == Some(Token::Mark(b'.')) {
                    continue;
                }
                let from = match i.checked_sub(2).and_then(at) {
                    Some(Token::Word(p)) if named && !WORDS.contains(&p.to_ascii_lowercase().as_str()) => tidy(p),
                    _ => String::new(),
                };
                let args = if called { Some(close(i + 1).map_or(0, |c| c.1)) } else { None };
                unit.calls.push(Call { from, name: w.to_ascii_lowercase(), args, line: t[i].1 });
            }
            _ => {}
        }
    }
    unit
}

/// Um script em três textos: o que inclui, as funções e as chamadas.
#[derive(PartialEq, Eq, PartialOrd, Ord)]
pub struct Unit2(pub String, pub String, pub String);

impl Unit2 {
    pub fn of(u: &Unit) -> Self {
        let functions = u.functions.iter().map(|f| format!("{}:{}", f.0, f.1)).collect::<Vec<_>>().join(",");
        let calls: BTreeSet<String> = u.calls.iter().map(|c| format!("{}::{}:{}", c.from, c.name, c.args.map_or(-1, i32::from))).collect();
        Self(u.includes.join(","), functions, calls.into_iter().collect::<Vec<_>>().join(","))
    }
}

/// Os scripts de um pacote, como estão gravados.
pub fn bytes(archive: &Path, password: Option<&str>, tracker: &ProgressTracker, cancel: &CancelToken) -> Result<Vec<(String, Vec<u8>)>, RustyRarError> {
    crate::texts::raw(&crate::pending::live(archive), password, true, tracker, cancel)
}

// ---- o que os jogos têm ----

#[derive(Default)]
struct Known {
    /// As funções do próprio jogo e do Plutonium. No BO2, também o mínimo e o máximo de valores.
    own: HashMap<&'static str, Option<(u8, u8)>>,
    /// Por lado (`g` ou `c`) e caminho. Sem lista, sabe-se só que o script existe.
    scripts: HashMap<&'static str, Option<HashMap<&'static str, u8>>>,
    /// Os scripts que têm cada função.
    homes: HashMap<&'static str, Vec<&'static str>>,
    /// Chamadas do próprio jogo a funções que não existem: o script, e a função com o caminho.
    faults: HashSet<(&'static str, &'static str)>,
}

fn known(game: Game) -> &'static Known {
    static ALL: OnceLock<[Known; 3]> = OnceLock::new();
    let all = ALL.get_or_init(|| {
        let data = zstd::decode_all(&include_bytes!("../assets/gsc/functions.txt.zst")[..]).unwrap_or_default();
        let text: &'static str = String::from_utf8(data).unwrap_or_default().leak();
        let mut all: [Known; 3] = Default::default();
        let mut at = 0;
        for line in text.lines() {
            if let Some(tag) = line.strip_prefix('@') {
                at = match tag { "t4" => 0, "t5" => 1, _ => 2 };
                continue;
            }
            let k = &mut all[at];
            if let Some(names) = line.strip_prefix('=') {
                for n in names.split(' ') {
                    let mut p = n.split(':');
                    let name = p.next().unwrap_or_default();
                    k.own.insert(name, p.next().and_then(|a| a.parse().ok()).zip(p.next().and_then(|b| b.parse().ok())));
                }
                continue;
            }
            if let Some(pair) = line.strip_prefix('!').and_then(|l| l.split_once('|')) {
                k.faults.insert(pair);
                continue;
            }
            let mut p = line.split('|');
            let (key, modes, list) = (p.next().unwrap_or_default(), p.next().unwrap_or_default(), p.next().unwrap_or_default());
            let functions: HashMap<&str, u8> = list.split(' ').filter_map(|f| f.split_once(':')).filter_map(|(n, a)| Some((n, a.parse().ok()?))).collect();
            for f in functions.keys() {
                k.homes.entry(f).or_default().push(key);
            }
            k.scripts.insert(key, (modes != "?").then_some(functions));
        }
        all
    });
    match game {
        Game::WorldAtWar => &all[0],
        Game::BlackOps => &all[1],
        Game::BlackOps2 => &all[2],
    }
}

// ---- a verificação ----

/// Onde um script está: dentro de um pacote, ou solto no disco.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Place {
    pub file: PathBuf,
    pub entry: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Level {
    /// O jogo não carrega o script, ou para quando chega ali.
    Error,
    /// Deve estar errado, mas uma novidade do Plutonium pode explicar.
    Warning,
    /// Muitos mods que funcionam têm isto.
    Note,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Problem {
    pub place: Place,
    /// Como o jogo chama o script, em `maps/mp/_utility.gsc`.
    pub script: String,
    pub line: usize,
    pub level: Level,
    pub text: String,
}

#[derive(Debug, Default)]
pub struct Report {
    /// Quantos scripts foram verificados.
    pub scripts: usize,
    /// Os erros antes dos avisos, os avisos antes das observações, e cada grupo por script e linha.
    pub problems: Vec<Problem>,
    /// Pacotes e scripts que não puderam ser lidos, e por quê.
    pub unread: Vec<(PathBuf, String)>,
}

struct Script {
    place: Place,
    /// `g` ou `c`, e o caminho em minúsculas sem a extensão.
    key: String,
    data: Vec<u8>,
    compiled: bool,
    unit: Unit,
}

impl Script {
    fn name(&self) -> String {
        format!("{}.{}sc", &self.key[1..], &self.key[..1])
    }

    fn client(&self) -> bool {
        self.key.starts_with('c')
    }
}

/// O que o GSC Tool diz, em palavras simples.
fn plainly(why: &str) -> String {
    let named = |s: &str| s.trim_matches('\'').to_owned();
    if let Some(what) = why.strip_prefix("unexpected token ") {
        return t!("{what} está fora do lugar.", "{what} is out of place.");
    }
    if let Some((want, got)) = why.strip_prefix("expected ").and_then(|w| w.split_once(", got ")) {
        return t!("faltou {} antes de {got}.", "{} is missing before {got}.", if want == "identifier" { tr("um nome", "a name") } else { want });
    }
    if let Some(name) = why.strip_prefix("local variable ").and_then(|w| w.strip_suffix(" not found")) {
        return t!("a variável {} é usada sem ter recebido um valor.", "the variable {} is used before it gets a value.", named(name));
    }
    format!("{why}.")
}

/// O caminho de um script no jogo, a partir do caminho dentro do pacote ou da pasta.
fn key(path: &str) -> String {
    let side = if extension(path) == "csc" { 'c' } else { 'g' };
    let path = tidy(path);
    let path = path.strip_prefix("script/").or(path.strip_prefix("rawfile/")).unwrap_or(&path);
    format!("{side}{path}")
}

/// O mesmo, para um script solto: as pastas dos jogos dizem onde o caminho começa.
fn loose_key(base: &Path, file: &Path) -> String {
    const TOPS: [&str; 10] = ["maps", "scripts", "clientscripts", "common_scripts", "codescripts", "animscripts", "character", "aitype", "xmodelalias", "mpbody"];
    let parts: Vec<String> = file.iter().map(|p| p.to_string_lossy().to_lowercase()).collect();
    let root = parts.iter().rposition(|p| p == "raw").map(|i| i + 1).or_else(|| parts.iter().position(|p| TOPS.contains(&p.as_str())));
    match root {
        Some(i) => key(&parts[i..].join("/")),
        None => key(&file.strip_prefix(base).unwrap_or(file).to_string_lossy().to_lowercase()),
    }
}

/// Os scripts soltos de uma pasta e das que estão dentro dela, e os pacotes .iwd e .ff que ela tem.
fn walk(base: &Path, cancel: &CancelToken) -> (Vec<PathBuf>, Vec<PathBuf>) {
    let (mut scripts, mut packages, mut todo, mut seen) = (Vec::new(), Vec::new(), vec![base.to_path_buf()], 0);
    while let Some(d) = todo.pop() {
        for e in fs::read_dir(&d).into_iter().flatten().flatten() {
            seen += 1;
            // Uma pasta enorme não é só de um mod.
            if seen > 50_000 || cancel.is_cancelled() {
                return (scripts, packages);
            }
            let p = e.path();
            if p.is_dir() {
                todo.push(p);
                continue;
            }
            match extension(&p.to_string_lossy()).as_str() {
                "gsc" | "csc" if e.metadata().is_ok_and(|m| m.len() < 8 << 20) => scripts.push(p),
                "iwd" | "ff" if d == base => packages.push(p),
                _ => {}
            }
        }
    }
    scripts.sort();
    packages.sort();
    (scripts, packages)
}

/// A pasta do mod de um pacote: a que está dentro de `mods`.
pub fn mod_folder(archive: &Path) -> Option<&Path> {
    let here = archive.parent()?;
    here.parent()?.file_name()?.eq_ignore_ascii_case("mods").then_some(here)
}

/// Os scripts de um pacote e os que acompanham o mod dele, ou os de uma pasta do disco, e o que não pôde ser lido.
fn gather(target: &Path, password: Option<&str>, tracker: &ProgressTracker, cancel: &CancelToken) -> Result<(Vec<Script>, Vec<(PathBuf, String)>), RustyRarError> {
    let mut unread = Vec::new();
    let folder = if target.is_dir() { Some(target) } else { mod_folder(target) };
    let (loose, mut packages) = folder.map(|f| walk(f, cancel)).unwrap_or_default();
    if target.is_file() {
        packages.retain(|p| p != target);
        packages.insert(0, target.to_path_buf());
    }
    let mut found: Vec<(Place, String, Vec<u8>)> = Vec::new();
    for p in &packages {
        cancel.check()?;
        let password = password.filter(|_| p == target);
        match bytes(p, password, tracker, cancel) {
            Ok(list) => found.extend(list.into_iter().map(|(e, d)| { let k = key(&e); (Place { file: p.clone(), entry: Some(e) }, k, d) })),
            Err(RustyRarError::Cancelled) => return Err(RustyRarError::Cancelled),
            Err(e) if p == target => return Err(e),
            Err(e) => unread.push((p.clone(), e.to_string())),
        }
    }
    for p in loose {
        match fs::read(&p) {
            Ok(d) => {
                let k = loose_key(folder.unwrap_or(target), &p);
                found.push((Place { file: p, entry: None }, k, d));
            }
            Err(e) => unread.push((p, e.to_string())),
        }
    }
    let scripts = found
        .into_par_iter()
        .map(|(place, key, data)| {
            let made = compiled(&data);
            let unit = made.clone().unwrap_or_else(|| source(&text::decode(&data)));
            Script { place, key, compiled: made.is_some(), data, unit }
        })
        .collect();
    cancel.check()?;
    Ok((scripts, unread))
}

/// Com menos bytes livres do que isto, um script está perto do limite.
const NEAR: usize = 2048;

/// Verifica os scripts de um pacote e os que acompanham o mod dele, ou os de uma pasta do disco.
pub fn check(target: &Path, password: Option<&str>, game: Game, tracker: &ProgressTracker, cancel: &CancelToken) -> Result<Report, RustyRarError> {
    let (scripts, unread) = gather(target, password, tracker, cancel)?;
    let mut report = Report { unread, ..Default::default() };
    tracker.set_current_file(tr("Verificando os scripts", "Checking the scripts"));
    report.scripts = scripts.len();

    // Os erros de escrita. Um script com erro não diz o que chama com certeza.
    let plain: Vec<usize> = (0..scripts.len()).filter(|&i| !scripts[i].compiled).collect();
    let mut broken: HashSet<usize> = HashSet::new();
    if !plain.is_empty() {
        let list: Vec<(bool, &[u8])> = plain.iter().map(|&i| (scripts[i].client(), crate::gsc::without_header(&scripts[i].data))).collect();
        for (&i, fault) in plain.iter().zip(crate::gsc::faults(&list, cancel)?) {
            let Some((line, why)) = fault else { continue };
            // O compilador é o do BO2, que tem palavras que os outros dois não têm.
            let same = game == Game::BlackOps2;
            let missing_word = why.starts_with("expected identifier, got");
            let why = plainly(&why);
            if !same && missing_word {
                continue;
            }
            broken.insert(i);
            let s = &scripts[i];
            // As linhas que o GSC Tool não viu continuam contando.
            let skipped = s.data[..s.data.len() - crate::gsc::without_header(&s.data).len()].iter().filter(|&&b| b == b'\n').count();
            report.problems.push(Problem { place: s.place.clone(), script: s.name(), line: line + skipped, level: if same { Level::Error } else { Level::Warning }, text: if same { t!("Erro de escrita: {why}", "Syntax error: {why}") } else { t!("Parece um erro de escrita: {why}", "Looks like a syntax error: {why}") } });
        }
    }

    // O limite do BO2 para os nomes e os textos de um script.
    if game == Game::BlackOps2 {
        let place = |s: &Script, level: Level, text: String| Problem { place: s.place.clone(), script: s.name(), line: 1, level, text };
        for s in scripts.iter().enumerate().filter(|(i, s)| !broken.contains(i) && (s.compiled || s.data.len() > crate::gsc::FAR)).map(|x| x.1) {
            cancel.check()?;
            let made = if s.compiled { None } else { crate::gsc::compile(&[(s.name(), crate::gsc::without_header(&s.data).to_vec())], cancel)?.remove(0).ok() };
            let data = made.as_deref().unwrap_or(&s.data);
            let Some(size) = crate::gsc::names_size(data).filter(|_| !crate::gsc::modern()) else { continue };
            let limit = crate::gsc::LIMIT;
            if let Some(over) = crate::gsc::excess(data) {
                report.problems.push(place(s, Level::Error, t!("Passa do limite do jogo: os nomes e os textos somam {size} bytes, e o máximo é {limit}. Corte pelo menos {over} bytes.", "Over the game limit: its names and texts add up to {size} bytes, and the maximum is {limit}. Cut at least {over} bytes.")));
            } else if limit - size < NEAR {
                report.problems.push(place(s, Level::Note, t!("Perto do limite do jogo: os nomes e os textos somam {size} de {limit} bytes. Sobram {}.", "Close to the game limit: its names and texts add up to {size} of {limit} bytes. {} are left.", limit - size)));
            }
        }
    }

    let known = known(game);
    let mut mine: HashMap<&str, Vec<&Unit>> = HashMap::new();
    let mut homes: HashMap<&str, BTreeSet<&str>> = HashMap::new();
    for s in &scripts {
        mine.entry(&s.key).or_default().push(&s.unit);
        for f in &s.unit.functions {
            homes.entry(&f.0).or_default().insert(&s.key);
        }
    }
    // Quantos parâmetros a função tem naquele script. `Err` diz se o script existe.
    let lookup = |key: &str, name: &str| -> Result<Option<u8>, bool> {
        if let Some(units) = mine.get(key) {
            let most = units.iter().flat_map(|u| &u.functions).filter(|f| f.0 == name).map(|f| f.1).max();
            return most.map(Some).ok_or(true);
        }
        match known.scripts.get(key) {
            None => Err(false),
            Some(None) => Ok(None),
            Some(Some(list)) => list.get(name).map(|&n| Some(n)).ok_or(true),
        }
    };
    let shown = |path: &str| path.replace('/', "\\");
    // Um lugar que tem a função, para a pessoa saber o que falta.
    let hint = |side: &str, name: &str| -> String {
        let here = homes.get(name).into_iter().flatten().copied();
        let mut all: Vec<&str> = here.chain(known.homes.get(name).into_iter().flatten().copied()).filter(|k| k.starts_with(side)).map(|k| &k[1..]).collect();
        // Os scripts de uso geral vêm primeiro.
        all.sort_by_key(|p| (!p.contains("utility"), p.len()));
        all.first().map_or(String::new(), |p| { let p = shown(p); t!(" Ela existe em {p}.", " It exists in {p}.") })
    };
    let several = |n: u8| if n == 1 { tr("1 valor", "1 value").to_owned() } else { t!("{n} valores", "{n} values") };
    // O BO2 segue em frente sem um include que falta. Os outros dois param.
    let include = if game == Game::BlackOps2 { Level::Note } else { Level::Error };
    type Found = (usize, Call, Level, String);
    let one = |(i, s): (usize, &Script)| -> Vec<Found> {
        let side = &s.key[..1];
        let mut out: Vec<Found> = Vec::new();
        let mut seen = HashSet::new();
        let exists = |p: &str| { let k = format!("{side}{p}"); mine.contains_key(k.as_str()) || known.scripts.contains_key(k.as_str()) };
        // O compilador do BO2 também inclui cada script chamado pelo caminho.
        let far: BTreeSet<&String> = s.unit.calls.iter().map(|c| &c.from).filter(|f| !f.is_empty()).collect();
        let missing: Vec<&String> = s.unit.includes.iter().filter(|p| !exists(p) && !far.contains(p)).collect();
        let reach: Vec<&String> = s.unit.includes.iter().chain(far.into_iter().filter(|_| game == Game::BlackOps2)).collect();
        for p in &missing {
            let p = shown(p);
            out.push((i, Call { from: p.clone(), name: "#include".into(), args: None, line: 0 }, include, t!("Inclui {p}, um script que não existe no mod nem no jogo.", "Includes {p}, a script that is in neither the mod nor the game.")));
        }
        for c in &s.unit.calls {
            if !seen.insert((&c.from, &c.name, c.args)) {
                continue;
            }
            let name = &c.name;
            let mut add = |level: Level, text: String| out.push((i, c.clone(), level, text));
            let from = if c.from.is_empty() { &s.key[1..] } else { c.from.as_str() };
            let params = if !c.from.is_empty() && from != &s.key[1..] {
                match lookup(&format!("{side}{from}"), name) {
                    Ok(n) => n,
                    Err(_) if known.faults.contains(&(s.key.as_str(), format!("{from}::{name}").as_str())) => continue,
                    Err(there) => {
                        let from = shown(from);
                        add(Level::Error, if there { t!("Chama {from}::{name}, mas esse script não tem a função {name}.{}", "Calls {from}::{name}, but that script has no function {name}.{}", hint(side, name)) } else { t!("Chama {from}::{name}, mas o script {from} não existe no mod nem no jogo.{}", "Calls {from}::{name}, but the script {from} is in neither the mod nor the game.{}", hint(side, name)) });
                        continue;
                    }
                }
            } else if let Some(n) = s.unit.functions.iter().filter(|f| f.0 == *name).map(|f| f.1).max() {
                Some(n)
            } else {
                let mut inside = reach.iter().filter_map(|p| lookup(&format!("{side}{p}"), name).ok());
                if let Some(n) = inside.next() {
                    n
                } else if let Some(limits) = known.own.get(name.as_str()) {
                    if let (Some((least, most)), Some(n)) = (limits, c.args) {
                        if n < *least {
                            add(Level::Warning, t!("Passa {} para {name}, que precisa de pelo menos {least}.", "Passes {} to {name}, which needs at least {least}.", several(n)));
                        } else if n > *most {
                            add(Level::Warning, t!("Passa {} para {name}, que aceita no máximo {most}.", "Passes {} to {name}, which takes at most {most}.", several(n)));
                        }
                    }
                    continue;
                } else {
                    // Um include que falta já explica a função que falta.
                    let there = hint(side, name);
                    if !there.is_empty() {
                        add(Level::Note, t!("A função {name} não está neste script nem nos que ele inclui.{there}", "The function {name} is not in this script or in the ones it includes.{there}"));
                    } else if missing.is_empty() {
                        add(Level::Warning, t!("A função {name} não existe no mod, no jogo nem entre as do Plutonium que o CODRAR conhece.", "The function {name} is not in the mod, in the game, or among the Plutonium ones CODRAR knows."));
                    }
                    continue;
                }
            };
            if let (Some(most), Some(n)) = (params, c.args) {
                if n > most {
                    add(Level::Note, t!("Passa {} para {name}, que só recebe {most}.", "Passes {} to {name}, which only takes {most}.", several(n)));
                }
            }
        }
        out
    };
    let found: Vec<Found> = scripts.par_iter().enumerate().filter(|(i, _)| !broken.contains(i)).flat_map_iter(one).collect();
    cancel.check()?;

    // Num script compilado, a linha é a do texto que o editor mostra.
    let without: Vec<usize> = found.iter().map(|f| f.0).filter(|&i| scripts[i].compiled).collect::<BTreeSet<_>>().into_iter().collect();
    let mut texts: HashMap<usize, Unit> = HashMap::new();
    let mut lines: HashMap<usize, String> = HashMap::new();
    if !without.is_empty() {
        tracker.set_current_file(tr("Procurando as linhas", "Finding the lines"));
        let list: Vec<(bool, Vec<u8>)> = without.iter().map(|&i| (scripts[i].client(), scripts[i].data.clone())).collect();
        for (&i, source_text) in without.iter().zip(crate::gsc::decompile_all(&list, cancel)?) {
            let text = source_text.map(|t| text::decode(&t)).unwrap_or_default();
            texts.insert(i, source(&text));
            lines.insert(i, text);
        }
    }
    for (i, call, level, text) in found {
        let s = &scripts[i];
        let line = if call.name == "#include" {
            let decoded;
            let text = match lines.get(&i) {
                Some(t) => t,
                None => {
                    decoded = text::decode(&s.data);
                    &decoded
                }
            };
            text.lines().position(|l| l.trim_start().starts_with("#include") && l.replace('/', "\\").to_lowercase().contains(&call.from)).map_or(1, |x| x + 1)
        } else if call.line > 0 {
            call.line
        } else {
            let calls = texts.get(&i).map(|u| u.calls.as_slice()).unwrap_or_default();
            let same = |c: &&Call| c.name == call.name && (c.from == call.from || call.from.is_empty() || c.from.is_empty());
            calls.iter().filter(same).find(|c| c.args == call.args).or(calls.iter().find(same)).map_or(1, |c| c.line)
        };
        report.problems.push(Problem { place: s.place.clone(), script: s.name(), line, level, text });
    }
    report.problems.sort_by(|a, b| (a.level, &a.script, a.line, &a.text).cmp(&(b.level, &b.script, b.line, &b.text)));
    // O mesmo script pode estar no .ff e no .iwd do mod.
    report.problems.dedup_by(|b, a| (a.level, &a.script, a.line, &a.text) == (b.level, &b.script, b.line, &b.text));
    Ok(report)
}

// ---- ir até uma função ----

/// O que a pessoa pediu para ver.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Wanted {
    /// O script que tem a função, se a chamada diz.
    pub from: String,
    /// Sem nome, é o próprio script.
    pub name: String,
}

/// Onde uma função está.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Found {
    At { place: Place, line: usize },
    /// É do jogo, que ninguém escreveu em script. No BO2, com o mínimo e o máximo de valores.
    Own(Option<(u8, u8)>),
    /// Está num script do jogo que não pôde ser aberto.
    Game(String),
    Nowhere,
}

/// O que está escrito em volta do cursor, contado em letras: uma função, com o caminho dela, ou um script incluído.
pub fn wanted(text: &str, at: usize) -> Option<Wanted> {
    let part = |c: char| c == '_' || c.is_alphanumeric();
    let at = text.char_indices().nth(at).map_or(text.len(), |x| x.0);
    let all = |c: char| part(c) || matches!(c, '\\' | ':');
    let start = text[..at].rfind(|c| !all(c)).map_or(0, |i| i + text[i..].chars().next().map_or(1, char::len_utf8));
    let end = text[at..].find(|c| !all(c)).map_or(text.len(), |i| at + i);
    let whole = &text[start..end];
    let line = text[..start].rsplit('\n').next().unwrap_or_default().trim_start();
    if line.starts_with("#include") {
        let rest = text[start..].split([';', '\n']).next().unwrap_or_default();
        let path = line.strip_prefix("#include").unwrap_or_default().trim_start().to_owned() + rest;
        return Some(Wanted { from: tidy(path.trim()), name: String::new() }).filter(|w| !w.from.is_empty());
    }
    let (from, name) = whole.rsplit_once("::").unwrap_or(("", whole));
    let ok = !name.is_empty() && name.chars().all(part) && !name.starts_with(|c: char| c.is_ascii_digit());
    ok.then(|| Wanted { from: tidy(from), name: name.to_ascii_lowercase() })
}

/// A linha em que uma função começa no texto.
pub fn line_of(text: &str, name: &str) -> Option<usize> {
    let t = tokens(text);
    let mut depth = 0usize;
    for (i, x) in t.iter().enumerate() {
        match x.0 {
            Token::Mark(b'{') => depth += 1,
            Token::Mark(b'}') => depth = depth.saturating_sub(1),
            Token::Word(w) if depth == 0 && w.eq_ignore_ascii_case(name) && t.get(i + 1).map(|x| x.0) == Some(Token::Mark(b'(')) => return Some(x.1),
            _ => {}
        }
    }
    None
}

/// Procura uma função que não está no próprio texto: nos scripts do mod, e depois nos do jogo.
/// `here` é o caminho do script em que ela foi chamada, e `library` abre a lista do que há nos pacotes do jogo.
#[allow(clippy::too_many_arguments)]
pub fn locate(want: &Wanted, text: &str, here: &Place, target: &Path, password: Option<&str>, game: Game, library: &dyn Fn() -> Option<Library>, tracker: &ProgressTracker, cancel: &CancelToken) -> Result<Found, RustyRarError> {
    let known = known(game);
    let here = here.entry.clone().unwrap_or_else(|| here.file.to_string_lossy().into_owned());
    let side = if extension(&here) == "csc" { "c" } else { "g" };
    let (scripts, _) = gather(target, password, tracker, cancel)?;
    let unit = source(text);
    let has = |s: &Script| want.name.is_empty() || s.unit.functions.iter().any(|f| f.0 == want.name);
    let in_game = |key: &str| known.scripts.get(key).is_some_and(|l| want.name.is_empty() || l.as_ref().is_some_and(|l| l.contains_key(want.name.as_str())));
    // Primeiro onde o jogo procuraria: o caminho escrito, ou os scripts incluídos.
    let paths: Vec<String> = if want.from.is_empty() { unit.includes.iter().chain(unit.calls.iter().map(|c| &c.from).filter(|f| !f.is_empty())).map(|p| format!("{side}{p}")).collect() } else { vec![format!("{side}{}", want.from)] };
    let mut mine = paths.iter().find_map(|k| scripts.iter().find(|s| s.key == *k && has(s)));
    let mut theirs = paths.iter().find(|k| in_game(k)).cloned();
    if mine.is_none() && theirs.is_none() && want.from.is_empty() {
        if let Some(limits) = known.own.get(want.name.as_str()) {
            return Ok(Found::Own(*limits));
        }
        // Num script que não foi incluído, a pessoa ao menos vê onde a função está.
        mine = scripts.iter().find(|s| s.key.starts_with(side) && has(s));
        let mut homes: Vec<&str> = known.homes.get(want.name.as_str()).into_iter().flatten().copied().filter(|k| k.starts_with(side)).collect();
        homes.sort_by_key(|p| (!p.contains("utility"), p.len()));
        theirs = homes.first().map(|k| k.to_string());
    }
    let seen = |data: &[u8], client: bool| -> Result<String, RustyRarError> {
        if !crate::gsc::is_compiled(data) {
            return Ok(text::decode(crate::gsc::without_header(data)).replace("\r\n", "\n"));
        }
        let source = crate::gsc::decompile_all(&[(client, data.to_vec())], cancel)?.remove(0)?;
        Ok(text::decode(&source).replace("\r\n", "\n"))
    };
    let line = |data: &[u8]| -> Result<usize, RustyRarError> { Ok(if want.name.is_empty() { 1 } else { line_of(&seen(data, side == "c")?, &want.name).unwrap_or(1) }) };
    if let Some(s) = mine {
        return Ok(Found::At { place: s.place.clone(), line: line(&s.data)? });
    }
    let Some(key) = theirs else { return Ok(Found::Nowhere) };
    let path = format!("{}.{side}sc", &key[1..]);
    let Some(library) = library() else { return Ok(Found::Game(path)) };
    let items = [format!("script/{path}"), format!("rawfile/{path}"), path.clone()];
    let zombies = here.contains("zm") || target.to_string_lossy().contains("zm");
    let mut places: Vec<(usize, usize)> = library.homes(&items).into_iter().enumerate().flat_map(|(i, l)| l.into_iter().map(move |p| (i, p))).collect();
    places.sort_by_key(|&(i, p)| {
        let name = library.packages[p].path.to_string_lossy().to_lowercase();
        // O pacote de correções é o que vale no jogo.
        (i, name.contains("zm") != zombies, !name.contains("patch"), p)
    });
    for (i, p) in places {
        let file = library.place(p);
        let name = &items[i];
        let Some(entry) = library.packages[p].items().find(|(e, cited)| !cited && e.eq_ignore_ascii_case(name)).map(|e| e.0.to_owned()) else { continue };
        let data = crate::read_entry(&file, &entry, None, 8 << 20)?.0;
        return Ok(Found::At { place: Place { file, entry: Some(entry) }, line: line(&data)? });
    }
    Ok(Found::Game(path))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn le_o_texto_e_a_tabela_do_mesmo_jeito() {
        let text = "// f( 1 )\n#include maps/mp\\_utility;\n#using_animtree( \"zombie\" );\n\nmain( a, b )\n{\n\tif ( a ) wait( 1 );\n\tlevel thread foo( ( 1, 2, 3 ), \"x, ) \\\" y\" );\n\t/* bar(); */ self [[ level.f ]]( 1 );\n\tlevel.b = ::bar;\n\tc = maps\\mp\\_other::baz( [], a[ 1, 2 ] );\n\t/# println( \"so aqui\" ); #/\n\td = maps\\mp\\_other::ref;\n}\n\nfoo( a, b ) // nota\n{\n\treturn main( foo( 1, 2 ), 2 );\n}\n";
        let u = source(text);
        assert_eq!((u.includes.as_slice(), u.functions.as_slice()), (&["maps/mp/_utility".to_owned()][..], &[("main".to_owned(), 2), ("foo".to_owned(), 2)][..]));
        let calls: Vec<(&str, &str, Option<u8>, usize)> = u.calls.iter().map(|c| (c.from.as_str(), c.name.as_str(), c.args, c.line)).collect();
        assert_eq!(calls, [("", "foo", Some(2), 8), ("", "bar", None, 10), ("maps/mp/_other", "baz", Some(2), 11), ("maps/mp/_other", "ref", None, 13), ("", "main", Some(2), 18), ("", "foo", Some(2), 18)]);

        // O mesmo script compilado diz o mesmo, menos o que ele chama de si mesmo e as linhas.
        let plain = "#include maps\\mp\\_utility;\n\nmain( a, b )\n{\n\tlevel thread foo( 1, 2 );\n\tlevel.b = ::bar;\n\tmaps\\mp\\_other::baz( a );\n}\n";
        let made = crate::gsc::compile_all(&[("maps/a.gsc".into(), plain.as_bytes().to_vec())], &CancelToken::new()).unwrap();
        let (a, mut b) = (compiled(&made[0]).unwrap(), source(plain));
        b.calls.iter_mut().for_each(|c| c.line = 0);
        b.calls.sort();
        b.includes.push("maps/mp/_other".into());
        assert_eq!(a, b);
        assert_eq!(compiled(b"main() {}"), None);
    }

    #[test]
    fn acha_o_nome_no_cursor_e_a_linha_da_funcao() {
        let text = "// ação\n#include maps\\mp\\_utility;\n#include maps/mp/_b;\nmain()\n{\n\tself maps\\mp\\_Other::Baz( 1 );\n\tfoo( 12 );\n\tx = ::foo;\n}\n\nFoo( a )\n{\n}";
        let at = |mark: &str, more: usize| wanted(text, text[..text.find(mark).unwrap()].chars().count() + more).map(|w| (w.from, w.name));
        let is = |from: &str, name: &str| Some((from.to_owned(), name.to_owned()));
        assert_eq!((at("Baz", 1), at("Baz", 3), at("_Other", 2), at("maps\\mp\\_O", 0)), (is("maps/mp/_other", "baz"), is("maps/mp/_other", "baz"), is("maps/mp/_other", "baz"), is("maps/mp/_other", "baz")));
        assert_eq!((at("foo( 12", 0), at("::foo", 3)), (is("", "foo"), is("", "foo")));
        assert_eq!((at("_utility", 3), at("mp/_b", 1)), (is("maps/mp/_utility", ""), is("maps/mp/_b", "")));
        assert_eq!((at("12 )", 1), at(" = ", 2), wanted("", 0), wanted("a", 9).map(|w| w.name)), (None, None, None, Some("a".into())));
        assert_eq!((line_of(text, "foo"), line_of(text, "main"), line_of(text, "baz")), (Some(11), Some(4), None));
    }

    #[test]
    fn a_lista_dos_jogos_abre() {
        for g in [Game::WorldAtWar, Game::BlackOps, Game::BlackOps2] {
            let k = known(g);
            assert!(k.scripts.len() > 1000 && k.own.len() > 1000 && k.homes.len() > 5000, "{}", k.scripts.len());
        }
        assert_eq!(known(Game::BlackOps2).own["getent"], Some((2, 3)));
        assert_eq!(known(Game::BlackOps2).scripts["gmaps/mp/zombies/_zm_utility"].as_ref().unwrap()["is_player_valid"], 3);
        let at = |f: &str| loose_key(Path::new("C:/x/mods/meu"), Path::new(f));
        assert_eq!((at("C:/x/mods/meu/scripts/zm/A.gsc"), at("C:/x/raw/scripts/b.csc"), at("C:/x/mods/meu/solto.gsc")), ("gscripts/zm/a".into(), "cscripts/b".into(), "gsolto".into()));
    }
}
