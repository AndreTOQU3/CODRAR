use sevenz_rust::{
    AesEncoderOptions, Password, SevenZArchiveEntry, SevenZMethod, SevenZMethodConfiguration,
    SevenZReader, SevenZWriter,
};
use std::collections::HashMap;
use std::fs::{self, File};
use std::io::{self, BufWriter, Read, Write};
use std::path::Path;

use codrar_formats::lang::tr;

use crate::change::{Job, Report};
use crate::formats::{InputItem, build_listing, collect_input_items, make_entry, matches_selection};
use crate::model::{
    ArchiveFormat, ArchiveListing, CompressionLevel, OperationSummary, TestSummary,
};
use crate::progress::{CancelToken, ProgressTracker, TrackedWriter};
use crate::security::{normalize_archive_entry_path, sanitize_extract_path};
use crate::RustyRarError;

pub fn list_7z(path: &Path, password: Option<&str>) -> Result<ArchiveListing, RustyRarError> {
    let pw = password.map(Password::from).unwrap_or_else(Password::empty);
    let reader = SevenZReader::open(path, pw).map_err(|e| map_7z_error(e, password.is_some()))?;
    let archive_encrypted = reader.archive().folders.iter().any(|fold| {
        fold.coders
            .iter()
            .any(|c| c.decompression_method_id() == [0x06, 0xf1, 0x07, 0x01])
    });
    let mut entries = Vec::with_capacity(reader.archive().files.len());

    for f in &reader.archive().files {
        if f.name().is_empty() {
            continue;
        }
        if let Ok(norm) = normalize_archive_entry_path(f.name()) {
            if norm.is_empty() {
                continue;
            }
            let modified = if f.has_last_modified_date {
                Some(format!("{:?}", f.last_modified_date))
            } else {
                None
            };
            entries.push(make_entry(
                &norm,
                f.is_directory(),
                f.size,
                None,
                modified,
                archive_encrypted && !f.is_directory(),
                Some("7z/LZMA2".to_owned()),
                if f.has_crc { Some(f.crc as u32) } else { None },
            )?);
        }
    }

    build_listing(path, ArchiveFormat::SevenZ, entries)
}

pub fn create_7z(
    inputs: &[std::path::PathBuf],
    output_path: &Path,
    level: CompressionLevel,
    password: Option<&str>,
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

    let mut writer = SevenZWriter::create(output_path).map_err(|e| map_7z_error(e, false))?;
    let base_method = match level {
        CompressionLevel::Store => SevenZMethodConfiguration::new(SevenZMethod::COPY),
        _ => {
            let _preset = level.sevenz_level();
            SevenZMethodConfiguration::new(SevenZMethod::LZMA2)
        }
    };

    if let Some(pw) = password {
        writer.set_content_methods(vec![
            AesEncoderOptions::new(Password::from(pw)).into(),
            base_method,
        ]);
    } else {
        writer.set_content_methods(vec![base_method]);
    }

    for item in items {
        cancel.check()?;
        tracker.set_current_file(&item.archive_path);
        let entry = SevenZArchiveEntry::from_path(&item.disk_path, item.archive_path.clone());
        if item.is_dir {
            writer
                .push_archive_entry::<File>(entry, None)
                .map_err(|e| map_7z_error(e, false))?;
        } else {
            let f = File::open(&item.disk_path)?;
            writer
                .push_archive_entry(entry, Some(f))
                .map_err(|e| map_7z_error(e, false))?;
            tracker.inc_bytes(item.size);
            tracker.inc_files(1);
        }
    }

    writer.finish()?;
    tracker.finish();
    let snap = tracker.snapshot();
    Ok(OperationSummary {
            undecompiled: 0,
        output_path: output_path.to_path_buf(),
        format: ArchiveFormat::SevenZ,
        files_processed: snap.files_done,
        bytes_processed: snap.bytes_done,
        elapsed_ms: snap.elapsed_ms,
        average_speed_mb_s: snap.speed_mb_s,
    })
}

