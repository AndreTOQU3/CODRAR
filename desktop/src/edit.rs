//! Criar, editar, apagar, copiar, recortar, colar, desfazer, refazer e aplicar. As mudanças num pacote ficam em versões à parte, e o
//! arquivo original só muda quando a pessoa aplica.
use crate::app::{App, Dialog, Msg, Outcome, Task, Waiting, decimal, file_name};
use crate::editor;
use crate::tabs::After;
use crate::{disk, drag};
use eframe::egui;
use rustyrar_core::change::{Stamp, stamp};
use rustyrar_core::cod::{lang::tr, t};
use rustyrar_core::tools::TempDir;
use rustyrar_core::*;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Instant;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Act {
    Insert,
    Create,
    /// Salvar o que está no editor.
    Edit,
    Paste,
    Move,
    Delete,
    Rename,
    /// Criar sons novos num .ff.
    Sound,
    /// Pôr num .ff um modelo novo.
    Model,
    /// Mudar como os sons de um .ff tocam.
    Tune,
    /// Trazer itens de outro .ff, com tudo o que eles usam.
    Bring,
    /// Mandar o jogo ler mais arquivos .ipak.
    Read,
}

impl Act {
    pub fn verb(self) -> &'static str {
        match self {
            Self::Insert => tr("inserir", "insert"),
            Self::Create => tr("criar", "create"),
            Self::Edit => tr("editar", "edit"),
            Self::Paste => tr("colar", "paste"),
            Self::Move => tr("mover", "move"),
            Self::Delete => tr("apagar", "delete"),
            Self::Rename => tr("renomear", "rename"),
            Self::Sound | Self::Model => tr("adicionar", "add"),
            Self::Tune => tr("ajustar", "adjust"),
            Self::Bring => tr("trazer", "bring"),
            Self::Read => tr("ler", "read"),
        }
    }
}

/// Itens de um pacote que passam por uma pasta temporária a caminho de outro lugar.
#[derive(Clone)]
pub struct Take {
    pub options: ExtractOptions,
    /// Pasta em que os itens foram copiados. Vazia se a lista era filtrada.
    pub dir: String,
    pub names: Vec<String>,
    /// Pasta de destino no mesmo pacote e os nomes que ela já tem: ali, uma cópia precisa de outro nome.
    pub beside: Option<(String, HashSet<String>)>,
}

/// Um texto do editor que vai para um item do pacote ou para um arquivo do disco.
#[derive(Clone)]
pub struct Write {
    /// O pacote, ou o próprio arquivo do disco quando `entry` é vazio.
    pub archive: PathBuf,
    pub entry: Option<String>,
    pub name: String,
    pub data: Vec<u8>,
    /// O nome que o script leva no jogo, se ele precisa ser compilado aqui.
    pub compile: Option<String>,
    /// Um arquivo que ainda não existe.
    pub new: bool,
}

impl Write {
    fn bytes(&self, cancel: &CancelToken) -> Result<Vec<u8>, RustyRarError> {
        match &self.compile {
            Some(name) => Ok(gsc::compile_all(&[(name.clone(), self.data.clone())], cancel)?.remove(0)),
            None => Ok(self.data.clone()),
        }
    }

    /// Grava num arquivo do disco. Ele só é trocado quando o conteúdo novo já está inteiro ao lado dele.
    fn to_disk(&self, cancel: &CancelToken) -> Result<(), RustyRarError> {
        let data = self.bytes(cancel)?;
        std::fs::create_dir_all(self.archive.parent().unwrap_or(Path::new("")))?;
        if self.new {
            return Ok(std::io::Write::write_all(&mut std::fs::File::create_new(&self.archive)?, &data)?);
        }
        let mut name = self.archive.as_os_str().to_owned();
        name.push(format!(".codrar-{}", std::process::id()));
        let part = PathBuf::from(name);
        let done = std::fs::write(&part, data).and_then(|()| std::fs::rename(&part, &self.archive));
        if done.is_err() {
            let _ = std::fs::remove_file(&part);
        }
        Ok(done?)
    }
}

/// Uma mudança pedida pela pessoa. Pode envolver dois pacotes, ou um pacote e uma pasta.
#[derive(Clone)]
pub struct Edit {
    pub act: Act,
    /// Os itens e onde, para o aviso e para o botão de desfazer.
    pub what: String,
    pub place: PathBuf,
    pub take: Option<Take>,
    /// O que o editor grava: um arquivo, ou vários itens do mesmo pacote.
    pub write: Vec<Write>,
    /// Pacote que recebe ou perde itens.
    pub change: Option<ChangeOptions>,
    /// Arquivos do disco e a pasta para onde vão.
    pub disk: Option<(disk::Act, Vec<PathBuf>, PathBuf)>,
    /// Um arquivo do disco que muda de nome: o caminho de agora e o novo.
    pub rename: Option<(PathBuf, PathBuf)>,
    /// Áudios que vieram junto, e viram sons novos depois que os outros arquivos entrarem.
    pub audio: Vec<PathBuf>,
    /// Pacote de onde os itens recortados saem, depois de chegarem ao destino.
    pub source: Option<ChangeOptions>,
    /// Arquivos recortados no Explorer que entraram num pacote: vão para a Lixeira quando ele for gravado.
    pub recycle: Vec<PathBuf>,
    /// O que foi recortado só é colado uma vez. Guarda a versão da área de transferência.
    pub once: Option<u32>,
    /// O que já foi extraído, enquanto a pessoa decide se substitui.
    ready: Arc<Mutex<Option<Ready>>>,
}

/// A pasta temporária, com cada arquivo dela e o item de onde ele veio.
type Ready = (TempDir, Vec<(PathBuf, String)>);

impl Edit {
    pub fn new(act: Act, what: String, place: &Path) -> Self {
        Self { act, what, place: place.to_path_buf(), take: None, write: Vec::new(), change: None, disk: None, rename: None, audio: Vec::new(), source: None, recycle: Vec::new(), once: None, ready: Arc::default() }
    }

    /// "apagar 3 itens em mod.ff"
    pub fn label(&self) -> String {
        t!("{} {} em {}", "{} {} in {}", self.act.verb(), self.what, file_name(&self.place))
    }

