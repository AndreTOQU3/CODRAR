//! O índice de um jogo inteiro, ou de uma pasta que a pessoa carregou: em que pacotes está cada item.
use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, OnceLock, RwLock};
use std::time::UNIX_EPOCH;

use codrar_formats::lang::tr;
use rayon::prelude::*;
use walkdir::WalkDir;

use crate::RustyRarError;
use crate::formats::{cod_fmt, zip_fmt};
use crate::progress::{CancelToken, ProgressTracker};

pub struct Library {
    pub root: PathBuf,
    pub packages: Vec<Package>,
    /// Pacotes que não puderam ser lidos, e por quê.
    pub unread: Vec<(PathBuf, String)>,
    art: OnceLock<Art>,
}

/// Onde está cada imagem e cada material, pelo nome em minúsculas: o pacote e onde o caminho começa na lista dele.
#[derive(Default)]
struct Art {
    images: HashMap<String, Vec<(u32, u32)>>,
    materials: HashMap<String, Vec<(u32, u32)>>,
}

/// A pasta que a pessoa carregou. O que há nela completa a prévia dos outros pacotes.
static LOADED: RwLock<Option<Arc<Library>>> = RwLock::new(None);

pub fn set_loaded(library: Option<Arc<Library>>) {
    *LOADED.write().unwrap_or_else(|e| e.into_inner()) = library;
    // O pacote aberto procura de novo as texturas dele.
    cod_fmt::close();
}

pub fn loaded() -> Option<Arc<Library>> {
    LOADED.read().unwrap_or_else(|e| e.into_inner()).clone()
}

pub struct Package {
    /// A partir da pasta do jogo.
    pub path: PathBuf,
    size: u64,
    modified: u64,
    /// Um item por linha. Os que o pacote só cita, sem ter, começam com vírgula.
    items: String,
    /// O mesmo texto em minúsculas, com cada item no mesmo lugar.
    lower: String,
}

/// Um item achado, com os pacotes em que ele está.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Hit {
    pub item: String,
    pub packages: Vec<usize>,
    /// Em quantos outros pacotes ele é só citado.
    pub cited: usize,
}

#[derive(Debug, Clone, Default)]
pub struct Hits {
    pub hits: Vec<Hit>,
    /// Quantos itens diferentes foram achados, contando os que não cabem na lista.
    pub total: usize,
}

const HEAD: &str = "CODRAR 1\n";

impl Package {
    fn new(path: PathBuf, (size, modified): (u64, u64), items: String) -> Self {
        let lower = items.to_ascii_lowercase();
        Self { path, size, modified, items, lower }
    }

    pub fn len(&self) -> usize {
        self.items.lines().count()
    }

    /// Os arquivos soltos da pasta, que não estão em pacote nenhum. O caminho de cada um parte da pasta.
    pub fn is_loose(&self) -> bool {
        self.path.as_os_str().is_empty()
    }

    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }

    /// Os itens, e se cada um é só citado.
    pub fn items(&self) -> impl Iterator<Item = (&str, bool)> {
        self.items.lines().map(|l| l.strip_prefix(',').map_or((l, false), |l| (l, true)))
    }
}

/// Os pacotes de um jogo: os .ff de `zone` e os .iwd de `main`.
fn packages(root: &Path) -> Vec<(PathBuf, (u64, u64))> {
    let list = |dir: PathBuf| fs::read_dir(dir).into_iter().flatten().flatten();
    let zone = root.join("zone");
    let mut files: Vec<fs::DirEntry> = list(root.join("main")).chain(list(zone.clone())).collect();
    files.extend(list(zone).filter(|d| d.path().is_dir()).flat_map(|d| list(d.path())));
    let one = |f: fs::DirEntry| {
        let path = f.path();
        path.extension().filter(|e| e.eq_ignore_ascii_case("ff") || e.eq_ignore_ascii_case("iwd"))?;
        let m = f.metadata().ok().filter(fs::Metadata::is_file)?;
        let time = m.modified().ok()?.duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs());
        Some((path.strip_prefix(root).ok()?.to_path_buf(), (m.len(), time)))
    };
    files.into_iter().filter_map(one).collect()
}

