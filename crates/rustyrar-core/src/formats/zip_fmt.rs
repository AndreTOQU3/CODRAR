use rayon::prelude::*;
use std::collections::{HashMap, HashSet};
use std::fs::{self, File};
use std::io::{self, BufReader, BufWriter, Read, Write};
use std::path::Path;
use zip::write::SimpleFileOptions;
use zip::{AesMode, CompressionMethod, ZipArchive, ZipWriter};

use codrar_formats::fastfile::Game;
use codrar_formats::lang::tr;
use codrar_formats::t;

use crate::change::{Found, Job, Report, extension, is_picture, is_sound, renamed, to_iwi, to_pcm};
use codrar_formats::sound;
use crate::formats::{InputItem, build_listing, collect_input_items, make_entry, matches_selection};
use crate::model::{
    ArchiveFormat, ArchiveListing, CompressionLevel, OperationSummary, TestSummary,
};
use crate::progress::{CancelToken, ProgressTracker, TrackedWriter};
use crate::security::{normalize_archive_entry_path, sanitize_extract_path};
use crate::RustyRarError;

pub fn list_zip(path: &Path) -> Result<ArchiveListing, RustyRarError> {
    let file = BufReader::new(File::open(path)?);
    let mut archive = ZipArchive::new(file)?;
    let mut entries = Vec::with_capacity(archive.len());

    for i in 0..archive.len() {
        // A leitura crua dá os metadados sem precisar da senha.
        let entry = archive.by_index_raw(i)?;
        let raw_name = entry.name()?.into_owned();
        let (is_dir, size, encrypted) = (entry.is_dir(), entry.size(), entry.encrypted());
        let compressed_size = Some(entry.compressed_size());
        let modified = format_zip_time(entry.last_modified());
        let method = Some(format!("{:?}", entry.compression()));
        let crc32 = Some(entry.crc32());
        drop(entry);

        if let Ok(norm) = normalize_archive_entry_path(&raw_name) {
            if norm.is_empty() {
                continue;
            }
            entries.push(make_entry(
                &norm,
                is_dir,
                size,
                compressed_size,
                modified,
                encrypted,
                method,
                crc32,
            )?);
        }
    }

    build_listing(path, ArchiveFormat::Zip, entries)
}

enum PreparedZipPayload {
    InMemory(Vec<u8>),
    StreamFromDisk,
}

struct PreparedZipEntry {
    archive_path: String,
    disk_path: std::path::PathBuf,
    is_dir: bool,
    payload: PreparedZipPayload,
}

