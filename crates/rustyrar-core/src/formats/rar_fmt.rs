//! RAR 1.3 a 7, só leitura, pela biblioteca `rars` (Apache-2.0). Ela não usa o código do UnRAR, cuja licença não
//! combina com a GPL do CODRAR.
use std::cell::{Cell, RefCell};
use std::fs::{self, File};
use std::io::{self, BufWriter, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::Duration;

use rars::filename::LegacyNameEncoding;
use rars::{Archive, ArchiveMember, ArchiveReadOptions, ArchiveReader, ErrorKind, ExtractionDecision};

use crate::RustyRarError;
use crate::formats::{build_listing, make_entry, matches_selection};
use crate::model::{ArchiveFormat, ArchiveListing, OperationSummary, TestSummary};
use crate::progress::{CancelToken, ProgressTracker};
use crate::security::{normalize_archive_entry_path, sanitize_extract_path};

struct Item {
    /// Nome como está no pacote, em UTF-8.
    raw: String,
    member: ArchiveMember,
}

impl Item {
    fn is_file(&self) -> bool {
        !self.member.meta.is_directory
    }

    /// Cópia de outro item do pacote, que o RAR 5 guarda só como referência (4: link físico, 5: cópia).
    fn copy_of(&self) -> Option<String> {
        let link = self.member.readable_redirection().filter(|l| matches!(l.redirection_type, 4 | 5))?;
        normalize_archive_entry_path(&String::from_utf8_lossy(&link.target_name)).ok()
    }

    /// Link simbólico ou junção: nunca é criado no disco.
    fn is_link(&self) -> bool {
        self.member.meta.is_redirection && self.copy_of().is_none()
    }
}

/// O pacote, com todos os volumes, e os itens dele na ordem.
struct Rar {
    volumes: Vec<Archive>,
    items: Vec<Item>,
}

fn options(password: Option<&str>) -> ArchiveReadOptions<'_> {
    // Num pacote sólido, pular um item exige descompactá-lo mesmo assim.
    ArchiveReadOptions::with_optional_password(password.map(str::as_bytes)).with_solid_skip_budget(u64::MAX)
}

fn open(path: &Path, password: Option<&str>) -> Result<Rar, RustyRarError> {
    let read = |p: &Path| ArchiveReader::read_path_with_options(p, options(password)).map_err(map_error);
    let mut volumes = vec![read(path)?];
    if volumes[0].is_volume() {
        // A partir de qualquer parte, abre o conjunto desde a primeira.
        let first = rars::volume_name::find_first(path).unwrap_or_else(|| path.to_path_buf());
        volumes = rars::volume_name::find_set(&first).iter().map(|p| read(p)).collect::<Result<_, _>>()?;
    }
    let encoding = rars::detect_volume_legacy_name_encoding(&volumes).unwrap_or(LegacyNameEncoding::Cp850);
    let members = match &volumes[..] {
        [one] => one.members().collect(),
        many => rars::volume_members(many).map_err(map_error)?,
    };
    let name = |m: &ArchiveMember| m.decoded_name(Some(encoding)).map_or_else(|_| m.meta.name_lossy(), |n| String::from_utf8_lossy(&n).into_owned());
    let items = members.into_iter().map(|member| Item { raw: name(&member), member }).collect();
    Ok(Rar { volumes, items })
}

pub fn list_rar(path: &Path, password: Option<&str>) -> Result<ArchiveListing, RustyRarError> {
    let mut entries = Vec::new();
    for item in open(path, password)?.items {
        let Ok(name) = normalize_archive_entry_path(&item.raw) else { continue };
        if name.is_empty() {
            continue;
        }
        let meta = &item.member.meta;
        let modified = meta
            .modification_time()
            .and_then(|t| chrono::DateTime::from_timestamp(t.unix_seconds(), 0))
            .map(|t| t.with_timezone(&chrono::Local).format("%Y-%m-%d %H:%M:%S").to_string());
        entries.push(make_entry(
            &name,
            meta.is_directory,
            meta.unpacked_size,
            None,
            modified,
            meta.is_encrypted,
            Some("RAR".to_owned()),
            item.member.crc32(),
        )?);
    }
    build_listing(path, ArchiveFormat::Rar, entries)
}

/// O que os destinos dos itens contam para a barra de progresso.
#[derive(Default)]
struct Counts {
    files: AtomicU64,
    bytes: AtomicU64,
}

enum Target {
    Nowhere,
    /// Arquivo provisório, que só ganha o nome final depois de conferido.
    Disk { out: Option<BufWriter<File>>, partial: PathBuf, path: PathBuf },
}

/// Destino de um item. A biblioteca só chama `flush` depois de conferir a soma do item inteiro.
struct Sink {
    target: Target,
    counts: Arc<Counts>,
    cancel: CancelToken,
    done: bool,
}

