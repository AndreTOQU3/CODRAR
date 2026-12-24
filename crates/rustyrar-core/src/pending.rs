//! Mudanças que a pessoa ainda não aplicou. Cada versão nova de um pacote fica num arquivo à parte, e quem lê o pacote
//! pelo caminho dele recebe essa versão. O arquivo original só muda em `apply_package`.
use std::fs::{self, File};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard};

use codrar_formats::lang::tr;

use crate::RustyRarError;
use crate::change::{Stamp, Staged, beside, duplicate, stamp, swap};
use crate::formats::cod_fmt;
use crate::progress::{CancelToken, ProgressTracker};

/// Os pacotes com mudanças e a versão que vale para cada um, na ordem em que mudaram.
static LIVE: Mutex<Vec<(PathBuf, PathBuf)>> = Mutex::new(Vec::new());

fn all() -> MutexGuard<'static, Vec<(PathBuf, PathBuf)>> {
    LIVE.lock().unwrap_or_else(|e| e.into_inner())
}

/// O Windows não diferencia maiúsculas nem o sentido das barras.
fn same(a: &Path, b: &Path) -> bool {
    let key = |p: &Path| std::path::absolute(p).unwrap_or_else(|_| p.to_path_buf()).to_string_lossy().replace('/', "\\").to_lowercase();
    a == b || key(a) == key(b)
}

/// Passa a ler `version` no lugar do pacote. Sem ela, volta a valer o arquivo original.
pub fn set(path: &Path, version: Option<PathBuf>) {
    let mut all = all();
    let at = all.iter().position(|x| same(&x.0, path));
    match (at, version) {
        (Some(i), Some(v)) => all[i].1 = v,
        (Some(i), None) => drop(all.remove(i)),
        (None, Some(v)) => all.push((path.to_path_buf(), v)),
        (None, None) => {}
    }
}

/// A versão com as mudanças que ainda não foram aplicadas.
pub fn version(path: &Path) -> Option<PathBuf> {
    all().iter().find(|x| same(&x.0, path)).map(|x| x.1.clone())
}

/// O arquivo que tem o conteúdo atual do pacote.
pub fn live(path: &Path) -> PathBuf {
    version(path).unwrap_or_else(|| path.to_path_buf())
}

/// O pacote a que uma versão pertence: é ao lado dele que ficam os outros arquivos do jogo.
pub fn original(version: &Path) -> PathBuf {
    all().iter().find(|x| same(&x.1, version)).map_or_else(|| version.to_path_buf(), |x| x.0.clone())
}

/// A pasta com os arquivos que acompanham uma versão, como o banco dos sons novos. Ao aplicar, eles vão para o lado do pacote.
pub fn companions(version: &Path) -> PathBuf {
    beside(version, ".com")
}

fn files(dir: &Path) -> Vec<PathBuf> {
    fs::read_dir(dir).into_iter().flatten().flatten().map(|e| e.path()).filter(|p| p.is_file()).collect()
}

/// Um arquivo que fica ao lado do pacote: o que acompanha as mudanças dele, se houver.
pub fn neighbor(path: &Path, name: &str) -> PathBuf {
    version(path).map(|v| companions(&v).join(name)).filter(|p| p.is_file()).unwrap_or_else(|| path.with_file_name(name))
}

/// Leva para `new` os arquivos que acompanham `old` e que ela não tem.
pub(crate) fn carry(old: &Path, new: &Path) -> Result<(), RustyRarError> {
    let to = companions(new);
    for f in files(&companions(old)) {
        let to = to.join(f.file_name().unwrap_or_default());
        if !to.exists() {
            fs::create_dir_all(companions(new))?;
            duplicate(&f, &to)?;
        }
    }
    Ok(())
}

/// Põe ao lado de `path` os arquivos que acompanham `version`. A versão `keep` fica com os que estavam lá.
pub(crate) fn place(version: &Path, path: &Path, backup: bool, keep: Option<&Path>, tracker: &ProgressTracker, cancel: &CancelToken) -> Result<(), RustyRarError> {
    let mut ready = Vec::new();
    // O destino só muda quando todos couberam no disco.
    for f in files(&companions(version)) {
        let to = path.with_file_name(f.file_name().unwrap_or_default());
        let staged = Staged::new(beside(&to, &format!(".codrar-{}", std::process::id())));
        copy(&f, &staged.0, tracker, cancel)?;
        ready.push((staged, to));
    }
    for (staged, to) in &ready {
        if let Some(dir) = keep.map(companions).filter(|_| to.is_file()) {
            fs::create_dir_all(&dir)?;
            duplicate(to, &dir.join(to.file_name().unwrap_or_default()))?;
        }
        swap(to, &staged.0, backup)?;
    }
    Ok(())
}

/// Pacotes com mudanças para aplicar.
pub fn packages() -> Vec<PathBuf> {
    all().iter().map(|x| x.0.clone()).collect()
}

/// O que ficou depois de aplicar.
#[derive(Debug, Clone)]
pub struct Applied {
    /// Cópia do primeiro original.
    pub backup: Option<PathBuf>,
    /// O conteúdo anterior foi guardado em `keep`.
    pub kept: bool,
    pub stamp: Stamp,
}

/// Grava no arquivo original as mudanças de um pacote. Se algo der errado, o original fica como estava e as mudanças
/// continuam por aplicar. `keep` recebe o conteúdo anterior, para desfazer.
pub fn apply_package(path: &Path, backup: bool, keep: Option<&Path>, tracker: &ProgressTracker, cancel: &CancelToken) -> Result<Applied, RustyRarError> {
    let Some(from) = version(path) else { return Err(RustyRarError::Other(tr("Este pacote não tem mudanças para aplicar.", "This package has no changes to apply.").to_owned())) };
    if fs::metadata(path).is_ok_and(|m| m.permissions().readonly()) {
        return Err(RustyRarError::Other(tr("Este pacote está marcado como somente leitura no Windows.", "This package is marked as read-only in Windows.").to_owned()));
    }
    tracker.set_current_file(path.file_name().unwrap_or_default().to_string_lossy());
    let staged = Staged::new(beside(path, &format!(".codrar-{}", std::process::id())));
    copy(&from, &staged.0, tracker, cancel)?;
    // Sem espaço para o conteúdo anterior, a mudança vale do mesmo jeito, mas não dá para desfazer.
    let kept = keep.is_some_and(|k| duplicate(path, k).is_ok());
    let undo = |e| {
        if let Some(k) = keep.filter(|_| kept) {
            let _ = fs::remove_file(k);
        }
        e
    };
    cancel.check().map_err(undo)?;
    cod_fmt::close();
    place(&from, path, backup, keep.filter(|_| kept), tracker, cancel).map_err(undo)?;
    let backup = swap(path, &staged.0, backup).map_err(undo)?;
    set(path, None);
    Ok(Applied { backup, kept, stamp: stamp(path)? })
}

fn copy(from: &Path, to: &Path, tracker: &ProgressTracker, cancel: &CancelToken) -> Result<(), RustyRarError> {
    let (mut input, mut output) = (File::open(from)?, File::create(to)?);
    let total = input.metadata()?.len();
    let (mut done, mut part) = (0, vec![0; 4 << 20]);
    loop {
        cancel.check()?;
        let n = input.read(&mut part)?;
        if n == 0 {
            break;
        }
        output.write_all(&part[..n])?;
        done += n as u64;
        tracker.fraction(done, total);
    }
    output.sync_all()?;
    if done != total {
        return Err(std::io::Error::from(std::io::ErrorKind::UnexpectedEof).into());
    }
    Ok(())
}