/// Create a `.zip` archive with Rayon parallel file loading + optional AES-256 encryption.
pub fn create_zip(
    inputs: &[std::path::PathBuf],
    output_path: &Path,
    level: CompressionLevel,
    password: Option<&str>,
    threads: usize,
    tracker: &ProgressTracker,
    cancel: &CancelToken,
) -> Result<OperationSummary, RustyRarError> {
    cancel.check()?;
    if let Some(parent) = output_path.parent() {
        fs::create_dir_all(parent)?;
    }

    let (items, total_bytes) = collect_input_items(inputs)?;
    let file_count = items.iter().filter(|i| !i.is_dir).count() as u64;
    tracker.set_totals(file_count, total_bytes);

    let pool = build_rayon_pool(threads)?;
    const PARALLEL_READ_CAP: u64 = 16 * 1024 * 1024;
    let prepared: Vec<PreparedZipEntry> = pool.install(|| {
        items
            .par_iter()
            .map(|item| {
                cancel.check()?;
                if item.is_dir {
                    return Ok(PreparedZipEntry {
                        archive_path: item.archive_path.clone(),
                        disk_path: item.disk_path.clone(),
                        is_dir: true,
                        payload: PreparedZipPayload::StreamFromDisk,
                    });
                }
                if item.size <= PARALLEL_READ_CAP {
                    let data = fs::read(&item.disk_path)?;
                    Ok(PreparedZipEntry {
                        archive_path: item.archive_path.clone(),
                        disk_path: item.disk_path.clone(),
                        is_dir: false,
                        payload: PreparedZipPayload::InMemory(data),
                    })
                } else {
                    Ok(PreparedZipEntry {
                        archive_path: item.archive_path.clone(),
                        disk_path: item.disk_path.clone(),
                        is_dir: false,
                        payload: PreparedZipPayload::StreamFromDisk,
                    })
                }
            })
            .collect::<Result<Vec<_>, RustyRarError>>()
    })?;

    let out_file = BufWriter::with_capacity(1024 * 1024, File::create(output_path)?);
    let mut writer = ZipWriter::new(out_file);

    let base_options = if level == CompressionLevel::Store {
        SimpleFileOptions::default().compression_method(CompressionMethod::Stored)
    } else {
        SimpleFileOptions::default()
            .compression_method(CompressionMethod::Deflated)
            .compression_level(Some(level.zip_level()))
    };

    let file_options = if let Some(pw) = password {
        base_options.with_aes_encryption(AesMode::Aes256, pw)
    } else {
        base_options
    };

    for entry in prepared {
        cancel.check()?;
        tracker.set_current_file(&entry.archive_path);
        if entry.is_dir {
            writer.add_directory(&entry.archive_path, SimpleFileOptions::default())?;
            continue;
        }

        match entry.payload {
            PreparedZipPayload::InMemory(data) => {
                writer.start_file(&entry.archive_path, file_options)?;
                let mut tw = TrackedWriter::new(&mut writer, tracker, cancel);
                tw.write_all(&data)?;
                tracker.inc_files(1);
            }
            PreparedZipPayload::StreamFromDisk => {
                let opts = if fs::metadata(&entry.disk_path)?.len() > u32::MAX as u64 {
                    file_options.large_file(true)
                } else {
                    file_options
                };
                writer.start_file(&entry.archive_path, opts)?;
                let mut f = BufReader::with_capacity(1024 * 1024, File::open(&entry.disk_path)?);
                let mut tw = TrackedWriter::new(&mut writer, tracker, cancel);
                let mut buf = vec![0u8; 1024 * 1024];
                loop {
                    let n = f.read(&mut buf)?;
                    if n == 0 {
                        break;
                    }
                    tw.write_all(&buf[..n])?;
                }
                tracker.inc_files(1);
            }
        }
    }

    writer.finish()?;
    tracker.finish();
    let snap = tracker.snapshot();

    Ok(OperationSummary {
            undecompiled: 0,
        output_path: output_path.to_path_buf(),
        format: ArchiveFormat::Zip,
        files_processed: snap.files_done,
        bytes_processed: snap.bytes_done,
        elapsed_ms: snap.elapsed_ms,
        average_speed_mb_s: snap.speed_mb_s,
    })
}