    pub fn title(&self) -> String {
        let place = file_name(&self.place);
        match self.act {
            Act::Insert => t!("Inserindo em {place}", "Inserting into {place}"),
            Act::Create => t!("Criando {}", "Creating {}", self.what),
            Act::Edit => t!("Salvando {}", "Saving {}", self.what),
            Act::Paste => t!("Colando em {place}", "Pasting into {place}"),
            Act::Move => t!("Movendo em {place}", "Moving in {place}"),
            Act::Delete => t!("Apagando em {place}", "Deleting in {place}"),
            Act::Rename => t!("Renomeando {}", "Renaming {}", self.what),
            Act::Sound => t!("Adicionando sons em {place}", "Adding sounds to {place}"),
            Act::Model if self.change.as_ref().and_then(|c| c.model.as_ref()).is_some_and(|m| m.replace) => t!("Trocando o modelo em {place}", "Replacing the model in {place}"),
            Act::Model => t!("Adicionando o modelo em {place}", "Adding the model to {place}"),
            Act::Tune => t!("Mudando sons de {place}", "Changing sounds of {place}"),
            Act::Bring => t!("Trazendo para {place}", "Bringing into {place}"),
            Act::Read => t!("Corrigindo as texturas de {place}", "Fixing the textures of {place}"),
        }
    }
}

/// Um item em texto, ou a quantidade deles.
pub fn counted(names: &[String]) -> String {
    match names {
        [one] => one.rsplit(['/', '\\']).next().unwrap_or(one).to_owned(),
        all => t!("{} itens", "{} items", all.len()),
    }
}

// ---- histórico ----

#[derive(Clone)]
pub enum Part {
    /// A versão de um pacote antes e depois da mudança. Sem versão, vale o arquivo que está no disco.
    Package { path: PathBuf, before: Option<PathBuf>, after: Option<PathBuf> },
    Disk(Vec<disk::Done>),
    /// Arquivos recortados do disco que entraram num pacote. Eles só saem do disco quando o pacote for gravado.
    Leaving(PathBuf, Vec<PathBuf>),
}

#[derive(Clone)]
pub struct Step {
    pub label: String,
    pub parts: Vec<Part>,
}

impl Step {
    fn packages(&self) -> Vec<PathBuf> {
        self.parts.iter().filter_map(|p| match p { Part::Package { path, .. } => Some(path.clone()), _ => None }).collect()
    }
}

#[derive(Default)]
pub struct History {
    past: Vec<Step>,
    future: Vec<Step>,
    /// Pastas com as versões. A chave é a pasta em que cada uma foi criada; a de sempre é a temporária.
    vaults: HashMap<PathBuf, TempDir>,
    versions: Vec<PathBuf>,
    serial: u32,
    /// Como estava cada pacote no disco quando a primeira mudança saiu dele.
    disk: HashMap<PathBuf, Stamp>,
    /// Os `Part::Leaving` de passos antigos demais para continuar no histórico.
    leaving: Vec<(PathBuf, Vec<PathBuf>)>,
}

const MAX_STEPS: usize = 20;
const MAX_BYTES: u64 = 4 << 30;

impl History {
    /// Lugar para uma versão de um pacote, com o mesmo nome de arquivo dele.
    fn slot(&mut self, package: &Path) -> Result<PathBuf, RustyRarError> {
        let size = pending::live(package).metadata().map_or(0, |m| m.len());
        let (temp, beside) = (std::env::temp_dir().join("CODRAR"), package.parent().unwrap_or(Path::new(".")).to_path_buf());
        std::fs::create_dir_all(&temp)?;
        let room = |d: &Path, spare: u64| disk::free(d) > size + spare;
        // A pasta temporária fica no disco do Windows. Se ele estiver cheio, a versão fica ao lado do pacote.
        let root = if room(&temp, 1 << 30) || !room(&beside, 1 << 30) { temp } else { beside };
        if !room(&root, 16 << 20) {
            return Err(RustyRarError::Other(tr("Falta espaço no disco para guardar a mudança.", "There is not enough disk space to keep the change.").into()));
        }
        if !self.vaults.contains_key(&root) {
            self.vaults.insert(root.clone(), TempDir::within(&root, ".codrar-")?);
        }
        self.serial += 1;
        let dir = self.vaults[&root].path().join(self.serial.to_string());
        std::fs::create_dir(&dir)?;
        let version = dir.join(package.file_name().unwrap_or_default());
        self.versions.push(version.clone());
        Ok(version)
    }

    /// Diz a cada mudança onde guardar a versão nova.
    pub fn prepare(&mut self, e: &mut Edit) -> Result<(), RustyRarError> {
        for c in [&mut e.change, &mut e.source].into_iter().flatten() {
            c.into = Some(self.slot(&c.archive)?);
        }
        Ok(())
    }

    /// Um pacote mudou de nome: os passos dele falam de um arquivo que não existe mais.
    pub fn gone(&mut self, package: &Path) {
        let about = |s: &Step| s.parts.iter().any(|p| matches!(p, Part::Package { path, .. } if path == package));
        self.past.retain(|s| !about(s));
        self.future.retain(|s| !about(s));
        self.disk.remove(package);
        self.sweep();
    }

    #[cfg(test)]
    pub fn places(&self) -> Vec<PathBuf> {
        self.vaults.values().map(|v| v.path().to_path_buf()).collect()
    }

    pub fn next(&self, redo: bool) -> Option<&Step> {
        if redo { self.future.last() } else { self.past.last() }
    }

    fn take(&mut self, redo: bool) -> Option<Step> {
        if redo { self.future.pop() } else { self.past.pop() }
    }

    /// Guarda um passo novo. `base` diz como estavam no disco os pacotes de onde ele partiu.
    pub fn push(&mut self, step: Step, base: Vec<(PathBuf, Stamp)>) {
        for (path, now) in base {
            // Outro programa mexeu no pacote desde então: os passos antigos eram de um conteúdo que não existe mais.
            if self.disk.insert(path, now).is_some_and(|old| old != now) {
                self.forget(usize::MAX);
            }
        }
        self.future.clear();
        self.past.push(step);
        self.forget(self.past.len().saturating_sub(MAX_STEPS));
        // O passo mais novo fica sempre, seja qual for o tamanho.
        while self.sweep() > MAX_BYTES && self.past.len() > 1 {
            self.forget(1);
        }
    }

    /// Esquece os passos mais antigos. As mudanças deles continuam valendo.
    fn forget(&mut self, n: usize) {
        for step in self.past.drain(..n.min(self.past.len())) {
            self.leaving.extend(step.parts.into_iter().filter_map(|p| match p { Part::Leaving(path, files) => Some((path, files)), _ => None }));
        }
    }

