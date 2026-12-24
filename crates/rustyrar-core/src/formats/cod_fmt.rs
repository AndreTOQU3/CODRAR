//! Pacotes próprios do Call of Duty: IPAK, SABS/SABL e FastFile.
use rayon::prelude::*;
use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::SystemTime;

use codrar_formats::lang::tr;
use codrar_formats::{ipak, names, soundbank, t};

use crate::formats::fastfile::FastFile;
use crate::health::Health;
use crate::library::Library;
use crate::change::{Existing, Found, Graft, Job, Lookup, NewItem, Report, Stamp, extension, is_picture, is_sound, stamp, stem, to_iwi, to_pcm};
use crate::pending;
use crate::formats::{InputItem, build_listing, make_entry, matches_selection};
use crate::sounds::{NewSound, Sound, Tune};
use crate::model::{ArchiveEntry, ArchiveFormat, ArchiveListing, OperationSummary, TestSummary};
use crate::progress::{CancelToken, ProgressTracker};
use crate::security::{sanitize_extract_path, sanitize_extract_paths};
use crate::RustyRarError;

impl From<codrar_formats::Error> for RustyRarError {
    fn from(e: codrar_formats::Error) -> Self {
        match e {
            codrar_formats::Error::Io(e) => Self::Io(e),
            codrar_formats::Error::Invalid(m) => Self::Other(m),
        }
    }
}

enum Source {
    Ipak(Vec<ipak::Entry>),
    Bank(Vec<soundbank::Entry>),
    Fast(FastFile),
}

/// Pacote aberto, mantido em memória para não reler o índice a cada prévia.
pub struct Catalog {
    path: PathBuf,
    stamp: (u64, Option<SystemTime>),
    source: Source,
    entries: Vec<ArchiveEntry>,
    index: HashMap<String, usize>,
}

static CURRENT: Mutex<Option<Arc<Catalog>>> = Mutex::new(None);

/// Fecha o pacote atual e apaga os arquivos temporários dele.
pub fn close() {
    CURRENT.lock().unwrap_or_else(|e| e.into_inner()).take();
    HOUSE.lock().unwrap_or_else(|e| e.into_inner()).take();
}

/// O último pacote do jogo que emprestou modelos para mostrar animações.
static HOUSE: Mutex<Option<(PathBuf, Arc<super::fastfile::FastFile>)>> = Mutex::new(None);

pub(in crate::formats) fn house(path: &Path) -> Result<Arc<super::fastfile::FastFile>, RustyRarError> {
    let mut last = HOUSE.lock().unwrap_or_else(|e| e.into_inner());
    if let Some((_, f)) = last.as_ref().filter(|l| l.0 == path) {
        return Ok(f.clone());
    }
    let f = Arc::new(super::fastfile::FastFile::open(path)?);
    *last = Some((path.to_owned(), f.clone()));
    Ok(f)
}