impl Write for Sink {
    fn write(&mut self, data: &[u8]) -> io::Result<usize> {
        self.cancel.check().map_err(io::Error::other)?;
        match &mut self.target {
            Target::Nowhere => {}
            Target::Disk { out, .. } => out.as_mut().ok_or(io::ErrorKind::BrokenPipe)?.write_all(data)?,
        }
        self.counts.bytes.fetch_add(data.len() as u64, Ordering::Relaxed);
        Ok(data.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        if self.done {
            return Ok(());
        }
        if let Target::Disk { out, partial, path } = &mut self.target {
            if let Some(mut file) = out.take() {
                file.flush()?;
            }
            fs::rename(partial, path)?;
        }
        self.done = true;
        self.counts.files.fetch_add(1, Ordering::Relaxed);
        Ok(())
    }
}

impl Drop for Sink {
    fn drop(&mut self) {
        if let Target::Disk { out, partial, .. } = &mut self.target
            && !self.done
        {
            drop(out.take());
            let _ = fs::remove_file(partial);
        }
    }
}

impl Rar {
    /// Entrega a `pick` cada item que tem conteúdo, na ordem, e descompacta para o destino que ele devolver.
    fn run(
        &self,
        password: Option<&str>,
        tracker: &ProgressTracker,
        cancel: &CancelToken,
        pick: &mut dyn FnMut(&Item) -> Result<Option<Target>, RustyRarError>,
    ) -> Result<(), RustyRarError> {
        let counts = Arc::new(Counts::default());
        // Um erro nosso atravessa a biblioteca guardado aqui.
        let failed = RefCell::new(None);
        let at = Cell::new(0);
        let mut choose = |item: &Item| {
            let picked = cancel.check().and_then(|()| {
                if item.member.meta.is_encrypted && password.is_none() {
                    return Err(RustyRarError::PasswordRequired);
                }
                pick(item)
            });
            picked.map(|t| t.map(|target| Sink { target, counts: counts.clone(), cancel: cancel.clone(), done: false })).map_err(|e| {
                *failed.borrow_mut() = Some(e);
                rars::Error::Cancelled
            })
        };
        let over = AtomicBool::new(false);
        let result = std::thread::scope(|scope| {
            let counts = &counts;
            let over = &over;
            scope.spawn(move || {
                let mut seen = (0, 0);
                loop {
                    let last = over.load(Ordering::Acquire);
                    let now = (counts.files.load(Ordering::Relaxed), counts.bytes.load(Ordering::Relaxed));
                    if now != seen {
                        tracker.inc_bytes(now.1 - seen.1);
                        tracker.inc_files(now.0 - seen.0);
                        seen = now;
                    }
                    if last {
                        break;
                    }
                    std::thread::park_timeout(Duration::from_millis(40));
                }
            });
            // Também encerra a contagem se a biblioteca entrar em pânico.
            struct Finish<'a>(&'a AtomicBool);
            impl Drop for Finish<'_> {
                fn drop(&mut self) {
                    self.0.store(true, Ordering::Release);
                }
            }
            let _finish = Finish(over);
            match &self.volumes[..] {
                [one] => one
                    .extract_with_control(options(password), |_| {
                        let item = &self.items[at.replace(at.get() + 1)];
                        if !item.member.meta.has_payload() || item.is_link() {
                            return Ok(ExtractionDecision::Skip);
                        }
                        Ok(choose(item)?.map_or(ExtractionDecision::Skip, |s| ExtractionDecision::Extract(Box::new(s))))
                    })
                    .map(|_| ()),
                many => rars::extract_volumes_to_with_options(many, options(password), |meta| {
                    // Aqui a biblioteca já deixa os links de fora: segue até o item com este nome.
                    let item = loop {
                        let item = self.items.get(at.replace(at.get() + 1)).ok_or(rars::Error::EntryNotFound)?;
                        if item.member.meta.name == meta.name {
                            break item;
                        }
                    };
                    if !item.is_file() {
                        return Ok(Box::new(io::sink()));
                    }
                    Ok(choose(item)?.map_or_else(|| Box::new(io::sink()) as Box<dyn Write>, |s| Box::new(s)))
                }),
            }
        });
        if let Some(e) = failed.take() {
            return Err(e);
        }
        cancel.check()?;
        result.map_err(map_error)
    }
}