    /// Apaga as versões que nenhum passo usa mais. Devolve quanto as outras ocupam.
    fn sweep(&mut self) -> u64 {
        let mut used: HashSet<PathBuf> = pending::packages().iter().filter_map(|p| pending::version(p)).collect();
        for part in self.past.iter().chain(&self.future).flat_map(|s| &s.parts) {
            if let Part::Package { before, after, .. } = part {
                used.extend([before, after].into_iter().flatten().cloned());
            }
        }
        self.versions.retain(|v| {
            // Um arquivo ainda em uso, na prévia por exemplo, sai na próxima vez.
            used.contains(v) || std::fs::remove_dir_all(v.parent().unwrap_or(v)).is_err()
        });
        self.versions.iter().filter_map(|v| v.metadata().ok()).map(|m| m.len()).sum()
    }

    /// Pacotes com mudanças por aplicar que outro programa também mudou.
    pub fn outside(&self) -> Vec<PathBuf> {
        pending::packages().into_iter().filter(|p| self.disk.get(p).is_some_and(|s| stamp(p).ok() != Some(*s))).collect()
    }

    /// O que falta gravar, e onde guardar o conteúdo de agora de cada pacote para poder desfazer.
    fn plan(&mut self, backup: bool) -> Apply {
        let packages: Vec<_> = pending::packages().into_iter().map(|p| { let keep = self.slot(&p).ok(); (p, keep) }).collect();
        let in_steps = self.past.iter().flat_map(|s| &s.parts).filter_map(|p| match p { Part::Leaving(path, files) => Some((path.clone(), files.clone())), _ => None });
        let leaving = self.leaving.iter().cloned().chain(in_steps).collect();
        Apply { packages, leaving, backup }
    }

    /// Depois de gravar um pacote, o arquivo do disco é a versão nova, e o conteúdo antigo dele é mais uma versão.
    fn applied(&mut self, done: Written) {
        let Written { path, version, old, stamp } = done;
        self.disk.insert(path.clone(), stamp);
        if old.is_none() {
            self.past.clear();
            self.future.clear();
        }
        for part in self.past.iter_mut().chain(&mut self.future).flat_map(|s| &mut s.parts) {
            if let Part::Package { path: p, before, after } = part {
                for v in [before, after].into_iter().filter(|_| *p == path) {
                    *v = if *v == version { None } else if v.is_none() { old.clone() } else { v.take() };
                }
            }
        }
    }

    /// Os arquivos recortados já foram para a Lixeira, e desfazer passa a trazê-los de volta.
    fn left(&mut self, files: &[PathBuf], done: Vec<disk::Done>) {
        self.leaving.retain(|l| l.1 != files);
        for part in self.past.iter_mut().flat_map(|s| &mut s.parts) {
            if matches!(part, Part::Leaving(_, f) if f == files) {
                *part = Part::Disk(done);
                return;
            }
        }
    }

    /// Volta a valer o que está no disco. O passo que isso cria pode ser desfeito.
    fn discard(&mut self) -> Vec<PathBuf> {
        let packages = pending::packages();
        let parts = packages.iter().map(|p| Part::Package { path: p.clone(), before: pending::version(p), after: None }).collect();
        packages.iter().for_each(|p| pending::set(p, None));
        // Nada do que foi recortado no disco está nos pacotes agora, então fica onde está.
        self.leaving.clear();
        self.past.iter_mut().for_each(|s| s.parts.retain(|p| !matches!(p, Part::Leaving(..))));
        self.push(Step { label: t!("descartar alterações em {}", "discard changes in {}", named(&packages)), parts }, Vec::new());
        packages
    }
}

/// O nome de um pacote, ou quantos são.
pub fn named(packages: &[PathBuf]) -> String {
    match packages {
        [one] => file_name(one),
        all => t!("{} pacotes", "{} packages", all.len()),
    }
}

/// Volta cada parte ao que era. O passo devolvido faz o contrário. Na falha, diz se algo já tinha mudado.
pub fn revert(step: &Step) -> Result<Step, (RustyRarError, bool)> {
    let mut parts = Vec::new();
    for p in step.parts.iter().rev() {
        let new = match p {
            Part::Package { path, before, after } => match before {
                Some(v) if !v.is_file() => Err(RustyRarError::Other(tr("A versão guardada deste pacote não existe mais.", "The stored version of this package no longer exists.").into())),
                _ => {
                    pending::set(path, before.clone());
                    Ok(Part::Package { path: path.clone(), before: after.clone(), after: before.clone() })
                }
            },
            Part::Disk(done) => disk::undo(done).map(Part::Disk),
            Part::Leaving(..) => Ok(p.clone()),
        };
        parts.push(new.map_err(|e| (e, !parts.is_empty()))?);
    }
    Ok(Step { label: step.label.clone(), parts })
}

// ---- aplicar ----

/// Gravar as mudanças nos arquivos originais.
#[derive(Clone)]
pub struct Apply {
    /// Cada pacote e onde guardar o conteúdo que ele tem agora no disco.
    pub packages: Vec<(PathBuf, Option<PathBuf>)>,
    leaving: Vec<(PathBuf, Vec<PathBuf>)>,
    backup: bool,
}

/// Um pacote gravado: a versão que foi para o disco e a que estava nele.
pub struct Written {
    path: PathBuf,
    version: Option<PathBuf>,
    old: Option<PathBuf>,
    stamp: Stamp,
}

/// O que foi gravado e o que foi para a Lixeira.
#[derive(Default)]
pub struct Saved {
    written: Vec<Written>,
    left: Vec<(Vec<PathBuf>, Vec<disk::Done>)>,
}