fn read(path: &Path, cancel: &CancelToken) -> Result<String, RustyRarError> {
    let items = match extension(path).as_str() {
        "iwd" | "zip" | "pk3" => zip_fmt::names(path)?.into_iter().filter(|n| !n.ends_with('/')).map(|n| (n, false)).collect(),
        "ipak" | "sabs" | "sabl" => cod_fmt::names(path)?.into_iter().map(|n| (n, false)).collect(),
        _ => cod_fmt::paths(path, cancel)?,
    };
    let mut out = String::with_capacity(items.len() * 40);
    for (name, reference) in items.iter().filter(|i| !i.0.contains(['\n', '\r'])) {
        if *reference {
            out.push(',');
        }
        out.push_str(name);
        out.push('\n');
    }
    Ok(out)
}

fn extension(path: &Path) -> String {
    path.extension().unwrap_or_default().to_string_lossy().to_lowercase()
}

/// Os pacotes que dá para listar sem extrair. Os outros compactados aparecem como arquivos soltos.
fn is_package(path: &Path) -> bool {
    matches!(extension(path).as_str(), "ff" | "iwd" | "zip" | "pk3" | "ipak" | "sabs" | "sabl")
}

/// A pasta em que todos os caminhos estão. Vazia, se eles estão em discos diferentes.
fn common(paths: &[PathBuf]) -> PathBuf {
    let Some(first) = paths.first() else { return PathBuf::new() };
    if let ([one], true) = (paths, first.is_dir()) {
        return one.clone();
    }
    first.ancestors().skip(1).find(|a| paths.iter().all(|p| p.starts_with(a))).unwrap_or(Path::new("")).to_path_buf()
}

impl Library {
    /// O índice guardado em `saved`, atualizado com os pacotes que mudaram desde então.
    pub fn open(root: &Path, saved: Option<&Path>, tracker: &ProgressTracker, cancel: &CancelToken) -> Result<Self, RustyRarError> {
        tracker.set_current_file(tr("Procurando os pacotes do jogo", "Looking for the game packages"));
        let found = packages(root);
        if found.is_empty() {
            return Err(RustyRarError::Other(tr("Não há pacotes nesta pasta de jogo.", "There are no packages in this game folder.").into()));
        }
        Self::build(root, found, saved, tracker, cancel)
    }

    /// Tudo o que há nestas pastas e nestes arquivos, com as pastas de dentro delas.
    pub fn folder(paths: &[PathBuf], saved: Option<&Path>, tracker: &ProgressTracker, cancel: &CancelToken) -> Result<Self, RustyRarError> {
        tracker.set_current_file(tr("Procurando os arquivos da pasta", "Looking for the files in the folder"));
        let root = common(paths);
        let (mut found, mut loose) = (vec![], vec![]);
        for p in paths {
            for f in WalkDir::new(p).sort_by_file_name().into_iter().flatten().filter(|f| f.file_type().is_file()) {
                cancel.check()?;
                let name = f.file_name().to_string_lossy();
                // Uma cópia de segurança repetiria tudo o que já aparece.
                if name.ends_with(".bak") || name.contains(".codrar-") || matches!(name.to_lowercase().as_str(), "desktop.ini" | "thumbs.db") {
                    continue;
                }
                let rel = f.path().strip_prefix(&root).unwrap_or(f.path()).to_path_buf();
                match f.metadata() {
                    Ok(m) if is_package(f.path()) => {
                        let time = m.modified().ok().and_then(|t| t.duration_since(UNIX_EPOCH).ok()).map_or(0, |d| d.as_secs());
                        found.push((rel, (m.len(), time)));
                    }
                    _ => loose.push(rel.to_string_lossy().replace('\\', "/")),
                }
            }
        }
        if found.is_empty() && loose.is_empty() {
            return Err(RustyRarError::Other(tr("Esta pasta está vazia.", "This folder is empty.").into()));
        }
        found.sort();
        found.dedup();
        loose.sort();
        loose.dedup();
        let mut this = Self::build(&root, found, saved, tracker, cancel)?;
        if !loose.is_empty() {
            this.packages.push(Package::new(PathBuf::new(), (0, 0), loose.join("\n") + "\n"));
        }
        Ok(this)
    }

