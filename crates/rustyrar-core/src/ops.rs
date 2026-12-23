use codrar_formats::lang::tr;
use codrar_formats::t;
use std::path::{Path, PathBuf};

use crate::detect::{archive_folder_stem, detect_format};
use crate::formats::{cod_fmt, rar_fmt, sevenz_fmt, tar_fmt, zip_fmt, zstd_fmt};
use crate::model::{
    ArchiveFormat, ArchiveListing, CreateOptions, ExtractOptions, ExtractTarget, OperationSummary,
    PreviewContent, TestSummary,
};
use crate::pending;
use crate::progress::{CancelToken, ProgressTracker};
use crate::RustyRarError;

/// Inspect an archive's contents without extracting it to disk.
pub fn list_archive(
    archive_path: &Path,
    password: Option<&str>,
) -> Result<ArchiveListing, RustyRarError> {
    let live = pending::live(archive_path);
    let mut listing = list_file(&live, password)?;
    listing.archive_path = archive_path.to_path_buf();
    Ok(listing)
}

fn list_file(archive_path: &Path, password: Option<&str>) -> Result<ArchiveListing, RustyRarError> {
    let format = detect_format(archive_path)?;
    match format {
        ArchiveFormat::Zip => {
            let mut listing = zip_fmt::list_zip(archive_path)?;
            if archive_path.extension().is_some_and(|e| e.eq_ignore_ascii_case("iwd")) {
                listing.format_label = "IWD".to_owned();
            }
            Ok(listing)
        }
        ArchiveFormat::Ipak | ArchiveFormat::SoundBank | ArchiveFormat::FastFile => cod_fmt::list(archive_path, format),
        ArchiveFormat::SevenZ => sevenz_fmt::list_7z(archive_path, password),
        ArchiveFormat::Rar => rar_fmt::list_rar(archive_path, password),
        ArchiveFormat::Tar | ArchiveFormat::TarGz | ArchiveFormat::TarZst | ArchiveFormat::Gz => {
            tar_fmt::list_tar(archive_path, format)
        }
        ArchiveFormat::Zst => zstd_fmt::list_zst(archive_path),
    }
}

/// Resolve the effective output directory for `ExtractTarget`.
pub fn resolve_extract_destination(archive_path: &Path, target: &ExtractTarget) -> PathBuf {
    let parent = archive_path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    match target {
        ExtractTarget::Here => parent.to_path_buf(),
        ExtractTarget::ToFolder => parent.join(archive_folder_stem(archive_path)),
        ExtractTarget::Custom(path) => path.clone(),
    }
}

/// Extract an archive (full or selected entries) with Zip-Slip protection, progress tracking,
/// and cooperative cancellation.
pub fn extract_archive(
    opts: &ExtractOptions,
    threads: usize,
    tracker: &ProgressTracker,
    cancel: &CancelToken,
) -> Result<OperationSummary, RustyRarError> {
    let archive = pending::live(&opts.archive_path);
    let format = detect_format(&archive)?;
    let dest_dir = resolve_extract_destination(&opts.archive_path, &opts.target);
    let pw = opts.password.as_deref().filter(|s| !s.is_empty());

    if opts.convert || opts.decompile {
        return extract_converted(opts, &dest_dir, tracker, cancel);
    }
    match format {
        ArchiveFormat::Ipak | ArchiveFormat::SoundBank | ArchiveFormat::FastFile => cod_fmt::extract(
            &archive,
            format,
            &dest_dir,
            &opts.selected_entries,
            opts.overwrite,
            tracker,
            cancel,
        ),
        ArchiveFormat::Zip => zip_fmt::extract_zip(
            &archive,
            &dest_dir,
            pw,
            &opts.selected_entries,
            opts.overwrite,
            threads,
            tracker,
            cancel,
        ),
        ArchiveFormat::SevenZ => sevenz_fmt::extract_7z(
            &archive,
            &dest_dir,
            pw,
            &opts.selected_entries,
            opts.overwrite,
            tracker,
            cancel,
        ),
        ArchiveFormat::Rar => rar_fmt::extract_rar(
            &archive,
            &dest_dir,
            pw,
            &opts.selected_entries,
            opts.overwrite,
            tracker,
            cancel,
        ),
        ArchiveFormat::Tar | ArchiveFormat::TarGz | ArchiveFormat::TarZst | ArchiveFormat::Gz => {
            tar_fmt::extract_tar(
                &archive,
                &dest_dir,
                format,
                &opts.selected_entries,
                opts.overwrite,
                tracker,
                cancel,
            )
        }
        ArchiveFormat::Zst => zstd_fmt::extract_zst(
            &archive,
            &dest_dir,
            opts.overwrite,
            tracker,
            cancel,
        ),
    }
}