/// Grava um pacote de cada vez. Uma falha num deles não atrapalha os outros, que já estão prontos.
pub fn save(a: &Apply, tracker: &ProgressTracker, cancel: &CancelToken) -> Result<Outcome, RustyRarError> {
    let start = Instant::now();
    let (mut out, mut saved, mut failed) = (Outcome::default(), Saved::default(), Vec::new());
    let mut copies = Vec::new();
    for (i, (path, keep)) in a.packages.iter().enumerate() {
        let n = a.packages.len() as f64;
        tracker.begin(i as f64 / n, (i + 1) as f64 / n);
        let version = pending::version(path);
        match apply_package(path, a.backup, keep.as_deref(), tracker, cancel) {
            Ok(done) => {
                copies.extend(done.backup);
                saved.written.push(Written { path: path.clone(), version, old: keep.clone().filter(|_| done.kept), stamp: done.stamp });
            }
            Err(RustyRarError::Cancelled) if saved.written.is_empty() => return Err(RustyRarError::Cancelled),
            Err(RustyRarError::Cancelled) => break,
            Err(e) => failed.push((path, e)),
        }
    }
    // Só um pacote, e não deu certo.
    if saved.written.is_empty() && failed.len() == 1 {
        return Err(failed.remove(0).1);
    }
    out.notes = failed.iter().map(|(p, e)| t!("{} não foi gravado: {}", "{} was not saved: {}", file_name(p), e)).collect();
    for (path, files) in a.leaving.iter().filter(|l| saved.written.iter().any(|w| w.path == l.0)) {
        let there: Vec<PathBuf> = files.iter().filter(|f| f.exists()).cloned().collect();
        let done = if there.is_empty() { Ok(Vec::new()) } else { disk::run(disk::Act::Recycle, &there, Path::new(""), cancel).map(|r| r.done) };
        match done {
            Ok(done) => saved.left.push((files.clone(), done)),
            Err(e) => {
                out.notes.push(t!("Os arquivos entraram em {}, mas não saíram da pasta de origem. {e}", "The files are in {}, but were not removed from the source folder. {e}", file_name(path)));
                saved.left.push((files.clone(), Vec::new()));
            }
        }
    }
    let names: Vec<PathBuf> = saved.written.iter().map(|w| w.path.clone()).collect();
    out.text = t!("Alterações aplicadas em {}.", "Changes applied to {}.", named(&names));
    match &copies[..] {
        [] => {}
        [one] => out.text += &t!(" Original guardado em {}.", " Original kept as {}.", file_name(one)),
        _ => out.text += tr(" Originais guardados com .bak no nome.", " Originals kept with .bak in the name."),
    }
    if saved.written.iter().any(|w| w.old.is_none()) {
        out.text += tr(" Não dá para desfazer: falta espaço no disco para guardar a versão anterior.", " This cannot be undone: there is no disk space to keep the previous version.");
    }
    let time = decimal(format!("{:.1} s", start.elapsed().as_secs_f64()));
    out.text += &t!(" Tempo: {time}", " Time: {time}");
    out.folder = names.first().and_then(|p| p.parent()).map(Path::to_path_buf);
    out.saved = Some(saved);
    Ok(out)
}

// ---- execução, fora da linha da janela ----

impl Take {
    /// Os arquivos extraídos, com nomes que não se repetem no destino, e o item de cada um.
    fn gather(&self, root: &Path) -> std::io::Result<Vec<(PathBuf, String)>> {
        let items = drag::found(root, &self.dir, &self.names);
        let mut used: HashSet<String> = HashSet::new();
        let mut out = Vec::new();
        for (i, p) in items.into_iter().enumerate() {
            let name = file_name(&p);
            let item = p.strip_prefix(root).unwrap_or(&p).to_string_lossy().replace('\\', "/");
            let from = p.parent().and_then(|d| d.strip_prefix(root).ok()).map(|d| d.to_string_lossy().replace('\\', "/")).unwrap_or_default();
            let there = self.beside.as_ref().filter(|b| b.0 == from).map(|b| &b.1);
            let taken = |n: &str| used.contains(&n.to_lowercase()) || there.is_some_and(|t| t.contains(&n.to_lowercase()));
            let new = if taken(&name) { copy_name(&name, p.is_dir(), &taken) } else { name.clone() };
            used.insert(new.to_lowercase());
            if new == name {
                out.push((p, item));
                continue;
            }
            let dir = root.join(format!(".colar{i}"));
            std::fs::create_dir(&dir)?;
            std::fs::rename(&p, dir.join(&new))?;
            out.push((dir.join(new), item));
        }
        Ok(out)
    }
}

/// "foto.png" vira "foto - Copia.png" e depois "foto - Copia (2).png", como no Explorer.
fn copy_name(name: &str, folder: bool, taken: &dyn Fn(&str) -> bool) -> String {
    let (stem, ext) = match name.rfind('.') {
        Some(i) if i > 0 && !folder => name.split_at(i),
        _ => (name, ""),
    };
    let word = tr("Copia", "Copy");
    let first = format!("{stem} - {word}{ext}");
    std::iter::once(first).chain((2..).map(|n| format!("{stem} - {word} ({n}){ext}"))).find(|n| !taken(n)).unwrap_or_default()
}

