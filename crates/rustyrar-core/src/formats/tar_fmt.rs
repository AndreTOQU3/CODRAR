use flate2::Compression;
use flate2::read::GzDecoder;
use flate2::write::GzEncoder;
use std::collections::{HashMap, HashSet};
use std::fs::{self, File};
use std::io::{self, BufReader, BufWriter, Read, Write};
use std::path::Path;
use tar::{Archive, Builder, EntryType};

use codrar_formats::lang::tr;

use crate::change::{Job, Report};
use crate::formats::{InputItem, build_listing, collect_input_items, format_unix_timestamp, make_entry, matches_selection};
use crate::model::{
    ArchiveEntry, ArchiveFormat, ArchiveListing, CompressionLevel, OperationSummary,
    TestSummary,
};
use crate::progress::{CancelToken, ProgressTracker, SourceReader, TrackedReader, TrackedWriter};
use crate::security::{normalize_archive_entry_path, sanitize_extract_path};
use crate::RustyRarError;

pub fn list_tar(path: &Path, format: ArchiveFormat) -> Result<ArchiveListing, RustyRarError> {
    let entries = match format {
        ArchiveFormat::Tar => read_tar_entries(BufReader::new(File::open(path)?))?,
        ArchiveFormat::TarGz => read_tar_entries(GzDecoder::new(BufReader::new(File::open(path)?)))?,
        ArchiveFormat::TarZst => {
            let dec = zstd::stream::read::Decoder::new(BufReader::new(File::open(path)?))?;
            read_tar_entries(dec)?
        }
        ArchiveFormat::Gz => {
            let archive_size = fs::metadata(path)?.len();
            let inner_name = gzip_inner_name(path);
            let e = make_entry(
                &inner_name,
                false,
                archive_size,
                Some(archive_size),
                None,
                false,
                Some("GZip".to_owned()),
                None,
            )?;
            vec![e]
        }
        _ => return Err(RustyRarError::UnsupportedFormat(path.display().to_string())),
    };

    build_listing(path, format, entries)
}

fn read_tar_entries<R: Read>(reader: R) -> Result<Vec<ArchiveEntry>, RustyRarError> {
    let mut archive = Archive::new(reader);
    let mut out = Vec::new();

    for entry_res in archive.entries()? {
        let entry = entry_res?;
        let raw_path = entry.path()?.to_string_lossy().into_owned();
        if raw_path.is_empty() || raw_path == "." || raw_path == "./" {
            continue;
        }
        let header = entry.header();
        let kind = header.entry_type();
        let is_dir = kind.is_dir();
        let size = header.size().unwrap_or(0);
        let modified = header.mtime().ok().and_then(format_unix_timestamp);

        let norm = normalize_archive_entry_path(&raw_path)?;
        if norm.is_empty() {
            continue;
        }
        out.push(make_entry(
            &norm,
            is_dir,
            size,
            None,
            modified,
            false,
            Some("TAR".to_owned()),
            None,
        )?);
    }

    Ok(out)
}