/// Create an archive (`.zip`, `.7z`, `.tar`, `.tar.gz`, `.tar.zst`, `.gz`, `.zst`) with optional
/// compression levels, multi-threading, and AES-256 encryption (`.zip` / `.7z`).
pub fn create_archive(
    opts: &CreateOptions,
    tracker: &ProgressTracker,
    cancel: &CancelToken,
) -> Result<OperationSummary, RustyRarError> {
    if !opts.format.supports_create() {
        return Err(RustyRarError::UnsupportedFormat(format!(
            "creating {} archives is not supported (RAR is extract-only)",
            opts.format.label()
        )));
    }
    let pw = opts.password.as_deref().filter(|s| !s.is_empty());
    if pw.is_some() && !opts.format.supports_encryption() {
        return Err(RustyRarError::InvalidInput(format!(
            "{} format does not support AES-256 encryption; choose ZIP or 7Z",
            opts.format.label()
        )));
    }

    // Um pacote criado por cima de outro não herda as mudanças que faltavam aplicar nele.
    create_file(opts, pw, tracker, cancel).inspect(|_| pending::set(&opts.output_path, None))
}

fn create_file(opts: &CreateOptions, pw: Option<&str>, tracker: &ProgressTracker, cancel: &CancelToken) -> Result<OperationSummary, RustyRarError> {
    match opts.format {
        ArchiveFormat::Zip => zip_fmt::create_zip(
            &opts.inputs,
            &opts.output_path,
            opts.level,
            pw,
            opts.threads,
            tracker,
            cancel,
        ),
        ArchiveFormat::SevenZ => sevenz_fmt::create_7z(
            &opts.inputs,
            &opts.output_path,
            opts.level,
            pw,
            tracker,
            cancel,
        ),
        ArchiveFormat::Tar | ArchiveFormat::TarGz | ArchiveFormat::Gz => tar_fmt::create_tar_or_gz(
            &opts.inputs,
            &opts.output_path,
            opts.format,
            opts.level,
            tracker,
            cancel,
        ),
        ArchiveFormat::Zst | ArchiveFormat::TarZst => zstd_fmt::create_zst(
            &opts.inputs,
            &opts.output_path,
            opts.format,
            opts.level,
            opts.threads,
            tracker,
            cancel,
        ),
        ArchiveFormat::Rar | ArchiveFormat::Ipak | ArchiveFormat::SoundBank | ArchiveFormat::FastFile => Err(RustyRarError::UnsupportedFormat(
            format!("criar {}", opts.format.label()),
        )),
    }
}

/// Verify archive readability, path safety, and decompression checksums without writing files.
pub fn test_archive(
    archive_path: &Path,
    password: Option<&str>,
    tracker: &ProgressTracker,
    cancel: &CancelToken,
) -> Result<TestSummary, RustyRarError> {
    let archive_path = &pending::live(archive_path);
    let format = detect_format(archive_path)?;
    let pw = password.filter(|s| !s.is_empty());
    match format {
        ArchiveFormat::Ipak | ArchiveFormat::SoundBank | ArchiveFormat::FastFile => cod_fmt::test(archive_path, format, tracker, cancel),
        ArchiveFormat::Zip => zip_fmt::test_zip(archive_path, pw, tracker, cancel),
        ArchiveFormat::SevenZ => sevenz_fmt::test_7z(archive_path, pw, tracker, cancel),
        ArchiveFormat::Rar => rar_fmt::test_rar(archive_path, pw, tracker, cancel),
        ArchiveFormat::Tar | ArchiveFormat::TarGz | ArchiveFormat::TarZst | ArchiveFormat::Gz => {
            tar_fmt::test_tar(archive_path, format, tracker, cancel)
        }
        ArchiveFormat::Zst => zstd_fmt::test_zst(archive_path, tracker, cancel),
    }
}