pub fn perform(e: &Edit, tracker: &ProgressTracker, cancel: &CancelToken) -> Result<Outcome, RustyRarError> {
    let start = Instant::now();
    let mut out = Outcome::default();
    if let Some((from, to)) = &e.rename {
        std::fs::rename(from, to)?;
        out.text = t!("Nome novo: {}.", "New name: {}.", file_name(to));
        out.step = Some(Step { label: e.label(), parts: vec![Part::Disk(vec![disk::Done::Moved { from: from.clone(), to: to.clone() }])] });
        out.fresh = vec![to.clone()];
        return Ok(out);
    }
    let mut parts = Vec::new();
    let mut ready = e.ready.lock().unwrap_or_else(|p| p.into_inner()).take();
    let from = if e.take.is_some() && ready.is_none() { 0.3 } else { 0.0 };
    let to = if e.source.is_some() { 0.6 } else { 1.0 };
    if let (Some(t), None) = (&e.take, &ready) {
        let dir = TempDir::new()?;
        tracker.begin(0.0, from);
        let root = dir.path().join("itens");
        extract_archive(&ExtractOptions { target: ExtractTarget::Custom(root.clone()), ..t.options.clone() }, 0, tracker, cancel)?;
        let files = t.gather(&root)?;
        ready = Some((dir, files));
    }
    let mut placed = Vec::new();
    if let Some(w) = e.write.first() {
        tracker.set_current_file(w.name.clone());
        if w.entry.is_none() {
            w.to_disk(cancel)?;
            out.prints.push(editor::print(w, None));
            out.text = if w.new { t!("Criado: {}.", "Created: {}.", e.what) } else { t!("Salvo: {}.", "Saved: {}.", e.what) };
            out.step = w.new.then(|| Step { label: e.label(), parts: vec![Part::Disk(vec![disk::Done::Created(w.archive.clone())])] });
            return Ok(out);
        }
        let dir = TempDir::new()?;
        let mut files = Vec::new();
        if e.write.len() == 1 {
            // Um só entra pela pasta dele, porque ainda pode não existir no pacote.
            let file = security::sanitize_extract_path(dir.path(), &w.name)?;
            std::fs::write(&file, w.bytes(cancel)?)?;
            files.push((file, String::new()));
        } else {
            // Vários ficam cada um no seu caminho: um menu procura perto dele os outros que carrega.
            for (i, w) in e.write.iter().enumerate() {
                let entry = w.entry.clone().unwrap_or_default();
                let own = security::sanitize_extract_path(dir.path(), &entry).ok().filter(|p| !p.exists());
                let file = own.map_or_else(|| security::sanitize_extract_path(dir.path(), &format!("{i}/{}", w.name)), Ok)?;
                std::fs::create_dir_all(file.parent().unwrap_or(dir.path()))?;
                std::fs::write(&file, w.bytes(cancel)?)?;
                placed.push((file, entry));
            }
        }
        ready = Some((dir, files));
    }
    let inputs: Option<Vec<PathBuf>> = ready.as_ref().map(|r| r.1.iter().map(|f| f.0.clone()).collect());
    let mut skipped = Vec::new();
    let mut change = |c: &ChangeOptions, out: &mut Outcome, span: (f64, f64)| -> Result<ChangeSummary, RustyRarError> {
        tracker.begin(span.0, span.1);
        let before = pending::version(&c.archive);
        let s = change_package(c, tracker, cancel)?;
        if s.version.is_some() {
            parts.push(Part::Package { path: c.archive.clone(), before, after: s.version.clone() });
            out.base.extend(s.stamp.map(|b| (c.archive.clone(), b)));
        }
        out.changed.push(c.archive.clone());
        for n in &s.notes {
            // Os dois pacotes de um recortar e colar podem ter a mesma observação.
            if !out.notes.contains(n) {
                out.notes.push(n.clone());
            }
        }
        Ok(s)
    };

    let mut text = String::new();
    if let Some(c) = &e.change {
        let mut c = c.clone();
        if let Some(i) = &inputs {
            c.inputs = i.clone();
        }
        if !placed.is_empty() {
            c.folder.clear();
            c.placed = placed;
        }
        if e.act == Act::Move {
            c.moved = ready.as_ref().map(|r| r.1.clone()).unwrap_or_default();
        }
        let s = match change(&c, &mut out, (from, to)) {
            Err(RustyRarError::Replaces { names, .. }) if e.write.iter().any(|w| w.new) => {
                return Err(RustyRarError::Other(t!("Já existe um item com este nome: {}.", "There is already an item with this name: {}.", names.join(", "))));
            }
            Err(why @ RustyRarError::Replaces { .. }) => {
                *e.ready.lock().unwrap_or_else(|p| p.into_inner()) = ready;
                return Err(why);
            }
            r => r?,
        };
        skipped = s.skipped;
        let (new, old, gone) = (s.added, s.replaced, s.removed);
        text = match e.act {
            Act::Delete => t!("Apagados: {gone}.", "Deleted: {gone}."),
            Act::Move => t!("Movidos: {}.", "Moved: {}.", new + old),
            Act::Create => t!("Criado: {}.", "Created: {}.", e.what),
            Act::Edit if e.write.len() > 1 => t!("Salvos: {}. Falta aplicar as alterações.", "Saved: {}. The changes still have to be applied.", e.what),
            Act::Edit => t!("Salvo: {}. Falta aplicar as alterações.", "Saved: {}. The changes still have to be applied.", e.what),
            Act::Rename => t!("Nome novo: {}.", "New name: {}.", c.rename.first().map(|r| counted(&[r.1.clone()])).unwrap_or_default()),
            Act::Sound if old == 0 => t!("Sons novos: {new}.", "New sounds: {new}."),
            Act::Sound => t!("Sons novos: {new}. Trocados: {old}.", "New sounds: {new}. Replaced: {old}."),
            Act::Model if old > 0 => t!("Modelo trocado: {}.", "Model replaced: {}.", e.what),
            Act::Model => t!("Modelo novo: {}.", "New model: {}.", e.what),
            Act::Tune => t!("Sons mudados: {}.", "Sounds changed: {}.", c.tunes.len() + c.louder.len()),
            Act::Read => t!("O jogo agora lê {} com este pacote.", "The game now reads {} with this package.", e.what),
            Act::Bring => t!("Trazidos: {new}. Substituídos: {old}.", "Brought: {new}. Replaced: {old}."),
            Act::Insert | Act::Paste => t!("Adicionados: {new}. Substituídos: {old}.", "Added: {new}. Replaced: {old}."),
        };
        if !skipped.is_empty() {
            text += &t!(" Pulados: {}.", " Skipped: {}.", skipped.len());
        }
        out.prints = e.write.iter().map(|w| editor::print(w, c.password.as_deref())).collect();
        if e.write.is_empty() {
            out.fresh = c.inputs;
        }
    }
    let mut disk_done = Vec::new();
    if let Some((act, items, to)) = &e.disk {
        let items = inputs.as_deref().unwrap_or(items);
        let r = disk::run(*act, items, to, cancel)?;
        let n = r.done.len();
        text = match act {
            disk::Act::Copy | disk::Act::Place => t!("Colados: {n}.", "Pasted: {n}."),
            disk::Act::Move => t!("Movidos: {n}.", "Moved: {n}."),
            disk::Act::Recycle => t!("Movidos para a Lixeira: {n}.", "Moved to the Recycle Bin: {n}."),
        };
        if n < items.len() && !r.lost {
            text += &t!(" Ficaram de fora: {}.", " Left out: {}.", items.len() - n);
        }
        if r.lost {
            text += tr(" Não dá para desfazer, porque arquivos antigos foram substituídos ou apagados de vez.", " This cannot be undone, because old files were replaced or permanently deleted.");
        } else {
            disk_done.extend(r.done.iter().cloned());
        }
        out.fresh = r.done.iter().filter_map(|d| match d { disk::Done::Created(p) | disk::Done::Moved { to: p, .. } => Some(to.join(p.file_name()?)), _ => None }).collect();
        // Quem recusou parte da cópia fica com os itens nos dois lugares, e não em nenhum.
        if e.source.is_some() && n < items.len() {
            out.notes.push(tr("Nem todos os itens foram colados, então nada saiu do pacote de origem.", "Not every item was pasted, so nothing was removed from the source package.").into());
            out.step = (!disk_done.is_empty()).then(|| Step { label: e.label(), parts: vec![Part::Disk(disk_done)] });
            out.text = text;
            return Ok(out);
        }
    }

    // Daqui em diante os itens já chegaram: uma falha vira uma observação.
    if let Some(c) = &e.source {
        // O que foi pulado continua no pacote de origem.
        let files = ready.as_ref().map_or(&[][..], |r| &r.1);
        let Some(stay) = origins(&c.archive, c.password.as_deref(), files, &skipped) else {
            out.notes.push(tr("Nem todos os itens foram colados, então nada saiu do pacote de origem.", "Not every item was pasted, so nothing was removed from the source package.").into());
            out.step = (!parts.is_empty()).then(|| Step { label: e.label(), parts });
            out.text = text;
            return Ok(out);
        };
        let c = &ChangeOptions { stay, ..c.clone() };
        let name = file_name(&c.archive);
        match change(c, &mut out, (to, 1.0)) {
            Ok(s) => text += &t!(" Tirados de {name}: {}.", " Removed from {name}: {}.", s.removed),
            Err(e) => out.notes.push(t!("Os itens foram colados, mas não saíram de {name}. {e}", "The items were pasted, but were not removed from {name}. {e}")),
        }
    }
    let recycle: Vec<PathBuf> = e.recycle.iter().filter(|p| !skipped.iter().any(|s| s.starts_with(p))).cloned().collect();
    if !recycle.is_empty() {
        if !parts.is_empty() {
            text += tr(" Os arquivos recortados vão para a Lixeira quando você aplicar.", " The cut files go to the Recycle Bin when you apply.");
            parts.push(Part::Leaving(e.place.clone(), recycle));
        }
    } else if !disk_done.is_empty() {
        parts.push(Part::Disk(disk_done));
    }
    let time = decimal(format!("{:.1} s", start.elapsed().as_secs_f64()));
    out.text = text + &t!(" Tempo: {time}", " Time: {time}");
    out.step = (!parts.is_empty()).then(|| Step { label: e.label(), parts });
    Ok(out)
}