pub fn create_tar_or_gz(
    inputs: &[std::path::PathBuf],
    output_path: &Path,
    format: ArchiveFormat,
    level: CompressionLevel,
    tracker: &ProgressTracker,
    cancel: &CancelToken,
) -> Result<OperationSummary, RustyRarError> {
    cancel.check()?;
    if let Some(parent) = output_path.parent() {
        fs::create_dir_all(parent)?;
    }

    match format {
        ArchiveFormat::Gz => {
            if inputs.len() != 1 || !inputs[0].is_file() {
                return Err(RustyRarError::InvalidInput(
                    "single-stream .gz requires exactly one input file (use .tar.gz for folders or multiple files)"
                        .to_owned(),
                ));
            }
            let src = &inputs[0];
            let total = fs::metadata(src)?.len();
            tracker.set_totals(1, total);
            tracker.set_current_file(src.file_name().unwrap_or_default().to_string_lossy());

            let out_file = BufWriter::new(File::create(output_path)?);
            let mut encoder = GzEncoder::new(out_file, Compression::new(level.gzip_level()));
            let mut reader = TrackedReader::new(BufReader::new(File::open(src)?), tracker, cancel);
            io::copy(&mut reader, &mut encoder)?;
            encoder.finish()?;
            tracker.inc_files(1);
            tracker.finish();

            let snap = tracker.snapshot();
            Ok(OperationSummary {
            undecompiled: 0,
                output_path: output_path.to_path_buf(),
                format,
                files_processed: 1,
                bytes_processed: total,
                elapsed_ms: snap.elapsed_ms,
                average_speed_mb_s: snap.speed_mb_s,
            })
        }
        ArchiveFormat::Tar | ArchiveFormat::TarGz => {
            let (items, total_bytes) = collect_input_items(inputs)?;
            let file_count = items.iter().filter(|i| !i.is_dir).count() as u64;
            tracker.set_totals(file_count, total_bytes);

            let out_file = BufWriter::new(File::create(output_path)?);
            if format == ArchiveFormat::TarGz {
                let encoder = GzEncoder::new(out_file, Compression::new(level.gzip_level()));
                let mut builder = Builder::new(encoder);
                write_tar_items(&mut builder, &items, tracker, cancel)?;
                let encoder = builder.into_inner()?;
                encoder.finish()?;
            } else {
                let mut builder = Builder::new(out_file);
                write_tar_items(&mut builder, &items, tracker, cancel)?;
                builder.finish()?;
            }

            tracker.finish();
            let snap = tracker.snapshot();
            Ok(OperationSummary {
            undecompiled: 0,
                output_path: output_path.to_path_buf(),
                format,
                files_processed: snap.files_done,
                bytes_processed: snap.bytes_done,
                elapsed_ms: snap.elapsed_ms,
                average_speed_mb_s: snap.speed_mb_s,
            })
        }
        _ => Err(RustyRarError::UnsupportedFormat(output_path.display().to_string())),
    }
}

pub fn write_tar_items<W: Write>(
    builder: &mut Builder<W>,
    items: &[crate::formats::InputItem],
    tracker: &ProgressTracker,
    cancel: &CancelToken,
) -> Result<(), RustyRarError> {
    for item in items {
        cancel.check()?;
        tracker.set_current_file(&item.archive_path);
        if item.is_dir {
            builder.append_dir(&item.archive_path, &item.disk_path)?;
        } else {
            let mut file = TrackedReader::new(File::open(&item.disk_path)?, tracker, cancel);
            let meta = fs::metadata(&item.disk_path)?;
            let mut header = tar::Header::new_gnu();
            header.set_metadata(&meta);
            header.set_size(meta.len());
            header.set_cksum();
            builder.append_data(&mut header, &item.archive_path, &mut file)?;
            tracker.inc_files(1);
        }
    }
    Ok(())
}

pub fn extract_tar(
    archive_path: &Path,
    dest_dir: &Path,
    format: ArchiveFormat,
    selected: &[String],
    overwrite: bool,
    tracker: &ProgressTracker,
    cancel: &CancelToken,
) -> Result<OperationSummary, RustyRarError> {
    cancel.check()?;
    fs::create_dir_all(dest_dir)?;

    match format {
        ArchiveFormat::Gz => {
            let out_name = gzip_inner_name(archive_path);
            let target = sanitize_extract_path(dest_dir, &out_name)?;
            if target.exists() && !overwrite {
                return Err(RustyRarError::AlreadyExists(target.display().to_string()));
            }
            if let Some(parent) = target.parent() {
                fs::create_dir_all(parent)?;
            }
            tracker.set_totals(1, 0);
            tracker.set_current_file(&out_name);
            let mut decoder = GzDecoder::new(BufReader::new(SourceReader::open(archive_path, tracker)?));
            let mut out = TrackedWriter::new(BufWriter::new(File::create(&target)?), tracker, cancel);
            io::copy(&mut decoder, &mut out)?;
            out.flush()?;
            tracker.inc_files(1);
            tracker.finish();
            let snap = tracker.snapshot();
            Ok(OperationSummary {
            undecompiled: 0,
                output_path: dest_dir.to_path_buf(),
                format,
                files_processed: 1,
                bytes_processed: snap.bytes_done,
                elapsed_ms: snap.elapsed_ms,
                average_speed_mb_s: snap.speed_mb_s,
            })
        }
        ArchiveFormat::Tar => extract_tar_stream(
            BufReader::new(SourceReader::open(archive_path, tracker)?),
            dest_dir,
            format,
            selected,
            overwrite,
            tracker,
            cancel,
        ),
        ArchiveFormat::TarGz => extract_tar_stream(
            GzDecoder::new(BufReader::new(SourceReader::open(archive_path, tracker)?)),
            dest_dir,
            format,
            selected,
            overwrite,
            tracker,
            cancel,
        ),
        ArchiveFormat::TarZst => {
            let dec = zstd::stream::read::Decoder::new(BufReader::new(SourceReader::open(archive_path, tracker)?))?;
            extract_tar_stream(dec, dest_dir, format, selected, overwrite, tracker, cancel)
        }
        _ => Err(RustyRarError::UnsupportedFormat(
            archive_path.display().to_string(),
        )),
    }
}