/// Extract a `.zip` archive in parallel using Rayon worker-local `ZipArchive` handles,
/// enforcing Zip-Slip protection on every entry.
pub fn extract_zip(
    archive_path: &Path,
    dest_dir: &Path,
    password: Option<&str>,
    selected: &[String],
    overwrite: bool,
    threads: usize,
    tracker: &ProgressTracker,
    cancel: &CancelToken,
) -> Result<OperationSummary, RustyRarError> {
    cancel.check()?;
    fs::create_dir_all(dest_dir)?;

    let mut index_archive = ZipArchive::new(BufReader::new(File::open(archive_path)?))?;
    let mut file_indices: Vec<usize> = Vec::new();
    let mut total_bytes = 0u64;

    for i in 0..index_archive.len() {
        cancel.check()?;
        let mut need_decrypt = false;
        let basic = match index_archive.by_index(i) {
            Ok(e) => Some((e.name()?.into_owned(), e.is_dir(), e.size())),
            Err(zip::result::ZipError::UnsupportedArchive(_)) => {
                need_decrypt = true;
                None
            }
            Err(e) => return Err(e.into()),
        };

        let (raw_name, is_dir, size) = if need_decrypt {
            let pw = password.ok_or(RustyRarError::PasswordRequired)?;
            let e = index_archive
                .by_index_decrypt(i, pw.as_bytes())
                .map_err(map_zip_decrypt_error)?;
            (e.name()?.into_owned(), e.is_dir(), e.size())
        } else {
            basic.ok_or_else(|| RustyRarError::InvalidInput("missing zip entry metadata".to_owned()))?
        };

        let norm = normalize_archive_entry_path(&raw_name)?;
        if norm.is_empty() || !matches_selection(&norm, selected) {
            continue;
        }
        let target = sanitize_extract_path(dest_dir, &raw_name)?;
        if is_dir {
            fs::create_dir_all(&target)?;
        } else {
            if let Some(parent) = target.parent() {
                fs::create_dir_all(parent)?;
            }
            if target.exists() && !overwrite {
                return Err(RustyRarError::AlreadyExists(target.display().to_string()));
            }
            total_bytes = total_bytes.saturating_add(size);
            file_indices.push(i);
        }
    }

    tracker.set_totals(file_indices.len() as u64, total_bytes);

    let pool = build_rayon_pool(threads)?;
    let pw_owned = password.map(str::to_owned);

    pool.install(|| {
        file_indices
            .par_chunks(16)
            .try_for_each(|chunk| -> Result<(), RustyRarError> {
                let mut local_archive = ZipArchive::new(BufReader::with_capacity(
                    1024 * 1024,
                    File::open(archive_path)?,
                ))?;
                let mut copy_buf = vec![0u8; 1024 * 1024];
                for &idx in chunk {
                    cancel.check()?;
                    let mut entry = if let Some(pw) = pw_owned.as_deref() {
                        local_archive
                            .by_index_decrypt(idx, pw.as_bytes())
                            .map_err(map_zip_decrypt_error)?
                    } else {
                        match local_archive.by_index(idx) {
                            Ok(e) => e,
                            Err(zip::result::ZipError::UnsupportedArchive(_)) => {
                                return Err(RustyRarError::PasswordRequired);
                            }
                            Err(e) => return Err(e.into()),
                        }
                    };

                    let raw_name = entry.name()?.into_owned();
                    let target = sanitize_extract_path(dest_dir, &raw_name)?;
                    tracker.set_current_file(&raw_name);
                    if let Some(parent) = target.parent() {
                        fs::create_dir_all(parent)?;
                    }
                    let mut writer = TrackedWriter::new(
                        BufWriter::with_capacity(1024 * 1024, File::create(&target)?),
                        tracker,
                        cancel,
                    );
                    loop {
                        let n = entry.read(&mut copy_buf)?;
                        if n == 0 {
                            break;
                        }
                        writer.write_all(&copy_buf[..n])?;
                    }
                    writer.flush()?;
                    tracker.inc_files(1);
                }
                Ok(())
            })
    })?;

    tracker.finish();
    let snap = tracker.snapshot();
    Ok(OperationSummary {
            undecompiled: 0,
        output_path: dest_dir.to_path_buf(),
        format: ArchiveFormat::Zip,
        files_processed: snap.files_done,
        bytes_processed: snap.bytes_done,
        elapsed_ms: snap.elapsed_ms,
        average_speed_mb_s: snap.speed_mb_s,
    })
}

pub fn test_zip(
    archive_path: &Path,
    password: Option<&str>,
    tracker: &ProgressTracker,
    cancel: &CancelToken,
) -> Result<TestSummary, RustyRarError> {
    cancel.check()?;
    let mut archive = ZipArchive::new(BufReader::new(File::open(archive_path)?))?;
    let total_files = archive.len() as u64;
    tracker.set_totals(total_files, 0);
    let mut tested = 0u64;
    let mut bytes = 0u64;

    for i in 0..archive.len() {
        cancel.check()?;
        let mut entry = if let Some(pw) = password {
            archive
                .by_index_decrypt(i, pw.as_bytes())
                .map_err(map_zip_decrypt_error)?
        } else {
            match archive.by_index(i) {
                Ok(e) => e,
                Err(zip::result::ZipError::UnsupportedArchive(_)) => {
                    return Err(RustyRarError::PasswordRequired);
                }
                Err(e) => return Err(e.into()),
            }
        };
        let raw_name = entry.name()?.into_owned();
        let _ = normalize_archive_entry_path(&raw_name)?;
        tracker.set_current_file(&raw_name);
        if !entry.is_dir() {
            let mut sink = TrackedWriter::new(io::sink(), tracker, cancel);
            bytes = bytes.saturating_add(io::copy(&mut entry, &mut sink)?);
            tested += 1;
            tracker.inc_files(1);
        }
    }

    tracker.finish();
    Ok(TestSummary {
        archive_path: archive_path.to_path_buf(),
        format: ArchiveFormat::Zip,
        files_tested: tested,
        bytes_verified: bytes,
        elapsed_ms: tracker.elapsed().as_millis() as u64,
        ok: true,
    })
}

