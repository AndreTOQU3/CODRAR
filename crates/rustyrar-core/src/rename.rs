//! Muda o nome de itens dentro de um pacote, e o dos próprios pacotes.
use std::collections::{HashMap, HashSet};
use std::fs::{self, File};
use std::io::{BufReader, BufWriter};
use std::path::{Path, PathBuf};

use codrar_formats::fastfile::{self as ff, Game};
use codrar_formats::lang::tr;
use codrar_formats::t;
use codrar_formats::zone::{NewName, Zone};

use crate::RustyRarError;
use crate::change::{Job, Report, Staged, beside, swap};
use crate::detect::detect_format;
use crate::formats::{InputItem, cod_fmt, sevenz_fmt, tar_fmt};
use crate::model::{ArchiveFormat, ExtractOptions, ExtractTarget};
use crate::pending;
use crate::progress::{CancelToken, ProgressTracker};
use crate::project::package_name;
use crate::security::normalize_archive_entry_path;
use crate::tools::TempDir;

fn refuse<T>(m: impl Into<String>) -> Result<T, RustyRarError> {
    Err(RustyRarError::Other(m.into()))
}

/// O caminho novo de um item, se ele ou a pasta dele está entre os que mudam.
fn moved(names: &[(String, String)], path: &str) -> Option<String> {
    names.iter().find_map(|(from, to)| {
        let rest = path.strip_prefix(from.as_str())?;
        (rest.is_empty() || rest.starts_with('/')).then(|| format!("{to}{rest}"))
    })
}

/// Monta em `job.out` o pacote com os itens de nome novo.
pub(crate) fn rename(job: &Job, format: ArchiveFormat, names: &[(String, String)]) -> Result<Report, RustyRarError> {
    let mut clean = Vec::new();
    for (from, to) in names {
        clean.push((from.trim_end_matches('/').to_owned(), normalize_archive_entry_path(to)?.trim_end_matches('/').to_owned()));
    }
    clean.retain(|(from, to)| from != to);
    let names = &clean;
    let listing = crate::list_archive(job.path, job.password)?;
    let all: HashSet<String> = listing.entries.iter().filter(|e| moved(names, &e.path).is_none()).map(|e| e.path.to_lowercase()).collect();
    let pairs: Vec<(String, String)> = listing.entries.iter().filter(|e| !e.is_dir).filter_map(|e| Some((e.path.clone(), moved(names, &e.path)?))).collect();
    let mut new = HashSet::new();
    for (_, to) in &pairs {
        if all.contains(&to.to_lowercase()) || !new.insert(to.to_lowercase()) {
            return refuse(t!("Já existe um item com este nome: {to}.", "There is already an item with this name: {to}."));
        }
    }
    if pairs.is_empty() && !matches!(format, ArchiveFormat::Zip) {
        return refuse(tr("Não há itens para renomear.", "There are no items to rename."));
    }
    job.tracker.set_current_file(tr("Renomeando", "Renaming"));
    let mut report = match format {
        ArchiveFormat::Zip => zip(job, names)?,
        ArchiveFormat::Ipak | ArchiveFormat::FastFile => cod_fmt::rename(job, format, &pairs)?,
        ArchiveFormat::SoundBank => return refuse(tr("Num banco de sons, o nome de cada som é um código que o .ff do jogo procura. Ele não pode mudar só aqui.", "In a sound bank, the name of each sound is a code that the game's .ff looks for. It cannot change only here.")),
        ArchiveFormat::SevenZ | ArchiveFormat::Tar | ArchiveFormat::TarGz | ArchiveFormat::TarZst => again(job, format, &pairs)?,
        _ => return refuse(tr("Este formato só pode ser lido.", "This format can only be read.")),
    };
    (report.added, report.removed, report.replaced) = (0, 0, pairs.len() as u64);
    Ok(report)
}

/// Num ZIP, o conteúdo é copiado como está, só com outro nome.
fn zip(job: &Job, names: &[(String, String)]) -> Result<Report, RustyRarError> {
    let mut src = zip::ZipArchive::new(BufReader::new(File::open(job.path)?))?;
    let mut writer = zip::ZipWriter::new(BufWriter::with_capacity(1 << 20, File::create(job.out)?));
    writer.set_raw_comment(src.comment().into())?;
    let total = src.len() as u64;
    for i in 0..src.len() {
        job.cancel.check()?;
        let e = src.by_index_raw(i)?;
        let name = e.name()?.replace('\\', "/");
        match moved(names, name.trim_end_matches('/')) {
            Some(to) => writer.raw_copy_file_rename(e, if name.ends_with('/') { to + "/" } else { to })?,
            None => writer.raw_copy_file(e)?,
        }
        job.tracker.fraction(i as u64 + 1, total);
    }
    writer.finish()?.into_inner().map_err(|e| e.into_error())?;
    Ok(Report::default())
}

