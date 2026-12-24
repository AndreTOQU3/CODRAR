//! Os textos de um pacote inteiro: buscar neles e comparar os de dois pacotes.
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use codrar_formats::text;
use rayon::prelude::*;

use crate::RustyRarError;
use crate::change::{Stamp, extension, stamp};
use crate::detect::detect_format;
use crate::formats::cod_fmt;
use crate::model::{ArchiveFormat, ExtractOptions, ExtractTarget};
use crate::pending;
use crate::progress::{CancelToken, ProgressTracker};
use crate::tools::TempDir;

/// Arquivos maiores do que isso não são lidos como texto.
const LARGEST: u64 = 16 << 20;
/// Os textos de um pacote ficam na memória até este tamanho, para a próxima busca ser imediata.
const KEPT: usize = 256 << 20;
/// Mais resultados do que isso não ajudam ninguém a achar nada.
const MOST: usize = 5000;

/// Um texto do pacote, com os scripts já descompilados.
pub struct Text {
    pub path: String,
    pub text: String,
}

type Kept = (PathBuf, Stamp, bool, Arc<Vec<Text>>);
static LAST: Mutex<Option<Kept>> = Mutex::new(None);

pub fn is_script(path: &str) -> bool {
    matches!(extension(path).as_str(), "gsc" | "csc")
}

fn may_be_text(path: &str) -> bool {
    matches!(
        extension(path).as_str(),
        "gsc" | "csc" | "cfg" | "csv" | "txt" | "str" | "menu" | "vision" | "json" | "lua" | "arena" | "shock" | "rmb" | "atr" | "def" | "gdt" | "graph" | "ents" | "ini" | "xml" | "md" | "log" | "zone" | "inc" | "h" | "hlsl" | "techset" | "tech" | "html" | "js" | "css" | "bat" | "ps1" | "py" | "c" | "cpp" | "rs"
    )
}

/// Tipos de um .ff que são texto. Os outros só descrevem modelos, imagens e efeitos.
fn text_kind(path: &str) -> bool {
    let kind = path.split('/').next().unwrap_or_default();
    matches!(kind, "script" | "rawfile" | "stringtable" | "localize" | "weapon" | "menu" | "menulist" | "mapents" | "vehicle" | "attachment" | "attachmentunique")
}

/// O conteúdo de um item como o editor mostra. Nada se ele não é um texto.
fn shown(path: &str, data: &[u8]) -> Option<String> {
    if crate::gsc::is_compiled(data) {
        return crate::gsc::decompile(path, data).ok().map(|t| text::decode(&t).replace("\r\n", "\n"));
    }
    text::read(crate::gsc::without_header(data), true).map(|t| t.0.replace("\r\n", "\n"))
}

/// Os bytes dos textos de um pacote, ou só dos scripts dele.
pub(crate) fn raw(live: &Path, password: Option<&str>, scripts: bool, tracker: &ProgressTracker, cancel: &CancelToken) -> Result<Vec<(String, Vec<u8>)>, RustyRarError> {
    Ok(match detect_format(live)? {
        ArchiveFormat::Ipak | ArchiveFormat::SoundBank => Vec::new(),
        ArchiveFormat::FastFile => {
            let pick = |p: &str| if scripts { is_script(p) } else { text_kind(p) };
            cod_fmt::read_many(live, &pick, tracker, cancel)?
        }
        _ => {
            let listing = crate::list_archive(live, password)?;
            let fits = |e: &&crate::ArchiveEntry| !e.is_dir && e.size <= LARGEST && if scripts { is_script(&e.path) } else { may_be_text(&e.path) };
            let paths: Vec<String> = listing.entries.iter().filter(fits).map(|e| e.path.clone()).collect();
            let dir = TempDir::new()?;
            if !paths.is_empty() {
                let options = ExtractOptions { archive_path: live.to_path_buf(), target: ExtractTarget::Custom(dir.path().to_path_buf()), selected_entries: paths.clone(), password: password.map(str::to_owned), overwrite: true, convert: false, decompile: false };
                crate::extract_archive(&options, 0, tracker, cancel)?;
            }
            paths.into_iter().filter_map(|p| Some((p.clone(), std::fs::read(dir.path().join(&p)).ok()?))).collect()
        }
    })
}