pub fn extract_7z(
    archive_path: &Path,
    dest_dir: &Path,
    password: Option<&str>,
    selected: &[String],
    overwrite: bool,
    tracker: &ProgressTracker,
    cancel: &CancelToken,
) -> Result<OperationSummary, RustyRarError> {
    cancel.check()?;
    fs::create_dir_all(dest_dir)?;

    let pw = password.map(Password::from).unwrap_or_else(Password::empty);
    let mut reader =
        SevenZReader::open(archive_path, pw).map_err(|e| map_7z_error(e, password.is_some()))?;

    let picked = || {
        let wanted = |name: &str| normalize_archive_entry_path(name).is_ok_and(|n| matches_selection(&n, selected));
        reader.archive().files.iter().filter(move |f| !f.is_directory() && wanted(f.name()))
    };
    let (total_files, total_bytes) = (picked().count() as u64, picked().map(|f| f.size).sum());
    tracker.set_totals(total_files, total_bytes);

    let dest_owned = dest_dir.to_path_buf();
    let selected_owned = selected.to_vec();

    reader
        .for_each_entries(|entry, r| {
            if cancel.is_cancelled() {
                return Err(sevenz_rust::Error::other("operation cancelled"));
            }
            let raw_name = entry.name().to_owned();
            let norm = normalize_archive_entry_path(&raw_name)
                .map_err(|e| sevenz_rust::Error::other(e.to_string()))?;
            if norm.is_empty() || !matches_selection(&norm, &selected_owned) {
                if !entry.is_directory() {
                    io::copy(r, &mut io::sink())?;
                }
                return Ok(true);
            }

            let target = sanitize_extract_path(&dest_owned, &raw_name)
                .map_err(|e| sevenz_rust::Error::other(e.to_string()))?;
            tracker.set_current_file(&norm);

            if entry.is_directory() {
                fs::create_dir_all(&target)?;
                return Ok(true);
            }

            if let Some(parent) = target.parent() {
                fs::create_dir_all(parent)?;
            }
            if target.exists() && !overwrite {
                return Err(sevenz_rust::Error::other(format!(
                    "target exists: {}",
                    target.display()
                )));
            }

            let mut writer =
                TrackedWriter::new(BufWriter::new(File::create(&target)?), tracker, cancel);
            io::copy(r, &mut writer)?;
            writer.flush()?;
            tracker.inc_files(1);
            Ok(true)
        })
        .map_err(|e| {
            if cancel.is_cancelled() {
                RustyRarError::Cancelled
            } else {
                map_7z_error(e, password.is_some())
            }
        })?;

    tracker.finish();
    let snap = tracker.snapshot();
    Ok(OperationSummary {
            undecompiled: 0,
        output_path: dest_dir.to_path_buf(),
        format: ArchiveFormat::SevenZ,
        files_processed: snap.files_done,
        bytes_processed: snap.bytes_done,
        elapsed_ms: snap.elapsed_ms,
        average_speed_mb_s: snap.speed_mb_s,
    })
}

pub fn test_7z(
    archive_path: &Path,
    password: Option<&str>,
    tracker: &ProgressTracker,
    cancel: &CancelToken,
) -> Result<TestSummary, RustyRarError> {
    cancel.check()?;
    let pw = password.map(Password::from).unwrap_or_else(Password::empty);
    let mut reader =
        SevenZReader::open(archive_path, pw).map_err(|e| map_7z_error(e, password.is_some()))?;
    let mut tested = 0u64;
    let mut bytes = 0u64;

    reader
        .for_each_entries(|entry, r| {
            if cancel.is_cancelled() {
                return Err(sevenz_rust::Error::other("operation cancelled"));
            }
            let _ = normalize_archive_entry_path(entry.name())
                .map_err(|e| sevenz_rust::Error::other(e.to_string()))?;
            tracker.set_current_file(entry.name());
            if !entry.is_directory() {
                let mut sink = TrackedWriter::new(io::sink(), tracker, cancel);
                bytes = bytes.saturating_add(io::copy(r, &mut sink)?);
                tested += 1;
                tracker.inc_files(1);
            }
            Ok(true)
        })
        .map_err(|e| {
            if cancel.is_cancelled() {
                RustyRarError::Cancelled
            } else {
                map_7z_error(e, password.is_some())
            }
        })?;

    tracker.finish();
    Ok(TestSummary {
        archive_path: archive_path.to_path_buf(),
        format: ArchiveFormat::SevenZ,
        files_tested: tested,
        bytes_verified: bytes,
        elapsed_ms: tracker.elapsed().as_millis() as u64,
        ok: true,
    })
}

pub fn read_7z(
    archive_path: &Path,
    entry_path: &str,
    password: Option<&str>,
    max_bytes: usize,
) -> Result<(Vec<u8>, u64), RustyRarError> {
    let target_norm = normalize_archive_entry_path(entry_path)?;
    let pw = password.map(Password::from).unwrap_or_else(Password::empty);
    let mut reader =
        SevenZReader::open(archive_path, pw).map_err(|e| map_7z_error(e, password.is_some()))?;
    let mut found: Option<(Vec<u8>, u64)> = None;

    reader
        .for_each_entries(|entry, r| {
            if let Ok(norm) = normalize_archive_entry_path(entry.name()) {
                if norm == target_norm && !entry.is_directory() {
                    let mut buf = Vec::new();
                    r.take(max_bytes as u64 + 1).read_to_end(&mut buf)?;
                    found = Some((buf, entry.size));
                    return Ok(false);
                }
            }
            if !entry.is_directory() {
                io::copy(r, &mut io::sink())?;
            }
            Ok(true)
        })
        .map_err(|e| map_7z_error(e, password.is_some()))?;

    found.ok_or_else(|| RustyRarError::EntryNotFound(entry_path.to_owned()))
}