// ---- comandos da janela ----

/// O que a pessoa copiou ou recortou aqui.
pub struct Clip {
    pub data: drag::Clip,
    pub cut: bool,
    /// Caminhos no pacote ou no disco.
    pub paths: HashSet<String>,
    /// De que pacote os itens vieram.
    from: Option<Take>,
}

impl Clip {
    /// Os itens recortados aparecem apagados na lista.
    pub fn dims(&self, package: Option<&Path>) -> bool {
        self.cut && self.from.as_ref().map(|t| t.options.archive_path.as_path()) == package && self.data.current()
    }
}

/// O que fazer depois do aviso.
#[derive(Clone)]
pub enum Next {
    Run(Edit),
    Cut,
}

fn parent(path: &str) -> &str {
    path.rsplit_once('/').map_or("", |x| x.0)
}

fn kind(path: &str) -> &str {
    path.split('/').next().unwrap_or_default()
}

impl App {
    fn idle(&self) -> bool {
        self.job.is_none() && self.loading.is_none()
    }

    /// O pacote aberto aceita mudanças, ou é uma pasta do disco.
    pub fn editable(&self) -> bool {
        self.doc.as_ref().is_none_or(|d| d.listing.format.supports_insert())
    }

    /// Os comandos de edição só valem com o modo de edição ligado. Desligado, diz como ligar.
    pub fn edit_off(&mut self) -> bool {
        if !self.cfg.edit_mode {
            self.status = tr("Ligue o Modo de edição, na barra de cima, para inserir, criar, editar, apagar, copiar, colar, recortar, desfazer ou refazer.", "Turn on Edit mode, in the top bar, to insert, create, edit, delete, copy, paste, cut, undo or redo.").into();
        }
        !self.cfg.edit_mode
    }

    pub fn edit_mode_changed(&mut self) {
        self.cfg.save();
        if self.cfg.edit_mode {
            self.status = tr("Modo de edição ligado.", "Edit mode is on.").into();
            return;
        }
        self.status = tr("Modo de edição desligado.", "Edit mode is off.").into();
        // Um recorte pendente tiraria os itens do pacote ao ser colado no Explorer.
        if let Some(c) = self.clip.take_if(|c| c.cut) {
            c.data.clear();
        }
    }

    pub fn can_paste(&self) -> bool {
        self.cfg.edit_mode && self.idle() && self.editable() && drag::has_files()
    }

    fn chosen(&self) -> Vec<String> {
        self.rows.iter().filter(|r| self.selected.contains(&r.path)).map(|r| r.path.clone()).collect()
    }

    fn read_only(&mut self) {
        self.status = tr("Este formato só pode ser lido.", "This format can only be read.").into();
    }

    /// Mostra o aviso antes de mudar um pacote, se a pessoa não o desligou.
    pub fn warn(&mut self, e: Edit) {
        if self.cfg.warn_insert { self.dialog = Some(Dialog::Warn(e.act, e.what.clone(), e.place.clone(), Box::new(Next::Run(e)))) } else { self.run(Task::Edit(Box::new(e))) }
    }

    pub fn proceed(&mut self, next: Next) {
        match next {
            Next::Run(e) => self.run(Task::Edit(Box::new(e))),
            Next::Cut => self.copy_now(true),
        }
    }

    pub fn delete(&mut self) {
        if self.edit_off() {
            return;
        }
        let items = self.chosen();
        if items.is_empty() || !self.idle() {
            return;
        }
        let what = counted(&items);
        let Some(d) = &self.doc else {
            let mut e = Edit::new(Act::Delete, what, &self.folder);
            e.disk = Some((disk::Act::Recycle, items.iter().map(PathBuf::from).collect(), PathBuf::new()));
            self.dialog = Some(Dialog::Recycle(Box::new(e)));
            return;
        };
        if !self.editable() {
            return self.read_only();
        }
        let mut e = Edit::new(Act::Delete, what, &d.path);
        e.change = Some(self.removal(d.path.clone(), d.password.clone(), items));
        self.warn(e);
    }

    fn removal(&self, archive: PathBuf, password: Option<String>, remove: Vec<String>) -> ChangeOptions {
        ChangeOptions { archive, remove, password, existing: self.existing(), ..Default::default() }
    }

    /// Perguntar antes de substituir itens, ou trocar sem perguntar.
    pub fn existing(&self) -> Existing {
        if self.cfg.warn_replace { Existing::Ask } else { Existing::Replace }
    }

    pub fn copy(&mut self, cut: bool) {
        if self.edit_off() {
            return;
        }
        let items = self.chosen();
        if items.is_empty() || !self.idle() {
            return;
        }
        match &self.doc {
            Some(_) if cut && !self.editable() => self.read_only(),
            Some(d) if cut && self.cfg.warn_insert => self.dialog = Some(Dialog::Warn(Act::Move, counted(&items), d.path.clone(), Box::new(Next::Cut))),
            _ => self.copy_now(cut),
        }
    }