/// Lê os textos de um pacote, com as mudanças ainda não aplicadas.
pub fn load(archive: &Path, password: Option<&str>, scripts: bool, tracker: &ProgressTracker, cancel: &CancelToken) -> Result<Arc<Vec<Text>>, RustyRarError> {
    let live = pending::live(archive);
    let now = stamp(&live)?;
    if let Some(k) = LAST.lock().unwrap_or_else(|e| e.into_inner()).as_ref().filter(|k| k.0 == live && k.1 == now && (k.2 == scripts || !k.2)) {
        return Ok(k.3.clone());
    }
    tracker.set_current_file(codrar_formats::lang::tr("Lendo os textos do pacote", "Reading the texts of the package"));
    let raw = raw(&live, password, scripts, tracker, cancel)?;
    cancel.check()?;
    // Os scripts compilados vão todos de uma vez para o GSC Tool.
    let (compiled, plain): (Vec<_>, Vec<_>) = raw.into_iter().partition(|t| crate::gsc::is_compiled(&t.1));
    let mut texts: Vec<Text> = plain.into_par_iter().filter_map(|(path, data)| Some(Text { text: shown(&path, &data)?, path })).collect();
    if !compiled.is_empty() {
        tracker.set_current_file(codrar_formats::lang::tr("Descompilando os scripts", "Decompiling the scripts"));
        let (paths, data): (Vec<String>, Vec<(bool, Vec<u8>)>) = compiled.into_iter().map(|(p, d)| { let client = extension(&p) == "csc"; (p, (client, d)) }).unzip();
        for (path, source) in paths.into_iter().zip(crate::gsc::decompile_all(&data, cancel)?) {
            texts.extend(source.ok().map(|s| Text { path, text: text::decode(&s).replace("\r\n", "\n") }));
        }
    }
    texts.sort_by(|a, b| a.path.cmp(&b.path));
    let texts = Arc::new(texts);
    if texts.iter().map(|t| t.text.len()).sum::<usize>() <= KEPT {
        *LAST.lock().unwrap_or_else(|e| e.into_inner()) = Some((live, now, scripts, texts.clone()));
    }
    Ok(texts)
}

/// Solta os textos guardados.
pub fn close() {
    LAST.lock().unwrap_or_else(|e| e.into_inner()).take();
}

#[derive(Debug, Clone, Default)]
pub struct Query {
    pub text: String,
    pub match_case: bool,
    pub whole_word: bool,
    pub scripts_only: bool,
}

/// Uma linha que tem o texto procurado. Linha e coluna contam a partir de 1.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Hit {
    pub path: String,
    pub line: usize,
    pub column: usize,
    pub text: String,
}

#[derive(Debug, Clone, Default)]
pub struct Hits {
    pub hits: Vec<Hit>,
    pub files: usize,
    /// Havia mais do que cabe na lista.
    pub more: bool,
}

/// Onde o texto aparece numa linha, em letras. `needle` já vem em minúsculas se tanto faz.
fn find(line: &str, needle: &str, q: &Query) -> Option<usize> {
    let lower;
    let line = if q.match_case { line } else { lower = line.to_lowercase(); &lower };
    let word = |c: Option<char>| c.is_some_and(|c| c.is_alphanumeric() || c == '_');
    let alone = |&(at, _): &(usize, &str)| !q.whole_word || !word(line[..at].chars().next_back()) && !word(line[at + needle.len()..].chars().next());
    line.match_indices(needle).find(alone).map(|(at, _)| line[..at].chars().count() + 1)
}

/// Procura um texto em todos os do pacote.
pub fn search(archive: &Path, password: Option<&str>, q: &Query, tracker: &ProgressTracker, cancel: &CancelToken) -> Result<Hits, RustyRarError> {
    let needle = if q.match_case { q.text.clone() } else { q.text.to_lowercase() };
    if needle.is_empty() {
        return Ok(Hits::default());
    }
    let texts = load(archive, password, q.scripts_only, tracker, cancel)?;
    cancel.check()?;
    let from = |t: &&Text| !q.scripts_only || is_script(&t.path);
    let one = |t: &Text| -> Vec<Hit> {
        let line = |(i, l): (usize, &str)| {
            let column = find(l, &needle, q)?;
            // Uma linha enorme mostra só o trecho em volta.
            let skip = column.saturating_sub(120) * usize::from(l.len() > 300);
            Some(Hit { path: t.path.clone(), line: i + 1, column, text: l.chars().skip(skip).take(300).collect::<String>().trim().replace('\t', " ") })
        };
        t.text.lines().enumerate().filter_map(line).take(MOST).collect()
    };
    let mut hits: Vec<Hit> = texts.par_iter().filter(from).flat_map_iter(one).collect();
    let more = hits.len() > MOST;
    hits.truncate(MOST);
    let files = hits.iter().map(|h| h.path.as_str()).collect::<HashSet<_>>().len();
    Ok(Hits { hits, files, more })
}

/// O texto de um só item, como o editor mostra.
pub fn one(archive: &Path, entry: &str, password: Option<&str>) -> Result<Option<String>, RustyRarError> {
    let (data, total) = crate::read_entry(archive, entry, password, LARGEST as usize)?;
    Ok(if total > LARGEST { None } else { shown(entry, &data) })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn acha_com_e_sem_maiusculas_e_so_palavra_inteira() {
        let q = |match_case, whole_word| Query { text: String::new(), match_case, whole_word, scripts_only: false };
        assert_eq!(find("level.Foo_bar = foo;", "foo", &q(false, false)), Some(7));
        assert_eq!(find("level.Foo_bar = foo;", "foo", &q(false, true)), Some(17));
        assert_eq!(find("level.Foo_bar = foo;", "Foo", &q(true, false)), Some(7));
        assert_eq!(find("level.Foo_bar = foo;", "Foo", &q(true, true)), None);
        assert_eq!(find("ação foo", "foo", &q(true, true)), Some(6));
    }
}