    fn build(root: &Path, mut found: Vec<(PathBuf, (u64, u64))>, saved: Option<&Path>, tracker: &ProgressTracker, cancel: &CancelToken) -> Result<Self, RustyRarError> {
        let mut known: HashMap<PathBuf, Package> = saved.and_then(|p| load(p, root)).unwrap_or_default().into_iter().map(|p| (p.path.clone(), p)).collect();
        // Os maiores primeiro, para o último não ficar sozinho no fim.
        found.sort_by(|a, b| b.1.0.cmp(&a.1.0).then_with(|| a.0.cmp(&b.0)));
        let (mut ready, mut todo) = (vec![], vec![]);
        for (path, stamp) in found {
            match known.remove(&path).filter(|k| (k.size, k.modified) == stamp) {
                Some(p) => ready.push(p),
                None => todo.push((path, stamp)),
            }
        }
        let fresh = !todo.is_empty() || !known.is_empty();
        let total: u64 = todo.iter().map(|t| t.1.0).sum();
        let done = AtomicU64::new(0);
        let work = |(path, stamp): (PathBuf, (u64, u64))| -> Result<Result<Package, (PathBuf, String)>, RustyRarError> {
            cancel.check()?;
            tracker.set_current_file(path.display().to_string());
            let r = read(&root.join(&path), cancel);
            cancel.check()?;
            tracker.fraction(done.fetch_add(stamp.0, Ordering::Relaxed) + stamp.0, total);
            Ok(match r {
                Ok(items) => Ok(Package::new(path, stamp, items)),
                Err(e) => Err((path, e.to_string())),
            })
        };
        // Um pacote grande ocupa centenas de megabytes aberto: poucos de cada vez.
        let pool = rayon::ThreadPoolBuilder::new().num_threads(4).build().map_err(|e| RustyRarError::Other(e.to_string()))?;
        let read: Vec<_> = pool.install(|| todo.into_par_iter().with_max_len(1).map(work).collect::<Result<Vec<_>, _>>())?;
        let mut unread = vec![];
        for r in read {
            match r {
                Ok(p) => ready.push(p),
                Err(e) => unread.push(e),
            }
        }
        ready.sort_by(|a, b| a.path.cmp(&b.path));
        let this = Self { root: root.to_path_buf(), packages: ready, unread, art: OnceLock::new() };
        if let Some(p) = saved.filter(|_| fresh) {
            // Sem o índice guardado, a próxima busca só demora mais.
            let _ = this.save(p);
        }
        tracker.finish();
        Ok(this)
    }

    fn save(&self, to: &Path) -> Result<(), RustyRarError> {
        let mut out = format!("{HEAD}{}\n", self.root.display());
        for p in &self.packages {
            out.push_str(&format!("\u{1}{}\t{}\t{}\n{}", p.path.display(), p.size, p.modified, p.items));
        }
        if let Some(dir) = to.parent() {
            fs::create_dir_all(dir)?;
        }
        let part = to.with_extension("parte");
        fs::write(&part, zstd::encode_all(out.as_bytes(), 3)?)?;
        Ok(fs::rename(part, to)?)
    }

    /// Procura itens que têm todas as palavras no caminho. `fits` diz se o tipo dele interessa.
    pub fn find(&self, words: &str, fits: &(dyn Fn(&str) -> bool + Sync), most: usize) -> Hits {
        if words.trim().is_empty() { Hits::default() } else { self.search(words, fits, None, most) }
    }

