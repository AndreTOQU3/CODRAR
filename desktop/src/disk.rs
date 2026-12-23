//! Copiar, mover e apagar no disco pelo próprio Windows: as perguntas, o progresso e a Lixeira são os dele.
use rustyrar_core::cod::{lang::tr, t};
use rustyrar_core::{CancelToken, RustyRarError};
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::mpsc::{RecvTimeoutError, channel};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use windows::Win32::Foundation::{E_ABORT, E_NOTIMPL, HWND};
use windows::Win32::System::Com::{CLSCTX_ALL, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx, CoTaskMemFree};
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::{GetForegroundWindow, GetWindowThreadProcessId};
use windows::core::{HRESULT, HSTRING, PCWSTR, Ref, Result, implement};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Act {
    Copy,
    Move,
    /// Mover arquivos que só existem para isso: desfazer apaga, em vez de devolver.
    Place,
    Recycle,
}

/// Uma mudança feita, com o que é preciso para voltar atrás.
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum Done {
    Moved { from: PathBuf, to: PathBuf },
    Created(PathBuf),
    Recycled { from: PathBuf, bin: String },
}

#[derive(Default)]
pub struct Report {
    pub done: Vec<Done>,
    /// Arquivos que não existem mais, porque foram substituídos ou não couberam na Lixeira.
    pub lost: bool,
}

enum Step {
    Copy(PathBuf, PathBuf),
    /// De onde, para que pasta e com que nome.
    Move(String, PathBuf, Option<String>),
    Recycle(PathBuf),
}

fn text(p: &Path) -> String {
    p.to_string_lossy().into_owned()
}