fn map_7z_error(err: sevenz_rust::Error, has_password: bool) -> RustyRarError {
    let msg = err.to_string();
    let lower = msg.to_ascii_lowercase();
    if lower.contains("password") || lower.contains("maybe bad password") {
        if has_password {
            RustyRarError::InvalidPassword
        } else {
            RustyRarError::PasswordRequired
        }
    } else if lower.contains("unsafe") || lower.contains("traversal") {
        RustyRarError::UnsafePath {
            entry: String::new(),
            reason: msg,
        }
    } else {
        RustyRarError::SevenZ(msg)
    }
}

/// Monta em `job.out` o 7z com os arquivos novos. O formato não deixa trocar um item só, então tudo é
/// comprimido de novo.
pub(crate) fn change(job: &Job) -> Result<Report, RustyRarError> {
    let mut report = Report::default();
    let has_password = job.password.is_some();
    let pw = job.password.map_or_else(Password::empty, Password::from);
    let fail = |e: sevenz_rust::Error| if job.cancel.is_cancelled() { RustyRarError::Cancelled } else { map_7z_error(e, has_password) };
    let mut reader = SevenZReader::open(job.path, pw).map_err(fail)?;
    let locked = reader.archive().folders.iter().any(|f| f.coders.iter().any(|c| c.decompression_method_id() == [0x06, 0xf1, 0x07, 0x01]));
    if locked && !has_password {
        return Err(RustyRarError::PasswordRequired);
    }
    let clean = |name: &str| name.replace('\\', "/").trim_end_matches('/').to_lowercase();
    let known: HashMap<String, String> = reader.archive().files.iter().map(|f| (clean(f.name()), f.name().to_owned())).collect();
    let fresh: HashMap<String, &InputItem> = job.files().map(|i| (clean(&job.place(i)), i)).collect();
    let count = reader.archive().files.len();
    let leaves = |name: &str| fresh.contains_key(&clean(name)) || job.removes(name);
    let gone = reader.archive().files.iter().filter(|f| leaves(f.name())).count();
    report.removed = reader.archive().files.iter().filter(|f| !f.is_directory && job.removes(f.name()) && !fresh.contains_key(&clean(f.name()))).count() as u64;
    let total: u64 = reader.archive().files.iter().map(|f| f.size).sum::<u64>() + fresh.values().map(|i| i.size).sum::<u64>();

    let mut writer = SevenZWriter::create(job.out).map_err(fail)?;
    let mut methods: Vec<SevenZMethodConfiguration> = vec![SevenZMethodConfiguration::new(SevenZMethod::LZMA2)];
    if let Some(pw) = job.password.filter(|_| locked) {
        methods.insert(0, AesEncoderOptions::new(Password::from(pw)).into());
    }
    writer.set_content_methods(methods);
    job.tracker.stage(0.0, 0.85);
    let mut done = 0;
    reader
        .for_each_entries(|e, r| {
            if job.cancel.is_cancelled() {
                return Err(sevenz_rust::Error::other("operation cancelled"));
            }
            if leaves(e.name()) {
                // Os itens de um bloco saem em sequência: o que sai do pacote também precisa ser lido.
                io::copy(r, &mut io::sink())?;
            } else {
                job.tracker.set_current_file(e.name());
                let entry = e.clone();
                let has_data = !entry.is_directory && entry.size > 0;
                writer.push_archive_entry(entry, has_data.then_some(r))?;
            }
            done += e.size;
            job.tracker.fraction(done, total);
            Ok(true)
        })
        .map_err(fail)?;
    for (key, item) in &fresh {
        job.cancel.check()?;
        job.tracker.set_current_file(&item.archive_path);
        let name = known.get(key).cloned().unwrap_or_else(|| job.place(item));
        let entry = SevenZArchiveEntry::from_path(&item.disk_path, name);
        writer.push_archive_entry(entry, if item.size > 0 { Some(File::open(&item.disk_path)?) } else { None }).map_err(fail)?;
        report.count(known.contains_key(key));
        done += item.size;
        job.tracker.fraction(done, total);
    }
    let mut folders = 0;
    for d in job.empty_folders().filter(|d| !known.contains_key(&clean(&job.place(d)))) {
        writer.push_archive_entry::<File>(SevenZArchiveEntry::from_path(&d.disk_path, job.place(d)), None).map_err(fail)?;
        folders += 1;
    }
    writer.finish()?;

    job.tracker.set_current_file(tr("Conferindo o pacote novo", "Checking the new package"));
    job.tracker.stage(0.85, 1.0);
    job.tracker.fraction(0, 1);
    test_7z(job.out, job.password, &ProgressTracker::noop("test"), job.cancel)?;
    let made = SevenZReader::open(job.out, job.password.map_or_else(Password::empty, Password::from)).map_err(fail)?.archive().files.len();
    if made != count - gone + fresh.len() + folders {
        return Err(RustyRarError::Other(tr("O pacote novo não passou na conferência. O original não foi mudado.", "The new package did not pass the check. The original was not changed.").into()));
    }
    Ok(report)
}