pub fn read_zip(
    archive_path: &Path,
    entry_path: &str,
    password: Option<&str>,
    max_bytes: usize,
) -> Result<(Vec<u8>, u64), RustyRarError> {
    let target_norm = normalize_archive_entry_path(entry_path)?;
    let mut archive = ZipArchive::new(BufReader::new(File::open(archive_path)?))?;

    for i in 0..archive.len() {
        let name_matches = matches!(
            archive.name_for_index(i),
            Some(Ok(n)) if normalize_archive_entry_path(n.as_ref()).is_ok_and(|norm| norm == target_norm)
        );
        if !name_matches {
            continue;
        }
        let entry = if let Some(pw) = password {
            archive
                .by_index_decrypt(i, pw.as_bytes())
                .map_err(map_zip_decrypt_error)?
        } else {
            match archive.by_index(i) {
                Ok(e) => e,
                Err(zip::result::ZipError::UnsupportedArchive(_)) => {
                    return Err(RustyRarError::PasswordRequired);
                }
                Err(e) => return Err(e.into()),
            }
        };

        if entry.is_dir() {
            return Err(RustyRarError::InvalidInput(
                "cannot preview a directory entry".to_owned(),
            ));
        }

        let total = entry.size();
        let mut buf = Vec::new();
        entry.take(max_bytes as u64 + 1).read_to_end(&mut buf)?;
        return Ok((buf, total));
    }

    Err(RustyRarError::EntryNotFound(entry_path.to_owned()))
}

fn map_zip_decrypt_error(err: zip::result::ZipError) -> RustyRarError {
    match err {
        zip::result::ZipError::InvalidPassword => RustyRarError::InvalidPassword,
        zip::result::ZipError::UnsupportedArchive(msg)
            if msg.to_ascii_lowercase().contains("password") =>
        {
            RustyRarError::PasswordRequired
        }
        other => other.into(),
    }
}

fn format_zip_time(dt: Option<zip::DateTime>) -> Option<String> {
    let dt = dt?;
    Some(format!(
        "{:04}-{:02}-{:02} {:02}:{:02}:{:02}",
        dt.year(),
        dt.month(),
        dt.day(),
        dt.hour(),
        dt.minute(),
        dt.second()
    ))
}

pub fn build_rayon_pool(threads: usize) -> Result<rayon::ThreadPool, RustyRarError> {
    let mut builder = rayon::ThreadPoolBuilder::new();
    if threads > 0 {
        builder = builder.num_threads(threads);
    }
    builder
        .build()
        .map_err(|e| RustyRarError::Other(format!("failed to initialize worker pool: {e}")))
}

/// Só os nomes, sem abrir cada entrada.
pub fn names(path: &Path) -> Result<Vec<String>, RustyRarError> {
    let archive = ZipArchive::new(BufReader::new(File::open(path)?))?;
    Ok((0..archive.len())
        .filter_map(|i| archive.name_for_index(i)?.ok().map(|n| n.into_owned()))
        .collect())
}

/// Data de um arquivo do disco, na hora local, como o ZIP guarda.
fn disk_time(path: &Path) -> Option<zip::DateTime> {
    use chrono::{Datelike, Timelike};
    let t: chrono::DateTime<chrono::Local> = fs::metadata(path).ok()?.modified().ok()?.into();
    zip::DateTime::from_date_and_time(t.year().try_into().ok()?, t.month() as u8, t.day() as u8, t.hour() as u8, t.minute() as u8, t.second() as u8).ok()
}

/// O nome com a extensão que o jogo usa, se o arquivo é uma imagem ou um som.
fn game_name(name: &str) -> Option<String> {
    renamed(name, is_picture, "iwi").or_else(|| renamed(name, is_sound, "wav"))
}