/// O caminho por extenso, como o Windows o devolve: "ADMINI~1" vira o nome inteiro.
fn long(p: &Path) -> String {
    let t = std::fs::canonicalize(p).map_or_else(|_| text(p), |p| text(&p));
    match t.strip_prefix(r"\\?\UNC\") {
        Some(rest) => format!(r"\\{rest}"),
        None => t.strip_prefix(r"\\?\").unwrap_or(&t).to_owned(),
    }
}

fn item(path: &str) -> Result<IShellItem> {
    unsafe { SHCreateItemFromParsingName(&HSTRING::from(path), None) }
}

fn name_of(item: &IShellItem, kind: SIGDN) -> Option<String> {
    unsafe {
        let p = item.GetDisplayName(kind).ok()?;
        let s = p.to_string().ok();
        CoTaskMemFree(Some(p.0.cast()));
        s
    }
}

type Results = Arc<Mutex<Vec<Option<String>>>>;

/// Recebe do Windows o nome com que cada item ficou.
#[implement(IFileOperationProgressSink)]
struct Sink {
    sources: Vec<String>,
    results: Results,
    finished: Arc<AtomicBool>,
    cancel: CancelToken,
}

impl Sink {
    fn go(&self) -> Result<()> {
        if self.cancel.is_cancelled() { Err(E_ABORT.into()) } else { Ok(()) }
    }

    fn done(&self, from: &Ref<IShellItem>, new: &Ref<IShellItem>, kind: SIGDN) -> Result<()> {
        let (Some(from), Some(new)) = (from.as_ref(), new.as_ref()) else { return Ok(()) };
        let from = [SIGDN_FILESYSPATH, SIGDN_DESKTOPABSOLUTEPARSING].map(|k| name_of(from, k).unwrap_or_default().to_lowercase());
        let mut results = self.results.lock().unwrap_or_else(|e| e.into_inner());
        // Os itens de dentro de uma pasta também passam por aqui, mas só a pasta foi pedida.
        if let Some(i) = self.sources.iter().position(|s| from.contains(s)) {
            results[i] = results[i].take().or_else(|| name_of(new, kind));
        }
        Ok(())
    }
}

impl IFileOperationProgressSink_Impl for Sink_Impl {
    fn StartOperations(&self) -> Result<()> {
        Ok(())
    }
    fn FinishOperations(&self, _: HRESULT) -> Result<()> {
        self.finished.store(true, Relaxed);
        Ok(())
    }
    fn PreRenameItem(&self, _: u32, _: Ref<IShellItem>, _: &PCWSTR) -> Result<()> {
        self.go()
    }
    fn PostRenameItem(&self, _: u32, _: Ref<IShellItem>, _: &PCWSTR, _: HRESULT, _: Ref<IShellItem>) -> Result<()> {
        Ok(())
    }
    fn PreMoveItem(&self, _: u32, _: Ref<IShellItem>, _: Ref<IShellItem>, _: &PCWSTR) -> Result<()> {
        self.go()
    }
    fn PostMoveItem(&self, _: u32, from: Ref<IShellItem>, _: Ref<IShellItem>, _: &PCWSTR, _: HRESULT, new: Ref<IShellItem>) -> Result<()> {
        self.done(&from, &new, SIGDN_FILESYSPATH)
    }
    fn PreCopyItem(&self, _: u32, _: Ref<IShellItem>, _: Ref<IShellItem>, _: &PCWSTR) -> Result<()> {
        self.go()
    }
    fn PostCopyItem(&self, _: u32, from: Ref<IShellItem>, _: Ref<IShellItem>, _: &PCWSTR, _: HRESULT, new: Ref<IShellItem>) -> Result<()> {
        self.done(&from, &new, SIGDN_FILESYSPATH)
    }
    fn PreDeleteItem(&self, _: u32, _: Ref<IShellItem>) -> Result<()> {
        self.go()
    }
    fn PostDeleteItem(&self, _: u32, from: Ref<IShellItem>, _: HRESULT, new: Ref<IShellItem>) -> Result<()> {
        self.done(&from, &new, SIGDN_DESKTOPABSOLUTEPARSING)
    }
    fn PreNewItem(&self, _: u32, _: Ref<IShellItem>, _: &PCWSTR) -> Result<()> {
        self.go()
    }
    fn PostNewItem(&self, _: u32, _: Ref<IShellItem>, _: &PCWSTR, _: &PCWSTR, _: u32, _: HRESULT, _: Ref<IShellItem>) -> Result<()> {
        Ok(())
    }
    fn UpdateProgress(&self, _: u32, _: u32) -> Result<()> {
        self.go()
    }
    fn ResetTimer(&self) -> Result<()> {
        Err(E_NOTIMPL.into())
    }
    fn PauseTimer(&self) -> Result<()> {
        Err(E_NOTIMPL.into())
    }
    fn ResumeTimer(&self) -> Result<()> {
        Err(E_NOTIMPL.into())
    }
}

/// A janela do CODRAR, para as perguntas do Windows aparecerem na frente dela.
fn owner() -> Option<HWND> {
    let mut pid = 0;
    let w = unsafe { GetForegroundWindow() };
    unsafe { GetWindowThreadProcessId(w, Some(&mut pid)) };
    (pid == std::process::id()).then_some(w)
}

/// O nome novo de cada item, ou nada para os que não foram.
fn perform(steps: Vec<Step>, rename: bool, cancel: &CancelToken) -> std::result::Result<Vec<Option<String>>, RustyRarError> {
    let sources = steps.iter().map(|s| match s { Step::Copy(p, _) | Step::Recycle(p) => long(p), Step::Move(p, ..) => long(Path::new(p)) }.to_lowercase()).collect();
    let results: Results = Arc::new(Mutex::new(vec![None; steps.len()]));
    let gone: Vec<Option<PathBuf>> = steps.iter().map(|s| match s { Step::Copy(..) => None, Step::Move(p, ..) => Some(p.into()), Step::Recycle(p) => Some(p.clone()) }).collect();
    let recycling = steps.iter().all(|s| matches!(s, Step::Recycle(_)));
    let finished = Arc::new(AtomicBool::new(false));
    let sink = Sink { sources, results: results.clone(), finished: finished.clone(), cancel: cancel.clone() };
    let owner = owner().map(|w| w.0 as isize);
    let work = move || -> Result<bool> {
        unsafe {
            CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok()?;
            let op: IFileOperation = CoCreateInstance(&FileOperation, None, CLSCTX_ALL)?;
            let mut flags = FOF_NOCONFIRMMKDIR;
            if recycling {
                flags |= FOF_ALLOWUNDO | FOFX_RECYCLEONDELETE;
            }
            flags |= if cfg!(test) { FOF_NO_UI } else { FOF_WANTNUKEWARNING };
            if rename {
                flags |= FOF_RENAMEONCOLLISION;
            }
            op.SetOperationFlags(flags)?;
            if let Some(w) = owner {
                op.SetOwnerWindow(HWND(w as *mut _))?;
            }
            for s in &steps {
                match s {
                    Step::Copy(p, to) => op.CopyItem(&item(&text(p))?, &item(&text(to))?, None, None)?,
                    Step::Move(p, to, Some(n)) => op.MoveItem(&item(p)?, &item(&text(to))?, &HSTRING::from(n), None)?,
                    Step::Move(p, to, None) => op.MoveItem(&item(p)?, &item(&text(to))?, None, None)?,
                    Step::Recycle(p) => op.DeleteItem(&item(&text(p))?, None)?,
                }
            }
            let sink: IFileOperationProgressSink = sink.into();
            let cookie = op.Advise(&sink)?;
            let r = op.PerformOperations();
            let _ = op.Unadvise(cookie);
            let aborted = op.GetAnyOperationsAborted()?.as_bool();
            if aborted { Ok(true) } else { r.map(|()| false) }
        }
    };
    // Um item movido ou apagado está pronto quando tem nome novo e sumiu de onde estava.
    let settled = |r: &[Option<String>]| gone.iter().zip(r).all(|(p, r)| r.is_some() && p.as_ref().is_some_and(|p| !p.exists()));
    let (tx, rx) = channel();
    std::thread::spawn(move || tx.send(work()));
    let mut end: Option<Instant> = None;
    let r = loop {
        match rx.recv_timeout(Duration::from_millis(50)) {
            Ok(r) => break r,
            Err(RecvTimeoutError::Disconnected) => break Err(E_ABORT.into()),
            // Há computadores em que o Windows faz tudo na hora, mas a chamada leva quase um minuto para voltar.
            Err(RecvTimeoutError::Timeout) if finished.load(Relaxed) || results.lock().is_ok_and(|r| settled(&r)) => {
                if end.get_or_insert_with(Instant::now).elapsed() > Duration::from_millis(300) {
                    break Ok(false);
                }
            }
            Err(RecvTimeoutError::Timeout) => {}
        }
    };
    let results = std::mem::take(&mut *results.lock().unwrap_or_else(|e| e.into_inner()));
    match r {
        _ if results.iter().any(Option::is_some) => Ok(results),
        Ok(true) => Err(RustyRarError::Cancelled),
        Ok(false) => Ok(results),
        Err(e) => Err(RustyRarError::Other(e.message())),
    }
}

/// Faz a mudança em todos os itens. `to` é a pasta de destino.
pub fn run(act: Act, items: &[PathBuf], to: &Path, cancel: &CancelToken) -> std::result::Result<Report, RustyRarError> {
    let full = |p: &Path| std::path::absolute(p).unwrap_or_else(|_| p.to_path_buf());
    let items: Vec<PathBuf> = items.iter().map(|p| full(p)).collect();
    let to = full(to);
    let same = |p: &Path| p.parent().is_some_and(|d| text(d).eq_ignore_ascii_case(&text(&to)));
    if act != Act::Recycle {
        if items.iter().any(|p| to.starts_with(p)) {
            return Err(RustyRarError::Other(tr("Uma pasta não pode ir para dentro dela mesma.", "A folder cannot go inside itself.").into()));
        }
        if act == Act::Move && items.iter().all(|p| same(p)) {
            return Err(RustyRarError::Other(tr("Os itens já estão nesta pasta.", "The items are already in this folder.").into()));
        }
    }
    let name = |p: &Path| p.file_name().map(|n| n.to_string_lossy().to_lowercase()).unwrap_or_default();
    let there: HashSet<String> = items.iter().map(|p| name(p)).filter(|n| act != Act::Recycle && to.join(n).exists()).collect();
    let mut results: Vec<Option<String>> = vec![None; items.len()];
    let mut steps = Vec::new();
    let mut rest = Vec::new();
    for (i, p) in items.iter().enumerate() {
        let new = to.join(p.file_name().unwrap_or_default());
        // No mesmo disco e sem nada no lugar, mover é só trocar o nome.
        if matches!(act, Act::Move | Act::Place) && !new.exists() && std::fs::rename(p, &new).is_ok() {
            results[i] = Some(text(&new));
            continue;
        }
        steps.push(match act {
            Act::Copy => Step::Copy(p.clone(), to.clone()),
            Act::Move | Act::Place => Step::Move(text(p), to.clone(), None),
            Act::Recycle => Step::Recycle(p.clone()),
        });
        rest.push(i);
    }
    if !steps.is_empty() {
        match perform(steps, act == Act::Copy && items.iter().all(|p| same(p)), cancel) {
            Ok(new) => rest.into_iter().zip(new).for_each(|(i, n)| results[i] = n),
            // O que já foi movido precisa entrar no histórico.
            Err(e) if results.iter().all(Option::is_none) => return Err(e),
            Err(_) => {}
        }
    }
    let mut report = Report::default();
    for (from, new) in items.into_iter().zip(results) {
        let Some(new) = new else {
            report.lost |= act == Act::Recycle && !from.exists();
            continue;
        };
        report.lost |= there.contains(&name(Path::new(&new)));
        report.done.push(match act {
            Act::Copy | Act::Place => Done::Created(new.into()),
            Act::Move => Done::Moved { from, to: new.into() },
            Act::Recycle => Done::Recycled { from, bin: new },
        });
    }
    Ok(report)
}

/// Devolve um item da Lixeira ao lugar dele. Cada item são dois arquivos: `$R…` com o conteúdo e `$I…`
/// com o endereço antigo. Pelo Explorer, a mesma coisa pode demorar quase um minuto.
fn restore(bin: &Path, to: &Path) -> std::result::Result<(), RustyRarError> {
    let name = bin.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let Some(id) = name.strip_prefix("$R").filter(|_| bin.exists()) else {
        return Err(RustyRarError::Other(t!("{} não está mais na Lixeira.", "{} is no longer in the Recycle Bin.", to.display())));
    };
    std::fs::rename(bin, to)?;
    let _ = std::fs::remove_file(bin.with_file_name(format!("$I{id}")));
    Ok(())
}

/// Desfaz as mudanças. Devolve o que é preciso para refazê-las.
pub fn undo(done: &[Done]) -> std::result::Result<Vec<Done>, RustyRarError> {
    // Nada do que está agora no lugar antigo pode ser perdido.
    for d in done {
        if let Done::Moved { from: p, .. } | Done::Recycled { from: p, .. } = d {
            if p.exists() {
                return Err(RustyRarError::Other(t!("Já existe outro item em {}. Mude o nome dele e tente de novo.", "There is already another item at {}. Rename it and try again.", p.display())));
            }
            std::fs::create_dir_all(p.parent().unwrap_or(p))?;
        }
    }
    let mut new = Vec::new();
    let mut steps = Vec::new();
    let mut slow = Vec::new();
    for d in done.iter().rev() {
        match d {
            Done::Recycled { from, bin } => {
                restore(Path::new(bin), from)?;
                new.push(Done::Created(from.clone()));
            }
            Done::Moved { from, to } if std::fs::rename(to, from).is_ok() => new.push(Done::Moved { from: to.clone(), to: from.clone() }),
            // Entre discos diferentes, quem copia é o Windows.
            Done::Moved { from, to } => {
                steps.push(Step::Move(text(to), from.parent().unwrap_or(from).to_path_buf(), from.file_name().map(|n| n.to_string_lossy().into_owned())));
                slow.push(d);
            }
            Done::Created(p) => {
                steps.push(Step::Recycle(p.clone()));
                slow.push(d);
            }
        }
    }
    if !steps.is_empty() {
        let results = perform(steps, false, &CancelToken::new())?;
        new.extend(slow.into_iter().zip(results).filter_map(|(d, r)| match (d, r?) {
            (Done::Moved { to, .. }, r) => Some(Done::Moved { from: to.clone(), to: r.into() }),
            (Done::Created(p), bin) => Some(Done::Recycled { from: p.clone(), bin }),
            _ => None,
        }));
    }
    Ok(new)
}

/// Espaço livre no disco de uma pasta.
pub fn free(dir: &Path) -> u64 {
    windows_core::link!("kernel32.dll" "system" fn GetDiskFreeSpaceExW(dir: PCWSTR, free: *mut u64, total: *mut u64, all: *mut u64) -> i32);
    let (mut n, dir) = (0, HSTRING::from(dir.as_os_str()));
    unsafe { GetDiskFreeSpaceExW(PCWSTR(dir.as_ptr()), &mut n, std::ptr::null_mut(), std::ptr::null_mut()) };
    n
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::drag;

    #[test]
    fn copia_move_apaga_e_volta_atras() {
        let _alone = drag::tests::isolate();
        let base = std::env::temp_dir().join(format!("codrar-disco-{}", std::process::id()));
        std::fs::create_dir_all(&base).unwrap();
        let base = PathBuf::from(long(&base));
        let put = |f: &str, s: &str| {
            std::fs::create_dir_all(base.join(f).parent().unwrap()).unwrap();
            std::fs::write(base.join(f), s).unwrap();
        };
        put("a/um.txt", "1");
        put("a/pasta/dois.txt", "2");
        std::fs::create_dir_all(base.join("b")).unwrap();
        let cancel = CancelToken::new();
        let read = |f: &str| std::fs::read_to_string(base.join(f)).ok();
        let items = [base.join("a/um.txt"), base.join("a/pasta")];

        // Copiar: só os itens pedidos contam, e não os de dentro da pasta.
        let r = run(Act::Copy, &items, &base.join("b"), &cancel).unwrap();
        assert_eq!(r.done, [Done::Created(base.join("b").join("um.txt")), Done::Created(base.join("b").join("pasta"))]);
        assert!(!r.lost && read("b/pasta/dois.txt").as_deref() == Some("2"));
        let back = undo(&r.done).unwrap();
        assert!(back.len() == 2 && read("b/um.txt").is_none() && !base.join("b/pasta").exists());
        let again = undo(&back).unwrap();
        assert_eq!((again.len(), read("b/pasta/dois.txt").as_deref(), read("b/um.txt").as_deref()), (2, Some("2"), Some("1")));
        std::fs::remove_file(base.join("b/um.txt")).unwrap();
        std::fs::remove_dir_all(base.join("b/pasta")).unwrap();

        // Na mesma pasta, a cópia ganha outro nome.
        let r = run(Act::Copy, &items[..1], &base.join("a"), &cancel).unwrap();
        assert!(matches!(&r.done[..], [Done::Created(p)] if *p != items[0] && p.exists()) && !r.lost);
        r.done.iter().for_each(|d| if let Done::Created(p) = d { std::fs::remove_file(p).unwrap() });

        // Mover e devolver.
        let r = run(Act::Move, &items, &base.join("b"), &cancel).unwrap();
        assert!(!base.join("a/pasta").exists() && read("b/pasta/dois.txt").is_some());
        let back = undo(&r.done).unwrap();
        assert!(read("a/pasta/dois.txt").is_some() && read("a/um.txt").is_some() && !base.join("b/um.txt").exists());
        assert_eq!(back.len(), 2);
        assert!(run(Act::Move, &items, &base.join("a"), &cancel).is_err());
        assert!(run(Act::Copy, &items, &base.join("a/pasta"), &cancel).is_err());

        // Apagar vai para a Lixeira e volta com o mesmo nome e conteúdo.
        let r = run(Act::Recycle, &items, Path::new(""), &cancel).unwrap();
        assert!(!r.lost && r.done.len() == 2 && !items[0].exists() && !items[1].exists());
        undo(&r.done).unwrap();
        assert!(read("a/um.txt").as_deref() == Some("1") && read("a/pasta/dois.txt").as_deref() == Some("2"));

        // Substituir um arquivo não tem volta, e isso fica dito.
        put("b/um.txt", "antigo");
        let r = run(Act::Copy, &items[..1], &base.join("b"), &cancel).unwrap();
        assert!(r.lost && read("b/um.txt").as_deref() == Some("1"));
        assert!(free(&base) > 0);
        std::fs::remove_dir_all(&base).unwrap();
    }
}