    fn copy_now(&mut self, cut: bool) {
        // Um item recortado sai do pacote, então vai no formato original.
        let Some(source) = self.source(cut) else { return };
        let from = match &source {
            drag::Source::Files(_) => None,
            drag::Source::Package { options, dir, names } => Some(Take {
                options: ExtractOptions { convert: false, decompile: false, ..options.clone() },
                dir: dir.clone(),
                names: names.clone(),
                beside: None,
            }),
        };
        let items = self.chosen();
        match drag::Clip::new(source, cut, self.tx.clone(), self.ctx.clone()) {
            Ok(data) => {
                let what = counted(&items);
                self.status = if cut { t!("Recortado: {what}", "Cut: {what}") } else { t!("Copiado: {what}", "Copied: {what}") };
                self.clip = Some(Clip { data, cut, paths: items.into_iter().collect(), from });
            }
            Err(e) => self.dialog = Some(Dialog::Error(t!("Não foi possível copiar: {e}", "Copying failed: {e}"))),
        }
    }

    /// Cola na pasta aberta, ou em `into`.
    pub fn paste(&mut self, into: Option<String>) {
        if self.edit_off() || !self.idle() {
            return;
        }
        if !self.editable() {
            return self.read_only();
        }
        let own = self.clip.as_ref().filter(|c| c.data.current());
        let cut = own.is_some_and(|c| c.cut);
        let edit = match own.and_then(|c| Some((c, c.from.clone()?))) {
            Some((c, take)) => {
                let mut items: Vec<String> = c.paths.iter().cloned().collect();
                items.sort_unstable();
                let from = take.options.archive_path.clone();
                let to = self.doc.as_ref().map(|d| d.path.clone());
                match to.filter(|to| *to != from).and_then(|to| self.crossing(&from, &to, &items)) {
                    Some(Ok(model)) => return self.model_from(from, Some(model), None),
                    Some(Err(why)) => Err(why),
                    None => self.paste_items(take, items, cut, into),
                }
            }
            None => self.paste_files(into),
        };
        match edit {
            Ok(mut e) => {
                if cut {
                    e.once = Some(drag::serial());
                }
                // Dentro do mesmo pacote, o aviso já veio na hora de recortar.
                let warned = e.act == Act::Move && e.source.is_none();
                if e.change.is_some() && !warned { self.warn(e) } else { self.run(Task::Edit(Box::new(e))) }
            }
            Err(why) => self.status = why,
        }
    }

    /// Itens copiados ou recortados num pacote, neste ou em outro.
    fn paste_items(&self, mut take: Take, items: Vec<String>, cut: bool, into: Option<String>) -> Result<Edit, String> {
        let origin = take.options.archive_path.clone();
        let removal = || self.removal(origin.clone(), take.options.password.clone(), items.clone());
        let what = counted(&items);
        let Some(d) = &self.doc else {
            let to = into.map_or_else(|| self.folder.clone(), PathBuf::from);
            let mut e = Edit::new(Act::Paste, what, &to);
            e.source = cut.then(removal);
            // Fora de um pacote, a cópia segue as opções de conversão, como ao arrastar.
            take.options.convert = !cut && self.cfg.convert;
            take.options.decompile = !cut && self.cfg.decompile;
            e.disk = Some((disk::Act::Place, Vec::new(), to));
            e.take = Some(take);
            return Ok(e);
        };
        let mut folder = into.unwrap_or_else(|| self.insert_folder());
        let same = origin == d.path;
        let format = d.listing.format;
        if same && matches!(format, ArchiveFormat::Ipak | ArchiveFormat::SoundBank) {
            return Err(tr("Este tipo de pacote não tem pastas: os itens já estão nele.", "This type of package has no folders: the items are already in it.").into());
        }
        if format == ArchiveFormat::FastFile && detect_format(&origin).is_ok_and(|f| f == format) && items.iter().any(|p| kind(p) != kind(&folder)) {
            // Num FF a primeira pasta é o tipo do item. Vindo de outro FF, cada item vai para a do tipo dele.
            if same {
                return Err(tr("Num .ff, a primeira pasta é o tipo do item. Ele só pode ser colado dentro dela.", "In a .ff, the first folder is the type of the item. It can only be pasted inside that folder.").into());
            }
            folder.clear();
        }
        // Entre dois .ff do mesmo jogo, os itens vêm inteiros, com o que usam, sem passar por um arquivo convertido.
        if !same && !cut && format == ArchiveFormat::FastFile && (folder.is_empty() || items.iter().all(|p| parent(p) == folder)) && can_graft(&origin, &d.path, &items) {
            let mut e = Edit::new(Act::Paste, what, &d.path);
            e.change = Some(ChangeOptions { graft: Some(Graft { from: origin, items }), ..self.removal(d.path.clone(), d.password.clone(), Vec::new()) });
            return Ok(e);
        }
        if same && items.iter().any(|p| folder == *p || folder.starts_with(&format!("{p}/"))) {
            return Err(tr("Uma pasta não pode ir para dentro dela mesma.", "A folder cannot go inside itself.").into());
        }
        if same && cut && items.iter().all(|p| parent(p) == folder) {
            return Err(tr("Os itens já estão nesta pasta.", "The items are already in this folder.").into());
        }
        if same && !cut {
            let prefix = if folder.is_empty() { String::new() } else { format!("{folder}/") };
            let names = d.listing.entries.iter().filter_map(|e| e.path.strip_prefix(&prefix)?.split('/').next()).map(str::to_lowercase).collect();
            take.beside = Some((folder.clone(), names));
        }
        let mut e = Edit::new(if same && cut { Act::Move } else { Act::Paste }, what, &d.path);
        e.source = (cut && !same).then(removal);
        let remove = if same && cut { items.clone() } else { Vec::new() };
        e.change = Some(ChangeOptions { folder, exact: same, ..self.removal(d.path.clone(), d.password.clone(), remove) });
        e.take = Some(take);
        Ok(e)
    }