/// O caminho que um arquivo recebe no pacote.
fn new_name<T>(job: &Job, item: &InputItem, iwd: bool, known: &HashMap<String, T>) -> Result<String, RustyRarError> {
    let mut name = job.place(item);
    let ext = extension(&name);
    if iwd && !job.exact && !name.contains('/') {
        // Arquivo solto na raiz do IWD: vale o item com esse nome, em qualquer pasta. O jogo só procura imagens em
        // `images` e sons em `sound`.
        if is_picture(&ext) {
            name = format!("images/{name}");
        } else if is_sound(&ext) {
            name = format!("sound/{name}");
        }
        let wanted = name.rsplit('/').next().unwrap_or(&name).to_lowercase();
        let wanted = game_name(&wanted).unwrap_or(wanted);
        let mut same = known.keys().filter(|k| k.rsplit('/').next() == Some(wanted.as_str()));
        match (same.next(), same.next()) {
            (Some(_), Some(_)) if !known.contains_key(&name.to_lowercase()) => {
                return Err(RustyRarError::Other(t!(
                    "O pacote tem mais de um item chamado {wanted}. Abra a pasta do item certo e insira de novo.",
                    "The package has more than one item named {wanted}. Open the folder of the right one and insert again."
                )));
            }
            (Some(one), None) => name = format!("{}{}", &one[..one.len() - wanted.len()], item.archive_path),
            _ => {}
        }
    }
    Ok(name)
}

/// Os itens que os arquivos novos substituiriam.
pub(crate) fn existing(job: &Job, iwd: bool) -> Result<Found, RustyRarError> {
    let mut src = ZipArchive::new(BufReader::new(File::open(job.path)?))?;
    let mut known: HashMap<String, String> = HashMap::new();
    for i in 0..src.len() {
        let e = src.by_index_raw(i)?;
        if !e.is_dir() {
            let name = e.name()?.replace('\\', "/");
            known.entry(name.to_lowercase()).or_insert(name);
        }
    }
    let mut found = Found::default();
    for (i, item) in job.items.iter().enumerate().filter(|x| !x.1.is_dir) {
        let name = new_name(job, item, iwd, &known)?.to_lowercase();
        // No IWD, uma imagem entra como IWI, e um som como WAV.
        let own = game_name(&name).filter(|_| iwd);
        if let Some(old) = own.and_then(|n| known.get(&n)).or_else(|| known.get(&name)) {
            found.add(job, i, old);
        }
    }
    Ok(found)
}

fn is_script(name: &str) -> bool {
    matches!(extension(name).as_str(), "gsc" | "csc")
}

/// O jogo que vai tocar os sons de um IWD.
#[derive(Clone, Copy, PartialEq)]
enum Speaker {
    Waw,
    Bo1,
}

impl Speaker {
    fn of(head: &[u8]) -> Option<Self> {
        if sound::is_bo1(head) { Some(Self::Bo1) } else { head.starts_with(b"RIFF").then_some(Self::Waw) }
    }

    /// O som no formato do jogo, ou nada se ele já está nesse formato.
    fn convert(self, name: &str, data: &[u8], old: Option<sound::Shape>) -> Result<Option<Vec<u8>>, RustyRarError> {
        if self == Self::Waw && sound::is_waw(data) || self == Self::Bo1 && sound::is_bo1(data) {
            return Ok(None);
        }
        let pcm = to_pcm(name, data)?;
        let shape = old.unwrap_or(sound::Shape::new(&pcm, if self == Self::Waw { 44100 } else { 48000 }));
        let made = sound::Coded::new(pcm, shape)?;
        Ok(Some(if self == Self::Waw { made.waw(true) } else { made.bo1() }))
    }
}