/// Lê uma entrada inteira, ou até `max_bytes`. Devolve os bytes e o tamanho total.
pub fn read_entry(
    archive_path: &Path,
    entry_path: &str,
    password: Option<&str>,
    max_bytes: usize,
) -> Result<(Vec<u8>, u64), RustyRarError> {
    let archive_path = &pending::live(archive_path);
    let format = detect_format(archive_path)?;
    let pw = password.filter(|s| !s.is_empty());
    match format {
        ArchiveFormat::Ipak | ArchiveFormat::SoundBank | ArchiveFormat::FastFile => {
            let data = cod_fmt::read(archive_path, format, entry_path)?;
            let total = data.len() as u64;
            Ok((data, total))
        }
        ArchiveFormat::Zip => zip_fmt::read_zip(archive_path, entry_path, pw, max_bytes),
        ArchiveFormat::SevenZ => sevenz_fmt::read_7z(archive_path, entry_path, pw, max_bytes),
        ArchiveFormat::Rar => rar_fmt::read_rar(archive_path, entry_path, pw),
        ArchiveFormat::Tar | ArchiveFormat::TarGz | ArchiveFormat::TarZst | ArchiveFormat::Gz => {
            tar_fmt::read_tar_or_gz(archive_path, format, entry_path, max_bytes)
        }
        ArchiveFormat::Zst => zstd_fmt::read_zst(archive_path, max_bytes),
    }
}

/// Read an archive entry into memory (bounded to preview caps) for in-app text/code/image preview.
pub fn preview_entry(
    archive_path: &Path,
    entry_path: &str,
    password: Option<&str>,
) -> Result<PreviewContent, RustyRarError> {
    let max = crate::preview::max_preview_bytes_for_entry(entry_path);
    let (data, total) = read_entry(archive_path, entry_path, password, max)?;
    Ok(crate::preview::build_preview(entry_path, &data, total))
}

/// Converte texturas do jogo para PNG e sons para WAV PCM. `None` se não for um desses formatos.
pub fn convert_media(data: &[u8]) -> Option<Result<(&'static str, Vec<u8>), RustyRarError>> {
    use codrar_formats::{audio, image};
    if image::is_image(data) {
        return Some(image::decode(data).map_err(RustyRarError::from).and_then(|i| Ok(("png", encode_png(&i)?))));
    }
    audio::is_audio(data).then(|| Ok(("wav", audio::decode(data)?.into_pcm()?.to_wav())))
}

pub fn encode_png(i: &codrar_formats::image::Image) -> Result<Vec<u8>, RustyRarError> {
    let fail = |e: png::EncodingError| RustyRarError::Other(format!("PNG: {e}"));
    let mut out = Vec::new();
    let mut enc = png::Encoder::new(&mut out, i.width as u32, i.height as u32);
    enc.set_color(png::ColorType::Rgba);
    enc.set_depth(png::BitDepth::Eight);
    let mut w = enc.write_header().map_err(fail)?;
    w.write_image_data(&i.rgba).map_err(fail)?;
    w.finish().map_err(fail)?;
    Ok(out)
}