fn extract_tar_stream<R: Read>(
    reader: R,
    dest_dir: &Path,
    format: ArchiveFormat,
    selected: &[String],
    overwrite: bool,
    tracker: &ProgressTracker,
    cancel: &CancelToken,
) -> Result<OperationSummary, RustyRarError> {
    let mut archive = Archive::new(reader);
    for entry_res in archive.entries()? {
        cancel.check()?;
        let mut entry = entry_res?;
        let raw_path = entry.path()?.to_string_lossy().into_owned();
        if raw_path.is_empty() || raw_path == "." || raw_path == "./" {
            continue;
        }
        let kind = entry.header().entry_type();

        // Reject symlinks and hardlinks in untrusted archives to prevent Zip-Slip / link attacks.
        if kind == EntryType::Symlink || kind == EntryType::Link {
            if let Ok(Some(link_target)) = entry.link_name() {
                let link_str = link_target.to_string_lossy();
                if sanitize_extract_path(dest_dir, &link_str).is_err() {
                    return Err(RustyRarError::UnsafePath {
                        entry: raw_path,
                        reason: format!("symlink/hardlink target '{link_str}' escapes destination"),
                    });
                }
            }
            continue;
        }

        let norm = normalize_archive_entry_path(&raw_path)?;
        if norm.is_empty() || !matches_selection(&norm, selected) {
            continue;
        }

        let target = sanitize_extract_path(dest_dir, &raw_path)?;
        tracker.set_current_file(&norm);

        if kind.is_dir() {
            fs::create_dir_all(&target)?;
            continue;
        }

        if let Some(parent) = target.parent() {
            fs::create_dir_all(parent)?;
        }
        if target.exists() && !overwrite {
            return Err(RustyRarError::AlreadyExists(target.display().to_string()));
        }

        let mut writer = TrackedWriter::new(BufWriter::new(File::create(&target)?), tracker, cancel);
        io::copy(&mut entry, &mut writer)?;
        writer.flush()?;
        tracker.inc_files(1);
    }

    tracker.finish();
    let snap = tracker.snapshot();
    Ok(OperationSummary {
            undecompiled: 0,
        output_path: dest_dir.to_path_buf(),
        format,
        files_processed: snap.files_done,
        bytes_processed: snap.bytes_done,
        elapsed_ms: snap.elapsed_ms,
        average_speed_mb_s: snap.speed_mb_s,
    })
}

pub fn test_tar(
    archive_path: &Path,
    format: ArchiveFormat,
    tracker: &ProgressTracker,
    cancel: &CancelToken,
) -> Result<TestSummary, RustyRarError> {
    cancel.check()?;
    match format {
        ArchiveFormat::Gz => {
            let mut dec = GzDecoder::new(BufReader::new(SourceReader::open(archive_path, tracker)?));
            let mut sink = TrackedWriter::new(io::sink(), tracker, cancel);
            let bytes = io::copy(&mut dec, &mut sink)?;
            tracker.inc_files(1);
            tracker.finish();
            return Ok(TestSummary {
                archive_path: archive_path.to_path_buf(),
                format,
                files_tested: 1,
                bytes_verified: bytes,
                elapsed_ms: tracker.elapsed().as_millis() as u64,
                ok: true,
            });
        }
        ArchiveFormat::Tar => test_tar_stream(
            BufReader::new(SourceReader::open(archive_path, tracker)?),
            archive_path,
            format,
            tracker,
            cancel,
        ),
        ArchiveFormat::TarGz => test_tar_stream(
            GzDecoder::new(BufReader::new(SourceReader::open(archive_path, tracker)?)),
            archive_path,
            format,
            tracker,
            cancel,
        ),
        ArchiveFormat::TarZst => {
            let dec = zstd::stream::read::Decoder::new(BufReader::new(SourceReader::open(archive_path, tracker)?))?;
            test_tar_stream(dec, archive_path, format, tracker, cancel)
        }
        _ => Err(RustyRarError::UnsupportedFormat(
            archive_path.display().to_string(),
        )),
    }
}