/// Nos outros formatos, os itens saem e entram de novo com o nome novo.
fn again(job: &Job, format: ArchiveFormat, pairs: &[(String, String)]) -> Result<Report, RustyRarError> {
    let dir = TempDir::new()?;
    let options = ExtractOptions {
        archive_path: job.path.to_path_buf(),
        target: ExtractTarget::Custom(dir.path().to_path_buf()),
        selected_entries: pairs.iter().map(|p| p.0.clone()).collect(),
        password: job.password.map(str::to_owned),
        overwrite: true,
        convert: false,
        decompile: false,
    };
    crate::extract_archive(&options, 0, &ProgressTracker::noop("rename"), job.cancel)?;
    let mut items = Vec::new();
    for (from, to) in pairs {
        let disk_path = dir.path().join(from);
        items.push(InputItem { size: fs::metadata(&disk_path)?.len(), disk_path, archive_path: to.clone(), is_dir: false });
    }
    let remove: HashSet<String> = pairs.iter().map(|p| p.0.clone()).collect();
    let job = Job { path: job.path, items: &items, folder: "", exact: true, keep_text: true, skip: false, remove: &remove, stay: job.stay, password: job.password, out: job.out, tracker: job.tracker, cancel: job.cancel, game: None };
    if format == ArchiveFormat::SevenZ { sevenz_fmt::change(&job) } else { tar_fmt::change(&job, format) }
}

/// Os outros pacotes da mesma pasta que têm o mesmo nome, como o .ipak de um .ff.
pub fn companions(path: &Path) -> Vec<PathBuf> {
    let Some(stem) = path.file_stem() else { return Vec::new() };
    let near = |ext: &str| path.with_file_name(format!("{}.{ext}", stem.to_string_lossy()));
    ["ff", "ipak", "iwd"].iter().map(|e| near(e)).filter(|p| p != path && !p.extension().is_some_and(|e| path.extension().is_some_and(|x| x.eq_ignore_ascii_case(e))) && p.is_file()).collect()
}

/// Muda o nome de um pacote no disco. `name` não leva a extensão. Um .ff do BO2 é gravado de novo, porque o nome faz
/// parte da cifra dele.
pub fn rename_package(path: &Path, name: &str, tracker: &ProgressTracker, cancel: &CancelToken) -> Result<PathBuf, RustyRarError> {
    let path = std::path::absolute(path)?;
    let ext = path.extension().map(|e| e.to_string_lossy().into_owned()).unwrap_or_default();
    let to = path.with_file_name(if ext.is_empty() { name.to_owned() } else { format!("{name}.{ext}") });
    if to == path {
        return Ok(path);
    }
    let format = detect_format(&path)?;
    if format == ArchiveFormat::FastFile {
        package_name(name)?;
    } else if name.is_empty() || name.ends_with(['.', ' ']) || name.contains(['<', '>', ':', '"', '/', '\\', '|', '?', '*']) || name.contains(char::is_control) {
        return refuse(tr("O Windows não aceita este nome de arquivo.", "Windows does not accept this file name."));
    }
    if pending::version(&path).is_some() {
        return refuse(tr("Aplique ou descarte as alterações deste pacote antes de mudar o nome dele.", "Apply or discard this package's changes before renaming it."));
    }
    // Só mudar maiúsculas dá no mesmo arquivo.
    if to.exists() && !to.to_string_lossy().eq_ignore_ascii_case(&path.to_string_lossy()) {
        return refuse(t!("Já existe um arquivo chamado {}.", "There is already a file named {}.", to.file_name().unwrap_or_default().to_string_lossy()));
    }
    cod_fmt::close();
    if format == ArchiveFormat::FastFile && ff::detect(&path)? == Game::BlackOps2 {
        tracker.set_current_file(tr("Gravando o .ff com o nome novo", "Writing the .ff under the new name"));
        let staged = Staged::new(beside(&to, &format!(".codrar-{}", std::process::id())));
        let data = ff::inflate(&path, &|done, total| {
            tracker.fraction(done, total * 3);
            !cancel.is_cancelled()
        })?;
        let data = own_name(data, &path, name)?;
        let total = data.len() as u64;
        ff::write(Game::BlackOps2, name, &data, &staged.0, &|done| {
            tracker.fraction(total / 2 + done, total * 3 / 2);
            !cancel.is_cancelled()
        })?;
        cancel.check()?;
        swap(&to, &staged.0, false)?;
        // A cifra depende do nome, então o arquivo só vale depois de aberto com ele.
        if ff::inflate(&to, &|_, _| true).ok().as_ref() != Some(&data) {
            fs::remove_file(&to)?;
            return refuse(tr("O .ff com o nome novo não passou na conferência. O original não foi mudado.", "The .ff with the new name did not pass the check. The original was not changed."));
        }
        fs::remove_file(&path)?;
    } else {
        fs::rename(&path, &to)?;
    }
    tracker.finish();
    Ok(to)
}