/// Extrai para uma pasta temporária e grava no destino já convertido.
fn extract_converted(
    opts: &ExtractOptions,
    dest: &Path,
    tracker: &ProgressTracker,
    cancel: &CancelToken,
) -> Result<OperationSummary, RustyRarError> {
    use rayon::prelude::*;
    std::fs::create_dir_all(dest)?;
    // No mesmo disco do destino, para mover em vez de copiar.
    let staging = dest.join(format!(".codrar-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&staging);
    let run = || {
        let plain = ExtractOptions { target: ExtractTarget::Custom(staging.clone()), convert: false, decompile: false, ..opts.clone() };
        // A barra vai de 0 a 100% uma vez só: extrair ocupa a primeira parte, converter o resto.
        tracker.scope(0.0, 0.6);
        let mut summary = extract_archive(&plain, 0, tracker, cancel)?;
        tracker.scope(0.6, 1.0);
        tracker.fraction(0, 1);
        let files: Vec<PathBuf> = walkdir::WalkDir::new(&staging)
            .into_iter()
            .flatten()
            .filter(|f| f.file_type().is_file())
            .map(|f| f.into_path())
            .collect();
        let (mut media, mut scripts, mut headed, mut others) = (Vec::new(), Vec::new(), Vec::new(), Vec::new());
        for f in files {
            use std::io::Read;
            let mut head = Vec::with_capacity(4096);
            std::fs::File::open(&f)?.take(4096).read_to_end(&mut head)?;
            if opts.convert && (codrar_formats::image::is_image(&head) || codrar_formats::audio::is_audio(&head)) {
                media.push(f);
            } else if opts.decompile && crate::gsc::is_compiled(&head) {
                scripts.push(f);
            } else if opts.decompile && crate::gsc::without_header(&head).len() < head.len() {
                headed.push(f);
            } else {
                others.push(f);
            }
        }
        let total = (media.len() + scripts.len() + headed.len() + others.len()) as u64;
        let done = std::sync::atomic::AtomicU64::new(0);
        // `new` traz a extensão nova, se mudar, e o conteúdo. Sem ele, o arquivo só muda de pasta.
        let place = |f: &PathBuf, new: Option<(Option<&str>, Vec<u8>)>| -> Result<(), RustyRarError> {
            cancel.check()?;
            let mut target = dest.join(f.strip_prefix(&staging).unwrap_or(f));
            if let Some((Some(ext), _)) = &new {
                target.set_extension(ext);
            }
            if !opts.overwrite && target.exists() {
                return Err(RustyRarError::AlreadyExists(target.display().to_string()));
            }
            if let Some(parent) = target.parent() {
                std::fs::create_dir_all(parent)?;
            }
            match new {
                Some((_, data)) => std::fs::write(target, data)?,
                None => std::fs::rename(f, target)?,
            }
            tracker.fraction(done.fetch_add(1, std::sync::atomic::Ordering::Relaxed) + 1, total);
            Ok(())
        };
        // O que não puder ser convertido sai no formato original.
        media.par_iter().try_for_each(|f| {
            tracker.set_current_file(t!("Convertendo {}", "Converting {}", f.strip_prefix(&staging).unwrap_or(f).display()));
            place(f, convert_media(&std::fs::read(f)?).and_then(Result::ok).map(|(ext, data)| (Some(ext), data)))
        })?;
        for group in scripts.chunks(200) {
            tracker.set_current_file(tr("Descompilando os scripts", "Decompiling the scripts"));
            let client = |f: &PathBuf| f.extension().is_some_and(|e| e.eq_ignore_ascii_case("csc"));
            let data = group.iter().map(|f| Ok((client(f), std::fs::read(f)?))).collect::<Result<Vec<_>, RustyRarError>>()?;
            for (f, text) in group.iter().zip(crate::gsc::decompile_all(&data, cancel)?) {
                summary.undecompiled += u64::from(text.is_err());
                place(f, text.ok().map(|t| (None, t)))?;
            }
        }
        headed.iter().try_for_each(|f| place(f, Some((None, crate::gsc::without_header(&std::fs::read(f)?).to_vec()))))?;
        // Renomear em paralelo é bem mais lento no NTFS.
        others.iter().try_for_each(|f| place(f, None))?;
        tracker.finish();
        summary.output_path = dest.to_path_buf();
        Ok(summary)
    };
    let result = run();
    let _ = std::fs::remove_dir_all(&staging);
    result
}