fn test_tar_stream<R: Read>(
    reader: R,
    archive_path: &Path,
    format: ArchiveFormat,
    tracker: &ProgressTracker,
    cancel: &CancelToken,
) -> Result<TestSummary, RustyRarError> {
    let mut archive = Archive::new(reader);
    let mut files = 0u64;
    let mut bytes = 0u64;
    for entry_res in archive.entries()? {
        cancel.check()?;
        let mut entry = entry_res?;
        let raw_path = entry.path()?.to_string_lossy().into_owned();
        if raw_path.is_empty() || raw_path == "." || raw_path == "./" {
            continue;
        }
        let _ = normalize_archive_entry_path(&raw_path)?;
        tracker.set_current_file(&raw_path);
        if !entry.header().entry_type().is_dir() {
            let mut sink = TrackedWriter::new(io::sink(), tracker, cancel);
            bytes = bytes.saturating_add(io::copy(&mut entry, &mut sink)?);
            files += 1;
            tracker.inc_files(1);
        }
    }
    tracker.finish();
    Ok(TestSummary {
        archive_path: archive_path.to_path_buf(),
        format,
        files_tested: files,
        bytes_verified: bytes,
        elapsed_ms: tracker.elapsed().as_millis() as u64,
        ok: true,
    })
}

pub fn read_tar_or_gz(
    archive_path: &Path,
    format: ArchiveFormat,
    entry_path: &str,
    max_bytes: usize,
) -> Result<(Vec<u8>, u64), RustyRarError> {
    match format {
        ArchiveFormat::Gz => {
            let dec = GzDecoder::new(BufReader::new(File::open(archive_path)?));
            let mut buf = Vec::new();
            dec.take(max_bytes as u64 + 1).read_to_end(&mut buf)?;
            let total = buf.len() as u64;
            Ok((buf, total))
        }
        ArchiveFormat::Tar => read_tar_entry_preview(BufReader::new(File::open(archive_path)?), entry_path, max_bytes),
        ArchiveFormat::TarGz => read_tar_entry_preview(
            GzDecoder::new(BufReader::new(File::open(archive_path)?)),
            entry_path,
            max_bytes,
        ),
        ArchiveFormat::TarZst => {
            let dec = zstd::stream::read::Decoder::new(BufReader::new(File::open(archive_path)?))?;
            read_tar_entry_preview(dec, entry_path, max_bytes)
        }
        _ => Err(RustyRarError::UnsupportedFormat(
            archive_path.display().to_string(),
        )),
    }
}

fn read_tar_entry_preview<R: Read>(
    reader: R,
    target_path: &str,
    max_bytes: usize,
) -> Result<(Vec<u8>, u64), RustyRarError> {
    let target_norm = normalize_archive_entry_path(target_path)?;
    let mut archive = Archive::new(reader);
    for entry_res in archive.entries()? {
        let entry = entry_res?;
        let raw_path = entry.path()?.to_string_lossy().into_owned();
        if let Ok(norm) = normalize_archive_entry_path(&raw_path) {
            if norm == target_norm && !entry.header().entry_type().is_dir() {
                let total = entry.header().size().unwrap_or(0);
                let mut buf = Vec::new();
                entry.take(max_bytes as u64 + 1).read_to_end(&mut buf)?;
                return Ok((buf, total));
            }
        }
    }
    Err(RustyRarError::EntryNotFound(target_path.to_owned()))
}

fn gzip_inner_name(path: &Path) -> String {
    let name = path
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("output");
    if let Some(stripped) = name.strip_suffix(".gz") {
        stripped.to_owned()
    } else {
        format!("{name}.out")
    }
}