    /// Como `find`, mas sem palavras mostra tudo. `only` limita a um pacote.
    pub fn search(&self, words: &str, fits: &(dyn Fn(&str) -> bool + Sync), only: Option<usize>, most: usize) -> Hits {
        let words: Vec<String> = words.to_ascii_lowercase().replace('\\', "/").split_whitespace().map(str::to_owned).collect();
        let found: Vec<_> = self.packages.par_iter().enumerate().filter(|(k, _)| only.is_none_or(|o| o == *k)).flat_map_iter(|(k, p)| matching(p, k, &words, fits)).collect();
        let mut all: HashMap<&str, Hit> = HashMap::new();
        for (key, item, k, cited) in found {
            let h = all.entry(key).or_insert_with(|| Hit { item: item.to_owned(), packages: vec![], cited: 0 });
            if cited {
                h.cited += 1;
            } else {
                h.packages.push(k);
            }
        }
        // Primeiro os itens com exatamente este nome, depois os que começam com ele.
        let rank = |key: &str| {
            let name = key.rsplit('/').next().unwrap_or(key);
            let stem = name.rsplit_once('.').map_or(name, |x| x.0);
            let w = words.last().map_or("", |w| w.rsplit('/').next().unwrap_or(w));
            if stem == w || name == w { 0 } else if name.starts_with(w) { 1 } else { 2 }
        };
        let mut hits: Vec<(usize, bool, &str, Hit)> = all.into_iter().map(|(k, h)| (rank(k), h.packages.is_empty(), k, h)).collect();
        hits.sort_unstable_by(|a, b| (a.0, a.1, a.2).cmp(&(b.0, b.1, b.2)));
        Hits { total: hits.len(), hits: hits.into_iter().take(most).map(|h| h.3).collect() }
    }

    /// Como `search`, mas na ordem da pasta: pacote por pacote e, em cada um, pasta por pasta. O que é só citado não aparece.
    pub fn sorted(&self, words: &str, fits: &(dyn Fn(&str) -> bool + Sync), only: Option<usize>, most: usize) -> Hits {
        let words: Vec<String> = words.to_ascii_lowercase().replace('\\', "/").split_whitespace().map(str::to_owned).collect();
        let one = |(k, p): (usize, &Package)| {
            let mut found = matching(p, k, &words, fits);
            found.retain(|f| !f.3);
            found.sort_unstable_by_key(|f| f.0.rsplit_once('/').map_or(("", f.0), |(dir, name)| (dir, name)));
            found.into_iter().map(|f| Hit { item: f.1.to_owned(), packages: vec![k], cited: 0 }).collect::<Vec<_>>()
        };
        let found: Vec<Vec<Hit>> = self.packages.par_iter().enumerate().filter(|(k, _)| only.is_none_or(|o| o == *k)).map(one).collect();
        Hits { total: found.iter().map(Vec::len).sum(), hits: found.into_iter().flatten().take(most).collect() }
    }

    /// Os pacotes que têm cada um destes itens, com o conteúdo.
    pub fn homes(&self, items: &[String]) -> Vec<Vec<usize>> {
        let mut wanted: HashMap<String, Vec<usize>> = HashMap::new();
        for (i, item) in items.iter().enumerate() {
            wanted.entry(item.to_ascii_lowercase()).or_default().push(i);
        }
        let found: Vec<(usize, usize)> = self.packages.par_iter().enumerate().flat_map_iter(|(k, p)| p.lower.lines().filter_map(|l| wanted.get(l)).flatten().map(move |&i| (i, k)).collect::<Vec<_>>()).collect();
        let mut out = vec![vec![]; items.len()];
        found.into_iter().for_each(|(i, k)| out[i].push(k));
        out.iter_mut().for_each(|v: &mut Vec<usize>| v.sort_unstable());
        out
    }

    pub fn place(&self, package: usize) -> PathBuf {
        self.root.join(&self.packages[package].path)
    }