    /// Arquivos copiados ou recortados no Explorer, ou numa pasta do disco aberta aqui.
    fn paste_files(&self, into: Option<String>) -> Result<Edit, String> {
        let Some((files, cut)) = drag::clipboard_files() else {
            return Err(tr("Não há arquivos para colar. Copie antes algum item.", "There are no files to paste. Copy an item first.").into());
        };
        let what = counted(&files.iter().map(|p| p.to_string_lossy().into_owned()).collect::<Vec<_>>());
        let mut e = match &self.doc {
            Some(d) => {
                let mut e = Edit::new(Act::Paste, what, &d.path);
                let folder = into.unwrap_or_else(|| self.insert_folder());
                if cut {
                    e.recycle = files.clone();
                }
                e.change = Some(ChangeOptions { inputs: files, folder, ..self.removal(d.path.clone(), d.password.clone(), Vec::new()) });
                e
            }
            None => {
                let to = into.map_or_else(|| self.folder.clone(), PathBuf::from);
                let mut e = Edit::new(if cut { Act::Move } else { Act::Paste }, what, &to);
                e.disk = Some((if cut { disk::Act::Move } else { disk::Act::Copy }, files, to));
                e
            }
        };
        e.once = cut.then(drag::serial);
        Ok(e)
    }

    /// Outro programa colou o que foi recortado aqui: os itens saem do pacote.
    pub fn finish_cut(&mut self) {
        let Some(c) = self.clip.as_ref().filter(|c| c.cut && c.from.is_some()) else { return };
        if self.job.is_some() || self.dialog.is_some() || !c.data.taken() {
            return;
        }
        let Some(c) = self.clip.take() else { return };
        c.data.clear();
        let Some(take) = &c.from else { return };
        let items: Vec<String> = c.paths.iter().cloned().collect();
        let mut e = Edit::new(Act::Delete, counted(&items), &take.options.archive_path);
        e.change = Some(self.removal(take.options.archive_path.clone(), take.options.password.clone(), items));
        self.run(Task::Edit(Box::new(e)));
    }

    /// Os itens recortados já foram colados.
    pub fn used(&mut self, once: Option<u32>) {
        let Some(serial) = once else { return };
        match self.clip.take() {
            Some(c) if c.data.current() => c.data.clear(),
            Some(c) => self.clip = Some(c),
            None if drag::serial() == serial => drag::clear(),
            None => {}
        }
    }

    pub fn undo(&mut self, redo: bool) {
        if self.edit_off() || !self.idle() {
            return;
        }
        let Some(step) = self.history.take(redo) else {
            self.status = if redo { tr("Não há nada para refazer.", "There is nothing to redo.") } else { tr("Não há nada para desfazer.", "There is nothing to undo.") }.into();
            return;
        };
        let title = if redo { t!("Refazendo: {}", "Redoing: {}", step.label) } else { t!("Desfazendo: {}", "Undoing: {}", step.label) };
        self.start(title, move |_, _| {
            let r = revert(&step).map_err(|(e, partly)| (e, step, partly));
            Msg::Reverted(redo, r)
        });
    }

    pub fn reverted(&mut self, redo: bool, r: Result<Step, (RustyRarError, Step, bool)>) {
        self.job = None;
        match r {
            Ok(step) => {
                let text = if redo { t!("Refeito: {}", "Redone: {}", step.label) } else { t!("Desfeito: {}", "Undone: {}", step.label) };
                let changed = step.packages();
                if redo { self.history.past.push(step) } else { self.history.future.push(step) }
                self.reload(text, &changed, Vec::new());
            }
            Err((e, step, partly)) => {
                let changed = step.packages();
                // Um arquivo em uso agora pode estar livre daqui a pouco.
                if !partly && matches!(e, RustyRarError::Io(_) | RustyRarError::Cancelled) {
                    if redo { self.history.future.push(step) } else { self.history.past.push(step) }
                }
                let text = crate::app::sentence(&e.to_string());
                self.reload(String::new(), &changed, Vec::new());
                self.dialog = Some(Dialog::Error(text));
            }
        }
    }

    // ---- aplicar ----

    /// Grava as mudanças nos arquivos originais, com o aviso antes.
    pub fn apply(&mut self) {
        // O que falta salvar no editor entra junto. Se um script tiver um erro, nada é aplicado.
        if self.job.is_none() && !self.tabs.unsaved(&After::Apply).is_empty() {
            return self.save_all(After::Apply);
        }
        if pending::packages().is_empty() || !self.idle() {
            return;
        }
        // Passar por cima do que outro programa gravou nunca é feito sem perguntar.
        if self.cfg.warn_apply || !self.history.outside().is_empty() {
            self.ask_apply(false);
        } else {
            self.apply_now();
        }
    }

    pub fn ask_apply(&mut self, quit: bool) {
        self.dialog = Some(Dialog::Apply { packages: pending::packages(), outside: self.history.outside(), quit });
    }

    pub fn apply_now(&mut self) {
        if self.job.is_none() {
            let plan = self.history.plan(self.cfg.backup_insert);
            self.run(Task::Apply(Box::new(plan)));
        }
    }

    pub fn saved(&mut self, saved: Saved) {
        for w in saved.written {
            self.history.applied(w);
        }
        for (files, done) in saved.left {
            self.history.left(&files, done);
        }
        self.history.sweep();
    }

    pub fn discard(&mut self) {
        if pending::packages().is_empty() || !self.idle() {
            return;
        }
        let packages = self.history.discard();
        let text = t!("Alterações descartadas em {}. Desfazer traz elas de volta.", "Changes discarded in {}. Undo brings them back.", named(&packages));
        self.reload(text, &packages, Vec::new());
    }

    /// Fechar a janela com mudanças por aplicar pergunta o que fazer com elas.
    pub fn closing(&mut self) {
        let asked = self.ctx.input(|i| i.viewport().close_requested());
        let unsaved = !self.tabs.unsaved(&After::Quit).is_empty();
        if !asked || self.leaving || !unsaved && pending::packages().is_empty() {
            return;
        }
        self.ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
        if self.job.is_none() {
            self.leave_text(After::Quit);
        }
    }

    pub fn leave(&mut self) {
        self.leaving = true;
        self.ctx.send_viewport_cmd(egui::ViewportCommand::Close);
    }

    /// Pede a senha se um dos itens escolhidos precisa dela.
    pub fn locked(&mut self, items: &[String]) -> bool {
        let Some(d) = self.doc.as_ref().filter(|d| d.password.is_none()) else { return false };
        let inside: HashSet<&str> = items.iter().map(String::as_str).collect();
        let locked = d.listing.entries.iter().any(|e| e.encrypted && inside.contains(e.path.as_str()));
        if locked {
            self.status = tr("Digite a senha e tente de novo.", "Enter the password and try again.").into();
            self.dialog = Some(Dialog::Password { wait: Waiting::Preview, text: String::new(), wrong: false });
        }
        locked
    }
}