/// Monta em `job.out` o TAR com os arquivos novos, com a mesma compressão.
pub(crate) fn change(job: &Job, format: ArchiveFormat) -> Result<Report, RustyRarError> {
    let input = BufReader::new(SourceReader::open(job.path, job.tracker)?);
    let output = BufWriter::new(File::create(job.out)?);
    job.tracker.stage(0.0, 0.7);
    let (report, expected) = match format {
        ArchiveFormat::TarGz => {
            let mut b = Builder::new(GzEncoder::new(output, Compression::default()));
            let r = rebuild(job, GzDecoder::new(input), &mut b)?;
            b.into_inner()?.finish()?.flush()?;
            r
        }
        ArchiveFormat::TarZst => {
            let mut b = Builder::new(zstd::stream::write::Encoder::new(output, 0)?);
            let r = rebuild(job, zstd::stream::read::Decoder::new(input)?, &mut b)?;
            b.into_inner()?.finish()?.flush()?;
            r
        }
        _ => {
            let mut b = Builder::new(output);
            let r = rebuild(job, input, &mut b)?;
            b.into_inner()?.flush()?;
            r
        }
    };
    job.tracker.set_current_file(tr("Conferindo o pacote novo", "Checking the new package"));
    job.tracker.stage(0.9, 1.0);
    job.tracker.fraction(0, 1);
    test_tar(job.out, format, &ProgressTracker::noop("test"), job.cancel)?;
    let made = list_tar(job.out, format)?.entries.iter().filter(|e| !e.is_dir).count();
    if made != expected {
        return Err(RustyRarError::Other(tr("O pacote novo não passou na conferência. O original não foi mudado.", "The new package did not pass the check. The original was not changed.").into()));
    }
    Ok(report)
}

/// Copia os itens que ficam e acrescenta os novos. Devolve também quantos arquivos o resultado tem.
fn rebuild<R: Read, W: Write>(job: &Job, input: R, out: &mut Builder<W>) -> Result<(Report, usize), RustyRarError> {
    let mut report = Report::default();
    let clean = |name: &str| name.replace('\\', "/").trim_start_matches("./").trim_end_matches('/').to_owned();
    let fresh: HashMap<String, &InputItem> = job.files().map(|i| (clean(&job.place(i)), i)).collect();
    let (mut replaced, mut folders, mut files) = (HashSet::new(), HashSet::new(), 0);
    let mut archive = Archive::new(input);
    for entry in archive.entries()? {
        job.cancel.check()?;
        let mut entry = entry?;
        let path = entry.path()?.into_owned();
        let name = clean(&path.to_string_lossy());
        if fresh.contains_key(&name) && !entry.header().entry_type().is_dir() {
            replaced.insert(name);
            continue;
        }
        if job.removes(&name) {
            report.removed += u64::from(!entry.header().entry_type().is_dir());
            continue;
        }
        job.tracker.set_current_file(&name);
        let mut header = entry.header().clone();
        let kind = header.entry_type();
        if let (true, Some(target)) = (kind.is_symlink() || kind.is_hard_link(), entry.link_name()?) {
            out.append_link(&mut header, &path, target)?;
            files += 1;
            continue;
        }
        if kind.is_dir() {
            folders.insert(name);
        } else {
            files += 1;
        }
        if kind.is_gnu_sparse() {
            header.set_entry_type(tar::EntryType::Regular);
        }
        header.set_size(if kind.is_dir() { 0 } else { entry.size() });
        out.append_data(&mut header, &path, &mut entry)?;
    }
    job.tracker.stage(0.7, 0.9);
    let (total, mut done) = (fresh.values().map(|i| i.size).sum::<u64>(), 0);
    for (name, item) in &fresh {
        job.cancel.check()?;
        job.tracker.set_current_file(&item.archive_path);
        let mut header = tar::Header::new_gnu();
        header.set_metadata(&fs::metadata(&item.disk_path)?);
        header.set_size(item.size);
        out.append_data(&mut header, job.place(item), BufReader::new(File::open(&item.disk_path)?).take(item.size))?;
        report.count(replaced.contains(name));
        files += 1;
        done += item.size;
        job.tracker.fraction(done, total);
    }
    for d in job.empty_folders().filter(|d| !folders.contains(&clean(&job.place(d)))) {
        out.append_dir(job.place(d), &d.disk_path)?;
    }
    Ok((report, files))
}