    /// Os pacotes, os arquivos soltos e as pastas em que eles estão.
    pub fn folders(&self) -> Vec<PathBuf> {
        let mut out: Vec<PathBuf> = self.packages.iter().filter(|p| !p.is_loose()).filter_map(|p| self.root.join(&p.path).parent().map(Path::to_path_buf)).collect();
        out.sort();
        out.dedup();
        out
    }

    fn art(&self) -> &Art {
        self.art.get_or_init(|| {
            let mut art = Art::default();
            for (k, p) in self.packages.iter().enumerate() {
                let mut at = 0;
                for l in p.lower.split_inclusive('\n') {
                    let from = at as u32;
                    at += l.len();
                    let l = l.trim_end();
                    if l.starts_with(',') {
                        continue;
                    }
                    let place = (k as u32, from);
                    let (stem, ext) = l.rsplit_once('.').unwrap_or((l, ""));
                    if let (Some(name), "json") = (stem.strip_prefix("material/"), ext) {
                        art.materials.entry(name.to_owned()).or_default().push(place);
                    } else if crate::change::is_picture(ext) {
                        // O nome de uma imagem pode ter barras, e ela também pode estar solta em qualquer pasta.
                        let name = stem.strip_prefix("image/").or_else(|| stem.strip_prefix("images/")).unwrap_or(stem.rsplit('/').next().unwrap_or(stem));
                        art.images.entry(name.to_owned()).or_default().push(place);
                    }
                }
            }
            art
        })
    }

    /// O arquivo do disco e, dentro dele, o item.
    fn spot(&self, (k, from): (u32, u32)) -> (PathBuf, Option<String>) {
        let p = &self.packages[k as usize];
        let item = p.items[from as usize..].lines().next().unwrap_or_default();
        if p.is_loose() { (self.root.join(item), None) } else { (self.root.join(&p.path), Some(item.to_owned())) }
    }

    /// Onde há uma imagem com este nome. Sem o item, o próprio arquivo é a imagem.
    pub fn images(&self, name: &str) -> Vec<(PathBuf, Option<String>)> {
        self.art().images.get(&cod_fmt::clean_name(name).to_lowercase()).into_iter().flatten().map(|p| self.spot(*p)).collect()
    }

    /// Os .ff que têm um material com este nome.
    pub fn materials(&self, name: &str) -> Vec<PathBuf> {
        self.art().materials.get(&cod_fmt::clean_name(name).to_lowercase()).into_iter().flatten().map(|p| self.spot(*p)).filter(|p| extension(&p.0) == "ff").map(|p| p.0).collect()
    }
}

/// Os itens de um pacote com todas as palavras: em minúsculas, como é, o pacote e se ele só é citado.
fn matching<'a>(p: &'a Package, k: usize, words: &[String], fits: &dyn Fn(&str) -> bool) -> Vec<(&'a str, &'a str, usize, bool)> {
    let mut at = 0;
    let mut out = vec![];
    for l in p.lower.split_inclusive('\n') {
        let (from, end) = (at, at + l.len() - 1);
        at += l.len();
        let cited = l.starts_with(',');
        let from = from + usize::from(cited);
        let lower = &p.lower[from..end];
        if words.iter().all(|w| lower.contains(w.as_str())) && fits(lower) {
            out.push((lower, &p.items[from..end], k, cited));
        }
    }
    out
}

/// O índice guardado, se ele for desta pasta.
fn load(from: &Path, root: &Path) -> Option<Vec<Package>> {
    let text = String::from_utf8(zstd::decode_all(fs::File::open(from).ok()?).ok()?).ok()?;
    let (of, rest) = text.strip_prefix(HEAD)?.split_once('\n')?;
    if Path::new(of) != root {
        return None;
    }
    let one = |t: &str| {
        let (head, items) = t.split_once('\n')?;
        let mut f = head.rsplitn(3, '\t');
        let (modified, size) = (f.next()?.parse().ok()?, f.next()?.parse().ok()?);
        Some(Package::new(f.next()?.into(), (size, modified), items.to_owned()))
    };
    rest.split('\u{1}').skip(1).map(one).collect()
}