/// Troca os caracteres que o Windows não aceita em nomes de arquivo.
pub fn clean_name(name: &str) -> String {
    let text: String = name
        .replace('\\', "/")
        .chars()
        .map(|c| if c.is_control() || r#"<>:"|?*"#.contains(c) { '_' } else { c })
        .collect();
    let parts: Vec<&str> = text
        .split('/')
        .map(|p| p.trim_end_matches(['.', ' ']))
        .filter(|p| !p.is_empty())
        .collect();
    if parts.is_empty() { "sem_nome".to_owned() } else { parts.join("/") }
}

/// Os nomes dos áudios que cada .ff cita, para não ler de novo o que não mudou.
type Cited = HashMap<PathBuf, (Stamp, Arc<HashMap<u32, String>>)>;
static CITED: Mutex<Option<Cited>> = Mutex::new(None);

/// Nomes de áudios de um mod, que o CODRAR não conhece: os .ff da pasta do banco dizem que arquivo cada um era.
fn local_names(bank: &Path, unknown: &HashSet<u32>) -> HashMap<u32, String> {
    let file = |p: &Path| p.file_name().unwrap_or_default().to_string_lossy().to_lowercase();
    let own = file(bank).split('.').next().unwrap_or_default().to_owned();
    let mut near: Vec<(PathBuf, u64)> = bank.parent().and_then(|d| fs::read_dir(d).ok()).into_iter().flatten().flatten().map(|e| e.path()).filter(|p| file(p).ends_with(".ff")).map(|p| (pending::live(&p), p)).filter_map(|(live, _)| Some((live.clone(), fs::metadata(&live).ok()?.len()))).collect();
    // Numa pasta do jogo há centenas deles: só os que têm chance e não demoram.
    near.retain(|f| f.1 < 160 << 20);
    near.sort_by_key(|(p, size)| (!file(p).starts_with(&own) && file(p) != "mod.ff", *size));
    let mut out = HashMap::new();
    for (path, _) in near.into_iter().take(6) {
        let Ok(now) = stamp(&path) else { continue };
        let known = CITED.lock().unwrap_or_else(|e| e.into_inner()).get_or_insert_default().get(&path).filter(|k| k.0 == now).map(|k| k.1.clone());
        let names = known.unwrap_or_else(|| {
            let read = || -> Option<HashMap<u32, String>> {
                let game = codrar_formats::fastfile::detect(&path).ok().filter(|g| *g == codrar_formats::fastfile::Game::BlackOps2)?;
                let data = codrar_formats::fastfile::inflate(&path, &|_, _| true).ok()?;
                let map = codrar_formats::zone::Map::open(game, &data).ok()?;
                Some(map.sounds().into_iter().map(|s| (s.id, bare_sound(&s.file).to_owned())).collect())
            };
            let names = Arc::new(read().unwrap_or_default());
            CITED.lock().unwrap_or_else(|e| e.into_inner()).get_or_insert_default().insert(path.clone(), (now, names.clone()));
            names
        });
        out.extend(unknown.iter().filter_map(|id| Some((*id, names.get(id)?.clone()))));
        if out.len() == unknown.len() {
            break;
        }
    }
    out
}

/// O caminho de um áudio sem a extensão, como os que o CODRAR conhece.
fn bare_sound(file: &str) -> &str {
    let mut file = file;
    while let Some((stem, _)) = file.rsplit_once('.').filter(|x| is_sound(&x.1.to_lowercase())) {
        file = stem;
    }
    file
}

/// O caminho de um item. Um que já existe ganha um número.
fn unrepeated(name: String, taken: &HashMap<String, usize>) -> String {
    let mut unique = name.clone();
    let mut n = 2;
    while taken.contains_key(&unique.to_lowercase()) {
        unique = match name.rsplit_once('.') {
            Some((stem, ext)) if !ext.contains('/') => format!("{stem}~{n}.{ext}"),
            _ => format!("{name}~{n}"),
        };
        n += 1;
    }
    unique
}

/// Os itens de um .ff, com os mesmos caminhos da lista, e se cada um é só uma referência. O pacote aberto continua aberto.
pub fn paths(path: &Path, cancel: &CancelToken) -> Result<Vec<(String, bool)>, RustyRarError> {
    let (names, references): (Vec<String>, Vec<bool>) = crate::formats::fastfile::paths(path, cancel)?.into_iter().unzip();
    Ok(unrepeated_all(names.into_iter()).into_iter().zip(references).collect())
}

fn texture_name(e: &ipak::Entry) -> String {
    let name = e.name.as_deref().or_else(|| names::image(e.name_hash)).map_or_else(|| format!("{:08X}", e.name_hash), clean_name);
    format!("{name}.iwi")
}

fn sound_names(path: &Path, list: &[soundbank::Entry]) -> Vec<String> {
    let unknown: HashSet<u32> = list.iter().map(|e| e.id).filter(|id| names::sound(*id).is_none()).collect();
    let local = if unknown.is_empty() { HashMap::new() } else { local_names(&pending::original(path), &unknown) };
    let name = |e: &soundbank::Entry| names::sound(e.id).or_else(|| local.get(&e.id).map(String::as_str)).map_or_else(|| format!("sem_nome/{:08X}", e.id), clean_name);
    list.iter().map(|e| format!("{}.{}", name(e), e.extension())).collect()
}

/// Os itens de um .ipak, .sabs ou .sabl, com os mesmos caminhos da lista. O pacote aberto continua aberto.
pub(crate) fn names(path: &Path) -> Result<Vec<String>, RustyRarError> {
    let names = if path.extension().is_some_and(|e| e.eq_ignore_ascii_case("ipak")) { ipak::list(path)?.iter().map(texture_name).collect() } else { sound_names(path, &soundbank::list(path)?) };
    Ok(unrepeated_all(names.into_iter()))
}

/// Os caminhos de uma lista de itens, sem repetição.
pub(crate) fn unrepeated_all(names: impl Iterator<Item = String>) -> Vec<String> {
    let mut taken = HashMap::new();
    names
        .enumerate()
        .map(|(i, name)| {
            let unique = unrepeated(name, &taken);
            taken.insert(unique.to_lowercase(), i);
            unique
        })
        .collect()
}

fn open(path: &Path, format: ArchiveFormat) -> Result<Arc<Catalog>, RustyRarError> {
    let meta = fs::metadata(path)?;
    let stamp = (meta.len(), meta.modified().ok());
    let mut current = CURRENT.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(c) = current.as_ref().filter(|c| c.path == path && c.stamp == stamp) {
        return Ok(c.clone());
    }

    // (nome, tamanho, tamanho no pacote, método, hash)
    type Row = (String, u64, Option<u64>, String, Option<u32>);
    let (mut source, rows): (Source, Vec<Row>) = match format {
        ArchiveFormat::Ipak => {
            let list = ipak::list(path)?;
            let rows = list
                .iter()
                .map(|e| {
                    (texture_name(e), 0, Some(e.stored.into()), "IPAK".to_owned(), Some(e.data_hash))
                })
                .collect();
            (Source::Ipak(list), rows)
        }
        ArchiveFormat::SoundBank => {
            let list = soundbank::list(path)?;
            let rows = list
                .iter()
                .zip(sound_names(path, &list))
                .map(|(e, name)| {
                    let codec = match e.format {
                        0 => "PCM".to_owned(),
                        8 => "FLAC".to_owned(),
                        n => format!("Codec {n}"),
                    };
                    let size = u64::from(e.size);
                    (name, size, Some(size), codec, Some(e.id))
                })
                .collect();
            (Source::Bank(list), rows)
        }
        _ => {
            let fast = FastFile::open(path)?;
            let rows = fast
                .items
                .iter()
                .map(|e| (e.display.clone(), e.size.unwrap_or(0), e.size, e.method().to_owned(), None))
                .collect();
            (Source::Fast(fast), rows)
        }
    };

    let mut entries = Vec::with_capacity(rows.len());
    let mut index = HashMap::with_capacity(rows.len());
    for (i, (name, size, packed, method, hash)) in rows.into_iter().enumerate() {
        let unique = unrepeated(name, &index);
        let entry = make_entry(&unique, false, size, packed, None, false, Some(method), hash)?;
        index.insert(entry.path.to_lowercase(), i);
        entries.push(ArchiveEntry { ratio: None, ..entry });
    }
    if let Source::Fast(f) = &mut source {
        // Dois itens com o mesmo caminho saem em arquivos separados, com os nomes da lista.
        f.items.iter_mut().zip(&entries).for_each(|(item, e)| item.display.clone_from(&e.path));
    }
    let catalog = Arc::new(Catalog { path: path.to_path_buf(), stamp, source, entries, index });
    *current = Some(catalog.clone());
    Ok(catalog)
}

pub fn list(path: &Path, format: ArchiveFormat) -> Result<ArchiveListing, RustyRarError> {
    let c = open(path, format)?;
    let mut listing = build_listing(path, format, c.entries.clone())?;
    if let Source::Fast(f) = &c.source {
        listing.format_label = format!("FF · {}", f.game_name());
    } else if let Some(ext) = path.extension().and_then(|e| e.to_str()) {
        listing.format_label = ext.to_uppercase();
    }
    Ok(listing)
}

impl Catalog {
    fn read(&self, i: usize, cancel: &CancelToken) -> Result<Vec<u8>, RustyRarError> {
        Ok(match &self.source {
            Source::Ipak(l) => ipak::read(&self.path, &l[i])?,
            Source::Bank(l) => soundbank::read(&self.path, &l[i])?,
            Source::Fast(f) => f.read(i, cancel)?,
        })
    }
}

pub fn read(path: &Path, format: ArchiveFormat, entry: &str) -> Result<Vec<u8>, RustyRarError> {
    let c = open(path, format)?;
    let i = c
        .index
        .get(&entry.replace('\\', "/").to_lowercase())
        .ok_or_else(|| RustyRarError::EntryNotFound(entry.to_owned()))?;
    c.read(*i, &CancelToken::new())
}

pub fn extract(
    path: &Path,
    format: ArchiveFormat,
    dest: &Path,
    selected: &[String],
    overwrite: bool,
    tracker: &ProgressTracker,
    cancel: &CancelToken,
) -> Result<OperationSummary, RustyRarError> {
    let c = open(path, format)?;
    fs::create_dir_all(dest)?;
    let mut picked: Vec<usize> =
        (0..c.entries.len()).filter(|&i| matches_selection(&c.entries[i].path, selected)).collect();

    if let Source::Fast(f) = &c.source {
        f.extract(&picked, selected.is_empty(), dest, overwrite, tracker, cancel)?;
    } else {
        // Uma pasta grande não pode parar no meio por causa de um arquivo que já existe.
        let names: Vec<&str> = picked.iter().map(|&i| c.entries[i].path.as_str()).collect();
        sanitize_extract_paths(dest, &names, overwrite)?;
        picked.sort_by_key(|&i| c.entries[i].compressed_size);
        tracker.set_totals(picked.len() as u64, picked.iter().filter_map(|&i| c.entries[i].compressed_size).sum());
        picked.par_iter().try_for_each(|&i| -> Result<(), RustyRarError> {
            cancel.check()?;
            let e = &c.entries[i];
            tracker.set_current_file(&e.path);
            let target = sanitize_extract_path(dest, &e.path)?;
            let data = c.read(i, cancel)?;
            if let Some(parent) = target.parent() {
                fs::create_dir_all(parent)?;
            }
            fs::write(target, data)?;
            tracker.inc_bytes(e.compressed_size.unwrap_or(0));
            tracker.inc_files(1);
            Ok(())
        })?;
    }
    tracker.finish();
    let snap = tracker.snapshot();
    Ok(OperationSummary {
        undecompiled: 0,
        output_path: dest.to_path_buf(),
        format,
        files_processed: snap.files_done,
        bytes_processed: snap.bytes_done,
        elapsed_ms: snap.elapsed_ms,
        average_speed_mb_s: snap.speed_mb_s,
    })
}

pub fn test(
    path: &Path,
    format: ArchiveFormat,
    tracker: &ProgressTracker,
    cancel: &CancelToken,
) -> Result<TestSummary, RustyRarError> {
    let c = open(path, format)?;
    if let Source::Fast(f) = &c.source {
        f.test(tracker, cancel)?;
    } else {
        tracker.set_totals(c.entries.len() as u64, 0);
        (0..c.entries.len()).into_par_iter().try_for_each(|i| -> Result<(), RustyRarError> {
            cancel.check()?;
            tracker.set_current_file(&c.entries[i].path);
            let data = c.read(i, cancel)?;
            if format == ArchiveFormat::SoundBank {
                codrar_formats::audio::decode(&data)?;
            }
            tracker.inc_bytes(data.len() as u64);
            tracker.inc_files(1);
            Ok(())
        })?;
    }
    tracker.finish();
    let snap = tracker.snapshot();
    Ok(TestSummary {
        archive_path: path.to_path_buf(),
        format,
        files_tested: snap.files_done,
        bytes_verified: snap.bytes_done,
        elapsed_ms: snap.elapsed_ms,
        ok: true,
    })
}

/// O lugar de um arquivo num .ff, a partir de uma pasta arrumada como a que o CODRAR extrai.
pub(crate) fn zone_path(game: codrar_formats::fastfile::Game, rel: &str) -> String {
    crate::formats::fastfile::zone_path(game, rel)
}

/// Se dá para saber que item de um .ff um arquivo de um projeto vira.
pub(crate) fn zone_fits(game: codrar_formats::fastfile::Game, rel: &str) -> bool {
    crate::formats::fastfile::zone_fits(game, rel)
}

/// Se uma observação só lembra de pôr a imagem também no outro pacote.
pub(crate) fn about_images(note: &str) -> bool {
    note.contains(tr("Insira o mesmo arquivo também", "Insert the same file into the"))
}

/// Diz por que um item não pode ser gravado de novo, se for o caso.
pub(crate) fn rewritable(path: &Path, format: ArchiveFormat, entry: &str) -> Result<(), RustyRarError> {
    let c = open(path, format)?;
    let i = c.index.get(&entry.to_lowercase()).ok_or_else(|| RustyRarError::EntryNotFound(entry.to_owned()))?;
    match &c.source {
        Source::Fast(f) => f.rewritable(*i),
        _ => Ok(()),
    }
}

pub(crate) fn home(path: &Path, format: ArchiveFormat, folder: &str, name: &str) -> Result<NewItem, RustyRarError> {
    match &open(path, format)?.source {
        Source::Fast(f) => f.home(folder, name),
        Source::Ipak(_) => Err(RustyRarError::Other(tr("Este tipo de pacote só guarda imagens.", "This type of package only holds images.").into())),
        Source::Bank(_) => Err(RustyRarError::Other(tr("Este tipo de pacote só guarda sons.", "This type of package only holds sounds.").into())),
    }
}

/// Monta em `job.out` o pacote com os arquivos novos.
pub(crate) fn change(job: &Job, format: ArchiveFormat) -> Result<Report, RustyRarError> {
    let c = open(job.path, format)?;
    match &c.source {
        Source::Ipak(list) => change_images(job, &c, list),
        Source::Bank(list) => replace_sounds(job, &c, list),
        Source::Fast(f) => f.change(job),
    }
}

/// Um modelo de um .ff, com as texturas dele.
pub(crate) fn scene(path: &Path, entry: &str) -> Result<crate::scene::Scene, RustyRarError> {
    let c = open(path, crate::detect_format(path)?)?;
    let i = c.index.get(&entry.to_lowercase()).ok_or_else(|| RustyRarError::EntryNotFound(entry.to_owned()))?;
    match &c.source {
        Source::Fast(f) => f.scene(*i),
        _ => crate::scene::not_a_model(),
    }
}

/// Um modelo de um .ff com as imagens dele inteiras.
pub fn carried(path: &Path, entry: &str) -> Result<super::fastfile::Carried, RustyRarError> {
    let c = open(path, ArchiveFormat::FastFile)?;
    let i = c.index.get(&entry.to_lowercase()).ok_or_else(|| RustyRarError::EntryNotFound(entry.to_owned()))?;
    match &c.source {
        Source::Fast(f) => f.carried(*i),
        _ => crate::scene::not_a_model(),
    }
}

pub(crate) fn colors(path: &Path) -> Result<crate::scene::Colors, RustyRarError> {
    super::fastfile::FastFile::open(path)?.colors()
}

/// Uma animação de um .ff e quem a mostra. `other` é outro .ff, de onde vêm os modelos.
pub(crate) fn show(path: &Path, entry: &str, wanted: Option<&crate::scene::Cast>, other: Option<&Path>) -> Result<crate::scene::Show, RustyRarError> {
    let c = open(path, ArchiveFormat::FastFile)?;
    let i = c.index.get(&entry.to_lowercase()).ok_or_else(|| RustyRarError::EntryNotFound(entry.to_owned()))?;
    let Source::Fast(f) = &c.source else { return Err(wrong()) };
    if let Some(p) = other {
        let h = house(p)?;
        if h.game() != f.game() {
            return Err(RustyRarError::Other(tr("Este .ff é de outro jogo.", "This .ff is from another game.").into()));
        }
        return f.show(*i, wanted, Some(&h));
    }
    let own = f.show(*i, wanted, None)?;
    if own.fits || wanted.is_some() {
        return Ok(own);
    }
    // Os corpos dos personagens costumam ficar nos pacotes dos mapas.
    let Some(zone) = crate::games::of(&pending::original(path)).or_else(|| crate::games::root(f.game())).map(|r| r.join("zone")) else { return Ok(own) };
    let folders: Vec<PathBuf> = fs::read_dir(&zone).into_iter().flatten().flatten().map(|e| e.path()).filter(|p| p.is_dir()).chain([zone]).chain(crate::library::loaded().iter().flat_map(|l| l.folders())).collect();
    for name in super::fastfile::houses(f.game(), &own.name) {
        let Some(p) = folders.iter().map(|d| d.join(name)).find(|p| p.is_file()) else { continue };
        if let Some(s) = house(&p).ok().and_then(|h| f.show(*i, None, Some(&h)).ok()).filter(|s| s.fits) {
            return Ok(s);
        }
    }
    Ok(own)
}

/// Os sons que um .ff cita.
pub(crate) fn sounds(path: &Path) -> Result<Vec<Sound>, RustyRarError> {
    let c = open(path, ArchiveFormat::FastFile)?;
    let Source::Fast(f) = &c.source else { return Err(wrong()) };
    f.sounds()
}

/// Monta em `job.out` um .ff com sons novos, ou com outros jeitos de tocar os que ele tem.
pub(crate) fn change_sounds(job: &Job, format: ArchiveFormat, new: &[NewSound], tunes: &[Tune]) -> Result<Report, RustyRarError> {
    let c = open(job.path, format)?;
    let Source::Fast(f) = &c.source else { return Err(RustyRarError::Other(tr("Só um .ff tem lista de sons.", "Only a .ff has a sound list.").into())) };
    if new.is_empty() { f.tune(job, tunes) } else { f.add_sounds(job, new) }
}

/// Monta em `job.out` um .ff que manda o jogo ler mais arquivos .ipak.
pub(crate) fn read_more(job: &Job, format: ArchiveFormat, paks: &[String]) -> Result<Report, RustyRarError> {
    let c = open(job.path, format)?;
    let Source::Fast(f) = &c.source else { return Err(wrong()) };
    f.read_more(job, paks)
}

/// Confere um .ff inteiro.
pub(crate) fn health(path: &Path, library: Option<&Library>, tracker: &ProgressTracker, cancel: &CancelToken) -> Result<Health, RustyRarError> {
    let c = open(path, crate::detect::detect_format(path)?)?;
    let Source::Fast(f) = &c.source else { return Err(RustyRarError::Other(tr("Só um .ff pode ser conferido.", "Only a .ff can be checked.").into())) };
    f.health(library, tracker, cancel)
}

pub(crate) use super::fastfile::read_model;

/// Monta em `job.out` um .ff com um modelo novo, feito de um .glb.
pub(crate) fn add_model(job: &Job, format: ArchiveFormat, m: &crate::NewModel) -> Result<Report, RustyRarError> {
    let c = open(job.path, format)?;
    let Source::Fast(f) = &c.source else { return Err(RustyRarError::Other(tr("Só um .ff recebe modelos novos.", "Only a .ff takes new models.").into())) };
    f.add_model(job, m)
}

/// Monta em `job.out` um .ff com itens de outro, e com tudo o que eles usam.
pub(crate) fn graft(job: &Job, format: ArchiveFormat, g: &Graft, existing: Existing) -> Result<Report, RustyRarError> {
    let c = open(job.path, format)?;
    let Source::Fast(f) = &c.source else { return Err(RustyRarError::Other(tr("Só um .ff recebe itens de outro .ff com tudo o que eles usam.", "Only a .ff takes items from another .ff with everything they use.").into())) };
    f.graft(job, g, existing)
}

/// O conteúdo de vários itens de um .ff, os que `pick` escolhe pelo caminho.
pub(crate) fn read_many(path: &Path, pick: &dyn Fn(&str) -> bool, tracker: &ProgressTracker, cancel: &CancelToken) -> Result<Vec<(String, Vec<u8>)>, RustyRarError> {
    let c = open(path, ArchiveFormat::FastFile)?;
    let Source::Fast(f) = &c.source else { return Err(wrong()) };
    let picked: Vec<usize> = (0..c.entries.len()).filter(|&i| pick(&c.entries[i].path)).collect();
    let data = f.read_many(&picked, tracker, cancel)?;
    Ok(data.into_iter().map(|(i, d)| (c.entries[i].path.clone(), d)).collect())
}

/// Monta em `job.out` o pacote com outros nomes nos itens dados.
pub(crate) fn rename(job: &Job, format: ArchiveFormat, pairs: &[(String, String)]) -> Result<Report, RustyRarError> {
    let c = open(job.path, format)?;
    let list = match &c.source {
        Source::Fast(f) => return f.rename(job, &c.entries.iter().map(|e| e.path.as_str()).collect::<Vec<_>>(), pairs),
        Source::Ipak(list) => list,
        Source::Bank(_) => return Err(wrong()),
    };
    let mut report = Report::default();
    let (mut items, mut leaving) = (Vec::new(), HashSet::new());
    for (from, to) in pairs {
        let i = *c.index.get(&from.to_lowercase()).ok_or_else(|| RustyRarError::EntryNotFound(from.clone()))?;
        let name = if extension(to) == "iwi" { to[..to.len() - 4].to_owned() } else { to.clone() };
        if list.iter().any(|e| e.name_hash == ipak::name_hash(&name)) {
            return Err(RustyRarError::Other(t!("Já existe um item com este nome: {to}.", "There is already an item with this name: {to}.")));
        }
        items.push(ipak::Insert { replace: None, name, hash: None, data: ipak::read(job.path, &list[i])? });
        leaving.insert(i);
    }
    ipak::change(job.path, job.out, &items, &leaving, &|done, total| {
        job.tracker.fraction(done, total);
        !job.cancel.is_cancelled()
    })
    .map_err(|e| if job.cancel.is_cancelled() { RustyRarError::Cancelled } else { e.into() })?;
    let new = ipak::list(job.out)?;
    let has = |x: &ipak::Insert| new.iter().any(|e| (e.name_hash, e.data_hash) == (ipak::name_hash(&x.name), ipak::data_hash(&x.data)));
    if new.len() != list.len() || !items.iter().all(has) {
        return Err(wrong());
    }
    report.note(tr(
        "O .ff que usa a imagem procura pelo nome dela. Mude o nome também no .ff, na pasta image, ou o jogo não acha a imagem.",
        "The .ff that uses the image looks for it by name. Rename it in the .ff as well, in the image folder, or the game will not find the image.",
    ));
    Ok(report)
}

fn wrong() -> RustyRarError {
    RustyRarError::Other(tr("O pacote novo não passou na conferência. O original não foi mudado.", "The new package did not pass the check. The original was not changed.").into())
}

/// O nome de uma imagem nova, o número dela se o nome não é conhecido, e a imagem que ela substitui.
fn image_name(job: &Job, item: &InputItem, lookup: &Lookup, list: &[ipak::Entry]) -> Result<(String, Option<u32>, Option<usize>), RustyRarError> {
    let place = job.place(item);
    let name = place[..place.len() - extension(&place).len() - 1].to_owned();
    // Uma imagem sem nome conhecido, vinda de outro IPAK, tem o número dela como nome.
    let number = name.len() == 8 && name.bytes().all(|b| matches!(b, b'0'..=b'9' | b'A'..=b'F'));
    let hash = if number { u32::from_str_radix(&name, 16).ok() } else { None };
    let mut old = lookup.find(job, item, job.folder.is_empty() && !job.exact, &stem)?;
    // E uma que a lista só conhece pelo número pode ter este nome.
    old = old.or_else(|| list.iter().position(|e| e.name_hash == hash.unwrap_or_else(|| ipak::name_hash(&name))));
    Ok((name, hash, old))
}

/// Os itens de um FF de onde vieram arquivos extraídos, que podem ter outro nome.
pub(crate) fn items_of(path: &Path, files: &[String]) -> Option<Vec<String>> {
    match &open(path, ArchiveFormat::FastFile).ok()?.source {
        Source::Fast(f) => f.items_of(files),
        _ => None,
    }
}

/// Os itens que os arquivos novos substituiriam. O que não puder entrar é explicado depois, por `change`.
pub(crate) fn existing(job: &Job, format: ArchiveFormat) -> Result<Found, RustyRarError> {
    let c = open(job.path, format)?;
    let mut lookup = Lookup::default();
    c.entries.iter().enumerate().for_each(|(i, e)| lookup.add(stem(&e.path), i));
    let mut found = Found::default();
    let old = |item: &InputItem| match &c.source {
        Source::Ipak(list) if is_picture(&extension(&item.archive_path)) => image_name(job, item, &lookup, list).map(|n| n.2),
        Source::Bank(_) => lookup.find(job, item, true, &stem),
        _ => Ok(None),
    };
    if let Source::Fast(f) = &c.source {
        return f.existing(job);
    }
    for (i, item) in job.items.iter().enumerate().filter(|x| !x.1.is_dir) {
        if let Some(o) = old(item)? {
            found.add(job, i, &c.entries[o].path);
        }
    }
    Ok(found)
}

fn change_images(job: &Job, c: &Catalog, list: &[ipak::Entry]) -> Result<Report, RustyRarError> {
    let mut report = Report::default();
    let mut lookup = Lookup::default();
    c.entries.iter().enumerate().for_each(|(i, e)| lookup.add(stem(&e.path), i));
    let mut items: Vec<ipak::Insert> = Vec::new();
    for item in job.files() {
        job.cancel.check()?;
        job.tracker.set_current_file(t!("Convertendo {}", "Converting {}", item.archive_path));
        if !is_picture(&extension(&item.archive_path)) {
            return Err(RustyRarError::Other(t!("{} não é uma imagem. Um IPAK só guarda imagens: insira .iwi, .dds, .png, .jpg, .tga ou .bmp.", "{} is not an image. An IPAK only holds images: insert .iwi, .dds, .png, .jpg, .tga or .bmp.", item.archive_path)));
        }
        let (mut name, hash, old) = image_name(job, item, &lookup, list)?;
        if old.is_none() {
            // Num FF as imagens ficam numa pasta, que não faz parte do nome delas.
            name = name.strip_prefix("images/").or(name.strip_prefix("image/")).map(str::to_owned).unwrap_or(name);
        }
        if let Some(i) = old {
            let e = &list[i];
            if let Some(known) = e.name.as_deref().or_else(|| names::image(e.name_hash)) {
                name = known.to_owned();
            }
            if list.iter().filter(|x| x.name_hash == e.name_hash).count() > 1 {
                report.note(t!("Este IPAK tem mais de uma versão de {name}. Só a que aparece como {} foi trocada.", "This IPAK has more than one version of {name}. Only the one listed as {} was replaced.", c.entries[i].path));
            }
        }
        if items.iter().any(|x| x.replace.is_some() && x.replace == old || old.is_none() && x.name.eq_ignore_ascii_case(&name)) {
            return Err(RustyRarError::Other(t!("Dois dos arquivos escolhidos entrariam como {name}.", "Two of the chosen files would be inserted as {name}.")));
        }
        let like = old.map(|i| ipak::read(job.path, &list[i])).transpose()?;
        let data = to_iwi(&item.archive_path, &fs::read(&item.disk_path)?, 27, like.as_deref())?;
        report.count(old.is_some());
        items.push(ipak::Insert { replace: old, name, hash, data });
    }
    let leaving: HashSet<usize> = (0..list.len()).filter(|&i| job.removes(&c.entries[i].path) && !items.iter().any(|x| x.replace == Some(i))).collect();
    report.removed = leaving.len() as u64;
    if !leaving.is_empty() {
        report.note(tr(
            "Os .ff que usam as imagens apagadas ainda citam cada uma. Sem elas, o jogo mostra uma textura padrão no lugar.",
            "The .ff files that use the deleted images still mention them. Without them, the game shows a default texture instead.",
        ));
    }
    if !items.is_empty() {
        report.note(tr(
        "No Black Ops II, o .ff que usa a imagem guarda o código de cada versão dela. Insira o mesmo arquivo também no .ff, ou o jogo continua procurando a versão antiga.",
        "In Black Ops II, the .ff that uses the image stores a code for each version of it. Insert the same file into the .ff as well, or the game keeps looking for the old version.",
        ));
    }
    job.tracker.set_current_file(tr("Gravando o pacote novo", "Writing the new package"));
    job.tracker.stage(0.1, 0.95);
    ipak::change(job.path, job.out, &items, &leaving, &|done, total| {
        job.tracker.fraction(done, total);
        !job.cancel.is_cancelled()
    })
    .map_err(|e| if job.cancel.is_cancelled() { RustyRarError::Cancelled } else { e.into() })?;
    job.tracker.set_current_file(tr("Conferindo o pacote novo", "Checking the new package"));
    job.tracker.stage(0.95, 1.0);
    let new: HashMap<(u32, u32), ipak::Entry> = ipak::list(job.out)?.into_iter().map(|e| ((e.name_hash, e.data_hash), e)).collect();
    let gone: Vec<usize> = items.iter().filter_map(|x| x.replace).collect();
    let stays = |i: &usize| !gone.contains(i) && !leaving.contains(i);
    if new.len() < (0..list.len()).filter(stays).map(|i| (list[i].name_hash, list[i].data_hash)).collect::<HashSet<_>>().len() || (0..list.len()).any(|i| stays(&i) && !new.contains_key(&(list[i].name_hash, list[i].data_hash))) {
        return Err(wrong());
    }
    for (n, x) in items.iter().enumerate() {
        let name = x.replace.map_or_else(|| x.hash.unwrap_or_else(|| ipak::name_hash(&x.name)), |i| list[i].name_hash);
        let e = new.get(&(name, ipak::data_hash(&x.data))).ok_or_else(wrong)?;
        if ipak::read(job.out, e)? != x.data {
            return Err(wrong());
        }
        job.tracker.fraction(n as u64 + 1, items.len() as u64);
    }
    Ok(report)
}

fn replace_sounds(job: &Job, c: &Catalog, list: &[soundbank::Entry]) -> Result<Report, RustyRarError> {
    use codrar_formats::audio;
    let mut report = Report::default();
    let mut lookup = Lookup::default();
    c.entries.iter().enumerate().for_each(|(i, e)| lookup.add(stem(&e.path), i));
    let mut sounds = HashMap::new();
    for item in job.files() {
        job.cancel.check()?;
        job.tracker.set_current_file(t!("Convertendo {}", "Converting {}", item.archive_path));
        let name = &item.archive_path;
        let data = fs::read(&item.disk_path)?;
        let Some(i) = lookup.find(job, item, true, &stem)? else {
            return Err(RustyRarError::Other(t!(
                "Este banco não tem um som chamado {name}. Bancos SABS e SABL só aceitam trocar sons que já existem, porque a lista de sons fica no .ff do jogo. Dê ao arquivo o nome do som que ele substitui.",
                "This bank has no sound named {name}. SABS and SABL banks only accept replacing sounds that already exist, because the sound list is in the game's .ff. Give the file the name of the sound it replaces."
            )));
        };
        let pcm = to_pcm(name, &data)?;
        if sounds.insert(i, pcm).is_some() {
            return Err(RustyRarError::Other(t!("Dois dos arquivos escolhidos entrariam como {}.", "Two of the chosen files would be inserted as {}.", c.entries[i].path)));
        }
        report.count(true);
    }
    // O .ff do jogo procura cada som pelo código: o que sai deixa silêncio no lugar.
    for i in (0..list.len()).filter(|&i| job.removes(&c.entries[i].path)) {
        if let std::collections::hash_map::Entry::Vacant(place) = sounds.entry(i) {
            let channels = list[i].channels.max(1).into();
            place.insert(audio::Pcm { rate: list[i].rate, channels, samples: vec![0; 480 * usize::from(channels)], codec: "" });
            report.removed += 1;
        }
    }
    if report.removed > 0 {
        report.note(tr(
            "A lista de sons fica no .ff do jogo, então os sons apagados continuam na lista do banco, trocados por silêncio.",
            "The sound list is in the game's .ff, so the deleted sounds stay in the bank's list, replaced by silence.",
        ));
    }
    let changed: Vec<usize> = sounds.keys().copied().collect();
    job.tracker.set_current_file(tr("Gravando o pacote novo", "Writing the new package"));
    job.tracker.stage(0.1, 0.95);
    soundbank::replace(job.path, job.out, sounds, &|done, total| {
        job.tracker.fraction(done, total);
        !job.cancel.is_cancelled()
    })
    .map_err(|e| if job.cancel.is_cancelled() { RustyRarError::Cancelled } else { e.into() })?;
    job.tracker.set_current_file(tr("Conferindo o pacote novo", "Checking the new package"));
    job.tracker.stage(0.95, 1.0);
    let new = soundbank::list(job.out)?;
    if new.len() != list.len() || list.iter().zip(&new).enumerate().any(|(i, (a, b))| a.id != b.id || a.size != b.size && !changed.contains(&i)) {
        return Err(wrong());
    }
    let loaded = job.path.extension().is_some_and(|e| e.eq_ignore_ascii_case("sabl"));
    for i in changed {
        audio::decode(&soundbank::read(job.out, &new[i])?)?.into_pcm()?;
        if loaded && new[i].size > list[i].size {
            report.note(t!(
                "{} ficou maior do que o som original. O .ff do jogo reserva a memória do original para os bancos .sabl, então o som pode não carregar. Se isso acontecer, use um som mais curto.",
                "{} is now larger than the original sound. The game's .ff reserves the memory of the original for .sabl banks, so the sound may not load. If that happens, use a shorter sound.",
                c.entries[i].path
            ));
        }
    }
    Ok(report)
}