/// A tabela de chaves de um FF do BO2 tem o nome dele, e muda junto.
pub(crate) fn own_name(data: Vec<u8>, path: &Path, name: &str) -> Result<Vec<u8>, RustyRarError> {
    let old = ff::zone_name(path).unwrap_or_else(|| path.file_stem().unwrap_or_default().to_string_lossy().into_owned());
    // O nome dentro da cifra tem no máximo 31 letras.
    let same = |n: &str| n == old || old.len() > 30 && n.starts_with(&old);
    if same(name) {
        return Ok(data);
    }
    let zone = Zone::parse(Game::BlackOps2, &data, &|_, _| true)?;
    let Some(index) = zone.assets.iter().position(|a| a.kind == "keyvaluepairs" && !a.reference && same(&a.name)) else { return Ok(data) };
    drop(zone);
    Ok(Zone::rename(Game::BlackOps2, &data, &[NewName { index, name: name.to_owned() }])?)
}

/// Os nomes novos dos recursos de um FF, a partir dos caminhos da lista.
pub(crate) fn zone_names(items: &[(&str, &str, &str, bool)], pairs: &[(String, String)]) -> Result<Vec<NewName>, RustyRarError> {
    let known: HashMap<&str, usize> = items.iter().enumerate().map(|(i, x)| (x.2, i)).collect();
    let mut out = Vec::new();
    for (from, to) in pairs {
        let index = *known.get(from.as_str()).ok_or_else(|| RustyRarError::EntryNotFound(from.clone()))?;
        let (kind, name, display, reference) = items[index];
        let shown = |p: &str| p.split_once('/').map(|x| (x.0.to_owned(), x.1.to_owned())).unwrap_or_default();
        let ((folder, old), (new_folder, mut new)) = (shown(display), shown(to));
        if folder != new_folder || new.is_empty() {
            return refuse(tr("Num .ff, a primeira pasta é o tipo do item. Ela não pode mudar.", "In a .ff, the first folder is the type of the item. It cannot change."));
        }
        let why = match kind {
            _ if reference => Some(tr("é só uma referência: o conteúdo está em outro pacote do jogo", "is only a reference: its content is in another game package")),
            "keyvaluepairs" => Some(tr("tem o nome do próprio .ff, e muda junto com ele", "has the name of the .ff itself, and changes with it")),
            "soundbank" => Some(tr("tem o nome dos arquivos .sabl e .sabs que o jogo abre", "has the name of the .sabl and .sabs files that the game opens")),
            _ if name.starts_with('*') => Some(tr("é gerado pelo jogo com um nome fixo", "is made by the game with a fixed name")),
            _ => None,
        };
        if let Some(why) = why {
            return refuse(format!("{display} {why}."));
        }
        // A lista completa o nome com uma extensão, que não existe dentro do .ff.
        if let Some(added) = old.strip_prefix(&cod_fmt::clean_name(name)).filter(|a| !a.is_empty()) {
            if new.len() > added.len() && new.is_char_boundary(new.len() - added.len()) && new[new.len() - added.len()..].eq_ignore_ascii_case(added) {
                new.truncate(new.len() - added.len());
            }
        }
        if name.contains('\\') && !name.contains('/') {
            new = new.replace('/', "\\");
        }
        out.push(NewName { index, name: new });
    }
    Ok(out)
}