/// Monta em `job.out` o ZIP com os arquivos novos. Os que não mudam são copiados como estão, sem
/// recomprimir. Num IWD, as imagens e os sons entram no formato do jogo.
pub(crate) fn change(job: &Job, iwd: bool) -> Result<Report, RustyRarError> {
    struct New {
        name: String,
        /// Conteúdo já convertido. Sem ele, vale o arquivo do disco.
        data: Option<Vec<u8>>,
        disk: std::path::PathBuf,
        old: Vec<usize>,
        stored: bool,
    }
    let mut report = Report::default();
    let mut src = ZipArchive::new(BufReader::new(File::open(job.path)?))?;
    let mut known: HashMap<String, Vec<usize>> = HashMap::new();
    let (mut locked, mut first_iwi, mut first_wav, mut scripts, mut kept_bytes, mut stored) = (None, None, None, Vec::new(), 0, Vec::new());
    // Extensões que o pacote guarda sempre sem compressão, como os sons que o jogo toca direto do IWD.
    let mut plain: HashMap<String, bool> = HashMap::new();
    for i in 0..src.len() {
        let e = src.by_index_raw(i)?;
        let name = e.name()?.replace('\\', "/").trim_end_matches('/').to_lowercase();
        if e.encrypted() && !e.is_dir() {
            locked.get_or_insert(i);
        }
        if name.ends_with(".iwi") {
            first_iwi.get_or_insert(i);
        } else if name.ends_with(".wav") {
            first_wav.get_or_insert(i);
        } else if is_script(&name) {
            scripts.push(i);
        }
        kept_bytes += e.compressed_size();
        stored.push(e.compression() == CompressionMethod::Stored && e.size() > 0);
        if e.size() > 0 {
            *plain.entry(extension(&name)).or_insert(true) &= stored[i];
        }
        known.entry(name).or_default().push(i);
    }
    // Um pacote com senha continua todo com a mesma senha.
    let password = match (locked, job.password) {
        (None, _) => None,
        (Some(_), None) => return Err(RustyRarError::PasswordRequired),
        (Some(i), Some(pw)) => {
            io::copy(&mut src.by_index_decrypt(i, pw.as_bytes()).map_err(map_zip_decrypt_error)?, &mut io::sink()).map_err(|_| RustyRarError::InvalidPassword)?;
            Some(pw)
        }
    };
    let head = |src: &mut ZipArchive<BufReader<File>>, i: usize, max: u64| -> Result<Vec<u8>, RustyRarError> {
        let mut out = Vec::new();
        match password {
            Some(pw) => src.by_index_decrypt(i, pw.as_bytes()).map_err(map_zip_decrypt_error)?.take(max).read_to_end(&mut out)?,
            None => src.by_index(i)?.take(max).read_to_end(&mut out)?,
        };
        Ok(out)
    };
    let version = match first_iwi.filter(|_| iwd) {
        Some(i) => codrar_formats::iwi::version(&head(&mut src, i, 4)?),
        None => match job.game {
            Some(Game::WorldAtWar) => Some(6),
            Some(Game::BlackOps) => Some(13),
            _ => None,
        },
    };

    // Os sons deste IWD dizem de que jogo ele é. Sem nenhum, valem as imagens.
    let speaker = match first_wav.filter(|_| iwd) {
        Some(i) => Speaker::of(&head(&mut src, i, 200)?),
        None => None,
    };
    let speaker = speaker.or(match version {
        Some(6) => Some(Speaker::Waw),
        Some(13) => Some(Speaker::Bo1),
        _ => None,
    });
    // Scripts em texto entram compilados num pacote que guarda os dele assim.
    let compiled = match scripts.first() {
        Some(&i) => crate::gsc::is_compiled(&head(&mut src, i, 16)?),
        None => false,
    };
    let mut sources: Vec<(usize, String, Vec<u8>)> = Vec::new();
    // Os que ficam em texto o jogo compila ao abrir, e no BO2 o limite dele vale também.
    let bo2 = version.map_or(job.game == Some(Game::BlackOps2), |v| v == 27);
    let mut texts: Vec<(String, Vec<u8>)> = Vec::new();

    let mut fresh: Vec<New> = Vec::new();
    for item in job.files() {
        job.cancel.check()?;
        let mut name = new_name(job, item, iwd, &known)?;
        let ext = extension(&name);
        let mut data = None;
        if iwd && is_picture(&ext) {
            let target = format!("{}.iwi", &name[..name.len() - ext.len() - 1]);
            let old = known.get(&target.to_lowercase()).map(|o| o[0]);
            let like = old.map(|i| head(&mut src, i, u64::MAX)).transpose()?;
            match like.as_deref().and_then(codrar_formats::iwi::version).or(version) {
                Some(v) => {
                    job.tracker.set_current_file(t!("Convertendo {}", "Converting {}", item.archive_path));
                    data = Some(to_iwi(&item.archive_path, &fs::read(&item.disk_path)?, v, like.as_deref())?);
                    name = target;
                }
                None if ext != "iwi" => report.note(t!("{} entrou como está: este IWD não tem imagens que digam para qual jogo converter.", "{} was inserted as it is: this IWD has no images to tell which game to convert it for.", item.archive_path)),
                None => {}
            }
        }
        if iwd && is_sound(&ext) {
            let target = renamed(&name, is_sound, "wav").unwrap_or_default();
            let old = match known.get(&target.to_lowercase()) {
                Some(o) => {
                    let size = src.by_index_raw(o[0])?.size() as usize;
                    Some((head(&mut src, o[0], 200)?, size))
                }
                None => None,
            };
            match old.as_ref().and_then(|o| Speaker::of(&o.0)).or(speaker) {
                Some(s) => {
                    job.tracker.set_current_file(t!("Convertendo {}", "Converting {}", item.archive_path));
                    data = s.convert(&item.archive_path, &fs::read(&item.disk_path)?, old.and_then(|(h, size)| sound::Shape::of(&h, size)))?;
                    name = target;
                }
                None => report.note(t!("{} entrou como está: este IWD não tem sons nem imagens que digam para qual jogo converter.", "{} was inserted as it is: this IWD has no sounds or images to tell which game to convert it for.", item.archive_path)),
            }
        }
        let old = known.get(&name.to_lowercase()).cloned().unwrap_or_default();
        if let Some(&i) = old.first() {
            // O nome continua com as maiúsculas que o jogo conhece.
            name = src.by_index_raw(i)?.name()?.into_owned();
        }
        if is_script(&name) {
            let was = match old.first() {
                Some(&i) => crate::gsc::is_compiled(&head(&mut src, i, 16)?),
                None => compiled,
            };
            let text = if was || bo2 { fs::read(&item.disk_path)? } else { Vec::new() };
            if crate::gsc::is_compiled(&text) {
                crate::gsc::fits(&name, &text)?;
            } else if was {
                sources.push((fresh.len(), name.replace('\\', "/"), text));
            } else if bo2 {
                texts.push((name.replace('\\', "/"), text));
            }
        }
        if fresh.iter().any(|n| n.name.eq_ignore_ascii_case(&name)) {
            return Err(RustyRarError::Other(t!("Dois dos arquivos escolhidos entrariam como {name}.", "Two of the chosen files would be inserted as {name}.")));
        }
        report.count(!old.is_empty());
        // Nos IWD dos jogos os sons nunca são comprimidos.
        let stored = old.first().map_or_else(|| plain.get(&extension(&name)).map_or(iwd && extension(&name) == "wav", |p| *p), |&i| stored[i]);
        fresh.push(New { name, data, disk: item.disk_path.clone(), old, stored });
    }
    crate::gsc::texts_fit(texts, job.cancel)?;
    if !sources.is_empty() {
        job.tracker.set_current_file(tr("Compilando os scripts", "Compiling the scripts"));
        let texts: Vec<(String, Vec<u8>)> = sources.iter_mut().map(|s| (std::mem::take(&mut s.1), std::mem::take(&mut s.2))).collect();
        for ((at, ..), made) in sources.iter().zip(crate::gsc::compile_all(&texts, job.cancel)?) {
            fresh[*at].data = Some(made);
        }
    }
    let size = |n: &New| n.data.as_ref().map_or_else(|| fs::metadata(&n.disk).map_or(0, |m| m.len()), |d| d.len() as u64);
    let total = kept_bytes + fresh.iter().map(size).sum::<u64>();

    let mut writer = ZipWriter::new(BufWriter::with_capacity(1 << 20, File::create(job.out)?));
    writer.set_raw_comment(src.comment().into())?;
    job.tracker.stage(0.0, 0.85);
    let mut done = 0;
    let put = |writer: &mut ZipWriter<BufWriter<File>>, n: &New| -> Result<(), RustyRarError> {
        job.tracker.set_current_file(&n.name);
        let mut options = SimpleFileOptions::default().large_file(size(n) >= u32::MAX.into());
        options = options.compression_method(if n.stored { CompressionMethod::Stored } else { CompressionMethod::Deflated });
        if let Some(t) = disk_time(&n.disk) {
            options = options.last_modified_time(t);
        }
        match password {
            Some(pw) => writer.start_file(&n.name, options.with_aes_encryption(AesMode::Aes256, pw))?,
            None => writer.start_file(&n.name, options)?,
        }
        let mut from: Box<dyn Read> = match &n.data {
            Some(d) => Box::new(d.as_slice()),
            None => Box::new(File::open(&n.disk)?),
        };
        let mut buffer = vec![0; 1 << 20];
        loop {
            job.cancel.check()?;
            let k = from.read(&mut buffer)?;
            if k == 0 {
                return Ok(());
            }
            writer.write_all(&buffer[..k])?;
        }
    };
    let mut leaving = HashSet::new();
    for i in 0..src.len() {
        if job.removes(&src.by_index_raw(i)?.name()?) {
            leaving.insert(i);
        }
    }
    let gone: HashMap<usize, usize> = fresh.iter().enumerate().flat_map(|(n, f)| f.old.iter().map(move |&i| (i, n))).collect();
    for i in 0..src.len() {
        job.cancel.check()?;
        match gone.get(&i) {
            // O novo ocupa o lugar do antigo na ordem do pacote.
            Some(&n) if fresh[n].old[0] == i => put(&mut writer, &fresh[n])?,
            Some(_) => {}
            None if leaving.contains(&i) => {
                report.removed += u64::from(!src.by_index_raw(i)?.is_dir());
            }
            None => {
                let e = src.by_index_raw(i)?;
                done += e.compressed_size();
                writer.raw_copy_file(e)?;
            }
        }
        job.tracker.fraction(done, total);
    }
    for n in fresh.iter().filter(|n| n.old.is_empty()) {
        put(&mut writer, n)?;
        done += size(n);
        job.tracker.fraction(done, total);
    }
    let mut folders = 0;
    for d in job.empty_folders() {
        let name = job.place(d);
        if !known.contains_key(&name.to_lowercase()) {
            writer.add_directory(name, SimpleFileOptions::default())?;
            folders += 1;
        }
    }
    writer.finish()?.into_inner().map_err(|e| e.into_error())?;

    // Confere a cópia: o que não mudou está idêntico, e o que entrou abre.
    job.tracker.set_current_file(tr("Conferindo o pacote novo", "Checking the new package"));
    job.tracker.stage(0.85, 1.0);
    let wrong = |name: &str| RustyRarError::Other(t!("O pacote novo não passou na conferência ({name}). O original não foi mudado.", "The new package did not pass the check ({name}). The original was not changed."));
    let mut new = ZipArchive::new(BufReader::new(File::open(job.out)?))?;
    leaving.retain(|i| !gone.contains_key(i));
    if new.len() != src.len() - gone.len() - leaving.len() + fresh.len() + folders {
        return Err(wrong("total"));
    }
    for i in (0..src.len()).filter(|i| !gone.contains_key(i) && !leaving.contains(i)) {
        let (name, facts) = {
            let a = src.by_index_raw(i)?;
            (a.name()?.into_owned(), (a.crc32(), a.size(), a.compressed_size(), a.encrypted()))
        };
        let j = new.index_for_name(&name).ok_or_else(|| wrong(&name))?;
        let b = new.by_index_raw(j)?;
        // Nomes repetidos no original apontam para o último deles.
        if (b.crc32(), b.size(), b.compressed_size(), b.encrypted()) != facts && src.index_for_name(&name) == Some(i) {
            return Err(wrong(&name));
        }
    }
    for (k, n) in fresh.iter().enumerate() {
        job.cancel.check()?;
        let i = new.index_for_name(&n.name).ok_or_else(|| wrong(&n.name))?;
        let read = match password {
            Some(pw) => io::copy(&mut new.by_index_decrypt(i, pw.as_bytes()).map_err(map_zip_decrypt_error)?, &mut io::sink())?,
            None => io::copy(&mut new.by_index(i)?, &mut io::sink())?,
        };
        if read != size(n) {
            return Err(wrong(&n.name));
        }
        job.tracker.fraction(k as u64 + 1, fresh.len() as u64);
    }
    Ok(report)
}
