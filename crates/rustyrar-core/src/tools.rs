//! Ferramentas embutidas (Unlinker e GSC Tool): pasta temporária e execução sem janela.
use std::fs::{self, File};
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::process::{Command, ExitStatus, Stdio};
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{Duration, Instant, SystemTime};

use crate::RustyRarError;
use crate::progress::CancelToken;

/// Pasta em `%TEMP%\CODRAR`, apagada quando sai de uso. O arquivo ao lado dela fica aberto enquanto ela é usada.
pub struct TempDir(PathBuf, Option<File>);

impl TempDir {
    pub fn new() -> Result<Self, RustyRarError> {
        Self::within(&std::env::temp_dir().join("CODRAR"), "")
    }

    /// Uma pasta provisória dentro de outra, com o nome começando por `prefix`.
    pub fn within(root: &Path, prefix: &str) -> Result<Self, RustyRarError> {
        static SERIAL: AtomicU32 = AtomicU32::new(0);
        fs::create_dir_all(root)?;
        // Sobras de uma execução interrompida há mais de dois dias.
        for old in fs::read_dir(root)?.flatten().filter(|f| f.file_name().to_string_lossy().starts_with(prefix)) {
            let age = old.metadata().and_then(|m| m.modified()).ok().and_then(|t| SystemTime::now().duration_since(t).ok());
            let path = old.path();
            // Uma janela aberta há dias ainda pode ter mudanças por aplicar na pasta dela.
            let used = |lock: PathBuf| lock.exists() && fs::remove_file(lock).is_err();
            if age.is_some_and(|a| a > Duration::from_secs(172_800)) && path.is_dir() && !used(path.with_extension("lock")) {
                let _ = fs::remove_dir_all(path);
            }
        }
        let nanos = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).map_or(0, |d| d.subsec_nanos());
        let dir = root.join(format!("{prefix}{}-{}-{nanos:x}", std::process::id(), SERIAL.fetch_add(1, Ordering::Relaxed)));
        fs::create_dir(&dir)?;
        let mut lock = File::options();
        lock.write(true).create(true).truncate(true);
        #[cfg(windows)]
        std::os::windows::fs::OpenOptionsExt::share_mode(&mut lock, 0);
        let lock = lock.open(dir.with_extension("lock")).ok();
        Ok(Self(dir, lock))
    }

    pub fn path(&self) -> &Path {
        &self.0
    }
}
impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
        if self.1.take().is_some() {
            let _ = fs::remove_file(self.0.with_extension("lock"));
        }
    }
}

/// Grava os arquivos embutidos na pasta; os terminados em `.zst` são expandidos.
pub fn unpack(dir: &Path, files: &[(&str, &[u8])]) -> Result<(), RustyRarError> {
    for (name, data) in files {
        match name.strip_suffix(".zst") {
            Some(plain) => fs::write(dir.join(plain), zstd::decode_all(*data)?)?,
            None => fs::write(dir.join(name), data)?,
        }
    }
    Ok(())
}

/// Roda sem janela de console, com a saída num arquivo dentro de `dir`, e devolve o texto dela.
pub fn run(cmd: &mut Command, dir: &Path, limit: Option<Duration>, cancel: &CancelToken) -> Result<(ExitStatus, String), RustyRarError> {
    watch(cmd, dir, limit, cancel, &|_| {})
}

/// Como `run`, entregando cada linha da saída assim que ela aparece.
pub fn watch(cmd: &mut Command, dir: &Path, limit: Option<Duration>, cancel: &CancelToken, line: &dyn Fn(&str)) -> Result<(ExitStatus, String), RustyRarError> {
    static SERIAL: AtomicU32 = AtomicU32::new(0);
    let log = dir.join(format!("log{}.txt", SERIAL.fetch_add(1, Ordering::Relaxed)));
    let file = File::create(&log)?;
    cmd.current_dir(dir).stdin(Stdio::null()).stderr(file.try_clone()?).stdout(file);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000);
    }
    let started = Instant::now();
    let mut child = cmd.spawn()?;
    let mut follow = BufReader::new(File::open(&log)?);
    let mut partial = Vec::new();
    let mut tick = 0;
    let status = loop {
        if let Some(s) = child.try_wait()? {
            break s;
        }
        let late = limit.is_some_and(|l| started.elapsed() > l);
        if late || cancel.is_cancelled() {
            let _ = child.kill();
            let _ = child.wait();
            return Err(if late { std::io::Error::from(std::io::ErrorKind::TimedOut).into() } else { RustyRarError::Cancelled });
        }
        tick += 1;
        if tick % 6 == 0 {
            // A última linha pode estar pela metade: ela espera o resto.
            while follow.read_until(b'\n', &mut partial)? > 0 && partial.ends_with(b"\n") {
                line(String::from_utf8_lossy(&partial).trim_end());
                partial.clear();
            }
        }
        std::thread::sleep(Duration::from_millis(15));
    };
    let text = String::from_utf8_lossy(&fs::read(&log)?).into_owned();
    let _ = fs::remove_file(&log);
    Ok((status, text))
}