pub fn extract_rar(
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
    let rar = open(archive_path, password)?;

    let mut wanted = Vec::new();
    for item in &rar.items {
        let name = normalize_archive_entry_path(&item.raw)?;
        if name.is_empty() || !matches_selection(&name, selected) || item.is_link() {
            continue;
        }
        wanted.push((item, name));
    }
    let files = || wanted.iter().filter(|(i, _)| i.is_file());
    tracker.set_totals(files().count() as u64, files().map(|(i, _)| i.member.meta.unpacked_size).sum());

    // As cópias ficam para o fim, quando o original já pode estar no disco.
    let mut copies = Vec::new();
    for (item, name) in &wanted {
        let target = sanitize_extract_path(dest_dir, &item.raw)?;
        if !item.is_file() {
            fs::create_dir_all(&target)?;
        } else if target.exists() && !overwrite {
            return Err(RustyRarError::AlreadyExists(target.display().to_string()));
        } else if let Some(source) = item.copy_of().filter(|_| !item.member.meta.has_payload()) {
            copies.push((name, target, source));
        }
    }

    rar.run(password, tracker, cancel, &mut |item| {
        let name = normalize_archive_entry_path(&item.raw)?;
        if name.is_empty() || !matches_selection(&name, selected) {
            return Ok(None);
        }
        let path = sanitize_extract_path(dest_dir, &item.raw)?;
        tracker.set_current_file(&name);
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        let mut partial = path.clone().into_os_string();
        partial.push(".codrar-parcial");
        let partial = PathBuf::from(partial);
        let out = Some(BufWriter::new(File::create(&partial)?));
        Ok(Some(Target::Disk { out, partial, path }))
    })?;

    for (name, target, source) in copies {
        cancel.check()?;
        tracker.set_current_file(name);
        let data = rar.read(&source, password)?;
        if let Some(parent) = target.parent() {
            fs::create_dir_all(parent)?;
        }
        fs::write(&target, &data)?;
        tracker.inc_bytes(data.len() as u64);
        tracker.inc_files(1);
    }

    tracker.finish();
    let snap = tracker.snapshot();
    Ok(OperationSummary {
        undecompiled: 0,
        output_path: dest_dir.to_path_buf(),
        format: ArchiveFormat::Rar,
        files_processed: snap.files_done,
        bytes_processed: snap.bytes_done,
        elapsed_ms: snap.elapsed_ms,
        average_speed_mb_s: snap.speed_mb_s,
    })
}

pub fn test_rar(
    archive_path: &Path,
    password: Option<&str>,
    tracker: &ProgressTracker,
    cancel: &CancelToken,
) -> Result<TestSummary, RustyRarError> {
    cancel.check()?;
    let rar = open(archive_path, password)?;
    let files = || rar.items.iter().filter(|i| i.member.meta.has_payload() && !i.is_link());
    tracker.set_totals(files().count() as u64, files().map(|i| i.member.meta.unpacked_size).sum());
    for item in &rar.items {
        normalize_archive_entry_path(&item.raw)?;
    }
    rar.run(password, tracker, cancel, &mut |item| {
        tracker.set_current_file(&item.raw);
        Ok(Some(Target::Nowhere))
    })?;
    tracker.finish();
    let snap = tracker.snapshot();
    Ok(TestSummary {
        archive_path: archive_path.to_path_buf(),
        format: ArchiveFormat::Rar,
        files_tested: snap.files_done,
        bytes_verified: snap.bytes_done,
        elapsed_ms: tracker.elapsed().as_millis() as u64,
        ok: true,
    })
}

impl Rar {
    fn read(&self, name: &str, password: Option<&str>) -> Result<Vec<u8>, RustyRarError> {
        let find = |name: &str| self.items.iter().position(|i| i.is_file() && normalize_archive_entry_path(&i.raw).is_ok_and(|n| n == name));
        let missing = || RustyRarError::EntryNotFound(name.to_owned());
        let mut at = find(name).ok_or_else(missing)?;
        // Uma cópia pode apontar para outra, mas nunca em círculo.
        for _ in 0..8 {
            match self.items[at].copy_of().filter(|_| !self.items[at].member.meta.has_payload()) {
                Some(source) => at = find(&source).ok_or_else(missing)?,
                None => break,
            }
        }
        let item = &self.items[at];
        if item.is_link() {
            return Ok(Vec::new());
        }
        if item.member.meta.is_encrypted && password.is_none() {
            return Err(RustyRarError::PasswordRequired);
        }
        match &self.volumes[..] {
            [one] => one.read_member_at_with_options(at, options(password)),
            many => rars::read_volume_member_at_with_options(many, at, options(password)),
        }
        .map_err(map_error)?
        .ok_or_else(missing)
    }
}

pub fn read_rar(archive_path: &Path, entry_path: &str, password: Option<&str>) -> Result<(Vec<u8>, u64), RustyRarError> {
    let data = open(archive_path, password)?.read(&normalize_archive_entry_path(entry_path)?, password)?;
    let total = data.len() as u64;
    Ok((data, total))
}

fn map_error(err: rars::Error) -> RustyRarError {
    match err.kind() {
        ErrorKind::PasswordRequired => RustyRarError::PasswordRequired,
        ErrorKind::BadPassword => RustyRarError::InvalidPassword,
        ErrorKind::Cancelled => RustyRarError::Cancelled,
        _ => RustyRarError::Rar(err.to_string()),
    }
}
