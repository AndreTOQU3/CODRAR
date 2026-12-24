//! Estado do programa e trabalhos em segundo plano. O desenho fica em `views`.
use crate::band::Band;
use crate::config::Config;
use crate::player::Player;
use crate::edit::{self, Act, Clip, Edit, History, Next, Step};
use crate::editor::{Loaded, NewFile};
use crate::panels::Panel;
use crate::preview::{self, Content, Reply, Request};
use crate::suggest::Scripts;
use crate::tabs::{After, Tabs};
use crate::tools::{Form, NewSounds, Slot, Work};
use crate::{Action, Startup, drag, shell, solid, theme};
use eframe::egui;
use rustyrar_core::cod::{fastfile::Game, lang::{english, tr}, mesh::{Look, Mode}, t};
use rustyrar_core::*;
use std::collections::{BTreeMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex};
use std::time::Duration;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kind {
    Folder,
    Package,
    Image,
    Audio,
    Script,
    Model,
    Material,
    Text,
    Other,
}

impl Kind {
    /// O editor tenta abrir. Se o conteúdo não for texto, ele avisa.
    pub fn in_editor(self) -> bool {
        !matches!(self, Self::Folder | Self::Package | Self::Image | Self::Audio)
    }

    pub const FILTERS: [Self; 7] = [Self::Image, Self::Audio, Self::Script, Self::Model, Self::Material, Self::Text, Self::Other];

    pub fn label(self) -> &'static str {
        match self {
            Self::Folder => tr("Pastas", "Folders"),
            Self::Package => tr("Pacotes", "Packages"),
            Self::Image => tr("Imagens", "Images"),
            Self::Audio => tr("Áudio", "Audio"),
            Self::Script => "Scripts",
            Self::Model => tr("Modelos", "Models"),
            Self::Material => tr("Materiais", "Materials"),
            Self::Text => tr("Textos", "Texts"),
            Self::Other => tr("Outros", "Other"),
        }
    }

    pub fn icon(self) -> &'static str {
        match self {
            Self::Folder => "📁",
            Self::Package => "📦",
            Self::Image => "🖼",
            Self::Audio => "🔊",
            Self::Script => "📜",
            Self::Model => "🔷",
            Self::Material => "🎨",
            Self::Text => "📄",
            Self::Other => "▪",
        }
    }

    pub fn of(path: &str) -> Self {
        let lower = path.to_ascii_lowercase();
        let name = lower.rsplit('/').next().unwrap_or(&lower);
        let ext = name.rsplit_once('.').map_or("", |x| x.1);
        match ext {
            "iwi" | "dds" | "png" | "jpg" | "jpeg" | "tga" | "bmp" | "gif" | "webp" | "ico" | "tif" | "tiff" => return Self::Image,
            "wav" | "xwma" | "wma" | "flac" | "mp3" | "ogg" | "oga" | "m4a" | "aac" | "aif" | "aiff" | "caf" => return Self::Audio,
            "ff" | "iwd" | "ipak" | "sabs" | "sabl" | "zip" | "rar" | "7z" | "tar" | "gz" | "tgz" | "zst" | "pk3" => return Self::Package,
            "gsc" | "csc" | "lua" => return Self::Script,
            _ => {}
        }
        match lower.split('/').next().unwrap_or_default() {
            "xmodel" | "xanim" | "xmodelalias" | "xmodelpieces" | "model_export" => return Self::Model,
            "material" | "techniqueset" | "techset" => return Self::Material,
            _ => {}
        }
        match ext {
            "txt" | "csv" | "cfg" | "str" | "json" | "menu" | "vision" | "xml" | "ini" | "md" | "log" | "atr" | "graph" | "sun" | "shock" | "rmb" | "def" | "arena" | "ents" => Self::Text,
            _ => Self::Other,
        }
    }
}

#[derive(Clone)]
pub struct Row {
    pub path: String,
    pub name: String,
    pub kind: Kind,
    pub size: Option<u64>,
    pub packed: Option<u64>,
    pub note: String,
    pub modified: String,
    /// Só o nome é conhecido: não há conteúdo para abrir.
    pub empty: bool,
}

/// Um trecho clicável do endereço.
pub enum Place {
    Disk(PathBuf),
    Package(String),
}

pub struct Doc {
    pub path: PathBuf,
    pub listing: ArchiveListing,
    pub password: Option<String>,
    pub dir: String,
    pub counts: BTreeMap<u8, usize>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Sort {
    Name,
    Size,
    Packed,
    Note,
    Modified,
}

#[derive(Clone)]
pub enum Task {
    Extract(ExtractOptions),
    Create(CreateOptions),
    Test(PathBuf, Option<String>),
    Edit(Box<Edit>),
    Apply(Box<edit::Apply>),
    Tool(Work),
}

pub struct Job {
    pub title: String,
    pub progress: Arc<Mutex<Option<ProgressEvent>>>,
    pub cancel: CancelToken,
}

pub enum Waiting {
    Open(PathBuf),
    Task(Task),
    Preview,
    /// Itens do pacote, para o editor.
    Text(PathBuf, Vec<String>),
}

pub struct NewArchive {
    pub inputs: Vec<PathBuf>,
    pub output: PathBuf,
    pub format: ArchiveFormat,
    pub level: CompressionLevel,
    pub password: String,
}

pub enum Dialog {
    Password { wait: Waiting, text: String, wrong: bool },
    /// Uma extração, e um dos arquivos que já existem no destino.
    Overwrite(Task, String),
    /// Itens do pacote que a mudança substituiria, e se dá para pular esses e seguir com os outros.
    Replace { edit: Box<Edit>, names: Vec<String>, others: bool },
    Create(NewArchive),
    /// O aviso antes de mudar um pacote: o que muda, quais itens e onde.
    Warn(Act, String, PathBuf, Box<Next>),
    /// Arquivos soltos na janela, quando há mais de uma coisa a fazer com eles.
    Dropped(crate::drop::Dropped),
    /// Gravar as mudanças nos pacotes. `outside` são os que outro programa também mudou. Com `quit`, a janela está fechando.
    Apply { packages: Vec<PathBuf>, outside: Vec<PathBuf>, quit: bool },
    NewFile(NewFile),
    /// Uma das janelas do menu Ferramentas.
    Tool(Form),
    /// Há textos no editor que não foram salvos, e a pessoa quer sair deles.
    Unsaved(After),
    /// Arquivos do disco que vão para a Lixeira.
    Recycle(Box<Edit>),
    /// Resultado de uma mudança que pede atenção.
    Notes { text: String, notes: Vec<String> },
    Settings { shell: bool },
    Error(String),
}

pub enum Pick {
    Open(PathBuf),
    /// Uma pasta para carregar inteira.
    Load(PathBuf),
    ExtractTo(PathBuf),
    Inputs(Vec<PathBuf>),
    /// Arquivos a inserir e a pasta do pacote que os recebe.
    Insert(Vec<PathBuf>, String),
    Output(PathBuf),
    /// Uma pasta para a janela de uma ferramenta.
    Tool(Slot, PathBuf),
    /// O pacote que será comparado com o aberto.
    Other(PathBuf),
    /// Áudios que viram sons novos.
    Sounds(Vec<PathBuf>),
    /// O .glb que vira um modelo novo.
    Model(PathBuf),
    /// O .glb que fica no lugar de um modelo, e o nome dele.
    Swap(PathBuf, String),
    /// O .ff de onde vêm os modelos de uma animação.
    House(PathBuf),
    /// O .glb com o movimento novo de uma animação.
    Motion(PathBuf),
    /// Onde fica um jogo.
    Game(Game, PathBuf),
}

/// O que um trabalho terminado mostra na janela.
#[derive(Default)]
pub struct Outcome {
    pub text: String,
    pub folder: Option<PathBuf>,
    pub notes: Vec<String>,
    /// Arquivos que entraram e pacotes que mudaram.
    pub fresh: Vec<PathBuf>,
    pub changed: Vec<PathBuf>,
    pub step: Option<Step>,
    /// Como estavam no disco os pacotes de onde a mudança partiu.
    pub base: Vec<(PathBuf, change::Stamp)>,
    pub saved: Option<edit::Saved>,
    /// A marca de cada texto que o editor gravou.
    pub prints: Vec<Option<u64>>,
    /// Pacotes criados, e os que mudaram de nome: o caminho antigo e o novo.
    pub made: Vec<PathBuf>,
    pub moved: Vec<(PathBuf, PathBuf)>,
}

/// Como a janela fica quando o pacote ou a pasta reabre depois de uma mudança.
struct Back {
    dir: String,
    status: String,
    inputs: Vec<PathBuf>,
    filter: Option<Kind>,
    search: String,
    /// Linha em que a pessoa estava.
    row: usize,
    /// O item que o editor acabou de salvar.
    item: Option<String>,
}

pub enum Msg {
    Opened(PathBuf, Option<String>, Result<ArchiveListing, RustyRarError>),
    Folder(PathBuf, Result<Vec<Row>, String>),
    Done(Task, Result<Outcome, RustyRarError>),
    /// Uma mudança desfeita (ou refeita), com o que é preciso para voltar dela.
    Reverted(bool, Result<Step, (RustyRarError, Step, bool)>),
    Saved(Result<PathBuf, String>),
    /// Itens soltos em outro programa: quantos arquivos saíram e quantos scripts não foram descompilados.
    Dragged(Result<(u64, u64), RustyRarError>),
    Picked(Option<Pick>),
    /// Um texto foi para a área de transferência, ou por que não foi.
    Copied(Result<(), String>),
    /// As funções dos scripts de um pacote ou de uma pasta, para o preenchimento automático.
    Scripts(Scripts),
    /// O primeiro texto da fila do editor foi lido.
    Text { password: Option<String>, result: Result<Loaded, RustyRarError> },
    /// O que há na pasta de um projeto, com as escolhas que valiam quando ela foi lida.
    Plan(PathBuf, Box<project::Project>, Result<project::Plan, String>),
    /// Os áudios escolhidos, prontos para a pessoa dizer como tocam.
    Audio(Result<Box<NewSounds>, RustyRarError>),
    /// O .glb que vai virar um modelo foi lido.
    Figure(Result<Box<crate::figure::Figure>, RustyRarError>),
    /// Os modelos do .ff que a pessoa abriu para escolher um.
    Models(Result<Box<crate::figure::Choose>, RustyRarError>),
    /// Uma busca nos textos: o que foi procurado, em que versão do pacote e o que achou.
    Found(String, Option<PathBuf>, Result<texts::Hits, RustyRarError>),
    Compared(PathBuf, PathBuf, Result<compare::Compared, RustyRarError>),
    /// As linhas que mudam num item dos dois pacotes, ou por que não dá para mostrar.
    Lines(String, Result<Vec<Option<compare::Line>>, String>),
    Sounds(PathBuf, Option<PathBuf>, Result<Vec<sounds::Sound>, RustyRarError>),
    Checked(Box<crate::checkup::Checked>),
    Verified(Box<crate::verify::Verified>),
    Located(scripts::Wanted, Result<scripts::Found, RustyRarError>),
    /// O índice de um jogo inteiro.
    Library(Game, Result<library::Library, RustyRarError>),
    /// Uma pasta inteira foi lida.
    Loaded(Result<Box<crate::shelf::Loaded>, RustyRarError>),
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Channels {
    Rgba,
    Rgb,
    Alpha,
}

pub struct View {
    pub name: String,
    pub request: (PathBuf, Option<String>),
    pub reply: Option<Reply>,
    pub texture: Option<egui::TextureHandle>,
    pub channels: Channels,
    /// Zero ajusta a imagem ao painel.
    pub zoom: f32,
    pub pan: egui::Vec2,
    /// Ponto em que a reprodução atual começou.
    pub from: Duration,
    /// Quantas vezes o som vai ficar mais alto no jogo.
    pub gain: f32,
    /// De onde se vê um modelo, e como estava o desenho que está em `texture`.
    pub look: Look,
    pub drawn: Option<solid::Drawn>,
    /// Mostra o texto de um modelo em vez da forma.
    pub data: bool,
    /// A animação que está tocando, e os modelos que a pessoa escolheu para ela.
    pub play: crate::motion::Play,
    pub cast: Option<rustyrar_core::scene::Cast>,
    pub house: Option<PathBuf>,
}

impl View {
    pub fn new(name: String, request: (PathBuf, Option<String>)) -> Self {
        Self {
            name,
            request,
            reply: None,
            texture: None,
            channels: Channels::Rgba,
            zoom: 0.0,
            pan: egui::Vec2::ZERO,
            from: Duration::ZERO,
            gain: 1.0,
            look: Look::default(),
            drawn: None,
            data: false,
            play: Default::default(),
            cast: None,
            house: None,
        }
    }
}

pub struct App {
    pub ctx: egui::Context,
    pub cfg: Config,
    pub tx: Sender<Msg>,
    rx: Receiver<Msg>,
    preview_tx: Sender<Request>,
    preview_rx: Receiver<Reply>,
    serial: u64,
    pub doc: Option<Doc>,
    pub loading: Option<PathBuf>,
    pub folder: PathBuf,
    folder_rows: Vec<Row>,
    pub rows: Vec<Row>,
    pub filter: Option<Kind>,
    pub search: String,
    pub sort: (Sort, bool),
    pub selected: HashSet<String>,
    pub anchor: usize,
    pub scroll_to: Option<usize>,
    pub view: Option<View>,
    pub player: Player,
    pub job: Option<Job>,
    pub dialog: Option<Dialog>,
    pub status: String,
    pub result_folder: Option<PathBuf>,
    pub picking: bool,
    pub focus_search: bool,
    /// O retângulo de seleção que está sendo arrastado na lista.
    pub band: Option<Band>,
    /// Itens da lista começaram a ser arrastados.
    pub dragged: bool,
    /// O botão foi solto fora da janela.
    dropped_outside: bool,
    ask_target: bool,
    pub want_item: Option<String>,
    back: Option<Back>,
    pub clip: Option<Clip>,
    /// O que aparece no lugar da lista.
    pub panel: Option<Panel>,
    /// Como a pessoa escolheu ver os modelos: com texturas, só a forma ou com linhas.
    pub view_mode: Mode,
    /// A pasta que a pessoa carregou inteira.
    pub loaded: Option<crate::shelf::Loaded>,
    /// Áudios que viram sons novos assim que nada mais estiver na frente.
    pub audio: Vec<PathBuf>,
    pub tabs: Tabs,
    /// As observações que a pessoa já viu.
    told: HashSet<String>,
    pub history: History,
    /// Fechar a janela depois de gravar as mudanças.
    pub quitting: bool,
    /// A janela pode fechar sem perguntar.
    pub leaving: bool,
    title: String,
    capture: Option<PathBuf>,
    show: Option<String>,
    settled: u32,
}

pub fn human(n: u64) -> String {
    let mut v = n as f64;
    for unit in ["B", "KB", "MB", "GB"] {
        if v < 1024.0 || unit == "GB" {
            return if unit == "B" { format!("{n} B") } else { decimal(format!("{v:.1} {unit}")) };
        }
        v /= 1024.0;
    }
    unreachable!()
}

/// Vírgula decimal em português.
pub fn decimal(number: String) -> String {
    if english() { number } else { number.replace('.', ",") }
}

pub fn file_name(p: &Path) -> String {
    p.file_name().map_or_else(|| p.display().to_string(), |n| n.to_string_lossy().into_owned())
}

/// 2010-10-02T03:18:00Z vira 02/10/2010 03:18 em português.
fn date(iso: &str) -> String {
    match (iso.get(..4), iso.get(5..7), iso.get(8..10), iso.get(11..16)) {
        (Some(y), Some(m), Some(d), Some(t)) => t!("{d}/{m}/{y} {t}", "{y}-{m}-{d} {t}"),
        _ => iso.to_owned(),
    }
}

fn method_name(m: &str) -> &str {
    match m {
        "Stored" => tr("Sem compressão", "Stored"),
        "Deflated" => "Deflate",
        "Referência" => tr("Referência", "Reference"),
        "Som embutido" => tr("Som embutido", "Embedded sound"),
        "Recurso" => tr("Recurso", "Asset"),
        _ => m,
    }
}

/// Mensagens de erro começam com maiúscula e terminam com ponto na janela.
pub fn sentence(text: &str) -> String {
    let mut c = text.chars();
    let start: String = c.next().map(|f| f.to_uppercase().collect()).unwrap_or_default();
    format!("{start}{}{}", c.as_str(), if text.ends_with(['.', '!', '?']) { "" } else { "." })
}

fn extracted(n: u64) -> String {
    if n == 1 { tr("1 arquivo extraído", "1 file extracted").into() } else { t!("{n} arquivos extraídos", "{n} files extracted") }
}

fn kept(scripts: u64) -> String {
    if scripts == 0 {
        return String::new();
    }
    t!(". Scripts que não puderam ser descompilados: {scripts}", ". Scripts that could not be decompiled: {scripts}")
}

fn read_folder(dir: &Path) -> Result<Vec<Row>, String> {
    let mut rows = Vec::new();
    for e in std::fs::read_dir(dir).map_err(|e| t!("Não foi possível abrir a pasta: {e}", "The folder could not be opened: {e}"))?.flatten() {
        let Ok(m) = e.metadata() else { continue };
        let name = e.file_name().to_string_lossy().into_owned();
        let kind = if m.is_dir() { Kind::Folder } else { Kind::of(&name) };
        rows.push(Row {
            path: e.path().to_string_lossy().into_owned(),
            note: if m.is_dir() { tr("Pasta", "Folder").into() } else { name.rsplit_once('.').map_or(tr("Arquivo", "File").into(), |x| x.1.to_uppercase()) },
            size: (!m.is_dir()).then_some(m.len()),
            packed: None,
            modified: m.modified().map(|t| chrono::DateTime::<chrono::Local>::from(t).format(tr("%d/%m/%Y %H:%M", "%Y-%m-%d %H:%M")).to_string()).unwrap_or_default(),
            kind,
            name,
            empty: false,
        });
    }
    Ok(rows)
}

impl App {
    pub fn new(ctx: egui::Context, startup: Startup) -> Self {
        let cfg = Config::load();
        for (game, root) in &cfg.games {
            games::set(*game, Some(root.clone()));
        }
        theme::fonts(&ctx);
        theme::apply(&ctx, cfg.theme);
        let (tx, rx) = channel();
        ctx.add_plugin(CopyText(tx.clone()));
        let (preview_tx, preview_rx) = preview::start(ctx.clone());
        let home = std::env::var_os("USERPROFILE").or_else(|| std::env::var_os("HOME")).map(PathBuf::from).unwrap_or_default();
        let folder = cfg.folder.clone().filter(|p| p.is_dir()).unwrap_or(home);
        let mut app = Self {
            ctx,
            cfg,
            tx,
            rx,
            preview_tx,
            preview_rx,
            serial: 0,
            doc: None,
            loading: None,
            folder: folder.clone(),
            folder_rows: Vec::new(),
            rows: Vec::new(),
            filter: None,
            search: String::new(),
            sort: (Sort::Name, true),
            selected: HashSet::new(),
            anchor: 0,
            scroll_to: None,
            view: None,
            player: Player::default(),
            job: None,
            dialog: None,
            status: String::new(),
            result_folder: None,
            picking: false,
            focus_search: false,
            band: None,
            dragged: false,
            dropped_outside: false,
            ask_target: false,
            want_item: startup.item,
            back: None,
            clip: None,
            panel: None,
            view_mode: Mode::default(),
            loaded: None,
            audio: Vec::new(),
            tabs: Tabs::default(),
            told: HashSet::new(),
            history: History::default(),
            quitting: false,
            leaving: false,
            title: String::new(),
            capture: startup.capture,
            show: startup.show,
            settled: 0,
        };
        app.browse(folder);
        if let Some(p) = startup.open {
            app.open(std::path::absolute(&p).unwrap_or(p));
        }
        match startup.action {
            Some(Action::ExtractHere(p)) => app.extract_file(p, ExtractTarget::Here),
            Some(Action::ExtractToFolder(p)) => app.extract_file(p, ExtractTarget::ToFolder),
            Some(Action::ExtractTo(p)) => {
                app.ask_target = true;
                app.open(p);
            }
            Some(Action::Compress(p)) => app.new_archive(vec![p]),
            None => {}
        }
        app
    }

    pub fn spawn(&self, work: impl FnOnce() -> Msg + Send + 'static) {
        let (tx, ctx) = (self.tx.clone(), self.ctx.clone());
        std::thread::spawn(move || {
            let _ = tx.send(work());
            ctx.request_repaint();
        });
    }

    // ---- abrir e navegar ----

    pub fn open(&mut self, path: PathBuf) {
        if path.is_dir() {
            return self.browse(path);
        }
        if detect_format(&path).is_err() {
            // Arquivo solto: mostra a pasta dele e a prévia.
            if let Some(dir) = path.parent() {
                self.want_item = Some(path.to_string_lossy().into_owned());
                self.browse(dir.to_path_buf());
            }
            return;
        }
        self.open_with(path, None);
    }

    pub fn open_with(&mut self, path: PathBuf, password: Option<String>) {
        self.loading = Some(path.clone());
        self.status = t!("Abrindo {}…", "Opening {}…", file_name(&path));
        self.result_folder = None;
        self.spawn(move || {
            let r = list_archive(&path, password.as_deref());
            Msg::Opened(path, password, r)
        });
    }

    pub fn browse(&mut self, dir: PathBuf) {
        self.loading = Some(dir.clone());
        self.spawn(move || {
            let r = read_folder(&dir);
            Msg::Folder(dir, r)
        });
    }

    /// Vai para uma pasta do pacote aberto.
    pub fn go(&mut self, dir: String, focus: Option<&str>) {
        let Some(d) = &mut self.doc else { return };
        d.dir = dir;
        self.search.clear();
        if !self.cfg.focus {
            self.filter = None;
        }
        self.recount();
        self.refresh();
        if let Some(p) = focus {
            self.focus_row(p);
        }
    }

    pub fn up(&mut self) {
        let wide = self.flat() && !self.cfg.focus;
        match &self.doc {
            // A lista mostra o pacote inteiro: volta para a pasta em que estava.
            Some(d) if wide => self.go(d.dir.clone(), None),
            Some(d) if !d.dir.is_empty() => {
                let from = d.dir.clone();
                self.go(from.rsplit_once('/').map_or(String::new(), |x| x.0.to_owned()), Some(&from));
            }
            Some(d) => {
                let file = d.path.clone();
                if let Some(dir) = file.parent() {
                    self.browse_to(dir.to_path_buf(), &file);
                }
            }
            None => {
                let from = self.folder.clone();
                if let Some(p) = from.parent() {
                    self.browse_to(p.to_path_buf(), &from);
                }
            }
        }
    }

    /// Abre uma pasta do disco com um item dela selecionado.
    pub fn browse_to(&mut self, dir: PathBuf, item: &Path) {
        self.want_item = Some(item.to_string_lossy().into_owned());
        self.browse(dir);
    }

    /// O endereço atual, do disco até a pasta aberta no pacote.
    pub fn trail(&self) -> Vec<(String, Place)> {
        let disk = self.doc.as_ref().map_or(Some(self.folder.as_path()), |d| d.path.parent());
        let mut out: Vec<_> = disk
            .into_iter()
            .flat_map(Path::ancestors)
            .filter(|p| !p.as_os_str().is_empty())
            .map(|p| (file_name(p).trim_end_matches(['\\', '/']).to_owned(), Place::Disk(p.to_path_buf())))
            .collect();
        out.reverse();
        if let Some(d) = &self.doc {
            out.push((file_name(&d.path), Place::Package(String::new())));
            if !self.flat() || self.cfg.focus {
                let ends = d.dir.match_indices('/').map(|x| x.0).chain((!d.dir.is_empty()).then_some(d.dir.len()));
                let mut start = 0;
                for end in ends {
                    out.push((d.dir[start..end].to_owned(), Place::Package(d.dir[..end].to_owned())));
                    start = end + 1;
                }
            }
        }
        out
    }

    /// Leva até onde o item está: a pasta dele no pacote ou, fora disso, o Explorer.
    pub fn reveal(&mut self, row: &Row) {
        let file = match &self.doc {
            Some(_) if self.flat() => {
                self.filter = None;
                let dir = row.path.rsplit_once('/').map_or(String::new(), |x| x.0.to_owned());
                return self.go(dir, Some(&row.path));
            }
            Some(d) => d.path.display().to_string(),
            None => row.path.clone(),
        };
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            let _ = std::process::Command::new("explorer.exe").raw_arg(format!("/select,\"{}\"", file.replace('/', "\\"))).spawn();
        }
        #[cfg(not(windows))]
        let _ = file;
    }

    pub fn activate(&mut self, row: &Row) {
        match (self.doc.is_some(), row.kind) {
            (true, Kind::Folder) => self.go(row.path.clone(), None),
            (false, Kind::Folder) => self.browse(PathBuf::from(&row.path)),
            (false, Kind::Package) => self.open(PathBuf::from(&row.path)),
            _ if self.sound().is_some() => self.toggle_play(),
            (_, Kind::Image | Kind::Audio) => {}
            _ => self.edit(row),
        }
    }

    /// Filtro ou busca em uso: a lista mostra arquivos de várias pastas do pacote.
    pub fn flat(&self) -> bool {
        self.doc.is_some() && (self.filter.is_some() || !self.search.trim().is_empty())
    }

    /// Pasta do pacote a que filtros, busca e contagens se limitam.
    fn scope(&self) -> String {
        match &self.doc {
            Some(d) if self.cfg.focus && !d.dir.is_empty() => format!("{}/", d.dir),
            _ => String::new(),
        }
    }

    fn focus_row(&mut self, path: &str) {
        if let Some(i) = self.rows.iter().position(|r| r.path.eq_ignore_ascii_case(path)) {
            self.click(i, false, false);
            self.scroll_to = Some(i);
        }
    }

    /// Refaz a lista visível a partir do pacote ou da pasta.
    pub fn refresh(&mut self) {
        let needle = self.search.trim().to_lowercase();
        let mut rows = Vec::new();
        if let Some(d) = &self.doc {
            let flat = self.flat();
            let prefix = if flat { self.scope() } else if d.dir.is_empty() { String::new() } else { format!("{}/", d.dir) };
            let mut dirs: BTreeMap<&str, (usize, u64)> = BTreeMap::new();
            for e in &d.listing.entries {
                let Some(rest) = e.path.strip_prefix(&prefix) else { continue };
                let method = e.method.as_deref().unwrap_or_default();
                let reference = method == "Referência";
                if rest.is_empty() || (reference && self.cfg.hide_references) {
                    continue;
                }
                if !flat {
                    if let Some((dir, _)) = rest.split_once('/') {
                        let t = dirs.entry(dir).or_default();
                        t.0 += usize::from(!e.is_dir);
                        t.1 += e.size;
                        continue;
                    }
                    if e.is_dir {
                        dirs.entry(rest).or_default();
                        continue;
                    }
                }
                let kind = Kind::of(&e.path);
                let shown = self.filter.is_none_or(|f| f == kind || (f == Kind::Other && kind == Kind::Package));
                if e.is_dir || !shown || (!needle.is_empty() && !e.path.to_lowercase().contains(&needle)) {
                    continue;
                }
                rows.push(Row {
                    path: e.path.clone(),
                    name: if flat { rest.to_owned() } else { e.name.clone() },
                    kind,
                    size: (e.size > 0).then_some(e.size),
                    packed: e.compressed_size.filter(|&c| c > 0),
                    note: if e.encrypted { tr("🔒 Com senha", "🔒 Encrypted").to_owned() } else { method_name(method).to_owned() },
                    modified: e.modified.as_deref().map(date).unwrap_or_default(),
                    empty: reference,
                });
            }
            for (dir, (n, size)) in dirs {
                rows.push(Row {
                    path: format!("{prefix}{dir}"),
                    name: dir.to_owned(),
                    kind: Kind::Folder,
                    size: (size > 0).then_some(size),
                    packed: None,
                    note: if n == 1 { "1 item".into() } else { t!("{n} itens", "{n} items") },
                    modified: String::new(),
                    empty: false,
                });
            }
        } else {
            rows.extend(self.folder_rows.iter().filter(|r| needle.is_empty() || r.name.to_lowercase().contains(&needle)).cloned());
        }
        let (by, up) = self.sort;
        rows.sort_by_cached_key(|r| r.name.to_lowercase());
        match by {
            Sort::Name => {}
            Sort::Size => rows.sort_by_key(|r| r.size),
            Sort::Packed => rows.sort_by_key(|r| r.packed),
            Sort::Note => rows.sort_by(|a, b| a.note.cmp(&b.note)),
            // dd/mm/aaaa vira aaaa/mm/dd só para comparar.
            Sort::Modified => rows.sort_by_cached_key(|r| {
                let m = &r.modified;
                if m.as_bytes().get(2) == Some(&b'/') { format!("{}{}{}{}", &m[6..10], &m[3..5], &m[..2], &m[10..]) } else { m.clone() }
            }),
        }
        if !up {
            rows.reverse();
        }
        rows.sort_by_key(|r| r.kind != Kind::Folder);
        self.rows = rows;
        self.selected.clear();
        self.anchor = 0;
        self.band = None;
    }

    /// Aplica o que mudou em Opções.
    pub fn settings_changed(&mut self) {
        self.cfg.save();
        self.cfg.apply_language();
        self.cfg.apply_scripts();
        // O menu do Explorer acompanha o idioma. Num teste, ele não pode ser tocado.
        if !cfg!(test) {
            shell::repair();
        }
        theme::apply(&self.ctx, self.cfg.theme);
        self.status.clear();
        if self.doc.is_some() {
            self.recount();
            self.refresh();
        } else {
            self.browse(self.folder.clone());
        }
    }

    /// Conta os itens de cada categoria da barra lateral.
    pub fn recount(&mut self) {
        let hide = self.cfg.hide_references;
        let scope = self.scope();
        let Some(d) = &mut self.doc else { return };
        d.counts.clear();
        for e in d.listing.entries.iter().filter(|e| !e.is_dir && e.path.starts_with(&scope) && !(hide && e.method.as_deref() == Some("Referência"))) {
            *d.counts.entry(Kind::of(&e.path) as u8).or_default() += 1;
        }
    }

    pub fn click(&mut self, i: usize, ctrl: bool, shift: bool) {
        let Some(row) = self.rows.get(i).cloned() else { return };
        if shift {
            let (a, b) = (self.anchor.min(i), self.anchor.max(i));
            if !ctrl {
                self.selected.clear();
            }
            self.selected.extend(self.rows[a..=b.min(self.rows.len() - 1)].iter().map(|r| r.path.clone()));
        } else if ctrl {
            if !self.selected.remove(&row.path) {
                self.selected.insert(row.path.clone());
            }
            self.anchor = i;
        } else {
            self.selected.clear();
            self.selected.insert(row.path.clone());
            self.anchor = i;
        }
        self.preview(&row);
    }

    // ---- prévia e som ----

    pub fn preview(&mut self, row: &Row) {
        self.player.stop();
        self.view = None;
        if matches!(row.kind, Kind::Folder) || (self.doc.is_none() && row.kind == Kind::Package) {
            return;
        }
        let request = match &self.doc {
            Some(d) => (d.path.clone(), Some(row.path.clone())),
            None => (PathBuf::from(&row.path), None),
        };
        // Ao passar de um modelo para outro, a pessoa continua vendo do mesmo jeito.
        let mode = self.view_mode;
        let mut view = View::new(row.name.rsplit('/').next().unwrap_or(&row.name).to_owned(), request);
        view.look.mode = mode;
        self.view = Some(view);
        if let Some(from) = row.empty.then(|| self.lent(&row.path)).flatten() {
            // O conteúdo está em outro arquivo da pasta carregada.
            return self.preview_from(&from, &row.path);
        }
        if row.empty {
            self.serial += 1;
            let text = tr("Este item é só uma referência: o conteúdo está em outro pacote do jogo.", "This item is only a reference: its content is in another game package.");
            if let Some(v) = &mut self.view {
                v.reply = Some(Reply { serial: self.serial, size: 0, raw: Arc::default(), content: Content::Error(text.into()) });
            }
            return;
        }
        self.request_preview();
    }

    pub fn request_preview(&mut self) {
        let Some(v) = &mut self.view else { return };
        v.reply = None;
        self.serial += 1;
        let ((file, entry), data) = (v.request.clone(), v.data);
        let (cast, house) = (v.cast.clone(), v.house.clone());
        let password = self.doc.as_ref().and_then(|d| d.password.clone());
        let _ = self.preview_tx.send(Request { serial: self.serial, file, entry, password, data, cast, house });
    }

    pub fn sound(&self) -> Option<Arc<cod::audio::Pcm>> {
        match &self.view.as_ref()?.reply.as_ref()?.content {
            Content::Audio(s) => Some(s.pcm.clone()),
            _ => None,
        }
    }

    pub fn duration(pcm: &cod::audio::Pcm) -> Duration {
        let frames = pcm.samples.len() / usize::from(pcm.channels.max(1));
        Duration::from_secs_f64(frames as f64 / f64::from(pcm.rate.max(1)))
    }

    pub fn position(&self) -> Duration {
        let from = self.view.as_ref().map_or(Duration::ZERO, |v| v.from);
        if self.player.active() { from + self.player.elapsed() } else { from }
    }

    pub fn play_from(&mut self, at: Duration) {
        if let Some(pcm) = self.sound() {
            self.player.play(&pcm, at, self.cfg.volume, self.view.as_ref().map_or(1.0, |v| v.gain));
            if let Some(v) = &mut self.view {
                v.from = at;
            }
        }
    }

    /// Por que o volume do som da prévia não pode ser gravado no pacote.
    pub fn cannot_volume(&self) -> Option<&'static str> {
        let entry = self.view.as_ref().and_then(|v| v.request.1.as_deref().filter(|_| self.doc.as_ref().is_some_and(|d| d.path == v.request.0)));
        let Some(entry) = entry else { return Some(tr("Este som não está no pacote aberto. Salve em WAV para ficar com este volume", "This sound is not in the open package. Save it as WAV to keep this volume")) };
        if !self.editable() {
            return Some(tr("Este formato só pode ser lido", "This format can only be read"));
        }
        if !matches!(entry.rsplit('.').next().unwrap_or_default().to_ascii_lowercase().as_str(), "wav" | "flac") {
            return Some(tr("Este tipo de som não muda de volume dentro do pacote. Salve em WAV e insira de novo", "This type of sound cannot change its volume inside the package. Save it as WAV and insert it again"));
        }
        if !self.cfg.edit_mode {
            return Some(tr("Ligue o Modo de edição", "Turn on Edit mode"));
        }
        None
    }

    /// Grava no pacote o som da prévia com o volume escolhido.
    pub fn keep_volume(&mut self) {
        if self.cannot_volume().is_some() || self.job.is_some() {
            return;
        }
        let (Some(d), Some(v)) = (&self.doc, &self.view) else { return };
        let Some(entry) = v.request.1.clone() else { return };
        let mut e = Edit::new(Act::Tune, edit::counted(std::slice::from_ref(&entry)), &d.path);
        e.change = Some(ChangeOptions { archive: d.path.clone(), louder: vec![(entry, v.gain)], exact: true, password: d.password.clone(), ..Default::default() });
        self.player.stop();
        self.warn(e);
    }

    pub fn toggle_play(&mut self) {
        if self.player.active() { self.player.toggle() } else { self.play_from(self.position()) }
    }

    pub fn seek(&mut self, at: Duration) {
        if self.player.playing() {
            self.play_from(at);
        } else {
            self.player.stop();
            if let Some(v) = &mut self.view {
                v.from = at;
            }
        }
    }

    // ---- trabalhos ----

    fn extract_file(&mut self, path: PathBuf, target: ExtractTarget) {
        self.open(path.clone());
        self.run(Task::Extract(ExtractOptions {
            archive_path: path,
            target,
            password: None,
            selected_entries: Vec::new(),
            overwrite: !self.cfg.warn_overwrite,
            convert: self.cfg.convert,
            decompile: self.cfg.decompile,
        }));
    }

    /// Itens a extrair: a seleção, com as pastas abertas, ou vazio para o pacote inteiro.
    fn selection(&self) -> Vec<String> {
        let Some(d) = &self.doc else { return Vec::new() };
        if self.selected.is_empty() {
            return Vec::new();
        }
        let dirs: Vec<String> = self.rows.iter().filter(|r| r.kind == Kind::Folder && self.selected.contains(&r.path)).map(|r| format!("{}/", r.path)).collect();
        let inside = |p: &str| self.selected.contains(p) || dirs.iter().any(|x| p.starts_with(x.as_str()));
        d.listing.entries.iter().filter(|e| !e.is_dir && inside(&e.path)).map(|e| e.path.clone()).collect()
    }

    pub fn extract(&mut self, target: ExtractTarget, only_selected: bool) {
        let Some(d) = &self.doc else { return };
        let task = Task::Extract(ExtractOptions {
            archive_path: d.path.clone(),
            target,
            password: d.password.clone(),
            selected_entries: if only_selected { self.selection() } else { Vec::new() },
            overwrite: !self.cfg.warn_overwrite,
            convert: self.cfg.convert,
            decompile: self.cfg.decompile,
        });
        self.run(task);
    }

    /// Os itens escolhidos, para outro programa receber. `raw` os leva no formato original.
    pub fn source(&mut self, raw: bool) -> Option<drag::Source> {
        let entries = self.selection();
        if self.doc.is_some() && (entries.is_empty() || self.locked(&entries)) {
            return None;
        }
        let chosen = self.rows.iter().filter(|r| self.selected.contains(&r.path));
        Some(match &self.doc {
            None => drag::Source::Files(chosen.map(|r| PathBuf::from(&r.path)).collect()),
            Some(d) => {
                let flat = self.flat();
                drag::Source::Package {
                    dir: if flat { String::new() } else { d.dir.clone() },
                    names: chosen.map(|r| if flat { r.path.clone() } else { r.name.clone() }).collect(),
                    options: ExtractOptions {
                        archive_path: d.path.clone(),
                        target: ExtractTarget::Here,
                        password: d.password.clone(),
                        selected_entries: entries,
                        overwrite: true,
                        convert: !raw && self.cfg.convert,
                        decompile: !raw && self.cfg.decompile,
                    },
                }
            }
        })
    }

    /// Leva a seleção para fora da janela. Só volta quando o botão é solto.
    fn drag_out(&mut self) {
        let Some(source) = self.source(false) else { return };
        self.dropped_outside = true;
        if let Err(e) = drag::run(source, self.tx.clone(), self.ctx.clone()) {
            self.dialog = Some(Dialog::Error(t!("Não foi possível arrastar: {e}", "Drag and drop failed: {e}")));
        }
        self.ctx.request_repaint();
    }

    pub fn new_archive(&mut self, inputs: Vec<PathBuf>) {
        let Some(first) = inputs.first() else { return };
        let stem = if inputs.len() == 1 { first.file_stem() } else { first.parent().and_then(Path::file_name) };
        let name = format!("{}.zip", stem.map_or(tr("Pacote", "Package").into(), |s| s.to_string_lossy().into_owned()));
        let output = first.parent().unwrap_or(Path::new("")).join(name);
        self.dialog = Some(Dialog::Create(NewArchive {
            inputs,
            output,
            format: ArchiveFormat::Zip,
            level: CompressionLevel::Normal,
            password: String::new(),
        }));
    }

    /// Pasta do pacote que recebe arquivos novos: a que o endereço mostra.
    pub fn insert_folder(&self) -> String {
        match &self.doc {
            Some(d) if !self.flat() || self.cfg.focus => d.dir.clone(),
            _ => String::new(),
        }
    }

    /// Insere arquivos no pacote aberto, com o aviso antes.
    pub fn insert(&mut self, inputs: Vec<PathBuf>, folder: String) {
        if inputs.is_empty() || self.edit_off() {
            return;
        }
        // Num .ff, um áudio que ele ainda não tem vira um som novo, e a pessoa escolhe como ele toca.
        let (audio, inputs) = self.new_audio(&inputs);
        if let ([one], true) = (&inputs[..], audio.is_empty() && folder.is_empty()) {
            if self.new_model(one) {
                return self.model_from(one.clone(), None, None);
            }
        }
        if inputs.is_empty() {
            return self.sounds_from(audio);
        }
        let Some(d) = &self.doc else { return };
        let names: Vec<String> = inputs.iter().map(|p| p.to_string_lossy().into_owned()).collect();
        let mut e = Edit::new(Act::Insert, edit::counted(&names), &d.path);
        e.change = Some(ChangeOptions { archive: d.path.clone(), inputs, folder, password: d.password.clone(), existing: self.existing(), ..Default::default() });
        e.audio = audio;
        // Num formato que só pode ser lido, a explicação vem sem o aviso.
        if d.listing.format.supports_insert() { self.warn(e) } else { self.run(Task::Edit(Box::new(e))) }
    }

    /// Reabre o que está na tela depois de uma mudança. A lista antiga já não vale.
    pub fn reload(&mut self, status: String, changed: &[PathBuf], inputs: Vec<PathBuf>) {
        self.status = status.clone();
        self.text_outdated(changed);
        let here = self.doc.as_ref().map(|d| (d.path.clone(), d.password.clone(), d.dir.clone()));
        if here.as_ref().is_some_and(|h| !changed.contains(&h.0)) {
            return;
        }
        let dir = here.as_ref().map(|h| h.2.clone()).unwrap_or_default();
        let back = Back { dir, status, inputs, filter: self.filter, search: self.search.clone(), row: self.anchor, item: None };
        match here {
            Some((path, password, _)) => self.open_with(path, password),
            None => self.browse(self.folder.clone()),
        }
        self.back = Some(back);
    }

    /// Volta para a pasta em que a pessoa estava, com o que acabou de entrar selecionado.
    fn come_back(&mut self, back: Back) {
        self.status = back.status;
        if back.inputs.is_empty() || self.doc.is_none() {
            if let Some(d) = &self.doc {
                // A pasta pode ter saído do pacote com a mudança.
                let mut dir = back.dir;
                while !dir.is_empty() && !d.listing.entries.iter().any(|e| e.path.strip_prefix(&dir).is_some_and(|r| r.is_empty() || r.starts_with('/'))) {
                    dir = dir.rsplit_once('/').map_or(String::new(), |x| x.0.to_owned());
                }
                self.go(dir, None);
                self.filter = back.filter;
            }
            self.search = back.search;
            self.refresh();
            let last = self.rows.len().saturating_sub(1);
            self.anchor = back.row.min(last);
            self.scroll_to = (!self.rows.is_empty()).then_some(self.anchor);
            let names: HashSet<String> = back.inputs.iter().map(|p| p.to_string_lossy().to_lowercase()).collect();
            return self.pick_rows(|r| names.contains(&r.path.to_lowercase()) || back.item.as_ref() == Some(&r.path));
        }
        let Some(d) = &self.doc else { return };
        let stem = |p: &str| {
            let name = p.rsplit(['/', '\\']).next().unwrap_or(p).to_lowercase();
            name.rsplit_once('.').map_or(name.clone(), |x| x.0.to_owned())
        };
        let wanted: Vec<_> = back.inputs.iter().map(|p| p.to_string_lossy()).map(|p| (stem(&p), Kind::of(&p))).collect();
        let fresh = |path: &str| wanted.contains(&(stem(path), Kind::of(path)));
        let mut found: Vec<&str> = d.listing.entries.iter().filter(|e| !e.is_dir && e.method.as_deref() != Some("Referência") && fresh(&e.path)).map(|e| e.path.rsplit_once('/').map_or("", |x| x.0)).collect();
        found.sort_unstable();
        found.dedup();
        // Num FF, os arquivos podem ter ido para outra pasta, que é a do tipo deles.
        let dir = match found[..] {
            [one] if d.listing.format == ArchiveFormat::FastFile => one.to_owned(),
            _ => back.dir,
        };
        self.go(dir, None);
        let names: HashSet<String> = back.inputs.iter().map(|p| file_name(p).to_lowercase()).collect();
        self.pick_rows(|r| if r.kind == Kind::Folder { names.contains(&file_name(Path::new(&r.path)).to_lowercase()) } else { fresh(&r.path) });
    }

    /// Seleciona as linhas que servem e mostra a primeira.
    fn pick_rows(&mut self, fits: impl Fn(&Row) -> bool) {
        let rows: Vec<usize> = (0..self.rows.len()).filter(|&i| fits(&self.rows[i])).collect();
        if let Some(&i) = rows.first() {
            self.click(i, false, false);
            self.scroll_to = Some(i);
            self.selected.extend(rows.iter().map(|&i| self.rows[i].path.clone()));
        }
    }

    pub fn run(&mut self, mut task: Task) {
        if self.job.is_some() {
            self.status = tr("Espere a operação atual terminar.", "Wait for the current operation to finish.").into();
            return;
        }
        let title = match &task {
            Task::Extract(o) => t!("Extraindo {}", "Extracting {}", file_name(&o.archive_path)),
            Task::Create(o) => t!("Criando {}", "Creating {}", file_name(&o.output_path)),
            Task::Test(p, _) => t!("Testando {}", "Testing {}", file_name(p)),
            Task::Edit(e) => e.title(),
            Task::Tool(w) => w.title(),
            Task::Apply(a) => t!("Aplicando as alterações em {}", "Applying the changes to {}", edit::named(&a.packages.iter().map(|p| p.0.clone()).collect::<Vec<_>>())),
        };
        if let Task::Edit(e) = &mut task {
            if let Err(e) = self.history.prepare(e) {
                self.dialog = Some(Dialog::Error(sentence(&e.to_string())));
                return;
            }
        }
        self.start(title, move |tracker, cancel| Self::work(task, tracker, cancel));
    }

    /// Faz um trabalho fora da linha da janela, com o progresso na frente dela.
    pub fn start(&mut self, title: String, work: impl FnOnce(&ProgressTracker, &CancelToken) -> Msg + Send + 'static) {
        let progress = Arc::new(Mutex::new(None));
        let cancel = CancelToken::new();
        self.status = format!("{title}…");
        self.result_folder = None;
        self.job = Some(Job { title: title.clone(), progress: progress.clone(), cancel: cancel.clone() });
        let ctx = self.ctx.clone();
        self.spawn(move || {
            let tracker = ProgressTracker::new(title, 0, 0, move |e| {
                *progress.lock().unwrap_or_else(|p| p.into_inner()) = Some(e);
                ctx.request_repaint();
            });
            work(&tracker, &cancel)
        });
    }

    fn work(task: Task, tracker: &ProgressTracker, cancel: &CancelToken) -> Msg {
        let secs = |ms: u64| decimal(format!("{:.1} s", ms as f64 / 1000.0));
        let result = match &task {
            Task::Extract(o) => extract_archive(o, 0, tracker, cancel).map(|s| {
                let (n, time, to) = (extracted(s.files_processed), secs(s.elapsed_ms), s.output_path.display());
                let text = t!("{n} em {time} para {to}", "{n} in {time} to {to}") + &kept(s.undecompiled);
                Outcome { text, folder: Some(s.output_path), ..Default::default() }
            }),
            Task::Create(o) => create_archive(o, tracker, cancel).map(|s| Outcome {
                text: t!("Pacote criado: {}", "Package created: {}", s.output_path.display()),
                folder: s.output_path.parent().map(Path::to_path_buf),
                ..Default::default()
            }),
            Task::Edit(e) => edit::perform(e, tracker, cancel),
            Task::Apply(a) => edit::save(a, tracker, cancel),
            Task::Tool(w) => w.run(tracker, cancel),
            Task::Test(p, pw) => test_archive(p, pw.as_deref(), tracker, cancel).and_then(|s| {
                if s.ok {
                    let (n, time) = (s.files_tested, secs(s.elapsed_ms));
                    Ok(Outcome { text: t!("Nenhum erro. Arquivos conferidos: {n}, em {time}", "No errors. Files checked: {n}, in {time}"), ..Default::default() })
                } else {
                    Err(RustyRarError::Other(tr("O teste encontrou erros no pacote.", "The test found errors in the package.").into()))
                }
            }),
        };
        Msg::Done(task, result)
    }

    pub fn password_entered(&mut self, wait: Waiting, text: String) {
        match wait {
            Waiting::Open(p) => self.open_with(p, Some(text)),
            Waiting::Preview | Waiting::Text(..) => {
                if let Some(d) = &mut self.doc {
                    d.password = Some(text);
                }
                self.request_preview();
                if let Waiting::Text(file, entries) = wait {
                    entries.into_iter().for_each(|e| self.open_text(file.clone(), Some(e)));
                }
            }
            Waiting::Task(mut t) => {
                match &mut t {
                    Task::Extract(o) => o.password = Some(text),
                    Task::Test(_, p) => *p = Some(text),
                    Task::Edit(e) => {
                        if let Some(d) = self.doc.as_mut().filter(|d| e.change.as_ref().is_some_and(|c| c.archive == d.path)) {
                            d.password = Some(text.clone());
                        }
                        if let Some(c) = &mut e.change {
                            c.password = Some(text);
                        }
                    }
                    Task::Create(_) | Task::Apply(_) | Task::Tool(_) => {}
                }
                self.run(t);
            }
        }
    }

    pub fn save_media(&mut self, convert: bool) {
        let Some(v) = &self.view else { return };
        let Some(r) = &v.reply else { return };
        let raw = r.raw.clone();
        let mut name = v.name.clone();
        let source = match &r.content {
            Content::Script(s) if convert => s.source.as_ref().ok().cloned(),
            _ => None,
        };
        if convert && source.is_none() {
            let ext = if matches!(r.content, Content::Image(_) | Content::Model(_) | Content::Anim(_)) { "png" } else { "wav" };
            name = format!("{}.{ext}", name.rsplit_once('.').map_or(name.as_str(), |x| x.0));
        }
        let image = match &r.content {
            Content::Image(i) if convert => Some(i.clone()),
            Content::Model(s) if convert => Some(Arc::new(solid::picture(&s.model, &s.textures, &v.look))),
            Content::Anim(s) if convert => s.at(v.play.frame, v.play.walk, 0).zip(s.scene.as_ref()).map(|(m, c)| Arc::new(solid::picture(&m, &c.textures, &v.look))),
            _ => None,
        };
        let gain = v.gain;
        let pcm = self.sound().filter(|_| convert).map(|p| if gain == 1.0 { p } else { Arc::new(p.louder(gain)) });
        self.pick(move || {
            let path = rfd::FileDialog::new().set_title(tr("Salvar como", "Save as")).set_file_name(name).save_file()?;
            let data = match (image, pcm, source) {
                (Some(i), ..) => encode_png(&i).map_err(|e| e.to_string()),
                (_, Some(p), _) => Ok(p.to_wav()),
                // Como na extração, com um byte por letra.
                (.., Some(s)) => Ok(cod::text::Form { crlf: false, ..cod::text::Form::new(true) }.write(&s).unwrap_or_else(|_| s.into_bytes())),
                _ => Ok(raw.to_vec()),
            };
            Some(Msg::Saved(data.and_then(|d| std::fs::write(&path, d).map_err(|e| e.to_string())).map(|()| path)))
        });
    }

    /// Janelas de escolha de arquivo rodam fora da interface para ela não travar.
    pub fn pick(&mut self, dialog: impl FnOnce() -> Option<Msg> + Send + 'static) {
        if !self.picking {
            self.picking = true;
            self.spawn(move || dialog().unwrap_or(Msg::Picked(None)));
        }
    }

    // ---- mensagens ----

    pub fn poll(&mut self) {
        while let Ok(m) = self.rx.try_recv() {
            self.handle(m);
        }
        while let Ok(r) = self.preview_rx.try_recv() {
            if r.serial != self.serial {
                continue;
            }
            let sound = matches!(r.content, Content::Audio(_));
            if let Some(v) = &mut self.view {
                if let Content::Model(s) = &r.content {
                    v.look = Look { mode: v.look.mode, ..Look::of(&s.model) };
                }
                if let (Content::Anim(s), None) = (&r.content, v.drawn) {
                    v.look = Look { mode: v.look.mode, eyes: s.first_person, ..Look::default() };
                }
                v.reply = Some(r);
            }
            if sound && self.cfg.autoplay {
                self.play_from(Duration::ZERO);
            }
        }
        if self.player.finished() {
            self.player.stop();
            if self.cfg.repeat {
                self.play_from(Duration::ZERO);
            } else if let Some(v) = &mut self.view {
                v.from = Duration::ZERO;
            }
        }
        if self.player.playing() {
            self.ctx.request_repaint_after(Duration::from_millis(33));
        }
        self.finish_cut();
        if self.tabs.after.is_some() && self.job.is_none() && self.loading.is_none() && self.dialog.is_none() {
            // Um texto que não foi salvo, ou que já mudou de novo, para tudo.
            if let Some((_, after)) = self.tabs.after.take().filter(|a| !a.0.iter().any(|&s| self.tabs.get(s).is_some_and(|e| e.changed()))) {
                self.save_all(after);
            }
        }
        self.closing();
        self.show_title();
        self.capture_when_ready();
    }

    /// O pacote aberto, com um asterisco se ele tem mudanças por aplicar.
    fn show_title(&mut self) {
        let title = match &self.doc {
            Some(d) => format!("{}{} · CODRAR", file_name(&d.path), if pending::version(&d.path).is_some() { "*" } else { "" }),
            None => "CODRAR".to_owned(),
        };
        if title != self.title {
            self.ctx.send_viewport_cmd(egui::ViewportCommand::Title(title.clone()));
            self.title = title;
        }
    }

    fn clear_place(&mut self) {
        self.player.stop();
        self.serial += 1;
        self.view = None;
        self.filter = None;
        self.search.clear();
        self.loading = None;
    }

    fn handle(&mut self, m: Msg) {
        match m {
            Msg::Opened(path, password, result) if self.loading.as_ref() == Some(&path) => match result {
                Ok(listing) => {
                    self.clear_place();
                    self.cfg.remember(&path);
                    if let (Some(game), Some(root)) = (solid::game_of(&path), games::of(&path)) {
                        self.set_game(game, &root);
                    }
                    self.status.clear();
                    // Depois de uma mudança no pacote, a busca no jogo continua aberta.
                    let changed = self.back.is_some();
                    self.panel.take_if(|p| p.archive().map_or(!changed, |a| a != path));
                    if let Some(l) = &mut self.loaded {
                        l.tree.package_read(&path, &listing, self.cfg.hide_references);
                    }
                    self.doc = Some(Doc { path, listing, password, dir: String::new(), counts: BTreeMap::new() });
                    self.recount();
                    self.refresh();
                    if let Some(back) = self.back.take() {
                        self.come_back(back);
                    }
                    if let Some(item) = self.want_item.take() {
                        let dir = item.rsplit_once('/').map_or("", |x| x.0).to_owned();
                        self.go(dir, Some(&item));
                    }
                    if std::mem::take(&mut self.ask_target) {
                        self.pick_extract();
                    }
                }
                Err(e) => {
                    self.loading = None;
                    self.back = None;
                    self.status.clear();
                    self.fail(e, |_| Some(Waiting::Open(path)));
                }
            },
            Msg::Opened(..) => {}
            Msg::Folder(dir, result) if self.loading.as_ref() == Some(&dir) => match result {
                Ok(rows) => {
                    self.clear_place();
                    self.panel = None;
                    self.doc = None;
                    if let Some(l) = &mut self.loaded {
                        l.tree.folder_read(&dir, &rows);
                    }
                    self.folder = dir;
                    self.folder_rows = rows;
                    self.refresh();
                    if let Some(back) = self.back.take() {
                        self.come_back(back);
                    }
                    if let Some(item) = self.want_item.take() {
                        self.focus_row(&item);
                    }
                }
                Err(e) => {
                    self.loading = None;
                    self.back = None;
                    self.dialog = Some(Dialog::Error(e));
                }
            },
            Msg::Folder(..) => {}
            Msg::Done(task, result) => {
                self.job = None;
                match result {
                    Ok(Outcome { text, folder, mut notes, fresh, changed, step, base, saved, prints, made, moved }) => {
                        // Quem salva no editor várias vezes não precisa ler a mesma observação em todas.
                        if matches!(&task, Task::Edit(e) if !e.write.is_empty()) {
                            notes.retain(|n| !self.told.contains(n));
                        }
                        self.told.extend(notes.iter().cloned());
                        let quit = std::mem::take(&mut self.quitting) && notes.is_empty();
                        // A senha que funcionou vale também para a prévia.
                        if let (Task::Extract(o), Some(d)) = (&task, &mut self.doc) {
                            if o.password.is_some() && o.archive_path == d.path {
                                d.password = o.password.clone();
                            }
                        }
                        if let Task::Tool(w) = &task {
                            self.tool_done(w, made, moved, text.clone());
                        }
                        if let Task::Edit(e) = task {
                            if let Some(s) = step {
                                self.history.push(s, base);
                            }
                            self.renamed(&e);
                            self.audio.clone_from(&e.audio);
                            self.used(e.once);
                            self.text_saved(&e, &prints);
                            self.reload(text.clone(), &changed, fresh);
                            self.text_settled();
                            if let (Some((item, _)), Some(b)) = (e.change.as_ref().and_then(|c| c.louder.first()), &mut self.back) {
                                b.item = Some(item.clone());
                            }
                            if let (Some((_, to)), Some(b)) = (e.change.as_ref().and_then(|c| c.rename.first()), &mut self.back) {
                                b.item = Some(to.clone());
                            }
                            let shown = e.write.iter().find(|w| self.tabs.current().is_some_and(|t| t.wrote(w)));
                            if let Some(w) = shown.or(e.write.first()) {
                                let item = w.entry.clone().unwrap_or_else(|| w.archive.to_string_lossy().into_owned());
                                // A lista continua onde estava, a não ser que o arquivo seja novo.
                                match &mut self.back {
                                    Some(_) if w.new => self.want_item = Some(item),
                                    Some(b) => b.item = Some(item),
                                    None => {}
                                }
                                self.created(w);
                            }
                        }
                        if let Some(s) = saved {
                            self.saved(s);
                            if quit && pending::packages().is_empty() {
                                self.leave();
                            }
                        }
                        if !notes.is_empty() {
                            self.dialog = Some(Dialog::Notes { text: text.clone(), notes });
                        }
                        self.status = text;
                        self.result_folder = folder;
                    }
                    Err(e) if matches!(&task, Task::Edit(edit) if self.text_failed(edit, &e)) => self.quitting = false,
                    Err(RustyRarError::Cancelled) => {
                        self.quitting = false;
                        self.status = tr("Operação cancelada.", "Operation cancelled.").into();
                    }
                    Err(RustyRarError::AlreadyExists(path)) if matches!(task, Task::Extract(_)) => {
                        self.status.clear();
                        self.dialog = Some(Dialog::Overwrite(task, path));
                    }
                    Err(RustyRarError::Replaces { names, others }) if matches!(task, Task::Edit(_)) => {
                        self.status.clear();
                        if let Task::Edit(edit) = task {
                            self.dialog = Some(Dialog::Replace { edit, names, others });
                        }
                    }
                    Err(e) => {
                        self.quitting = false;
                        self.status.clear();
                        self.fail(e, |_| Some(Waiting::Task(task)));
                    }
                }
            }
            Msg::Text { password, result } => self.text_loaded(password, result),
            Msg::Plan(dir, project, plan) => self.plan_read(&dir, &project, plan),
            Msg::Audio(r) => {
                self.job = None;
                self.status.clear();
                match r {
                    Ok(n) => self.dialog = Some(Dialog::Tool(Form::Sounds(*n))),
                    Err(e) => self.stopped(e),
                }
            }
            Msg::Figure(r) => {
                self.job = None;
                self.status.clear();
                match r {
                    Ok(f) => self.dialog = Some(Dialog::Tool(Form::Model(f))),
                    Err(e) => self.stopped(e),
                }
            }
            Msg::Models(r) => {
                self.job = None;
                self.status.clear();
                match r {
                    Ok(c) => self.dialog = Some(Dialog::Tool(Form::Choose(c))),
                    Err(e) => self.stopped(e),
                }
            }
            Msg::Found(text, version, r) => {
                self.job = None;
                match r {
                    Ok(hits) => self.found(text, version, hits),
                    Err(e) => self.stopped(e),
                }
            }
            Msg::Compared(archive, other, r) => {
                self.job = None;
                match r {
                    Ok(c) => self.compared(archive, other, c),
                    Err(e) => self.stopped(e),
                }
            }
            Msg::Checked(c) => {
                self.job = None;
                self.checked(*c);
            }
            Msg::Located(want, r) => {
                self.job = None;
                self.located(want, r);
            }
            Msg::Verified(v) => {
                self.job = None;
                self.verified(*v);
            }
            Msg::Library(game, r) => {
                self.job = None;
                self.library_read(game, r);
            }
            Msg::Loaded(r) => {
                self.job = None;
                self.folder_loaded(r);
            }
            Msg::Lines(path, lines) => self.lines_read(&path, lines),
            Msg::Sounds(archive, version, r) => self.sounds_read(&archive, version, r),
            Msg::Copied(r) => {
                self.result_folder = None;
                self.status = match r {
                    Ok(()) => tr("Texto copiado.", "Text copied.").into(),
                    Err(e) => t!("O texto não foi copiado: {e}", "The text was not copied: {e}"),
                };
            }
            Msg::Scripts(new) => self.scripts_read(new),
            Msg::Reverted(redo, r) => self.reverted(redo, r),
            Msg::Saved(r) => {
                self.picking = false;
                match r {
                    Ok(p) => {
                        self.status = t!("Salvo em {}", "Saved to {}", p.display());
                        self.result_folder = p.parent().map(Path::to_path_buf);
                    }
                    Err(e) => self.dialog = Some(Dialog::Error(t!("Não foi possível salvar: {e}", "The file could not be saved: {e}"))),
                }
            }
            Msg::Dragged(Ok((n, scripts))) => self.status = extracted(n) + &kept(scripts),
            Msg::Dragged(Err(RustyRarError::Cancelled)) => self.status = tr("Operação cancelada.", "Operation cancelled.").into(),
            Msg::Dragged(Err(e)) => {
                self.status.clear();
                self.fail(e, |_| Some(Waiting::Preview));
            }
            Msg::Picked(p) => {
                self.picking = false;
                match p {
                    Some(Pick::Open(p)) => self.open(p),
                    Some(Pick::Load(p)) => self.load_folder(vec![p]),
                    Some(Pick::ExtractTo(p)) => self.extract(ExtractTarget::Custom(p), true),
                    Some(Pick::Inputs(p)) => self.new_archive(p),
                    Some(Pick::Insert(p, folder)) => self.insert(p, folder),
                    Some(Pick::Tool(slot, p)) => self.folder_chosen(slot, p),
                    Some(Pick::Other(p)) => self.compare_with(p),
                    Some(Pick::Sounds(p)) => self.sounds_from(p),
                    Some(Pick::Model(p)) => self.model_file(p, None),
                    Some(Pick::Swap(p, name)) => self.model_file(p, Some(name)),
                    Some(Pick::House(p)) => self.house_chosen(p),
                    Some(Pick::Motion(p)) => self.motion_from(p),
                    Some(Pick::Game(game, p)) => self.game_chosen(game, &p),
                    Some(Pick::Output(p)) => {
                        if let Some(Dialog::Create(n)) = &mut self.dialog {
                            n.output = p;
                        }
                    }
                    None => {}
                }
            }
        }
    }

    /// Um trabalho que só lê não deu certo, ou a pessoa cancelou.
    pub fn stopped(&mut self, e: RustyRarError) {
        self.status.clear();
        match e {
            RustyRarError::Cancelled => self.status = tr("Operação cancelada.", "Operation cancelled.").into(),
            e => self.dialog = Some(Dialog::Error(sentence(&e.to_string()))),
        }
    }

    /// O texto que fica embaixo quando o que está abrindo terminar de abrir.
    pub fn say_after(&mut self, status: String) {
        self.back = Some(Back { dir: String::new(), status, inputs: Vec::new(), filter: None, search: String::new(), row: 0, item: None });
    }

    /// As abas de um item que mudou de nome, ou de uma pasta que mudou de nome, continuam sendo dele.
    fn renamed(&mut self, e: &Edit) {
        if let Some((from, to)) = &e.rename {
            for t in self.tabs.all.iter_mut().filter(|t| t.entry.is_none()) {
                if let Ok(rest) = t.file.strip_prefix(from) {
                    t.file = if rest.as_os_str().is_empty() { to.clone() } else { to.join(rest) };
                }
            }
        }
        for (c, (from, to)) in e.change.iter().flat_map(|c| c.rename.iter().map(move |r| (c, r))) {
            for t in self.tabs.all.iter_mut().filter(|t| t.file == c.archive) {
                let rest = t.entry.as_deref().and_then(|x| x.strip_prefix(from.as_str())).filter(|r| r.is_empty() || r.starts_with('/'));
                if let Some(new) = rest.map(|r| format!("{to}{r}")) {
                    t.entry = Some(new);
                }
            }
        }
    }

    fn fail(&mut self, e: RustyRarError, wait: impl FnOnce(&Self) -> Option<Waiting>) {
        let wrong = matches!(e, RustyRarError::InvalidPassword);
        self.dialog = Some(match (wrong || matches!(e, RustyRarError::PasswordRequired), wait(self)) {
            (true, Some(wait)) => Dialog::Password { wait, text: String::new(), wrong },
            _ => Dialog::Error(sentence(&e.to_string())),
        });
    }

    // ---- captura da janela para conferência (--captura) ----

    fn capture_when_ready(&mut self) {
        let Some(path) = self.capture.clone() else { return };
        let busy = self.loading.is_some() || self.job.is_some() || self.tool_busy() || !self.tabs.queue.is_empty() || self.view.as_ref().is_some_and(|v| v.reply.is_none());
        self.settled = if busy { 0 } else { self.settled + 1 };
        if self.settled == 5 {
            if let Some(what) = self.show.take() {
                self.settled = 0;
                let (now, rest) = what.split_once(';').unwrap_or((&what, ""));
                self.show = Some(rest.to_owned()).filter(|r| !r.is_empty());
                self.show_tool(now);
            }
        }
        if self.settled == 15 {
            let ctx = self.ctx.clone();
            self.ctx.request_screenshot(move |i| {
                let img = cod::image::Image {
                    width: i.resolution()[0],
                    height: i.resolution()[1],
                    rgba: i.pixels().iter().flat_map(|p| [p.r(), p.g(), p.b(), 255]).collect(),
                    label: String::new(),
                };
                let _ = encode_png(&img).map(|d| std::fs::write(path, d));
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            });
        }
        self.ctx.request_repaint_after(Duration::from_millis(30));
    }
}

/// Leva para a área de transferência do Windows todo texto copiado na janela. Sem isto, a biblioteca o guardaria só dentro do programa.
struct CopyText(Sender<Msg>);

impl egui::Plugin for CopyText {
    fn debug_name(&self) -> &'static str {
        "copiar texto"
    }
    fn output_hook(&mut self, ctx: &egui::Context, output: &mut egui::FullOutput) {
        output.platform_output.commands.retain(|c| {
            let egui::OutputCommand::CopyText(text) = c else { return true };
            let _ = self.0.send(Msg::Copied(drag::copy_text(text)));
            ctx.request_repaint();
            false
        });
    }
}

/// Copiar, recortar e colar valem para os itens da lista, a não ser que haja texto em uso.
fn text_keys(ctx: &egui::Context, input: &mut egui::RawInput) {
    use egui::{Event, Key};
    let writing = ctx.text_edit_focused();
    let marked = writing || ctx.plugin::<egui::text_selection::LabelSelectionState>().lock().has_selection();
    for e in &mut input.events {
        let Event::Key { key, pressed: true, modifiers: m, .. } = e else { continue };
        let new = match key {
            Key::C | Key::Insert if m.command && !m.alt && marked => Some(Event::Copy),
            Key::X if m.command && !m.alt && writing => Some(Event::Cut),
            Key::Delete if m.shift && writing => Some(Event::Cut),
            Key::V if m.command && !m.alt && writing => drag::clipboard_text().map(Event::Paste),
            Key::Insert if m.shift && writing => drag::clipboard_text().map(Event::Paste),
            _ => None,
        };
        if let Some(new) = new {
            *e = new;
        }
    }
}

impl eframe::App for App {
    fn raw_input_hook(&mut self, ctx: &egui::Context, input: &mut egui::RawInput) {
        text_keys(ctx, input);
        if std::mem::take(&mut self.dropped_outside) {
            let up = egui::Event::PointerButton { pos: egui::Pos2::ZERO, button: egui::PointerButton::Primary, pressed: false, modifiers: egui::Modifiers::NONE };
            input.events.extend([up, egui::Event::PointerGone]);
        }
    }
    fn logic(&mut self, _ctx: &egui::Context, _frame: &mut eframe::Frame) {
        if std::mem::take(&mut self.dragged) {
            self.drag_out();
        }
        self.poll();
    }
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        self.draw(ui);
    }
    /// Entre dois painéis pode sobrar uma linha: no tema branco, o fundo preto apareceria nela.
    fn clear_color(&self, visuals: &egui::Visuals) -> [f32; 4] {
        visuals.panel_fill.to_normalized_gamma_f32()
    }
    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        self.player.stop();
        if let Some(j) = &self.job {
            j.cancel.cancel();
        }
        if let Some(c) = self.clip.take() {
            c.data.leave();
        }
        self.cfg.save();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::editor::Editor;
    use egui::{Event, Modifiers, PointerButton, Pos2};

    /// A janela de verdade, sem tela: recebe eventos de mouse e devolve onde cada controle está.
    struct Window {
        app: App,
        time: f64,
        seen: Vec<(String, Pos2)>,
        closing: bool,
    }

    #[derive(Debug)]
    struct Dropped(PathBuf);
    impl egui::DroppedFile for Dropped {
        fn path(&self) -> &Path {
            &self.0
        }
        fn bytes(&self) -> Result<Vec<u8>, String> {
            std::fs::read(&self.0).map_err(|e| e.to_string())
        }
    }

    impl Window {
        fn frame(&mut self, events: Vec<Event>) {
            self.input(events, &[]);
        }

        fn input(&mut self, events: Vec<Event>, dropped: &[&Path]) {
            self.time += 0.05;
            let dropped_files = dropped.iter().map(|p| Arc::new(Dropped(p.to_path_buf())) as egui::DroppedFileHandle).collect();
            let screen_rect = Some(egui::Rect::from_min_size(Pos2::ZERO, egui::vec2(1280.0, 780.0)));
            let mut input = egui::RawInput { screen_rect, time: Some(self.time), events, dropped_files, ..Default::default() };
            if std::mem::take(&mut self.closing) {
                input.viewports.entry(egui::ViewportId::ROOT).or_default().events.push(egui::ViewportEvent::Close);
            }
            let ctx = self.app.ctx.clone();
            text_keys(&ctx, &mut input);
            let out = ctx.run_ui(input, |ui| {
                self.app.poll();
                self.app.draw(ui);
            });
            let Some(update) = out.platform_output.accesskit_update else { return };
            self.seen = update
                .nodes
                .iter()
                .filter_map(|(_, n)| {
                    let b = n.bounds()?;
                    Some((n.label().or(n.value())?.to_owned(), egui::pos2((b.x0 + b.x1) as f32 / 2.0, (b.y0 + b.y1) as f32 / 2.0)))
                })
                .collect();
        }

        fn settle(&mut self) {
            // Na primeira vez, o antivírus confere os programas que o CODRAR usa, e isso demora.
            for _ in 0..1500 {
                self.frame(vec![]);
                if self.app.loading.is_none() && self.app.job.is_none() && !self.app.tool_busy() && self.app.tabs.queue.is_empty() && self.app.tabs.after.is_none() && self.app.view.as_ref().is_none_or(|v| v.reply.is_some()) {
                    return self.frame(vec![]);
                }
                std::thread::sleep(Duration::from_millis(10));
            }
            let a = &self.app;
            panic!("a janela não terminou de carregar: abrindo {}, trabalho {}, ferramenta {}, fila {:?}, prévia {:?}, {}", a.loading.is_some(), a.job.is_some(), a.tool_busy(), a.tabs.queue.len(), a.view.as_ref().map(|v| (&v.name, v.reply.is_some())), a.status);
        }

        /// O X da janela.
        fn close(&mut self) {
            self.closing = true;
            self.frame(vec![]);
            self.settle();
        }

        fn drop_files(&mut self, files: &[&Path]) {
            self.input(vec![], files);
            self.settle();
        }

        fn shows(&self, name: &str) -> bool {
            self.seen.iter().any(|s| s.0 == name)
        }

        fn at(&self, name: &str) -> Pos2 {
            self.seen.iter().find(|s| s.0 == name).unwrap_or_else(|| panic!("não achei {name} em {:?}", self.seen)).1
        }

        fn press(&mut self, pos: Pos2, button: PointerButton, pressed: bool) {
            self.frame(vec![Event::PointerMoved(pos), Event::PointerButton { pos, button, pressed, modifiers: Modifiers::NONE }]);
        }

        fn click(&mut self, name: &str, button: PointerButton, times: usize) {
            let pos = self.at(name);
            for _ in 0..times {
                self.press(pos, button, true);
                self.press(pos, button, false);
            }
            self.settle();
            // Um clique seguinte não pode contar como duplo.
            self.time += 1.0;
        }

        /// Uma linha da lista, e não o mesmo nome na prévia ou no editor.
        fn click_row(&mut self, name: &str, button: PointerButton, times: usize) {
            self.seen.retain(|s| s.0 != name || (200.0..880.0).contains(&s.1.x) && s.1.y < 430.0);
            self.click(name, button, times);
        }

        /// Um botão da janela da frente que também existe atrás dela.
        fn click_front(&mut self, name: &str) {
            // A janela da frente fica no meio da tela.
            self.seen.sort_by_key(|s| (s.1 - egui::pos2(640.0, 390.0)).length() as i32);
            self.click(name, PointerButton::Primary, 1);
        }

        fn key(&mut self, key: egui::Key, modifiers: Modifiers) {
            let press = |pressed| Event::Key { key, physical_key: None, pressed, repeat: false, modifiers };
            self.time += 0.05;
            self.frame(vec![press(true)]);
            self.frame(vec![press(false)]);
            self.settle();
        }

        /// O que a pessoa digita onde o cursor está.
        fn write(&mut self, text: &str) {
            self.frame(vec![Event::Text(text.to_owned())]);
            self.settle();
        }

        /// Um comando do menu do botão direito, que mostra o atalho depois do nome.
        fn click_menu(&mut self, name: &str) {
            let full = self.seen.iter().find(|s| s.0.starts_with(&format!("{name} "))).unwrap_or_else(|| panic!("não achei {name} em {:?}", self.seen)).0.clone();
            self.click(&full, PointerButton::Primary, 1);
        }

        /// O texto que aparece no editor.
        fn text(&self) -> &Editor {
            self.app.tabs.current().expect("o editor está fechado")
        }

        /// Uma aba do editor, e não o mesmo nome na lista ou na prévia.
        fn click_tab(&mut self, name: &str, button: PointerButton) {
            let low = self.at("Fechar todas as abas").y;
            self.seen.retain(|s| s.0 != name || (s.1.y - low).abs() < 6.0);
            self.click(name, button, 1);
        }

        /// Aperta, arrasta e solta, com uma tecla segurada.
        fn sweep(&mut self, from: Pos2, to: Pos2, modifiers: Modifiers) {
            let button = |pos, pressed| Event::PointerButton { pos, button: PointerButton::Primary, pressed, modifiers };
            let held = Event::ModifiersChanged(modifiers);
            self.frame(vec![held.clone(), Event::PointerMoved(from), button(from, true)]);
            for part in [0.3, 1.0] {
                self.frame(vec![Event::PointerMoved(from + (to - from) * part)]);
            }
            self.frame(vec![button(to, false), Event::ModifiersChanged(Modifiers::NONE)]);
            self.settle();
            self.time += 1.0;
        }

        fn chosen(&self) -> Vec<&str> {
            self.app.rows.iter().filter(|r| self.app.selected.contains(&r.path)).map(|r| r.name.as_str()).collect()
        }

        fn names(&self) -> Vec<&str> {
            self.app.rows.iter().map(|r| r.name.as_str()).collect()
        }

        fn dir(&self) -> &str {
            &self.app.doc.as_ref().unwrap().dir
        }
    }

    /// Um teste de janela por vez, longe das preferências e da área de transferência de quem o roda.
    fn alone(base: &Path) -> std::sync::MutexGuard<'static, ()> {
        let guard = drag::tests::isolate();
        unsafe { std::env::set_var("APPDATA", base) };
        // Um teste que falhou pode ter deixado mudanças por aplicar.
        pending::packages().iter().for_each(|p| pending::set(p, None));
        guard
    }

    #[test]
    fn apaga_copia_recorta_cola_e_desfaz() {
        let base = std::env::temp_dir().join(format!("codrar-editar-{}", std::process::id()));
        let _alone = alone(&base);
        for f in ["mapa/fx/dois.txt", "mapa/fx/sub/tres.txt", "mapa/um.txt", "ceu.txt", "destino/ja.txt"] {
            std::fs::create_dir_all(base.join(f).parent().unwrap()).unwrap();
            std::fs::write(base.join(f), format!("texto de {f}")).unwrap();
        }
        let make = |name: &str, inputs: &[&str]| {
            let output_path = base.join(name);
            let inputs = inputs.iter().map(|i| base.join(i)).collect();
            let create = CreateOptions { inputs, output_path: output_path.clone(), format: ArchiveFormat::Zip, level: CompressionLevel::Fast, password: None, threads: 0 };
            create_archive(&create, &ProgressTracker::noop("teste"), &CancelToken::new()).unwrap();
            output_path
        };
        let (zip, other) = (make("teste.zip", &["mapa", "ceu.txt"]), make("outro.zip", &["ceu.txt"]));
        let files = |p: &Path| {
            let mut f: Vec<String> = list_archive(p, None).unwrap().entries.into_iter().filter(|e| !e.is_dir).map(|e| e.path).collect();
            f.sort();
            f
        };
        // O conteúdo com as mudanças. O arquivo do disco só muda ao aplicar.
        let bytes = |p: &Path| std::fs::read(pending::live(p)).unwrap();
        let first = bytes(&zip);
        let disk = |p: &Path| std::fs::read(p).unwrap();
        let ctx = egui::Context::default();
        ctx.enable_accesskit();
        let mut app = App::new(ctx, Startup { open: Some(zip.clone()), ..Default::default() });
        app.cfg = Config { language: crate::config::Language::Portugues, ..Config::default() };
        app.cfg.apply_language();
        let mut w = Window { app, time: 0.0, seen: Vec::new(), closing: false };
        w.settle();
        use PointerButton::{Primary, Secondary};
        const CTRL: Modifiers = Modifiers { ctrl: true, command: true, ..Modifiers::NONE };

        // Com o modo de edição desligado, que é o padrão, nenhum comando muda nem copia nada.
        w.click("mapa", Primary, 1);
        for (key, m) in [(egui::Key::Delete, Modifiers::NONE), (egui::Key::C, CTRL), (egui::Key::X, CTRL), (egui::Key::V, CTRL), (egui::Key::Z, CTRL), (egui::Key::Y, CTRL)] {
            w.app.status.clear();
            w.key(key, m);
            assert!(w.app.status.starts_with("Ligue o Modo de edição") && w.app.dialog.is_none() && w.app.clip.is_none(), "{key:?}");
        }
        // Um arquivo solto pergunta, e cancelar deixa tudo como estava.
        w.drop_files(&[&base.join("destino/ja.txt")]);
        assert!(w.shows("O que fazer com ja.txt?") && w.shows("Só abrir") && w.shows("Colocar ou trocar liga o Modo de edição."), "{:?}", w.seen);
        w.click("Cancelar", Primary, 1);
        for button in ["Editar ⏷", "+"] {
            w.click(button, Primary, 1);
        }
        assert!(!w.shows("Inserir") && !w.shows("Criar") && !w.seen.iter().any(|s| s.0.starts_with("Colar")));
        w.click("mapa", Secondary, 1);
        w.click_menu("Apagar");
        assert!(w.app.dialog.is_none() && bytes(&zip) == first && !drag::has_files());
        w.key(egui::Key::Escape, Modifiers::NONE);
        w.click("Modo de edição", Primary, 1);
        assert!(w.app.cfg.edit_mode && std::fs::read_to_string(base.join("CODRAR/config.json")).unwrap().contains("\"edit_mode\": true"));

        // Apagar avisa antes. Depois, desfazer devolve o pacote igualzinho, e refazer apaga de novo.
        w.click("mapa", Primary, 1);
        w.key(egui::Key::Delete, Modifiers::NONE);
        assert!(w.seen.iter().any(|s| s.0.starts_with("Não é seguro apagar itens dos arquivos originais do jogo")));
        w.click("Cancelar", Primary, 1);
        assert!(bytes(&zip) == first);
        w.key(egui::Key::Delete, Modifiers::NONE);
        w.click("OK", Primary, 1);
        assert_eq!((files(&zip), w.names()), (vec!["ceu.txt".into()], vec!["ceu.txt"]));
        assert!(w.app.status.starts_with("Apagados: 3."), "{}", w.app.status);
        assert!(disk(&zip) == first && bytes(&zip) != first && w.shows("Aplicar alterações") && w.app.title == "teste.zip* · CODRAR");
        w.key(egui::Key::Z, CTRL);
        assert!(bytes(&zip) == first && w.app.status == "Desfeito: apagar mapa em teste.zip", "{}", w.app.status);
        assert!(!w.shows("Aplicar alterações") && w.app.title == "teste.zip · CODRAR");
        w.click("Refazer", Primary, 1);
        assert_eq!(files(&zip), ["ceu.txt"]);
        w.click("Desfazer", Primary, 1);
        assert!(bytes(&zip) == first && w.app.history.next(false).is_none() && w.app.history.next(true).is_some());

        // Copiar e colar na mesma pasta cria uma cópia com outro nome.
        w.app.cfg.warn_insert = false;
        w.click("ceu.txt", Primary, 1);
        w.key(egui::Key::C, CTRL);
        assert_eq!(w.app.status, "Copiado: ceu.txt");
        w.key(egui::Key::V, CTRL);
        w.key(egui::Key::V, CTRL);
        assert_eq!(w.names(), ["mapa", "ceu - Copia (2).txt", "ceu - Copia.txt", "ceu.txt"]);
        assert!(w.app.selected.contains("ceu - Copia (2).txt") && w.app.history.next(true).is_none());

        // Recortar e colar em outra pasta move, com o aviso só na hora de recortar.
        w.app.cfg.warn_insert = true;
        w.click("ceu.txt", Secondary, 1);
        w.click_menu("Recortar");
        assert!(w.seen.iter().any(|s| s.0.starts_with("Os itens saem do pacote quando forem colados.")));
        w.click("OK", Primary, 1);
        assert!(w.app.clip.as_ref().unwrap().dims(Some(&zip)));
        w.click("mapa", Secondary, 1);
        w.click_menu("Colar");
        assert!(w.app.dialog.is_none() && w.app.status.starts_with("Movidos: 1."), "{}", w.app.status);
        assert_eq!(files(&zip), ["ceu - Copia (2).txt", "ceu - Copia.txt", "mapa/ceu.txt", "mapa/fx/dois.txt", "mapa/fx/sub/tres.txt", "mapa/um.txt"]);
        assert!(w.app.clip.is_none() && !drag::has_files());
        w.key(egui::Key::V, CTRL);
        assert!(w.app.status.starts_with("Não há arquivos para colar."));

        // Uma pasta não cola dentro dela mesma.
        w.click("mapa", Primary, 1);
        w.key(egui::Key::C, CTRL);
        assert_eq!((w.app.status.as_str(), w.app.clip.as_ref().map(|c| c.data.current())), ("Copiado: mapa", Some(true)));
        w.click("mapa", Primary, 2);
        w.click("fx", Primary, 2);
        w.key(egui::Key::V, CTRL);
        assert!(w.app.status.starts_with("Uma pasta não pode ir para dentro dela mesma."), "{} {}", w.app.status, w.dir());
        for _ in 0..3 {
            w.key(egui::Key::Z, CTRL);
        }
        assert!(bytes(&zip) == first && w.dir() == "mapa/fx");

        // De um pacote para outro: os dois mudam, e um só desfazer cuida dos dois.
        w.app.cfg.warn_insert = false;
        w.click("sub", Primary, 1);
        w.key(egui::Key::X, CTRL);
        let before = bytes(&other);
        w.app.open(other.clone());
        w.settle();
        w.key(egui::Key::V, CTRL);
        assert_eq!((files(&other), files(&zip)), (vec!["ceu.txt".into(), "sub/tres.txt".into()], vec!["ceu.txt".into(), "mapa/fx/dois.txt".into(), "mapa/um.txt".into()]));
        w.key(egui::Key::Z, CTRL);
        assert!(bytes(&zip) == first && bytes(&other) == before);
        w.key(egui::Key::Y, CTRL);
        assert_eq!(files(&zip).len(), 3);
        w.key(egui::Key::Z, CTRL | Modifiers::SHIFT);
        assert_eq!(w.app.status, "Não há nada para refazer.");
        w.key(egui::Key::Z, CTRL);

        // Colar no Explorer o que foi recortado tira os itens do pacote.
        w.app.open(zip.clone());
        w.settle();
        w.click("mapa", Primary, 1);
        w.key(egui::Key::X, CTRL);
        drag::tests::shell_paste(&base.join("destino"));
        for _ in 0..200 {
            drag::tests::pump();
            w.frame(vec![]);
            if w.app.clip.is_none() {
                break;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        w.settle();
        assert_eq!((files(&zip), w.names()), (vec!["ceu.txt".into()], vec!["ceu.txt"]));
        assert_eq!(std::fs::read_to_string(base.join("destino/mapa/fx/sub/tres.txt")).unwrap(), "texto de mapa/fx/sub/tres.txt");
        w.key(egui::Key::Z, CTRL);
        assert!(bytes(&zip) == first);

        // Do pacote para uma pasta aberta aqui mesmo, e da pasta para o pacote.
        w.click("ceu.txt", Primary, 1);
        w.key(egui::Key::C, CTRL);
        w.app.open(base.join("destino"));
        w.settle();
        w.key(egui::Key::V, CTRL);
        assert_eq!(w.names(), ["mapa", "ceu.txt", "ja.txt"]);
        assert!(w.app.status.starts_with("Colados: 1.") && w.app.selected.contains(&*base.join("destino").join("ceu.txt").to_string_lossy()), "{}", w.app.status);
        w.click("ja.txt", Primary, 1);
        w.key(egui::Key::X, CTRL);
        w.app.open(zip.clone());
        w.settle();
        w.key(egui::Key::V, CTRL);
        // O arquivo recortado só sai da pasta quando o pacote é gravado, e desfazer traz ele de volta.
        let there = || base.join("destino/ja.txt").exists();
        assert!(files(&zip).contains(&"ja.txt".into()) && there() && w.app.status.contains("vão para a Lixeira quando você aplicar"), "{}", w.app.status);
        w.app.cfg.warn_apply = false;
        w.key(egui::Key::S, CTRL);
        assert!(disk(&zip) != first && pending::packages().is_empty() && !there(), "{}", w.app.status);
        assert!(w.app.status.starts_with("Alterações aplicadas em teste.zip. Original guardado em teste.zip.bak."), "{}", w.app.status);
        w.key(egui::Key::Z, CTRL);
        assert!(bytes(&zip) == first && there() && pending::version(&zip).is_some());
        w.key(egui::Key::S, CTRL);
        assert!(disk(&zip) == first && there() && !w.shows("Aplicar alterações"));

        // No disco, apagar pergunta e manda para a Lixeira.
        w.app.open(base.join("destino"));
        w.settle();
        w.click("ja.txt", Primary, 1);
        w.key(egui::Key::Delete, Modifiers::NONE);
        assert!(w.shows("Mover para a Lixeira?"));
        w.click("Mover para a Lixeira", Primary, 1);
        assert_eq!(w.names(), ["mapa", "ceu.txt"]);
        w.key(egui::Key::Z, CTRL);
        assert_eq!((w.names(), w.app.status.as_str()), (vec!["mapa", "ceu.txt", "ja.txt"], "Desfeito: apagar ja.txt em destino"));

        // Desligar o modo de edição cancela o que estava recortado, e desfazer espera até ligar de novo.
        w.app.open(zip.clone());
        w.settle();
        w.click("mapa", Primary, 1);
        w.key(egui::Key::X, CTRL);
        assert!(w.app.clip.is_some() && drag::has_files());
        w.click("Modo de edição", Primary, 1);
        assert!(w.app.clip.is_none() && !drag::has_files() && w.app.history.next(true).is_some());
        w.click("Refazer", Primary, 1);
        assert!(bytes(&zip) == first && w.app.status == "Modo de edição desligado.");
        w.click("Opções", Primary, 1);
        w.click("Modo de edição: inserir, criar, editar, renomear, apagar, copiar, colar, desfazer", Primary, 1);
        w.click("Fechar", Primary, 1);
        assert!(w.app.cfg.edit_mode);

        // Enquanto a pessoa escreve na busca, os atalhos são do texto.
        w.app.open(zip.clone());
        w.settle();
        w.click("ceu.txt", Primary, 1);
        w.key(egui::Key::F, CTRL);
        w.key(egui::Key::Delete, Modifiers::NONE);
        assert!(w.app.ctx.text_edit_focused() && w.app.dialog.is_none() && bytes(&zip) == first);
        w.app.clip = None;
        drag::clear();
        std::fs::remove_dir_all(&base).unwrap();
    }

    #[test]
    fn pergunta_antes_de_substituir() {
        let base = std::env::temp_dir().join(format!("codrar-trocar-{}", std::process::id()));
        let _alone = alone(&base);
        for f in ["mapa/um.txt", "mapa/fx/um.txt", "mapa/fx/dois.txt", "ceu.txt", "novos/ceu.txt", "novos/sol.txt", "outra/ceu.txt"] {
            std::fs::create_dir_all(base.join(f).parent().unwrap()).unwrap();
            std::fs::write(base.join(f), f).unwrap();
        }
        let zip = base.join("teste.zip");
        let inputs = vec![base.join("mapa"), base.join("ceu.txt")];
        let create = CreateOptions { inputs, output_path: zip.clone(), format: ArchiveFormat::Zip, level: CompressionLevel::Fast, password: None, threads: 0 };
        create_archive(&create, &ProgressTracker::noop("teste"), &CancelToken::new()).unwrap();
        let read = |name: &str| read_entry(&zip, name, None, 1000).map(|r| String::from_utf8(r.0).unwrap()).unwrap_or_default();
        let bytes = || std::fs::read(pending::live(&zip)).unwrap();
        let first = bytes();
        let ctx = egui::Context::default();
        ctx.enable_accesskit();
        let mut app = App::new(ctx, Startup { open: Some(zip.clone()), ..Default::default() });
        app.cfg = Config { language: crate::config::Language::Portugues, edit_mode: true, ..Config::default() };
        app.cfg.apply_language();
        let mut w = Window { app, time: 0.0, seen: Vec::new(), closing: false };
        w.settle();
        use PointerButton::Primary;
        const CTRL: Modifiers = Modifiers { ctrl: true, command: true, ..Modifiers::NONE };
        let (sky, sun) = (base.join("novos/ceu.txt"), base.join("novos/sol.txt"));

        // Inserir: primeiro o aviso, depois a pergunta com o nome repetido. Cancelar não muda nada.
        w.drop_files(&[&sky, &sun]);
        w.click("OK", Primary, 1);
        assert!(w.shows("⚠ Substituir o arquivo?") && w.shows("teste.zip já tem um arquivo com este nome:") && w.shows("Pular"), "{:?}", w.seen);
        w.click("Cancelar", Primary, 1);
        assert!(bytes() == first && w.app.dialog.is_none());
        // Sem o aviso, a pergunta continua.
        w.app.cfg.warn_insert = false;
        w.drop_files(&[&sky, &sun]);
        w.click("Pular", Primary, 1);
        assert_eq!((read("ceu.txt"), read("sol.txt")), ("ceu.txt".into(), "novos/sol.txt".into()));
        assert!(w.app.status.starts_with("Adicionados: 1. Substituídos: 0. Pulados: 1."), "{}", w.app.status);
        // Com todos repetidos, não há o que pular.
        w.drop_files(&[&sky, &sun]);
        assert!(w.shows("⚠ Substituir os arquivos?") && w.shows("teste.zip já tem 2 arquivos com estes nomes:") && !w.shows("Pular"));
        w.click("OK", Primary, 1);
        assert_eq!(read("ceu.txt"), "novos/ceu.txt");
        w.key(egui::Key::Z, CTRL);
        w.key(egui::Key::Z, CTRL);
        assert!(bytes() == first);

        // Mover dentro do pacote: o que foi pulado fica onde estava.
        w.click("mapa", Primary, 2);
        w.click("fx", Primary, 2);
        w.key(egui::Key::A, CTRL);
        w.key(egui::Key::X, CTRL);
        w.click("mapa", Primary, 1);
        assert_eq!(w.dir(), "mapa");
        w.key(egui::Key::V, CTRL);
        assert!(w.shows("mapa/um.txt") && w.shows("Pular"), "{:?} {}", w.seen, w.app.status);
        w.click("Pular", Primary, 1);
        assert_eq!((read("mapa/um.txt"), read("mapa/fx/um.txt"), read("mapa/dois.txt"), read("mapa/fx/dois.txt")), ("mapa/um.txt".into(), "mapa/fx/um.txt".into(), "mapa/fx/dois.txt".into(), String::new()));
        w.key(egui::Key::Z, CTRL);
        assert!(bytes() == first);

        // Recortado de outro pacote: só sai de lá o que entrou aqui.
        let other = base.join("outro.zip");
        let create = CreateOptions { inputs: vec![sky.clone(), sun.clone()], output_path: other.clone(), ..create };
        create_archive(&create, &ProgressTracker::noop("teste"), &CancelToken::new()).unwrap();
        w.app.open(other.clone());
        w.settle();
        w.key(egui::Key::A, CTRL);
        w.key(egui::Key::X, CTRL);
        w.app.open(zip.clone());
        w.settle();
        w.key(egui::Key::V, CTRL);
        w.click("Pular", Primary, 1);
        assert_eq!((read("ceu.txt"), read("sol.txt")), ("ceu.txt".into(), "novos/sol.txt".into()));
        let left: Vec<String> = list_archive(&other, None).unwrap().entries.into_iter().map(|e| e.path).collect();
        assert_eq!(left, ["ceu.txt"], "{}", w.app.status);

        // Extrair por cima de um arquivo também pergunta, com o nome dele.
        w.click("ceu.txt", Primary, 1);
        w.app.extract(ExtractTarget::Custom(base.join("outra")), true);
        w.settle();
        assert!(w.shows("⚠ Substituir arquivos?") && w.seen.iter().any(|s| s.0.ends_with("ceu.txt") && s.0.contains("outra")), "{:?}", w.seen);
        assert_eq!(std::fs::read_to_string(base.join("outra/ceu.txt")).unwrap(), "outra/ceu.txt");
        w.click("OK", Primary, 1);
        assert_eq!(std::fs::read_to_string(base.join("outra/ceu.txt")).unwrap(), "ceu.txt");

        // "Não lembrar novamente" segue em frente e desliga só aquela pergunta.
        for f in ["outra/ceu.txt", "novos/ceu.txt"] {
            std::fs::write(base.join(f), "outro texto").unwrap();
        }
        w.app.extract(ExtractTarget::Custom(base.join("outra")), true);
        w.settle();
        w.click("Não lembrar novamente", Primary, 1);
        assert_eq!(std::fs::read_to_string(base.join("outra/ceu.txt")).unwrap(), "ceu.txt");
        assert!(!w.app.cfg.warn_overwrite && w.app.cfg.warn_replace);
        std::fs::write(base.join("outra/ceu.txt"), "outro texto").unwrap();
        w.app.extract(ExtractTarget::Custom(base.join("outra")), true);
        w.settle();
        assert!(w.app.dialog.is_none() && std::fs::read_to_string(base.join("outra/ceu.txt")).unwrap() == "ceu.txt");
        w.drop_files(&[&sky]);
        w.click("Não lembrar novamente", Primary, 1);
        assert!(!w.app.cfg.warn_replace && read("ceu.txt") == "outro texto");
        std::fs::write(&sky, "mais um").unwrap();
        w.drop_files(&[&sky]);
        assert!(w.app.dialog.is_none() && read("ceu.txt") == "mais um", "{}", w.app.status);
        let saved = std::fs::read_to_string(base.join("CODRAR/config.json")).unwrap();
        assert!(saved.contains("\"warn_replace\": false") && saved.contains("\"warn_overwrite\": false") && saved.contains("\"warn_apply\": true"));
        w.app.clip = None;
        drag::clear();
        std::fs::remove_dir_all(&base).unwrap();
    }

    #[test]
    fn aplica_descarta_e_pergunta_ao_fechar() {
        let base = std::env::temp_dir().join(format!("codrar-aplicar-{}", std::process::id()));
        let _alone = alone(&base);
        for f in ["um.txt", "dois.txt", "novos/tres.txt", "novos/quatro.txt"] {
            std::fs::create_dir_all(base.join(f).parent().unwrap()).unwrap();
            std::fs::write(base.join(f), f).unwrap();
        }
        let make = |name: &str, input: &str| {
            let output_path = base.join(name);
            let create = CreateOptions { inputs: vec![base.join(input)], output_path: output_path.clone(), format: ArchiveFormat::Zip, level: CompressionLevel::Fast, password: None, threads: 0 };
            create_archive(&create, &ProgressTracker::noop("teste"), &CancelToken::new()).unwrap();
            output_path
        };
        let (a, b) = (make("a.zip", "um.txt"), make("b.zip", "dois.txt"));
        let disk = |p: &Path| std::fs::read(p).unwrap();
        // O que está mesmo no arquivo, sem as mudanças por aplicar.
        let on_disk = |p: &Path| {
            let copy = base.join("copia.zip");
            std::fs::copy(p, &copy).unwrap();
            let mut f: Vec<String> = list_archive(&copy, None).unwrap().entries.into_iter().map(|e| e.path).collect();
            f.sort();
            f
        };
        let (first_a, first_b) = (disk(&a), disk(&b));
        let ctx = egui::Context::default();
        ctx.enable_accesskit();
        let mut app = App::new(ctx, Startup { open: Some(a.clone()), ..Default::default() });
        app.cfg = Config { language: crate::config::Language::Portugues, edit_mode: true, warn_insert: false, ..Config::default() };
        app.cfg.apply_language();
        let mut w = Window { app, time: 0.0, seen: Vec::new(), closing: false };
        w.settle();
        use PointerButton::Primary;
        const CTRL: Modifiers = Modifiers { ctrl: true, command: true, ..Modifiers::NONE };
        let (three, four) = (base.join("novos/tres.txt"), base.join("novos/quatro.txt"));

        // O botão só aparece quando há o que aplicar. Cancelar deixa tudo como estava.
        assert!(!w.shows("Aplicar alterações"));
        w.drop_files(&[&three]);
        assert!(w.shows("Aplicar alterações") && w.shows("Alterações ainda não gravadas em a.zip") && disk(&a) == first_a);
        assert_eq!(w.names(), ["tres.txt", "um.txt"]);
        w.click("Aplicar alterações", Primary, 1);
        assert!(w.shows("⚠ Aplicar as alterações?") && w.shows("O original fica guardado ao lado dele, como a.zip.bak.") && w.shows("Não lembrar novamente"));
        w.click("Cancelar", Primary, 1);
        assert!(disk(&a) == first_a && w.shows("Aplicar alterações"));
        w.click("Aplicar alterações", Primary, 1);
        w.click("OK", Primary, 1);
        assert_eq!(on_disk(&a), ["tres.txt", "um.txt"]);
        assert!(!w.shows("Aplicar alterações") && disk(&base.join("a.zip.bak")) == first_a && w.app.cfg.warn_apply, "{}", w.app.status);
        let second = disk(&a);

        // Desfazer depois de aplicar é outra mudança, que também espera ser aplicada.
        w.key(egui::Key::Z, CTRL);
        assert!(w.names() == ["um.txt"] && w.shows("Aplicar alterações") && disk(&a) == second);
        w.key(egui::Key::Y, CTRL);
        assert!(w.names() == ["tres.txt", "um.txt"] && !w.shows("Aplicar alterações"));

        // Descartar volta ao que está no disco, e desfazer traz as mudanças de novo.
        w.drop_files(&[&four]);
        w.click("Descartar", Primary, 1);
        assert!(w.names() == ["tres.txt", "um.txt"] && pending::packages().is_empty(), "{}", w.app.status);
        w.key(egui::Key::Z, CTRL);
        assert!(w.names() == ["quatro.txt", "tres.txt", "um.txt"] && w.shows("Aplicar alterações"));

        // Dois pacotes mudados: as mudanças ficam de um para o outro, e um clique grava os dois.
        w.click("quatro.txt", Primary, 1);
        w.key(egui::Key::X, CTRL);
        w.app.open(b.clone());
        w.settle();
        w.key(egui::Key::V, CTRL);
        assert!(w.shows("Alterações ainda não gravadas em 2 pacotes") && disk(&b) == first_b);
        w.click("Aplicar alterações", Primary, 1);
        w.click("Não lembrar novamente", Primary, 1);
        assert_eq!((on_disk(&a), on_disk(&b)), (vec!["tres.txt".into(), "um.txt".into()], vec!["dois.txt".into(), "quatro.txt".into()]));
        assert!(!w.app.cfg.warn_apply && std::fs::read_to_string(base.join("CODRAR/config.json")).unwrap().contains("\"warn_apply\": false"));

        // Sem o aviso, aplica direto. Mas se outro programa mudou o pacote, a janela aparece mesmo assim.
        w.click("dois.txt", Primary, 1);
        w.key(egui::Key::Delete, Modifiers::NONE);
        w.key(egui::Key::S, CTRL);
        assert!(w.app.dialog.is_none() && on_disk(&b) == ["quatro.txt"]);
        w.drop_files(&[&three]);
        std::fs::write(&b, &first_b).unwrap();
        w.key(egui::Key::S, CTRL);
        assert!(w.seen.iter().any(|s| s.0.starts_with("b.zip foi mudado por outro programa")) && disk(&b) == first_b);
        w.click("OK", Primary, 1);
        assert_eq!(on_disk(&b), ["quatro.txt", "tres.txt"]);

        // Um pacote que não pode ser gravado continua com as mudanças por aplicar.
        w.drop_files(&[&four, &base.join("um.txt")]);
        w.click("OK", Primary, 1);
        let before = disk(&b);
        let attributes = std::fs::metadata(&b).unwrap().permissions();
        let mut locked = attributes.clone();
        locked.set_readonly(true);
        std::fs::set_permissions(&b, locked).unwrap();
        w.key(egui::Key::S, CTRL);
        assert!(w.shows("Não deu certo") && disk(&b) == before);
        w.click("Fechar", Primary, 1);
        std::fs::set_permissions(&b, attributes).unwrap();
        assert!(w.shows("Aplicar alterações") && w.names() == ["quatro.txt", "tres.txt", "um.txt"]);

        // Fechar com mudanças por aplicar pergunta antes.
        w.close();
        assert!(w.shows("⚠ Aplicar as alterações antes de fechar?") && w.shows("Fechar sem aplicar") && !w.app.leaving);
        w.click("Cancelar", Primary, 1);
        assert!(!w.app.leaving && w.app.dialog.is_none());
        w.close();
        w.click("Aplicar alterações", Primary, 1);
        assert!(w.app.leaving && on_disk(&b) == ["quatro.txt", "tres.txt", "um.txt"], "{}", w.app.status);
        w.app.leaving = false;
        w.click("um.txt", Primary, 1);
        w.key(egui::Key::Delete, Modifiers::NONE);
        w.close();
        w.click("Fechar sem aplicar", Primary, 1);
        assert!(w.app.leaving && on_disk(&b).len() == 3);
        w.app.leaving = false;

        // Cada aviso liga e desliga em Opções.
        w.click("Opções", Primary, 1);
        for text in ["Inserir, criar, renomear, colar, recortar ou apagar itens de um pacote", "Substituir itens de um pacote que têm o mesmo nome", "Aplicar as alterações no arquivo original", "Substituir arquivos do disco ao extrair"] {
            w.click(text, Primary, 1);
        }
        let c = &w.app.cfg;
        assert_eq!((c.warn_insert, c.warn_replace, c.warn_apply, c.warn_overwrite), (true, false, true, false));
        w.click("Fechar", Primary, 1);

        // Desligar o modo de edição não perde o que falta aplicar.
        w.click("Modo de edição", Primary, 1);
        w.click("Descartar", Primary, 1);
        assert!(w.shows("Aplicar alterações") && w.names() == ["quatro.txt", "tres.txt"]);
        w.click("Aplicar alterações", Primary, 1);
        w.click("OK", Primary, 1);
        assert_eq!(on_disk(&b), ["quatro.txt", "tres.txt"]);
        // As versões guardadas ficam só enquanto o programa está aberto.
        let vault = w.app.history.places();
        assert!(!vault.is_empty() && vault.iter().all(|v| v.exists()));
        w.app.clip = None;
        drag::clear();
        drop(w);
        assert!(vault.iter().all(|v| !v.exists()));
        std::fs::remove_dir_all(&base).unwrap();
    }

    #[test]
    fn copia_textos_e_abre_os_menus() {
        let base = std::env::temp_dir().join(format!("codrar-menus-{}", std::process::id()));
        let _alone = alone(&base);
        let source = "main()\r\n{\r\n    level.teste = 1;\r\n}\r\n";
        let compiled = gsc::compile_all(&[("maps/mp/velho.gsc".into(), source.into())], &CancelToken::new()).unwrap().remove(0);
        for (f, data) in [("mapa/nota.txt", b"ola\r\nmundo".to_vec()), ("mapa/velho.gsc", compiled), ("mapa/sub/x.txt", b"x".to_vec())] {
            std::fs::create_dir_all(base.join(f).parent().unwrap()).unwrap();
            std::fs::write(base.join(f), data).unwrap();
        }
        std::fs::create_dir_all(base.join("vazia")).unwrap();
        let zip = base.join("teste.zip");
        let create = CreateOptions { inputs: vec![base.join("mapa")], output_path: zip.clone(), format: ArchiveFormat::Zip, level: CompressionLevel::Fast, password: None, threads: 0 };
        create_archive(&create, &ProgressTracker::noop("teste"), &CancelToken::new()).unwrap();
        let ctx = egui::Context::default();
        ctx.enable_accesskit();
        let mut app = App::new(ctx, Startup { open: Some(zip.clone()), ..Default::default() });
        app.cfg = Config { language: crate::config::Language::Portugues, warn_insert: false, ..Config::default() };
        app.cfg.apply_language();
        let mut w = Window { app, time: 0.0, seen: Vec::new(), closing: false };
        w.settle();
        use PointerButton::{Primary, Secondary};
        const CTRL: Modifiers = Modifiers { ctrl: true, command: true, ..Modifiers::NONE };

        // Os botões de copiar levam o texto para o Windows.
        w.click("mapa", Primary, 2);
        w.click_row("nota.txt", Primary, 1);
        w.click("Copiar texto", Primary, 1);
        assert_eq!((drag::clipboard_text().as_deref(), w.app.status.as_str()), (Some("ola\nmundo"), "Texto copiado."));
        w.click_row("velho.gsc", Primary, 1);
        w.click("Copiar texto", Primary, 1);
        assert!(drag::clipboard_text().unwrap().contains("level.teste = 1;"));
        w.click("Compilado (original)", Primary, 1);
        w.click("Copiar texto", Primary, 1);
        assert!(!drag::clipboard_text().unwrap().contains("level.teste = 1;"));
        w.click_row("nota.txt", Secondary, 1);
        w.click("Copiar nome", Primary, 1);
        assert_eq!(drag::clipboard_text().as_deref(), Some("nota.txt"));

        // As três formas de extrair ficam num botão só. Sem nada escolhido, sai o pacote inteiro.
        w.key(egui::Key::Backspace, Modifiers::NONE);
        w.app.selected.clear();
        w.frame(vec![]);
        w.click("Extrair ⏷", Primary, 1);
        assert!(w.shows("Extrair tudo… Ctrl+E") && w.shows("Extrair aqui") && w.shows("Extrair em pasta"), "{:?}", w.seen);
        w.click("Extrair em pasta", Primary, 1);
        assert!(base.join("teste/mapa/sub/x.txt").is_file(), "{}", w.app.status);
        w.click("mapa", Primary, 1);
        w.click("Extrair ⏷", Primary, 1);
        assert!(w.shows("Extrair seleção… Ctrl+E"));
        w.key(egui::Key::Escape, Modifiers::NONE);

        // Num ponto vazio, o botão direito vale para a pasta aberta. Sem o modo de edição, só para extrair.
        let empty = egui::pos2(540.0, 390.0);
        let blank = |w: &mut Window| {
            w.press(empty, Secondary, true);
            w.press(empty, Secondary, false);
            w.settle();
        };
        w.click("mapa", Primary, 2);
        w.click_row("nota.txt", Primary, 1);
        blank(&mut w);
        assert!(w.app.selected.is_empty() && w.shows("Criar") && w.shows("Extrair tudo… Ctrl+E") && w.shows("Colar Ctrl+V") && !w.shows("Apagar Del"), "{:?}", w.seen);
        w.click("Criar", Primary, 1);
        assert!(!w.shows("Outro tipo…"));
        w.key(egui::Key::Escape, Modifiers::NONE);
        w.click("Modo de edição", Primary, 1);
        blank(&mut w);
        w.click("Criar", Primary, 1);
        w.click("CFG Configuração", Primary, 1);
        assert!(w.shows("Criar um arquivo CFG"), "{:?}", w.seen);
        w.write("solto");
        w.key(egui::Key::Enter, Modifiers::NONE);
        assert!(w.names() == ["sub", "nota.txt", "solto.cfg", "velho.gsc"] && w.text().name() == "solto.cfg", "{:?} {}", w.names(), w.app.status);

        // No menu de uma pasta, o arquivo é criado dentro dela. No de um arquivo, ao lado dele.
        w.click_row("sub", Secondary, 1);
        w.click("Criar", Primary, 1);
        w.click("JSON Dados", Primary, 1);
        w.write("dentro");
        assert!(w.shows("Vai ficar em teste.zip › mapa › sub › dentro.json"), "{:?}", w.seen);
        w.click("Cancelar", Primary, 1);
        w.click_row("nota.txt", Secondary, 1);
        w.click("Criar", Primary, 1);
        w.click("JSON Dados", Primary, 1);
        w.write("fora");
        assert!(w.shows("Vai ficar em teste.zip › mapa › fora.json"), "{:?}", w.seen);
        w.click("Cancelar", Primary, 1);

        // Uma pasta vazia do disco também tem o menu.
        w.app.open(base.join("vazia"));
        w.settle();
        assert!(w.shows("Nada para mostrar aqui."));
        blank(&mut w);
        assert!(!w.shows("Extrair aqui"));
        w.click("Criar", Primary, 1);
        w.click("GSC Script do servidor", Primary, 1);
        w.write("novo");
        w.key(egui::Key::Enter, Modifiers::NONE);
        assert!(base.join("vazia/novo.gsc").is_file() && w.names() == ["novo.gsc"], "{:?} {}", w.names(), w.app.status);

        // O preenchimento automático: a lista abre ao escrever, e Tab confirma.
        let text = |w: &Window| w.text().text.clone();
        let write = |w: &mut Window, t: &str| t.chars().for_each(|c| w.write(&c.to_string()));
        const NONE: Modifiers = Modifiers::NONE;
        write(&mut w, "x = isdef");
        assert!(w.shows("IsDefined") && w.shows("Tab confirma · ↑ ↓ escolhem · Esc fecha"), "{:?}", w.seen);
        w.key(egui::Key::Tab, NONE);
        assert_eq!(text(&w), "x = IsDefined()");
        // O cursor fica entre os parênteses.
        write(&mut w, "a");
        w.key(egui::Key::Escape, NONE);
        assert!(w.app.ctx.text_edit_focused() && !w.shows("Tab confirma · ↑ ↓ escolhem · Esc fecha"));
        w.key(egui::Key::End, NONE);
        write(&mut w, ";");
        w.key(egui::Key::Enter, NONE);
        assert_eq!(text(&w), "x = IsDefined(a);\n");
        // Enter continua sendo uma linha nova, mesmo com a lista aberta, e sem ela Tab continua sendo um recuo.
        write(&mut w, "isdef");
        w.key(egui::Key::Enter, NONE);
        w.key(egui::Key::Tab, NONE);
        assert_eq!(text(&w), "x = IsDefined(a);\nisdef\n\t");
        // As setas escolhem, e um clique também confirma.
        write(&mut w, "get");
        let names = |w: &Window| w.text().suggestions();
        let (second, third) = (names(&w)[1].clone(), names(&w)[2].clone());
        w.key(egui::Key::ArrowDown, NONE);
        w.key(egui::Key::Tab, NONE);
        assert!(text(&w).contains(&format!("\t{second}(")), "{second} {}", text(&w));
        w.key(egui::Key::End, NONE);
        write(&mut w, " get");
        assert_eq!(names(&w)[2], third);
        w.click(&third, Primary, 1);
        assert!(text(&w).contains(&format!(" {third}(")) && w.app.ctx.text_edit_focused(), "{third} {}", text(&w));
        // Desfazer volta o que a sugestão trocou.
        w.key(egui::Key::Z, CTRL);
        assert!(text(&w).ends_with(&format!("\t{second}() get")) && w.app.ctx.text_edit_focused(), "{}", text(&w));

        // Ctrl+C no editor também chega ao Windows, e o que foi copiado cola de volta.
        w.key(egui::Key::A, CTRL);
        w.key(egui::Key::C, CTRL);
        assert_eq!(drag::clipboard_text(), Some(text(&w)));
        w.key(egui::Key::End, CTRL);
        w.key(egui::Key::V, CTRL);
        assert_eq!(text(&w).len(), drag::clipboard_text().unwrap().len() * 2);

        // O botão desliga as sugestões, e a escolha fica guardada.
        w.click("Autocompletar", Primary, 1);
        write(&mut w, " isdef");
        assert!(!w.app.cfg.autocomplete && names(&w).is_empty() && std::fs::read_to_string(base.join("CODRAR/config.json")).unwrap().contains("\"autocomplete\": false"));
        w.click("Autocompletar", Primary, 1);
        write(&mut w, "i");
        assert!(!names(&w).is_empty());

        // Cada tema tem as suas cores.
        use theme::Theme::*;
        let mut seen = HashSet::new();
        for t in [Roxo, Escuro, AzulEscuro, Branco, LaranjaEscuro] {
            w.app.cfg.theme = t;
            theme::apply(&w.app.ctx, t);
            w.frame(vec![]);
            let p = theme::now();
            assert!(seen.insert(p.bg.to_array()) && p.light == (t == Branco) && w.app.ctx.global_style().visuals.dark_mode != p.light);
            // Todo texto precisa ser fácil de ler sobre o fundo dele.
            for (name, front, back, least) in [
                ("texto", p.text, p.bg, 7.0), ("texto no painel", p.text, p.panel, 7.0), ("texto num botão", p.text, p.raised, 7.0), ("texto escolhido", p.text, p.select, 4.5), ("com o mouse", p.strong, p.hover, 7.0),
                ("fraco", p.muted, p.bg, 4.5), ("fraco no painel", p.muted, p.panel, 4.5), ("fraco num botão", p.muted, p.raised, 4.5), ("erro", p.danger, p.panel, 4.5), ("destaque", p.accent, p.panel, 4.5),
                ("botão principal", egui::Color32::WHITE, p.button, 4.5), ("código", p.pink, p.bg, 4.5), ("código", p.green, p.bg, 4.5), ("código", p.amber, p.bg, 4.5), ("código", p.cyan, p.bg, 4.5), ("pasta", p.folder, p.bg, 3.0),
            ] {
                let light = |c: egui::Color32| {
                    let [r, g, b] = [c.r(), c.g(), c.b()].map(|v| egui::ecolor::linear_f32_from_gamma_u8(v));
                    0.2126 * r + 0.7152 * g + 0.0722 * b
                };
                let (a, b) = (light(front).max(light(back)), light(front).min(light(back)));
                let ratio = (a + 0.05) / (b + 0.05);
                assert!(ratio >= least, "{name} no tema {}: {ratio:.1}", t as u8);
            }
        }
        w.app.clip = None;
        drag::clear();
        drop(w);
        std::fs::remove_dir_all(&base).unwrap();
    }

    #[test]
    fn abre_varios_textos_em_abas() {
        let base = std::env::temp_dir().join(format!("codrar-abas-{}", std::process::id()));
        let _alone = alone(&base);
        let source = |n: u8| format!("main()\r\n{{\r\n    level.teste = {n};\r\n}}\r\n").into_bytes();
        let scripts = [("maps/mp/a.gsc".to_owned(), source(1)), ("maps/mp/b.gsc".to_owned(), source(2))];
        let mut compiled = gsc::compile_all(&scripts, &CancelToken::new()).unwrap();
        let (b, a) = (compiled.remove(1), compiled.remove(0));
        let long: String = (0..400).map(|i| format!("linha {i}\r\n")).collect();
        for (f, data) in [("maps/a.gsc", a), ("maps/b.gsc", b), ("maps/longo.txt", long.into_bytes()), ("maps/um.cfg", b"set a 1\r\n".to_vec()), ("maps/x.bin", vec![0, 1, 2, 0]), ("outro/um.cfg", b"set b 2\r\n".to_vec()), ("solto/um.cfg", b"set c 3\r\n".to_vec())] {
            std::fs::create_dir_all(base.join(f).parent().unwrap()).unwrap();
            std::fs::write(base.join(f), data).unwrap();
        }
        let make = |name: &str, input: &str| {
            let output_path = base.join(name);
            let create = CreateOptions { inputs: vec![base.join(input)], output_path: output_path.clone(), format: ArchiveFormat::Zip, level: CompressionLevel::Fast, password: None, threads: 0 };
            create_archive(&create, &ProgressTracker::noop("teste"), &CancelToken::new()).unwrap();
            output_path
        };
        let (zip, other) = (make("teste.zip", "maps"), make("outro.zip", "outro"));
        let read = |p: &Path, name: &str| read_entry(p, name, None, 1 << 20).map(|r| r.0);
        let ctx = egui::Context::default();
        ctx.enable_accesskit();
        let mut app = App::new(ctx, Startup { open: Some(zip.clone()), ..Default::default() });
        app.cfg = Config { language: crate::config::Language::Portugues, edit_mode: true, warn_apply: false, ..Config::default() };
        app.cfg.apply_language();
        let mut w = Window { app, time: 0.0, seen: Vec::new(), closing: false };
        w.settle();
        use PointerButton::{Middle, Primary, Secondary};
        const NONE: Modifiers = Modifiers::NONE;
        const CTRL: Modifiers = Modifiers { ctrl: true, command: true, ..Modifiers::NONE };
        const BACK: Modifiers = Modifiers { shift: true, ..CTRL };
        let tabs = |w: &Window| w.app.tabs.all.iter().map(|e| format!("{}{}", e.name(), if e.unsaved() { "*" } else { "" })).collect::<Vec<_>>().join(" ");

        // Cada arquivo abre na sua aba, sem perguntar pelo que ainda não foi salvo na outra.
        w.click_row("maps", Primary, 2);
        w.click_row("um.cfg", Primary, 2);
        w.write("// um\n");
        w.click_row("longo.txt", Primary, 2);
        assert_eq!((tabs(&w).as_str(), w.text().name().as_str()), ("um.cfg* longo.txt", "longo.txt"));
        assert!(w.app.dialog.is_none() && w.shows("um.cfg, não salvo") && w.shows("Fechar longo.txt"), "{:?}", w.seen);

        // Ir para outra aba e voltar: o texto, o cursor, o desfazer e o que não foi salvo continuam lá.
        w.key(egui::Key::End, CTRL);
        assert!(w.shows("Lin 401, Col 1"));
        w.write("fim");
        w.click_tab("um.cfg, não salvo", Primary);
        assert!(w.text().text == "// um\nset a 1\n" && w.shows("Lin 2, Col 1") && w.app.ctx.text_edit_focused(), "{:?}", w.seen);
        w.write("set z 9\n");
        w.key(egui::Key::Tab, CTRL);
        assert!(w.text().name() == "longo.txt" && w.text().text.ends_with("linha 399\nfim") && w.shows("Lin 401, Col 4"), "{:?}", w.seen);
        w.key(egui::Key::Z, CTRL);
        assert!(w.text().text.ends_with("linha 399\n") && tabs(&w) == "um.cfg* longo.txt");
        w.key(egui::Key::Tab, BACK);
        assert_eq!(w.text().text, "// um\nset z 9\nset a 1\n");
        w.key(egui::Key::Z, CTRL);
        assert_eq!(w.text().text, "// um\nset a 1\n");

        // Um arquivo que já está aberto só volta para a aba dele.
        w.click_row("longo.txt", Primary, 2);
        w.click_row("um.cfg", Primary, 2);
        assert_eq!((tabs(&w).as_str(), w.text().name().as_str()), ("um.cfg* longo.txt", "um.cfg"));

        // Os escolhidos na lista abrem juntos, na ordem dela. O que não é texto fica de fora, com o motivo.
        w.click_row("a.gsc", Primary, 1);
        w.app.selected.extend(["maps/b.gsc", "maps/x.bin"].map(str::to_owned));
        w.click_row("b.gsc", Secondary, 1);
        w.click("Abrir no editor", Primary, 1);
        assert_eq!((tabs(&w).as_str(), w.text().name().as_str()), ("um.cfg* longo.txt a.gsc b.gsc", "b.gsc"));
        assert!(w.app.status.starts_with("x.bin: Este arquivo não é um texto"), "{}", w.app.status);

        // Salvar uma aba não mexe nas outras, nem nos comentários que só existem no texto aberto.
        w.key(egui::Key::End, CTRL);
        w.write("// nota\nnova_funcao( x, y )\n{\n}\n");
        w.key(egui::Key::S, CTRL);
        assert!(tabs(&w) == "um.cfg* longo.txt a.gsc b.gsc" && w.text().error.is_none(), "{} {:?}", tabs(&w), w.text().error);
        assert!(gsc::is_compiled(&read(&zip, "maps/b.gsc").unwrap()) && read(&zip, "maps/um.cfg").unwrap() == b"set a 1\r\n");
        w.click_tab("a.gsc", Primary);
        w.key(egui::Key::End, CTRL);
        w.write("// outra\nmais()\n{\n}\n");
        w.key(egui::Key::S, CTRL);
        w.click_tab("b.gsc", Primary);
        assert!(w.text().text.contains("// nota") && w.app.tabs.all[2].text.contains("// outra") && tabs(&w) == "um.cfg* longo.txt a.gsc b.gsc");

        // Uma função escrita numa aba já aparece nas sugestões da outra.
        w.key(egui::Key::End, CTRL);
        w.write("mais_uma( p )\n{\n}\n");
        w.click_tab("a.gsc", Primary);
        w.key(egui::Key::End, CTRL);
        "z()\n{\nmais_u".chars().for_each(|c| w.write(&c.to_string()));
        assert_eq!(w.text().suggestions()[..1], ["mais_uma"]);
        w.key(egui::Key::Tab, CTRL);
        assert!(w.text().name() == "b.gsc" && !w.shows("Tab confirma · ↑ ↓ escolhem · Esc fecha"));
        w.key(egui::Key::Tab, BACK);
        assert!(w.text().suggestions().is_empty() && w.text().text.ends_with("mais_u"));

        // Escolher arquivos com o retângulo tira o cursor do texto: Desfazer passa a ser o da lista.
        // Ele muda só a aba do arquivo que voltou.
        let list = |w: &Window, name: &str| w.seen.iter().find(|s| s.0 == name && (200.0..880.0).contains(&s.1.x) && s.1.y < 430.0).unwrap().1;
        assert!(w.app.ctx.text_edit_focused());
        w.sweep(list(&w, "b.gsc"), list(&w, "longo.txt"), Modifiers { alt: true, ..NONE });
        assert!(!w.app.ctx.text_edit_focused() && w.chosen() == ["b.gsc", "longo.txt"], "{:?}", w.chosen());
        let before = w.app.tabs.all.iter().map(|e| e.text.clone()).collect::<Vec<_>>();
        w.key(egui::Key::Z, CTRL);
        assert!(w.app.status.starts_with("Desfeito: editar a.gsc") && before == w.app.tabs.all.iter().map(|e| e.text.clone()).collect::<Vec<_>>(), "{}", w.app.status);
        w.key(egui::Key::Y, CTRL);

        // As abas de um pacote são salvas juntas: um erro mostra a aba dele, e nenhuma entra pela metade.
        w.click_tab("um.cfg, não salvo", Secondary);
        w.click("Salvar todas", Primary, 1);
        assert_eq!((tabs(&w).as_str(), w.text().name().as_str()), ("um.cfg* longo.txt a.gsc* b.gsc*", "a.gsc"));
        assert!(w.text().error.is_some() && read(&zip, "maps/um.cfg").unwrap() == b"set a 1\r\n" && w.app.tabs.after.is_none(), "{}", w.app.status);
        assert!(w.app.tabs.all.iter().all(|e| e.name() == "a.gsc" || e.error.is_none()) && w.app.status.starts_with("a.gsc não foi salvo"), "{}", w.app.status);
        // Aplicar também para ali, sem gravar nada no original.
        w.click("Aplicar alterações", Primary, 1);
        assert!(pending::version(&zip).is_some() && w.text().error.is_some() && tabs(&w) == "um.cfg* longo.txt a.gsc* b.gsc*", "{}", tabs(&w));
        w.key(egui::Key::End, CTRL);
        w.write("();\n}\n");
        // Sem o erro entram as três, numa mudança só, e os comentários continuam nas abas. Desfazer traz de volta o que elas tinham.
        w.click_tab("um.cfg, não salvo", Secondary);
        w.click("Salvar todas", Primary, 1);
        assert!(tabs(&w) == "um.cfg longo.txt a.gsc b.gsc" && w.app.status.starts_with("Salvos: 3 itens."), "{} {}", tabs(&w), w.app.status);
        assert!(w.app.tabs.all[2].text.contains("// outra") && w.app.tabs.all[3].text.contains("// nota"));
        assert!(read(&zip, "maps/um.cfg").unwrap().starts_with(b"// um") && String::from_utf8(gsc::decompile("a.gsc", &read(&zip, "maps/a.gsc").unwrap()).unwrap()).unwrap().contains("mais_u()"));
        w.app.undo(false);
        w.settle();
        assert!(w.app.status.starts_with("Desfeito: editar 3 itens em teste.zip") && read(&zip, "maps/um.cfg").unwrap() == b"set a 1\r\n", "{}", w.app.status);
        w.app.undo(true);
        w.settle();
        assert!(read(&zip, "maps/um.cfg").unwrap().starts_with(b"// um") && tabs(&w) == "um.cfg longo.txt a.gsc b.gsc", "{}", tabs(&w));
        w.click("Aplicar alterações", Primary, 1);
        assert!(pending::version(&zip).is_none() && tabs(&w) == "um.cfg longo.txt a.gsc b.gsc" && w.app.status.starts_with("Alterações aplicadas em"), "{} {}", tabs(&w), w.app.status);
        assert!(String::from_utf8(gsc::decompile("b.gsc", &read(&zip, "maps/b.gsc").unwrap()).unwrap()).unwrap().contains("mais_uma"));

        // Arquivos com o mesmo nome, de outro pacote e do disco: a aba diz de onde cada um é.
        w.app.open(other.clone());
        w.settle();
        w.click_row("outro", Primary, 2);
        w.click_row("um.cfg", Primary, 2);
        w.app.open(base.join("solto"));
        w.settle();
        w.click_row("um.cfg", Primary, 2);
        assert_eq!((tabs(&w).as_str(), w.text().text.as_str()), ("um.cfg longo.txt a.gsc b.gsc um.cfg um.cfg", "set c 3\n"));
        assert_eq!([0, 4, 5].map(|i| w.app.tabs.all[i].folder()), ["maps", "outro", "solto"]);
        w.write("d");
        w.key(egui::Key::Tab, BACK);
        w.write("e");
        w.key(egui::Key::Tab, CTRL);
        w.key(egui::Key::Tab, CTRL);
        assert!(w.text().text.starts_with("// um") && w.app.tabs.at == 0);
        // Cada um é salvo no seu lugar.
        w.click("Fechar todas as abas", Primary, 1);
        assert!(w.shows("Salvar o que mudou em 2 arquivos?") && w.text().text == "eset b 2\n", "{:?}", w.seen);
        w.click_front("Salvar");
        assert!(w.app.tabs.all.is_empty() && w.app.tabs.scripts.is_empty(), "{}", tabs(&w));
        assert_eq!((read(&other, "outro/um.cfg").unwrap(), std::fs::read(base.join("solto/um.cfg")).unwrap()), (b"eset b 2\r\n".to_vec(), b"dset c 3\r\n".to_vec()));

        // Fechar pelo ✕, pelo botão do meio e pelo menu. A aba ao lado toma o lugar da que aparecia.
        w.app.open(zip.clone());
        w.settle();
        w.click_row("maps", Primary, 2);
        for name in ["a.gsc", "b.gsc", "longo.txt", "um.cfg"] {
            w.click_row(name, Primary, 2);
        }
        w.click_tab("b.gsc", Primary);
        w.click("Fechar b.gsc", Primary, 1);
        assert_eq!((tabs(&w).as_str(), w.text().name().as_str()), ("a.gsc longo.txt um.cfg", "longo.txt"));
        assert!(w.app.ctx.text_edit_focused());
        w.click_tab("a.gsc", Middle);
        assert_eq!((tabs(&w).as_str(), w.text().name().as_str()), ("longo.txt um.cfg", "longo.txt"));
        w.key(egui::Key::Tab, CTRL);
        w.write("w");
        w.click_tab("longo.txt", Secondary);
        w.click("Fechar as outras", Primary, 1);
        w.click("Não salvar", Primary, 1);
        assert_eq!((tabs(&w).as_str(), read(&zip, "maps/um.cfg").unwrap()), ("longo.txt", b"// um\r\nset a 1\r\n".to_vec()));

        // O arquivo que sai do pacote leva a aba dele, a não ser que ela tenha texto por salvar.
        w.click_row("a.gsc", Primary, 2);
        w.click_row("um.cfg", Primary, 2);
        w.write("k");
        w.app.cfg.warn_insert = false;
        w.click_row("a.gsc", Primary, 1);
        w.app.selected.insert("maps/um.cfg".into());
        w.key(egui::Key::Delete, NONE);
        assert_eq!((tabs(&w).as_str(), w.names()), ("longo.txt um.cfg*", vec!["b.gsc", "longo.txt", "x.bin"]));
        assert!(!w.app.ctx.text_edit_focused());
        w.key(egui::Key::Z, CTRL);
        assert_eq!((tabs(&w).as_str(), w.names().len()), ("longo.txt um.cfg*", 5));

        // Fechar a janela pergunta por todos de uma vez. Cancelar deixa as abas como estavam.
        w.click_tab("longo.txt", Primary);
        w.write("q");
        w.close();
        assert!(w.shows("Salvar o que mudou em 2 arquivos?") && !w.app.leaving);
        w.click("Cancelar", Primary, 1);
        assert_eq!(tabs(&w), "longo.txt* um.cfg*");
        w.close();
        w.click_front("Salvar");
        assert!(w.shows("⚠ Aplicar as alterações antes de fechar?") && !w.app.leaving && tabs(&w) == "longo.txt um.cfg", "{:?}", w.seen);
        assert!(read(&zip, "maps/um.cfg").unwrap().starts_with(b"k//") && read(&zip, "maps/longo.txt").unwrap().starts_with(b"q"));
        w.click("Fechar sem aplicar", Primary, 1);
        assert!(w.app.leaving);
        w.app.clip = None;
        drag::clear();
        drop(w);
        std::fs::remove_dir_all(&base).unwrap();
    }

    #[test]
    fn abre_muitos_de_uma_vez_e_com_senha() {
        let base = std::env::temp_dir().join(format!("codrar-muitos-{}", std::process::id()));
        let _alone = alone(&base);
        for i in 0..33 {
            std::fs::create_dir_all(base.join("varios")).unwrap();
            std::fs::write(base.join(format!("varios/t{i:02}.cfg")), format!("set t {i}\r\n")).unwrap();
        }
        let zip = base.join("senha.zip");
        let inputs = ["t00.cfg", "t01.cfg", "t02.cfg"].map(|f| base.join("varios").join(f)).to_vec();
        let create = CreateOptions { inputs, output_path: zip.clone(), format: ArchiveFormat::Zip, level: CompressionLevel::Fast, password: Some("abc".into()), threads: 0 };
        create_archive(&create, &ProgressTracker::noop("teste"), &CancelToken::new()).unwrap();
        let ctx = egui::Context::default();
        ctx.enable_accesskit();
        let mut app = App::new(ctx, Startup { open: Some(zip.clone()), ..Default::default() });
        app.cfg = Config { language: crate::config::Language::Portugues, edit_mode: true, ..Config::default() };
        app.cfg.apply_language();
        let mut w = Window { app, time: 0.0, seen: Vec::new(), closing: false };
        w.settle();
        const CTRL: Modifiers = Modifiers { ctrl: true, command: true, ..Modifiers::NONE };
        const NONE: Modifiers = Modifiers::NONE;
        let texts = |w: &Window| w.app.tabs.all.iter().map(|e| e.text.trim().to_owned()).collect::<Vec<_>>();

        // A senha é pedida uma vez só, e vale para todos os que esperavam por ela.
        assert_eq!(w.names().len(), 3);
        w.key(egui::Key::A, CTRL);
        w.key(egui::Key::Enter, NONE);
        assert!(matches!(&w.app.dialog, Some(Dialog::Password { wrong: false, .. })) && w.app.tabs.all.is_empty(), "{}", w.app.status);
        w.write("xyz");
        w.key(egui::Key::Enter, NONE);
        assert!(matches!(&w.app.dialog, Some(Dialog::Password { wrong: true, .. })) && w.app.tabs.all.is_empty(), "{}", w.app.status);
        w.write("abc");
        w.key(egui::Key::Enter, NONE);
        assert!(w.app.dialog.is_none() && texts(&w) == ["set t 0", "set t 1", "set t 2"], "{} {:?}", w.app.status, texts(&w));

        // Um limite evita abrir o pacote inteiro sem querer, e é dito.
        w.app.open(base.join("varios"));
        w.settle();
        w.app.ctx.memory_mut(|m| m.stop_text_input());
        w.key(egui::Key::A, CTRL);
        w.key(egui::Key::Enter, NONE);
        assert_eq!((w.app.tabs.all.len(), w.app.tabs.at), (33, 32));
        assert!(w.app.status == "Abrem 30 arquivos de cada vez. Os outros 3 ficaram de fora.", "{}", w.app.status);
        // Os que já estão abertos não abrem de novo, e o aviso aparece igual.
        w.app.status.clear();
        w.app.ctx.memory_mut(|m| m.stop_text_input());
        w.key(egui::Key::Enter, NONE);
        assert!(w.app.tabs.all.len() == 33 && w.app.status.starts_with("Abrem 30 arquivos"), "{} {}", w.app.tabs.all.len(), w.app.status);
        // A aba que aparece fica à vista, mesmo com a faixa cheia.
        w.key(egui::Key::Tab, CTRL);
        w.frame(vec![]);
        let place = |w: &Window, name: &str| w.at(&format!("Fechar {name}")).x;
        w.app.show_tab(w.app.tabs.all[20].serial);
        for _ in 0..30 {
            w.frame(vec![]);
        }
        let name = w.text().name();
        assert!((0.0..1240.0).contains(&place(&w, &name)), "{name} {}", place(&w, &name));

        // Desligar e ligar o preenchimento automático vale para a aba aberta.
        w.click("Autocompletar", PointerButton::Primary, 1);
        assert!(!w.app.cfg.autocomplete);
        w.click("Autocompletar", PointerButton::Primary, 1);
        assert!(w.app.cfg.autocomplete && w.app.ctx.text_edit_focused());
        w.click("Fechar todas as abas", PointerButton::Primary, 1);
        assert!(w.app.tabs.all.is_empty());
        w.app.clip = None;
        drag::clear();
        drop(w);
        std::fs::remove_dir_all(&base).unwrap();
    }

    #[test]
    fn seleciona_com_o_retangulo() {
        let base = std::env::temp_dir().join(format!("codrar-retangulo-{}", std::process::id()));
        let _alone = alone(&base);
        std::fs::create_dir_all(base.join("muitos")).unwrap();
        std::fs::create_dir_all(base.join("poucos")).unwrap();
        for i in 0..60 {
            std::fs::write(base.join(format!("muitos/f{i:02}.txt")), "x").unwrap();
        }
        for i in 0..5 {
            std::fs::write(base.join(format!("poucos/g{i}.txt")), "x").unwrap();
        }
        let ctx = egui::Context::default();
        ctx.enable_accesskit();
        let mut app = App::new(ctx, Startup { open: Some(base.join("poucos")), ..Default::default() });
        app.cfg = Config { language: crate::config::Language::Portugues, ..Config::default() };
        app.cfg.apply_language();
        let mut w = Window { app, time: 0.0, seen: Vec::new(), closing: false };
        w.settle();
        const ALT: Modifiers = Modifiers { alt: true, ..Modifiers::NONE };
        const NONE: Modifiers = Modifiers::NONE;
        let row = |w: &Window, name: &str| w.at(name);

        // Alt e arrastar por cima dos itens: escolhe, e não leva nada para fora da janela.
        let (first, third) = (row(&w, "g1.txt"), row(&w, "g3.txt"));
        w.sweep(first, third + egui::vec2(60.0, 0.0), ALT);
        assert_eq!(w.chosen(), ["g1.txt", "g2.txt", "g3.txt"]);
        assert!(!w.app.dragged && w.app.band.is_none());
        // De baixo para cima também, e a escolha de antes não fica.
        w.sweep(first + egui::vec2(50.0, 0.0), row(&w, "g0.txt"), ALT);
        assert_eq!(w.chosen(), ["g0.txt", "g1.txt"]);
        // Com Shift, o retângulo soma. Com Ctrl, inverte.
        let (four, wide) = (row(&w, "g4.txt"), egui::vec2(40.0, 3.0));
        w.sweep(third, four + wide, Modifiers { shift: true, ..ALT });
        assert_eq!(w.chosen(), ["g0.txt", "g1.txt", "g3.txt", "g4.txt"]);
        w.sweep(first, third + wide, Modifiers { ctrl: true, command: true, ..ALT });
        assert_eq!(w.chosen(), ["g0.txt", "g2.txt", "g4.txt"]);
        // Um item só aparece na prévia, como num clique.
        w.sweep(first, first + wide, ALT);
        assert!(w.chosen() == ["g1.txt"] && w.app.view.as_ref().is_some_and(|v| v.name == "g1.txt"));

        // Num ponto vazio, como no Windows, nem precisa do Alt.
        let empty = four + egui::vec2(60.0, 200.0);
        w.sweep(empty, row(&w, "g3.txt"), NONE);
        assert_eq!(w.chosen(), ["g3.txt", "g4.txt"]);
        w.sweep(empty, empty + egui::vec2(-80.0, 60.0), ALT);
        assert!(w.chosen().is_empty());

        // Sem Alt, arrastar um item continua levando ele para fora.
        w.press(first, PointerButton::Primary, true);
        w.frame(vec![Event::PointerMoved(first + egui::vec2(30.0, 12.0))]);
        assert!(w.app.dragged && w.chosen() == ["g1.txt"] && w.app.band.is_none());
        w.app.dragged = false;
        w.press(first, PointerButton::Primary, false);
        // Alt e um clique, sem arrastar, continua sendo um clique.
        w.sweep(third, third, ALT);
        assert_eq!(w.chosen(), ["g3.txt"]);

        // Esc desiste, e volta o que estava escolhido.
        let hold = |w: &mut Window, from: Pos2, to: Pos2| {
            w.frame(vec![Event::ModifiersChanged(ALT), Event::PointerMoved(from), Event::PointerButton { pos: from, button: PointerButton::Primary, pressed: true, modifiers: ALT }]);
            w.frame(vec![Event::PointerMoved(to)]);
            w.frame(vec![]);
        };
        hold(&mut w, first, four);
        assert!(w.chosen().len() == 4 && w.app.band.is_some());
        w.frame(vec![Event::Key { key: egui::Key::Escape, physical_key: None, pressed: true, repeat: false, modifiers: ALT }]);
        assert!(w.chosen() == ["g3.txt"] && w.app.band.is_none());
        w.frame(vec![Event::PointerMoved(four + wide)]);
        w.frame(vec![Event::PointerButton { pos: four, button: PointerButton::Primary, pressed: false, modifiers: NONE }, Event::ModifiersChanged(NONE)]);
        w.settle();
        assert!(w.chosen() == ["g3.txt"] && !w.app.dragged);
        w.time += 1.0;

        // Com o mouse abaixo da lista, ela rola e a escolha continua até o último.
        w.app.open(base.join("muitos"));
        w.settle();
        assert!(!w.shows("f59.txt"));
        let from = row(&w, "f02.txt");
        hold(&mut w, from, egui::pos2(from.x + 40.0, 775.0));
        let part = w.chosen().len();
        for _ in 0..80 {
            w.frame(vec![]);
        }
        assert!(part < 40 && w.chosen().len() == 58 && w.shows("f59.txt"), "{part} {}", w.chosen().len());
        // De volta para cima, a escolha encolhe.
        w.frame(vec![Event::PointerMoved(egui::pos2(from.x + 40.0, 5.0))]);
        for _ in 0..80 {
            w.frame(vec![]);
        }
        assert!(w.chosen() == ["f00.txt", "f01.txt", "f02.txt"] && w.shows("f00.txt"), "{:?}", w.chosen());
        w.frame(vec![Event::PointerButton { pos: egui::pos2(from.x + 40.0, 5.0), button: PointerButton::Primary, pressed: false, modifiers: NONE }, Event::ModifiersChanged(NONE)]);
        w.settle();
        assert!(w.chosen() == ["f00.txt", "f01.txt", "f02.txt"] && w.app.band.is_none());
        w.app.clip = None;
        drag::clear();
        drop(w);
        std::fs::remove_dir_all(&base).unwrap();
    }

    #[test]
    fn cria_edita_e_salva_no_editor() {
        let base = std::env::temp_dir().join(format!("codrar-editor-{}", std::process::id()));
        let _alone = alone(&base);
        let source = "main()\r\n{\r\n    level.teste = 1;\r\n}\r\n";
        let compiled = gsc::compile_all(&[("maps/mp/velho.gsc".into(), source.into())], &CancelToken::new()).unwrap().remove(0);
        for (f, data) in [("maps/um.cfg", b"set a 1\r\nset b 2\r\n".to_vec()), ("maps/dois.json", b"{}\n".to_vec()), ("maps/bin.dat", vec![0, 1, 2, 0, 9]), ("bo2/maps/velho.gsc", compiled.clone()), ("mod/pronto.gsc", b"// T6 GSC SOURCE\n// Decompiled by https://github.com/xensik/gsc-tool\nmain()\n{\n}\n".to_vec())] {
            std::fs::create_dir_all(base.join(f).parent().unwrap()).unwrap();
            std::fs::write(base.join(f), data).unwrap();
        }
        let make = |name: &str, input: &str| {
            let output_path = base.join(name);
            let create = CreateOptions { inputs: vec![base.join(input)], output_path: output_path.clone(), format: ArchiveFormat::Zip, level: CompressionLevel::Fast, password: None, threads: 0 };
            create_archive(&create, &ProgressTracker::noop("teste"), &CancelToken::new()).unwrap();
            output_path
        };
        let (zip, bo2) = (make("teste.zip", "maps"), make("bo2.zip", "bo2/maps"));
        let read = |p: &Path, name: &str| read_entry(p, name, None, 1 << 20).map(|r| r.0);
        let first = std::fs::read(&zip).unwrap();
        let ctx = egui::Context::default();
        ctx.enable_accesskit();
        let mut app = App::new(ctx, Startup { open: Some(zip.clone()), ..Default::default() });
        app.cfg = Config { language: crate::config::Language::Portugues, ..Config::default() };
        app.cfg.apply_language();
        let mut w = Window { app, time: 0.0, seen: Vec::new(), closing: false };
        w.settle();
        use PointerButton::{Primary, Secondary};
        const CTRL: Modifiers = Modifiers { ctrl: true, command: true, ..Modifiers::NONE };
        let text = |w: &Window| w.text().text.clone();

        // Dois cliques só abrem o editor com o modo de edição ligado.
        w.click_row("maps", Primary, 2);
        w.click_row("um.cfg", Primary, 2);
        assert!(w.app.tabs.all.is_empty() && w.app.status.starts_with("Ligue o Modo de edição"), "{}", w.app.status);
        w.click("Modo de edição", Primary, 1);
        w.click_row("bin.dat", Primary, 2);
        assert!(w.app.tabs.all.is_empty() && w.app.status.starts_with("bin.dat: Este arquivo não é um texto"), "{}", w.app.status);
        w.click_row("um.cfg", Primary, 2);
        assert_eq!(text(&w), "set a 1\nset b 2\n");
        assert!(w.app.ctx.text_edit_focused() && w.shows("Fechar todas as abas") && w.shows("Lin 1, Col 1") && !w.shows("● não salvo"), "{:?}", w.seen);

        // O que é escrito fica só no editor até Ctrl+S, que põe a mudança no pacote. O original espera Aplicar.
        w.write("// ação\n");
        w.key(egui::Key::End, CTRL);
        assert!(w.shows("● não salvo") && w.shows("Lin 4, Col 1") && pending::packages().is_empty(), "{:?}", w.seen);
        w.key(egui::Key::S, CTRL);
        assert_eq!(read(&zip, "maps/um.cfg").unwrap(), b"// a\xe7\xe3o\r\nset a 1\r\nset b 2\r\n");
        assert!(std::fs::read(&zip).unwrap() == first && w.app.status.starts_with("Salvo: um.cfg. Falta aplicar as alterações."), "{}", w.app.status);
        assert!(w.app.ctx.text_edit_focused() && w.dir() == "maps" && w.app.selected.contains("maps/um.cfg") && !w.shows("● não salvo"));
        w.key(egui::Key::S, CTRL);
        assert!(w.app.dialog.is_none() && w.app.status.starts_with("Nada mudou em um.cfg"), "{}", w.app.status);

        // Desfazer com o foco na lista volta o pacote, e o editor acompanha.
        w.click_row("dois.json", Primary, 1);
        assert!(!w.app.ctx.text_edit_focused());
        w.key(egui::Key::Z, CTRL);
        assert_eq!((w.app.status.as_str(), text(&w).as_str()), ("Desfeito: editar um.cfg em teste.zip", "set a 1\nset b 2\n"));
        w.key(egui::Key::Y, CTRL);
        assert!(text(&w).starts_with("// ação\n"));

        // Fechar um texto que não foi salvo pergunta antes.
        w.app.tabs.all[0].focus();
        w.frame(vec![]);
        w.write("x");
        w.click("Fechar um.cfg", Primary, 1);
        assert!(w.shows("Salvar o que mudou em um.cfg?") && w.shows("Não salvar"), "{:?}", w.seen);
        w.click("Cancelar", Primary, 1);
        assert!(w.text().changed());
        w.click("Fechar todas as abas", Primary, 1);
        w.click_front("Salvar");
        assert!(w.app.tabs.all.is_empty() && read(&zip, "maps/um.cfg").unwrap().contains(&b'x'));
        w.click_row("dois.json", Primary, 2);
        w.write("y");
        w.key(egui::Key::W, CTRL);
        w.click("Não salvar", Primary, 1);
        assert!(w.app.tabs.all.is_empty() && read(&zip, "maps/dois.json").unwrap() == b"{}\n");

        // Criar: o tipo, o nome, o aviso, e o arquivo vazio abre no editor.
        w.click("+", Primary, 1);
        w.click("Criar", Primary, 1);
        w.click("JSON Dados", Primary, 1);
        assert!(w.shows("Criar um arquivo JSON"), "{:?}", w.seen);
        w.write("dois");
        assert!(w.shows("Já existe um item com este nome em teste.zip."), "{:?}", w.seen);
        w.key(egui::Key::Enter, Modifiers::NONE);
        assert!(w.shows("Criar um arquivo JSON"));
        w.write("/tres");
        assert!(w.shows("Vai ficar em teste.zip › maps › dois › tres.json"), "{:?}", w.seen);
        w.key(egui::Key::Enter, Modifiers::NONE);
        assert!(w.seen.iter().any(|s| s.0.starts_with("Não é seguro criar arquivos nos arquivos originais do jogo")), "{:?}", w.seen);
        w.click("OK", Primary, 1);
        assert_eq!((read(&zip, "maps/dois/tres.json").unwrap(), text(&w), w.dir()), (Vec::new(), String::new(), "maps/dois"));
        assert!(w.app.selected.contains("maps/dois/tres.json") && w.app.ctx.text_edit_focused());
        w.write("{\"a\": 1}");
        w.key(egui::Key::S, CTRL);
        assert_eq!(read(&zip, "maps/dois/tres.json").unwrap(), b"{\"a\": 1}");

        // Desfazer até antes de criar fecha o editor desse arquivo.
        w.click_row("maps", Primary, 1);
        w.key(egui::Key::Z, CTRL);
        assert_eq!(text(&w), "");
        w.key(egui::Key::Z, CTRL);
        assert!(w.app.tabs.all.is_empty() && read(&zip, "maps/dois/tres.json").is_err() && w.app.status == "Desfeito: criar tres.json em teste.zip", "{}", w.app.status);

        // Um script compilado aparece descompilado, sem o cabeçalho, e salvar compila de novo.
        w.app.open(bo2.clone());
        w.settle();
        w.click_row("maps", Primary, 2);
        w.click_row("velho.gsc", Secondary, 1);
        w.click("Abrir no editor", Primary, 1);
        assert!(text(&w).starts_with("main()\n{") && text(&w).contains("level.teste = 1;"), "{}", text(&w));
        w.key(egui::Key::End, CTRL);
        w.write("outra()\n{\n    x = ;\n}\n");
        w.key(egui::Key::S, CTRL);
        let e = w.text();
        assert!(e.error.as_ref().is_some_and(|e| e.contains(":7:") || e.contains(":8:")) && e.changed() && w.app.dialog.is_none(), "{:?} {}", e.error, e.text);
        assert!(w.app.status.starts_with("velho.gsc não foi salvo.") && pending::version(&bo2).is_none(), "{}", w.app.status);
        // Com um erro no script, aplicar não grava nada.
        w.app.apply();
        w.settle();
        assert!(w.app.dialog.is_none() && w.text().error.is_some() && w.app.tabs.after.is_none());
        w.write("5");
        assert!(w.text().error.is_none());
        w.key(egui::Key::S, CTRL);
        let made = read(&bo2, "maps/velho.gsc").unwrap();
        assert!(gsc::is_compiled(&made) && gsc::name(&made).as_deref() == Some("maps/mp/velho.gsc"), "{:?}", w.text().error);
        assert!(String::from_utf8(gsc::decompile("a.gsc", &made).unwrap()).unwrap().contains("x = 5;"));

        // Aplicar leva junto o que falta salvar.
        w.write("0");
        w.app.cfg.warn_apply = false;
        w.click("Aplicar alterações", Primary, 1);
        assert!(pending::version(&bo2).is_none() && w.app.status.starts_with("Alterações aplicadas em"), "{}", w.app.status);
        assert!(String::from_utf8(gsc::decompile("a.gsc", &read(&bo2, "maps/velho.gsc").unwrap()).unwrap()).unwrap().contains("x = 50;"));

        // Um script que já estava em texto também aparece sem o cabeçalho.
        w.app.open(base.join("mod"));
        w.settle();
        w.click_row("pronto.gsc", Primary, 2);
        assert_eq!(text(&w), "main()\n{\n}\n");
        let reply = w.app.view.as_ref().and_then(|v| v.reply.as_ref()).unwrap();
        assert!(matches!(&reply.content, Content::Text { text, .. } if text == "main()\n{\n}\n"));

        // Numa pasta do disco, o arquivo é gravado na hora.
        w.app.open(base.join("maps"));
        w.settle();
        w.click("+", Primary, 1);
        w.click("Criar", Primary, 1);
        w.click("Outro tipo…", Primary, 1);
        w.write("novo.efx");
        w.click("Criar", Primary, 1);
        assert!(w.app.dialog.is_none() && std::fs::read(base.join("maps/novo.efx")).unwrap().is_empty() && w.names().contains(&"novo.efx"), "{:?}", w.names());
        w.write("um\ndois");
        w.key(egui::Key::S, CTRL);
        assert_eq!(std::fs::read_to_string(base.join("maps/novo.efx")).unwrap(), "um\r\ndois");
        std::fs::write(base.join("maps/novo.efx"), "de fora, com outro tamanho").unwrap();
        w.write("!");
        w.key(egui::Key::S, CTRL);
        assert!(w.text().error.as_ref().is_some_and(|e| e.starts_with("Outro programa mudou")) && std::fs::read_to_string(base.join("maps/novo.efx")).unwrap().starts_with("de fora"));
        w.key(egui::Key::S, CTRL);
        assert_eq!(std::fs::read_to_string(base.join("maps/novo.efx")).unwrap(), "um\r\ndois!");

        // Sem o modo de edição, o texto aberto só pode ser lido.
        w.click("Modo de edição", Primary, 1);
        w.click_tab("novo.efx", Primary);
        w.write("nada");
        assert_eq!(text(&w), "um\ndois!");
        w.click("Modo de edição", Primary, 1);
        w.click_tab("novo.efx", Primary);
        w.write("?");

        // Fechar pergunta pelo texto e depois pelo que falta aplicar.
        w.close();
        assert!(w.shows("Salvar o que mudou em novo.efx?") && !w.app.leaving);
        w.click_front("Salvar");
        assert!(w.app.leaving && std::fs::read_to_string(base.join("maps/novo.efx")).unwrap().contains('?'), "{:?}", w.seen);
        w.app.leaving = false;
        w.app.open(zip.clone());
        w.settle();
        w.click_row("maps", Primary, 2);
        w.click_row("um.cfg", Primary, 2);
        let applied = std::fs::read(&zip).unwrap();
        w.write("1");
        w.key(egui::Key::S, CTRL);
        w.write("2");
        w.close();
        w.click_front("Salvar");
        assert!(w.shows("⚠ Aplicar as alterações antes de fechar?") && !w.app.leaving && read(&zip, "maps/um.cfg").unwrap().starts_with(b"12"), "{:?}", w.seen);
        w.click("Fechar sem aplicar", Primary, 1);
        assert!(w.app.leaving && std::fs::read(&zip).unwrap() == applied);
        w.app.clip = None;
        drag::clear();
        drop(w);
        std::fs::remove_dir_all(&base).unwrap();
    }

    #[test]
    fn navega_filtra_e_arrasta() {
        let base = std::env::temp_dir().join(format!("codrar-janela-{}", std::process::id()));
        let _alone = alone(&base);
        for f in ["mapa/fx/eletrica/um.txt", "mapa/fx/dois.txt", "mapa/fotos/raio.png", "ceu.png"] {
            std::fs::create_dir_all(base.join(f).parent().unwrap()).unwrap();
            std::fs::write(base.join(f), f).unwrap();
        }
        let zip = base.join("teste.zip");
        let create = CreateOptions {
            inputs: vec![base.join("mapa"), base.join("ceu.png")],
            output_path: zip.clone(),
            format: ArchiveFormat::Zip,
            level: CompressionLevel::Fast,
            password: None,
            threads: 0,
        };
        create_archive(&create, &ProgressTracker::noop("teste"), &CancelToken::new()).unwrap();
        let ctx = egui::Context::default();
        ctx.enable_accesskit();
        let startup = Startup { open: Some(zip.clone()), ..Default::default() };
        let mut w = Window { app: App::new(ctx, startup), time: 0.0, seen: Vec::new(), closing: false };
        w.app.cfg.language = crate::config::Language::Portugues;
        w.app.cfg.apply_language();
        w.settle();
        assert_eq!(w.names(), ["mapa", "ceu.png"]);

        use PointerButton::{Primary, Secondary};
        for dir in ["mapa", "fx", "eletrica"] {
            w.click(dir, Primary, 2);
        }
        assert_eq!((w.dir(), w.names()), ("mapa/fx/eletrica", vec!["um.txt"]));

        // Endereço clicável, com a pasta de onde se veio selecionada.
        w.click("fx", Primary, 1);
        assert_eq!((w.dir(), w.names()), ("mapa/fx", vec!["eletrica", "dois.txt"]));
        assert!(w.app.selected.contains("mapa/fx/eletrica"));

        // Sem foco, o filtro vale para o pacote inteiro.
        w.click("Imagens", Primary, 1);
        assert_eq!(w.names(), ["ceu.png", "mapa/fotos/raio.png"]);

        // O menu do botão direito leva até a pasta do item.
        w.click("mapa/fotos/raio.png", Secondary, 1);
        w.click("Ir para o local do arquivo", Primary, 1);
        assert_eq!((w.dir(), w.names()), ("mapa/fotos", vec!["raio.png"]));
        assert!(w.app.selected.contains("mapa/fotos/raio.png") && w.app.filter.is_none());

        // Com foco, filtros e contagens ficam na pasta aberta.
        w.app.cfg.focus = true;
        w.click("mapa", Primary, 1);
        w.click("fx", Primary, 2);
        assert!(!w.seen.iter().any(|s| s.0 == "Imagens"));
        w.click("teste.zip", Primary, 1);
        w.click("mapa", Primary, 2);
        w.click("Imagens", Primary, 1);
        assert_eq!(w.names(), ["fotos/raio.png"]);

        // Arrastar um item fora da seleção leva só ele, sem abrir a prévia.
        let from = w.at("fotos/raio.png");
        w.press(from, Primary, true);
        assert!(!w.app.dragged);
        w.frame(vec![Event::PointerMoved(from + egui::vec2(30.0, 12.0))]);
        assert!(w.app.dragged && w.app.selected.contains("mapa/fotos/raio.png"));
        w.app.dragged = false;
        w.press(from, Primary, false);

        // Do pacote para uma pasta do disco.
        let parent = base.file_name().unwrap().to_string_lossy().into_owned();
        w.click(&parent, Primary, 1);
        assert!(w.app.doc.is_none());
        assert_eq!(w.app.folder, base);
        assert!(w.app.selected.contains(&*zip.to_string_lossy()));

        // Idioma e tema mudam na hora, com a janela de Opções aberta.
        w.click("Opções", Primary, 1);
        w.click("Português (Brasil)", Primary, 1);
        w.click("English", Primary, 1);
        assert!(english());
        w.click("Dark purple", Primary, 1);
        w.click("Dark blue", Primary, 1);
        assert!(w.app.cfg.theme == theme::Theme::AzulEscuro && theme::now().bg == egui::Color32::from_rgb(0x0a, 0x11, 0x1e));
        assert!(w.seen.iter().any(|s| s.0 == "Created by AndreTOQU3"));
        w.click("Close", Primary, 1);
        w.at("Extract ⏷");
        let saved = std::fs::read_to_string(base.join("CODRAR/config.json")).unwrap();
        assert!(saved.contains("Ingles") && saved.contains("AzulEscuro"));

        // Inserir: o aviso vem antes, e cancelar não muda nada.
        w.app.cfg.language = crate::config::Language::Portugues;
        w.app.cfg.apply_language();
        w.app.open(zip.clone());
        w.settle();
        w.click("mapa", Primary, 2);
        let before = std::fs::read(&zip).unwrap();
        let new = base.join("novo.txt");
        std::fs::write(&new, "novo").unwrap();
        w.drop_files(&[&new]);
        assert!(w.shows("Colocar em teste.zip") && !w.app.cfg.edit_mode);
        w.click("Cancelar", Primary, 1);
        w.click("Modo de edição", Primary, 1);
        w.drop_files(&[&new]);
        assert!(w.seen.iter().any(|s| s.0.starts_with("Não é seguro inserir arquivos nos arquivos originais do jogo")));
        assert!(w.shows("OK") && w.shows("Não lembrar novamente"));
        w.click("Cancelar", Primary, 1);
        assert!(w.app.dialog.is_none() && std::fs::read(&zip).unwrap() == before);

        // OK insere na pasta aberta e volta para ela, com o arquivo selecionado.
        w.drop_files(&[&new]);
        w.click("OK", Primary, 1);
        assert_eq!((w.dir(), w.names()), ("mapa", vec!["fotos", "fx", "novo.txt"]));
        assert!(w.app.selected.contains("mapa/novo.txt") && w.app.status.starts_with("Adicionados: 1. Substituídos: 0."));
        assert!(std::fs::read(&zip).unwrap() == before && !base.join("teste.zip.bak").exists());

        // "Não lembrar novamente" insere e desliga o aviso, que volta em Opções.
        std::fs::write(&new, "outro").unwrap();
        w.drop_files(&[&new]);
        w.click("Não lembrar novamente", Primary, 1);
        w.click("OK", Primary, 1);
        assert!(w.app.status.starts_with("Adicionados: 0. Substituídos: 1.") && !w.app.cfg.warn_insert);
        w.drop_files(&[&base.join("ceu.png"), &base.join("mapa/fx")]);
        w.click("OK", Primary, 1);
        assert!(w.app.dialog.is_none() && w.app.status.starts_with("Adicionados: 1. Substituídos: 2."), "{}", w.app.status);
        assert_eq!(w.names(), ["fotos", "fx", "ceu.png", "novo.txt"]);
        assert!(std::fs::read_to_string(base.join("CODRAR/config.json")).unwrap().contains("\"warn_insert\": false"));
        w.click("Opções", Primary, 1);
        // A janela já abre do tamanho certo, sem crescer aos poucos.
        let place = w.at("Idioma");
        w.settle();
        assert_eq!(w.at("Idioma"), place);
        w.click("Inserir, criar, renomear, colar, recortar ou apagar itens de um pacote", Primary, 1);
        w.click("Fechar", Primary, 1);
        assert!(w.app.cfg.warn_insert);
        w.drop_files(&[&new]);
        assert!(w.shows("Não lembrar novamente"));
        w.click("Cancelar", Primary, 1);

        // Um pacote solto na janela continua abrindo.
        let other = base.join("outro.zip");
        std::fs::copy(&zip, &other).unwrap();
        w.drop_files(&[&other]);
        assert_eq!(w.app.doc.as_ref().unwrap().path, other);
        assert!(w.shows("Alterações ainda não gravadas em teste.zip"));
        pending::set(&zip, None);
        std::fs::remove_dir_all(&base).unwrap();
    }

    /// Um pacote aberto, com o modo de edição ligado e sem os avisos.
    fn window(open: Option<PathBuf>) -> Window {
        let ctx = egui::Context::default();
        ctx.enable_accesskit();
        let mut app = App::new(ctx, Startup { open, ..Default::default() });
        app.cfg = Config { language: crate::config::Language::Portugues, edit_mode: true, warn_insert: false, warn_apply: false, ..Config::default() };
        app.cfg.apply_language();
        let mut w = Window { app, time: 0.0, seen: Vec::new(), closing: false };
        w.settle();
        w
    }

    const CTRL: Modifiers = Modifiers { ctrl: true, command: true, ..Modifiers::NONE };
    const CTRL_SHIFT: Modifiers = Modifiers { ctrl: true, command: true, shift: true, ..Modifiers::NONE };

    fn wav(path: &Path, seconds: u32) {
        let data: Vec<u8> = (0..seconds * 22050).flat_map(|i| (((i as f32 * 0.1).sin() * 9000.0) as i16).to_le_bytes()).collect();
        let mut out = b"RIFF".to_vec();
        out.extend((36 + data.len() as u32).to_le_bytes());
        out.extend(b"WAVEfmt \x10\0\0\0\x01\0\x01\0");
        out.extend(22050u32.to_le_bytes());
        out.extend(44100u32.to_le_bytes());
        out.extend(b"\x02\0\x10\0data");
        out.extend((data.len() as u32).to_le_bytes());
        out.extend(data);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, out).unwrap();
    }

    #[test]
    fn mostra_um_modelo_em_3d() {
        let base = std::env::temp_dir().join(format!("codrar-modelo-{}", std::process::id()));
        let _alone = alone(&base);
        // Um triângulo de pé, com uma imagem que falta.
        let mut bin: Vec<u8> = [[0f32, 0.0, 0.0], [2.0, 0.0, 0.0], [0.0, 2.0, 0.5]].iter().flatten().flat_map(|v| v.to_le_bytes()).collect();
        let mut json = concat!(
            r#"{"asset":{"version":"2.0"},"nodes":[{"mesh":0}],"meshes":[{"primitives":[{"attributes":{"POSITION":0},"material":0}]}],"#,
            r#""materials":[{"pbrMetallicRoughness":{"baseColorTexture":{"index":0}}}],"textures":[{"source":0}],"images":[{"uri":"pano.dds"}],"#,
            r#""bufferViews":[{"buffer":0,"byteLength":36}],"accessors":[{"bufferView":0,"componentType":5126,"count":3,"type":"VEC3"}]}"#
        ).as_bytes().to_vec();
        json.resize(json.len().next_multiple_of(4), b' ');
        let mut glb = b"glTF".to_vec();
        glb.extend([2, 28 + json.len() + bin.len(), json.len()].iter().flat_map(|&n| (n as u32).to_le_bytes()));
        glb.extend(b"JSON");
        glb.append(&mut json);
        glb.extend((bin.len() as u32).to_le_bytes());
        glb.extend(b"BIN\0");
        glb.append(&mut bin);
        std::fs::create_dir_all(&base).unwrap();
        std::fs::write(base.join("peca.glb"), glb).unwrap();

        let mut w = window(None);
        w.app.browse(base.clone());
        w.settle();
        w.click_row("peca.glb", PointerButton::Primary, 1);
        assert!(w.shows("1 triângulo · 3 vértices") && w.shows("Falta 1 textura: a imagem não está no pacote nem nos arquivos do jogo ou do mod.") && !w.shows("Ver os dados"), "{:?}", w.seen);
        let look = |w: &Window| w.app.view.as_ref().unwrap().look;
        let first = look(&w);
        assert!(w.app.view.as_ref().unwrap().drawn.is_some_and(|d| d.0 == first && d.1[0] > 100));

        // Arrastar gira, a roda aproxima, e o duplo clique volta ao começo.
        let middle = egui::pos2(1080.0, 520.0);
        w.sweep(middle, middle + egui::vec2(60.0, 30.0), Modifiers::NONE);
        let turned = look(&w);
        assert!(turned.yaw < first.yaw && turned.pitch > first.pitch && turned.zoom == first.zoom, "{turned:?}");
        w.frame(vec![Event::PointerMoved(middle), Event::MouseWheel { unit: egui::MouseWheelUnit::Point, delta: egui::vec2(0.0, 120.0), modifiers: Modifiers::NONE, phase: egui::TouchPhase::Move, source: egui::MouseWheelSource::Unknown }]);
        w.settle();
        assert!(look(&w).zoom > 1.0);
        for _ in 0..2 {
            w.press(middle, PointerButton::Primary, true);
            w.press(middle, PointerButton::Primary, false);
        }
        w.settle();
        assert_eq!(look(&w), first);

        // O jeito de ver continua no próximo modelo.
        w.click("Linhas", PointerButton::Primary, 1);
        assert_eq!(w.app.view_mode, Mode::Lines);
        std::fs::copy(base.join("peca.glb"), base.join("outra.glb")).unwrap();
        w.app.browse(base.clone());
        w.settle();
        w.click_row("outra.glb", PointerButton::Primary, 1);
        assert_eq!(look(&w), Look { mode: Mode::Lines, ..first });
        let v = w.app.view.as_ref().unwrap();
        let Some(Content::Model(scene)) = v.reply.as_ref().map(|r| &r.content) else { panic!("sem modelo") };
        let picture = solid::picture(&scene.model, &scene.textures, &v.look);
        assert!(picture.rgba[3] == 0 && picture.rgba.as_chunks::<4>().0.iter().any(|p| p[3] == 255 && p[0] > 60));

        // Só vale como pasta de um jogo a que tem os pacotes dele.
        let game = base.join("jogo/zone/all");
        std::fs::create_dir_all(&game).unwrap();
        assert!(!w.app.set_game(Game::BlackOps, &base.join("jogo")));
        for i in 0..20 {
            std::fs::write(game.join(format!("{i}.ff")), b"").unwrap();
        }
        assert!(w.app.set_game(Game::BlackOps, &game) && w.app.cfg.games[&Game::BlackOps] == base.join("jogo"));
        games::set(Game::BlackOps, None);
        std::fs::remove_dir_all(&base).unwrap();
    }

    #[test]
    fn verifica_os_scripts_de_um_mod() {
        let base = std::env::temp_dir().join(format!("codrar-verifica-{}", std::process::id()));
        let _alone = alone(&base);
        let folder = base.join("mods/meu");
        let place = folder.join("scripts/zm");
        std::fs::create_dir_all(&place).unwrap();
        let ff = folder.join("mod.ff");
        project::create_blank(&ff, Game::BlackOps2).unwrap();
        std::fs::write(place.join("a.gsc"), "init()\n{\n\tx = 1;\n\tnao_existe_mesmo( x );\n}\n").unwrap();
        std::fs::write(place.join("b.gsc"), "init()\n{\n\tx = ;\n}\n").unwrap();
        let mut w = window(None);
        w.app.cfg.edit_mode = true;
        w.app.open(ff.clone());
        w.settle();
        w.app.verify_scripts();
        w.settle();
        assert!(w.shows("Scripts de mod.ff") && w.shows("Erros: 1") && w.shows("Avisos: 1") && w.shows("em 2 scripts de Black Ops II"), "{:?}", w.seen);

        // Um clique abre o script solto na linha do erro. Depois de consertar, o erro some.
        w.click("scripts/zm/b.gsc:3", PointerButton::Primary, 1);
        assert!(w.text().path().ends_with("b.gsc") && w.shows("Lin 3, Col 1"), "{:?}", w.seen);
        std::fs::write(place.join("b.gsc"), "init()\n{\n}\n").unwrap();
        w.click("Verificar de novo", PointerButton::Primary, 1);
        w.settle();
        assert!(w.shows("Erros: 0") && w.shows("Avisos: 1") && w.shows("A função nao_existe_mesmo não existe no mod, no jogo nem entre as do Plutonium que o CODRAR conhece."), "{:?}", w.seen);
        w.click("Fechar todas as abas", PointerButton::Primary, 1);
        w.key(egui::Key::Escape, Modifiers::NONE);
        assert!(w.app.panel.is_none());

        // Sem pacote aberto, vale a pasta em que a pessoa está.
        w.app.browse(place.clone());
        w.settle();
        std::fs::write(place.join("a.gsc"), "init()\n{\n}\n").unwrap();
        w.app.verify_scripts();
        w.settle();
        assert!(w.shows("Scripts de zm") && w.shows("Nada aqui. Está tudo certo."), "{:?}", w.seen);
        std::fs::remove_dir_all(&base).unwrap();
    }

    #[test]
    fn vai_ate_a_funcao() {
        let base = std::env::temp_dir().join(format!("codrar-funcao-{}", std::process::id()));
        let _alone = alone(&base);
        let place = base.join("mods/meu/scripts/zm");
        std::fs::create_dir_all(&place).unwrap();
        std::fs::create_dir_all(base.join("mods/meu/maps")).unwrap();
        project::create_blank(&base.join("mods/meu/mod.ff"), Game::BlackOps2).unwrap();
        std::fs::write(place.join("a.gsc"), "init()\n{\n\tmaps\\ajuda::dobro( 2 );\n\tgetent( 1, 2 );\n\tnada_disso();\n\tperto();\n}\n\nperto()\n{\n}\n").unwrap();
        std::fs::write(base.join("mods/meu/maps/ajuda.gsc"), "// nota\n\ndobro( a )\n{\n\treturn a * 2;\n}\n").unwrap();
        let mut w = window(None);
        w.app.cfg.edit_mode = true;
        let ask = |w: &mut Window, line: usize, column: usize| {
            w.app.open_at(place.join("a.gsc"), None, (line, column), 0);
            w.settle();
            w.key(egui::Key::F12, Modifiers::NONE);
        };
        // Outro script do mod, numa pasta diferente.
        ask(&mut w, 3, 16);
        assert!(w.text().path().ends_with("maps/ajuda.gsc") && w.shows("Lin 3, Col 6") && w.text().chosen_text(&w.app.ctx).as_deref() == Some("dobro"), "{:?}", w.seen);
        // O próprio texto.
        ask(&mut w, 6, 3);
        assert!(w.text().path().ends_with("a.gsc") && w.text().chosen_text(&w.app.ctx).as_deref() == Some("perto") && w.shows("Lin 9, Col 6"), "{:?}", w.seen);
        // Do jogo, e que não existe.
        ask(&mut w, 4, 3);
        assert_eq!(w.app.status, "getent é uma função do próprio jogo. Valores que ela recebe: de 2 a 3.");
        ask(&mut w, 5, 3);
        assert_eq!(w.app.status, "nada_disso não foi achado no mod nem no jogo.");

        // O botão, e um Ctrl+clique em cima do nome.
        w.app.open_at(place.join("a.gsc"), None, (3, 16), 0);
        w.settle();
        w.click("Ir para a função", PointerButton::Primary, 1);
        assert!(w.text().path().ends_with("maps/ajuda.gsc"), "{:?}", w.seen);
        w.app.open_at(place.join("a.gsc"), None, (1, 1), 0);
        w.settle();
        let spot = w.at("\tmaps\\ajuda::dobro( 2 );\n");
        w.sweep(spot, spot, Modifiers::COMMAND);
        assert!(w.text().path().ends_with("maps/ajuda.gsc"), "{:?}", w.seen);
        std::fs::remove_dir_all(&base).unwrap();
    }

    #[test]
    fn modelo_de_outro_jogo_abre_a_janela_dele() {
        let base = std::env::temp_dir().join(format!("codrar-cruzado-{}", std::process::id()));
        let _alone = alone(&base);
        std::fs::create_dir_all(&base).unwrap();
        let blank = |name: &str, game| {
            let p = base.join(name);
            rustyrar_core::project::create_blank(&p, game).unwrap();
            p
        };
        let (two, other, one) = (blank("mod.ff", Game::BlackOps2), blank("outro.ff", Game::BlackOps2), blank("waw.ff", Game::WorldAtWar));
        let mut w = window(Some(two.clone()));
        w.settle();
        let ask = |w: &Window, from: &Path, items: &[&str]| w.app.crossing(from, &two, &items.iter().map(|s| (*s).to_owned()).collect::<Vec<_>>());
        // Só um modelo, e só entre jogos diferentes. O resto segue o caminho de sempre.
        assert_eq!(ask(&w, &one, &["xmodel/a.json"]), Some(Ok("xmodel/a.json".into())));
        assert!(matches!(ask(&w, &one, &["xmodel/a.json", "xmodel/b.json"]), Some(Err(_))));
        assert!(matches!(ask(&w, &one, &["xmodel"]), Some(Err(_))));
        assert_eq!(ask(&w, &one, &["image/a.iwi"]), None);
        assert_eq!(ask(&w, &other, &["xmodel/a.json"]), None);
        assert_eq!(ask(&w, &base.join("a.iwd"), &["xmodel/a.json"]), None);
        // A lista de um .ff sem modelos diz isso, e a busca filtra pelos pedaços do nome.
        w.app.model_file(one.clone(), None);
        w.settle();
        assert!(w.shows("Escolha o modelo") && w.shows("Este .ff não tem modelos inteiros."), "{:?}", w.seen);
        let names = ["char_ger_body", "char_ger_head", "caixa"].map(String::from).to_vec();
        w.app.dialog = Some(Dialog::Tool(Form::Choose(Box::new(crate::figure::Choose::new(one, Some("alvo".into()), names)))));
        w.settle();
        assert!(w.shows("3 modelos") && w.shows("O modelo de waw.ff que fica no lugar de alvo.") && w.shows("caixa"), "{:?}", w.seen);
        w.click("Cancelar", PointerButton::Primary, 1);
        w.settle();
        assert!(w.app.dialog.is_none());
    }

    #[test]
    fn cola_animacoes_e_tabelas_de_outro_jogo() {
        use rustyrar_core::cod::anim::{Anim, Track};
        let base = std::env::temp_dir().join(format!("codrar-vizinho-{}", std::process::id()));
        let _alone = alone(&base);
        std::fs::create_dir_all(&base).unwrap();
        let turns = (0..=9).map(|f| (f, [0.0, 0.0, (f32::from(f) / 20.0).sin(), (f32::from(f) / 20.0).cos()])).collect();
        let walk = Anim { last: 9, rate: 30.0, tracks: vec![Track { bone: "j_mainroot".into(), turns, steps: vec![] }], kind: 2, ..Default::default() };
        let blank = |name: &str, game| {
            let p = base.join(name);
            rustyrar_core::project::create_blank(&p, game).unwrap();
            p
        };
        let (from, to) = (blank("waw.ff", Game::WorldAtWar), blank("mod.ff", Game::BlackOps2));
        for (rel, data) in [("xanim/anda", walk.to_raw(Game::WorldAtWar)), ("mp/tabela.csv", b"a,b\n1,2\n".to_vec())] {
            let file = base.join("de").join(rel);
            std::fs::create_dir_all(file.parent().unwrap()).unwrap();
            std::fs::write(file, data).unwrap();
        }
        let put = ChangeOptions { archive: from.clone(), inputs: vec![base.join("de/xanim"), base.join("de/mp")], ..Default::default() };
        rustyrar_core::change_package(&put, &ProgressTracker::noop("teste"), &CancelToken::new()).unwrap();
        let mut w = window(Some(from));
        w.app.cfg.edit_mode = true;
        w.app.cfg.warn_insert = false;
        w.settle();
        w.key(egui::Key::A, CTRL);
        w.app.copy(false);
        w.settle();
        w.app.open(to.clone());
        w.settle();
        w.app.paste(None);
        w.settle();
        let mut names: Vec<String> = list_archive(&to, None).unwrap().entries.into_iter().filter(|e| !e.is_dir).map(|e| e.path).collect();
        names.sort();
        assert_eq!(names, ["stringtable/mp/tabela.csv", "xanim/anda"], "{}", w.app.status);
        let got = rustyrar_core::read_entry(&to, "xanim/anda", None, 1 << 20).unwrap().0;
        let (old, new) = (Anim::from_raw(&walk.to_raw(Game::BlackOps2), Game::BlackOps2).unwrap(), Anim::from_raw(&got, Game::BlackOps2).unwrap());
        assert_eq!(old, new);
    }

    #[test]
    fn poe_um_modelo_novo_no_pacote() {
        let base = std::env::temp_dir().join(format!("codrar-figura-{}", std::process::id()));
        let _alone = alone(&base);
        std::fs::create_dir_all(&base).unwrap();
        // Um triângulo de 2 metros de altura.
        let bin: Vec<u8> = [[0f32, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 2.0, 0.0]].iter().flatten().flat_map(|v| v.to_le_bytes()).collect();
        let mut json = concat!(
            r#"{"asset":{"version":"2.0"},"nodes":[{"mesh":0}],"meshes":[{"primitives":[{"attributes":{"POSITION":0},"material":0}]}],"materials":[{"name":"Tinta"}],"#,
            r#""bufferViews":[{"buffer":0,"byteLength":36}],"accessors":[{"bufferView":0,"componentType":5126,"count":3,"type":"VEC3"}]}"#
        ).as_bytes().to_vec();
        json.resize(json.len().next_multiple_of(4), b' ');
        let mut glb = b"glTF".to_vec();
        glb.extend([2, 28 + json.len() + bin.len(), json.len()].iter().flat_map(|&n| (n as u32).to_le_bytes()));
        glb.extend([&b"JSON"[..], &json, &(bin.len() as u32).to_le_bytes(), b"BIN\0", &bin].concat());
        let file = base.join("Peça Nova.glb");
        std::fs::write(&file, glb).unwrap();
        let ff = base.join("mod.ff");
        rustyrar_core::project::create_blank(&ff, Game::BlackOps2).unwrap();
        let before = std::fs::read(&ff).unwrap();

        // Um .glb que o pacote não tem abre a janela do modelo novo, com o nome e o tamanho prontos.
        let mut w = window(Some(ff.clone()));
        w.app.insert(vec![file.clone()], String::new());
        w.settle();
        assert!(w.shows("Modelo novo") && w.shows("No jogo: 2,00 m de altura, 0,00 × 1,00 m"), "{:?}", w.seen);
        let shown = |w: &Window| w.seen.iter().any(|s| format!("{s:?}").contains("setmodel( \\\"peca_nova"));
        assert!(shown(&w), "{:?}", w.seen);
        // A colisão já vem marcada, e um clique a tira.
        assert!(matches!(&w.app.dialog, Some(Dialog::Tool(Form::Model(f))) if f.new.solid));
        w.click("Colisão automática", PointerButton::Primary, 1);
        assert!(matches!(&w.app.dialog, Some(Dialog::Tool(Form::Model(f))) if !f.new.solid));

        // Com o nome de um modelo que já existe, a mesma janela troca esse modelo.
        assert_eq!(NewModel::materials(&file).unwrap(), ["Tinta"]);
        let taken = |w: &mut Window, on: bool| {
            let Some(Dialog::Tool(Form::Model(f))) = &mut w.app.dialog else { panic!("sem janela") };
            f.pretend(on);
            w.settle();
        };
        taken(&mut w, true);
        assert!(w.shows("Trocar o modelo") && w.shows("Substituir") && w.shows("O modelo atual tem 1,00 m de altura.") && !w.shows("Adicionar"), "{:?}", w.seen);
        assert!(w.shows("O modelo atual tem 3 ossos, e assim o novo não terá: as animações dele param."), "{:?}", w.seen);
        w.click("Usar essa altura", PointerButton::Primary, 1);
        assert!(w.shows("No jogo: 1,00 m de altura, 0,00 × 0,50 m"), "{:?}", w.seen);
        taken(&mut w, false);
        assert!(w.shows("Modelo novo") && !w.shows("Substituir"), "{:?}", w.seen);

        // Sem um material que sirva nem a pasta do jogo, ele diz o que falta e não muda nada.
        w.click("Adicionar", PointerButton::Primary, 1);
        assert!(matches!(&w.app.dialog, Some(Dialog::Error(e)) if e.contains("material simples")), "{:?}", w.seen);
        assert!(std::fs::read(&ff).unwrap() == before && pending::version(&ff).is_none());
        std::fs::remove_dir_all(&base).unwrap();
    }

    #[test]
    fn toca_e_muda_uma_animacao() {
        use rustyrar_core::cod::anim::{Anim, Track};
        let base = std::env::temp_dir().join(format!("codrar-animacao-{}", std::process::id()));
        let _alone = alone(&base);
        std::fs::create_dir_all(&base).unwrap();
        let bone = Track { bone: "tag_origin".into(), turns: vec![(0, [0.0, 0.0, 0.0, 1.0]), (20, [0.0, 0.0, 0.6, 0.8])], steps: vec![] };
        let anim = Anim { last: 20, rate: 30.0, tracks: vec![bone], notes: vec![("porta_abre".into(), 5)], kind: 1, ..Default::default() };
        std::fs::write(base.join("abre"), anim.to_raw(Game::BlackOps2)).unwrap();
        let ff = base.join("mod.ff");
        rustyrar_core::project::create_blank(&ff, Game::BlackOps2).unwrap();
        change_package(&ChangeOptions { archive: ff.clone(), placed: vec![(base.join("abre"), "xanim/abre".into())], exact: true, ..Default::default() }, &ProgressTracker::noop("teste"), &CancelToken::new()).unwrap();

        // Sem um modelo com os ossos dela, a prévia conta o que a animação é.
        let mut w = window(Some(ff.clone()));
        w.click_row("xanim", PointerButton::Primary, 2);
        w.click_row("abre", PointerButton::Primary, 1);
        assert!(w.shows("20 quadros · 30 por segundo · 0,67 s · toca uma vez") && w.shows("1 osso · 1 aviso") && w.shows("Nenhum modelo deste pacote tem os ossos desta animação."), "{:?}", w.seen);

        // Sem mudar nada não há o que gravar. Com outro nome, ela entra ao lado da antiga.
        w.click("Mudar…", PointerButton::Primary, 1);
        assert!(w.shows("Mudar a animação"), "{:?}", w.seen);
        let form = |w: &mut Window, set: &dyn Fn(&mut crate::motion::Motion)| {
            let Some(Dialog::Tool(Form::Motion(m))) = &mut w.app.dialog else { panic!("sem janela") };
            set(m);
            w.settle();
        };
        w.click("Substituir", PointerButton::Primary, 1);
        assert!(w.shows("Mudar a animação") && pending::version(&ff).is_none());
        form(&mut w, &|m| m.fill("abre", 60, "21 porta_abre"));
        assert!(w.seen.iter().any(|s| s.0.contains("escreva o quadro, de 0 a 20")), "{:?}", w.seen);
        form(&mut w, &|m| m.fill("abre_rapido", 60, "3 porta_abre\n20 porta_fecha"));
        w.click("Criar", PointerButton::Primary, 1);
        let read = |name: &str| rustyrar_core::scene::animation(&ff, name, None, None).unwrap().anim;
        let new = read("xanim/abre_rapido");
        assert_eq!((new.rate, new.last, new.notes), (60.0, 20, vec![("porta_abre".into(), 3), ("porta_fecha".into(), 20)]));
        assert_eq!(read("xanim/abre").rate, 30.0);
        std::fs::remove_dir_all(&base).unwrap();
    }

    #[test]
    fn edita_uma_arma_em_campos() {
        let base = std::env::temp_dir().join(format!("codrar-arma-{}", std::process::id()));
        let _alone = alone(&base);
        std::fs::create_dir_all(&base).unwrap();
        let file = base.join("arma.txt");
        let old = "WEAPONFILE\\displayName\\ARMA\\fireType\\Full Auto\\barrelType\\Single\\damage\\20\\fireTime\\0.1\\silenced\\0\\outro\\valor";
        std::fs::write(&file, old).unwrap();
        let mut w = window(None);
        w.app.cfg.edit_mode = true;
        w.app.open_text(file.clone(), None);
        w.settle();
        assert!(w.shows("Principais") && w.shows("Todos: 7") && w.shows("Dano de perto") && w.shows("600 tiros por minuto") && !w.shows("outro") && !w.shows("Recuo"), "{:?}", w.seen);

        // Um número, escrito no lugar.
        w.click("20", PointerButton::Primary, 2);
        w.write("150");
        assert!(w.text().text == old.replace("\\20\\", "\\150\\") && w.shows("Mudados: 1") && w.shows("era 20"), "{} {:?}", w.text().text, w.seen);
        w.key(egui::Key::Z, Modifiers::COMMAND);
        assert!(w.text().text == old && w.shows("Mudados: 0"));
        w.key(egui::Key::Y, Modifiers::COMMAND);
        assert!(w.text().text.contains("damage\\150"));

        // Uma opção da lista, e um campo de sim ou não. O Ctrl+Z depois do clique também vale.
        w.click("Full Auto", PointerButton::Primary, 1);
        w.click("3-Round Burst", PointerButton::Primary, 1);
        w.click("Todos: 7", PointerButton::Primary, 1);
        w.click("Não", PointerButton::Primary, 1);
        assert!(w.text().text.contains("fireType\\3-Round Burst\\") && w.text().text.contains("silenced\\1\\") && w.shows("Mudados: 3"), "{}", w.text().text);
        w.key(egui::Key::Z, Modifiers::COMMAND);
        assert!(w.text().text.contains("silenced\\0\\") && w.text().text.contains("3-Round Burst"));
        w.key(egui::Key::S, Modifiers::COMMAND);
        assert_eq!(std::fs::read_to_string(&file).unwrap(), old.replace("\\20\\", "\\150\\").replace("Full Auto", "3-Round Burst"));

        // O filtro, e a volta para o texto.
        let filter = w.at("Todos: 7") + egui::vec2(150.0, 0.0);
        w.sweep(filter, filter, Modifiers::NONE);
        w.write("silenc");
        assert!(w.shows("silenced") && !w.shows("outro"), "{:?}", w.seen);
        w.click("Campos", PointerButton::Primary, 1);
        assert!(!w.app.cfg.fields && !w.shows("Principais") && w.shows("Lin 1, Col 1"), "{:?}", w.seen);
        std::fs::remove_dir_all(&base).unwrap();
    }

    #[test]
    fn edita_uma_tabela_em_grade() {
        let base = std::env::temp_dir().join(format!("codrar-grade-{}", std::process::id()));
        let _alone = alone(&base);
        std::fs::create_dir_all(&base).unwrap();
        let file = base.join("armas.csv");
        std::fs::write(&file, "nome,preço\r\nm1911,50\r\n\"ray, gun\",950\r\n").unwrap();
        let mut w = window(None);
        w.app.cfg.edit_mode = true;
        w.app.browse(base.clone());
        w.settle();
        w.click_row("armas.csv", PointerButton::Primary, 2);
        assert!(w.shows("ray, gun") && w.shows("Linha 0, coluna 0") && !w.shows("Lin 1, Col 1"), "{:?}", w.seen);

        // As setas andam, escrever troca o conteúdo, Enter desce e Tab vai para o lado.
        let none = Modifiers::NONE;
        w.key(egui::Key::ArrowDown, none);
        w.write("colt");
        w.key(egui::Key::Enter, none);
        assert!(w.text().grid.place() == (2, 0) && w.text().text == "nome,preço\ncolt,50\n\"ray, gun\",950\n", "{:?} {}", w.text().grid.place(), w.text().text);
        w.key(egui::Key::F2, none);
        w.write("!");
        w.key(egui::Key::Tab, none);
        assert!(w.text().grid.place() == (2, 1) && w.text().text.contains("\"ray, gun!\",950"), "{:?} {}", w.text().grid.place(), w.text().text);
        w.key(egui::Key::Delete, none);
        assert!(w.text().text.ends_with("\"ray, gun!\",\n"), "{}", w.text().text);
        w.key(egui::Key::Enter, none);
        w.write("7");
        w.key(egui::Key::Escape, none);
        w.key(egui::Key::Z, Modifiers::COMMAND);
        assert!(w.text().text.ends_with("950\n"), "{}", w.text().text);

        // Os botões de linha, e o que a lista faria com Delete não acontece aqui.
        w.click("Duplicar linha", PointerButton::Primary, 1);
        w.click("+ Linha", PointerButton::Primary, 1);
        assert_eq!(w.text().text, "nome,preço\ncolt,50\n\"ray, gun!\",950\n,\n\"ray, gun!\",950\n");
        w.click("colt", PointerButton::Primary, 1);
        w.click("Apagar linha", PointerButton::Primary, 1);
        assert!(file.is_file() && w.app.dialog.is_none());
        w.key(egui::Key::S, Modifiers::COMMAND);
        assert_eq!(std::fs::read(&file).unwrap(), "nome,preço\r\n\"ray, gun!\",950\r\n,\r\n\"ray, gun!\",950\r\n".as_bytes());

        // Ctrl+F mostra o texto, e a caixa Grade volta e fica lembrada.
        w.key(egui::Key::F, Modifiers::COMMAND);
        assert!(w.shows("Lin 1, Col 1"), "{:?}", w.seen);
        w.key(egui::Key::Escape, none);
        assert!(!w.shows("Lin 1, Col 1"), "{:?}", w.seen);
        w.click("Grade", PointerButton::Primary, 1);
        assert!(w.shows(&format!("Lin {}, Col 1", w.text().grid.place().0 + 1)) && !w.app.cfg.grid, "{:?} {:?}", w.text().grid.place(), w.seen);
        std::fs::remove_dir_all(&base).unwrap();
    }

    #[test]
    fn procura_no_jogo_inteiro_e_traz_o_item() {
        let base = std::env::temp_dir().join(format!("codrar-jogo-{}", std::process::id()));
        let _alone = alone(&base);
        let zone = base.join("jogo/zone/english");
        std::fs::create_dir_all(&zone).unwrap();
        let change = |o: ChangeOptions| change_package(&o, &ProgressTracker::noop("teste"), &CancelToken::new()).unwrap();
        let (full, mine) = (zone.join("mapa.ff"), base.join("mod.ff"));
        for f in [&zone.join("a0.ff"), &full, &mine] {
            project::create_blank(f, Game::WorldAtWar).unwrap();
        }
        for i in 1..20 {
            std::fs::copy(zone.join("a0.ff"), zone.join(format!("a{i}.ff"))).unwrap();
        }
        std::fs::write(base.join("receita.cfg"), "set bolo 1\n").unwrap();
        change(ChangeOptions { archive: full.clone(), inputs: vec![base.join("receita.cfg")], ..Default::default() });

        let mut w = window(Some(mine.clone()));
        w.app.cfg.edit_mode = true;
        w.key(egui::Key::G, Modifiers::COMMAND | Modifiers::SHIFT);
        assert!(w.shows("Escolher a pasta do jogo…"), "{:?}", w.seen);
        // Com a pasta escolhida, o índice é lido na hora.
        w.app.game_chosen(Game::WorldAtWar, &base.join("jogo"));
        w.settle();
        assert!(w.shows("1 item em 21 pacotes. Escreva parte do nome para procurar."), "{:?}", w.seen);
        w.write("receita");
        w.click("rawfile/receita.cfg", PointerButton::Primary, 1);
        assert!(w.shows("receita.cfg · mapa.ff") && w.app.view.as_ref().unwrap().request.0 == full, "{:?}", w.seen);
        w.app.cfg.warn_insert = true;
        w.click("Trazer para mod.ff", PointerButton::Primary, 1);
        w.click_front("OK");
        assert!(w.app.status.starts_with("Trazidos: 1."), "{}", w.app.status);
        let names = |p: &Path| list_archive(p, None).unwrap().entries.into_iter().map(|e| e.path).collect::<Vec<_>>();
        assert_eq!(names(&mine), ["rawfile/receita.cfg"]);
        assert!(matches!(w.app.panel, Some(Panel::Shelf(_))), "a busca fechou");
        w.app.undo(false);
        w.settle();
        assert!(names(&mine).is_empty());

        // Dois cliques abrem o pacote do jogo no item, e ele não recebe nada.
        w.click("rawfile/receita.cfg", PointerButton::Primary, 2);
        assert!(w.app.panel.is_none() && w.app.doc.as_ref().unwrap().path == full && w.dir() == "rawfile" && w.shows("receita.cfg"), "{:?}", w.seen);
        // Copiar dele e colar no mod passa o item direto de um .ff para o outro.
        w.click_row("receita.cfg", PointerButton::Primary, 1);
        w.app.copy(false);
        w.settle();
        w.app.open(mine.clone());
        w.settle();
        w.app.cfg.warn_insert = false;
        w.app.paste(None);
        w.settle();
        assert!(w.app.status.starts_with("Adicionados: 1.") && names(&mine) == ["rawfile/receita.cfg"], "{}", w.app.status);

        // A conferência mostra que o jogo já tem esse item, e quem está só na lista de sem uso.
        w.app.open_checkup();
        w.settle();
        assert!(w.shows("Conferência de mod.ff") && w.shows("Só citados: 0") && w.shows("Texturas com problema: 0"), "{:?}", w.seen);
        assert!(w.seen.iter().any(|s| s.0.starts_with("Iguais em nome aos do jogo: 1 (")), "{:?}", w.seen);
        w.click("rawfile/receita.cfg", PointerButton::Primary, 1);
        assert!(w.shows("No jogo, está em: mapa.ff") && w.shows("Nenhum item do pacote usa este."), "{:?}", w.seen);
        w.click_row("rawfile/receita.cfg", PointerButton::Primary, 2);
        assert!(w.app.panel.is_none() && w.dir() == "rawfile" && w.chosen() == ["receita.cfg"]);
        w.app.undo(false);
        w.settle();
        w.app.open(full.clone());
        w.settle();
        w.app.open_shelf();
        w.settle();
        w.app.show_shelf("receita");
        w.settle();
        assert!(w.shows("Trazer para o mod"));
        w.click("Trazer para o mod", PointerButton::Primary, 1);
        assert!(w.app.dialog.is_none());
        games::set(Game::WorldAtWar, None);
        std::fs::remove_dir_all(&base).unwrap();
    }

    #[test]
    fn cria_renomeia_busca_e_compara_pacotes() {
        let base = std::env::temp_dir().join(format!("codrar-ferramentas-{}", std::process::id()));
        let _alone = alone(&base);
        let script = "main()\n{\n    level.Teste = 1;\n    level.teste = level.teste + 1;\n}\n";
        for (f, text) in [("a/maps/um.gsc", script), ("a/maps/dois.gsc", "init()\n{\n}\n"), ("a/info/lista.txt", "um teste\n")] {
            std::fs::create_dir_all(base.join(f).parent().unwrap()).unwrap();
            std::fs::write(base.join(f), text).unwrap();
        }
        use PointerButton::{Primary, Secondary};
        let mut w = window(None);
        w.app.cfg.edit_mode = false;
        w.app.browse(base.clone());
        w.settle();

        // Criar um .ff vazio, que abre com o modo de edição ligado.
        w.key(egui::Key::N, CTRL);
        assert!(w.shows("Novo pacote") && w.shows("Criar"), "{:?}", w.seen);
        w.click("Criar", Primary, 1);
        let ff = base.join("mod.ff");
        assert!(ff.is_file() && w.app.cfg.edit_mode && w.app.doc.as_ref().unwrap().path == ff && w.app.status.starts_with("Pacote criado: mod.ff"), "{}", w.app.status);
        w.key(egui::Key::N, CTRL);
        assert!(w.shows("Já existe um arquivo com este nome nesta pasta."));
        w.click("Criar", Primary, 1);
        assert!(w.app.dialog.is_some());
        w.click("Cancelar", Primary, 1);

        w.drop_files(&[&base.join("a/maps"), &base.join("a/info")]);
        assert!(w.app.status.starts_with("Adicionados: 3."), "{} {:?}", w.app.status, w.app.dialog.is_some());
        // Um .ff que já não tinha assinatura não repete os avisos sobre ela.
        assert!(w.app.dialog.is_none());
        let first = std::fs::read(&ff).unwrap();
        w.app.apply();
        w.settle();
        assert!(first != std::fs::read(&ff).unwrap() && pending::packages().is_empty());
        std::fs::copy(&ff, base.join("mod_antigo.zip.bak")).unwrap();

        // F2 muda o nome de um item, desfazer volta, e a aba do editor acompanha.
        let find = |w: &Window, end: &str| w.app.doc.as_ref().unwrap().listing.entries.iter().find(|e| e.path.ends_with(end)).map(|e| e.path.clone());
        let old = find(&w, "maps/dois.gsc").unwrap();
        w.app.open_text(ff.clone(), Some(old.clone()));
        w.settle();
        w.app.go(old.rsplit_once('/').unwrap().0.to_owned(), Some(&old));
        w.settle();
        w.click_row("dois.gsc", Primary, 1);
        w.key(egui::Key::F2, Modifiers::NONE);
        assert!(w.shows("Mudar o nome"), "{:?}", w.seen);
        w.write("um");
        assert!(w.shows("Já existe um item com este nome aqui."), "{:?}", w.seen);
        for _ in 0..2 {
            w.key(egui::Key::Backspace, Modifiers::NONE);
        }
        w.write("tres");
        w.click("Mudar", Primary, 1);
        assert!(find(&w, "maps/tres.gsc").is_some() && find(&w, "maps/dois.gsc").is_none() && w.app.status.starts_with("Nome novo: tres.gsc."), "{}", w.app.status);
        assert_eq!((w.text().name().as_str(), w.chosen()), ("tres.gsc", vec!["tres.gsc"]));
        assert!(matches!(&w.app.dialog, Some(Dialog::Notes { notes, .. }) if notes.len() == 1 && notes[0].contains("nome antigo")));
        w.click("Fechar", Primary, 1);
        w.app.undo(false);
        w.settle();
        assert!(find(&w, "maps/dois.gsc").is_some() && w.app.tabs.all.is_empty(), "{}", w.app.status);

        // A busca nos textos abre o editor no lugar certo.
        w.key(egui::Key::F, CTRL_SHIFT);
        w.write("TESTE");
        w.key(egui::Key::Enter, Modifiers::NONE);
        assert!(w.seen.iter().any(|s| s.0.ends_with("maps/um.gsc:3")) && w.seen.iter().any(|s| s.0.ends_with("lista.txt:1")), "{:?}", w.seen);
        let hit = w.seen.iter().find(|s| s.0.ends_with("maps/um.gsc:4")).unwrap().0.clone();
        w.click(&hit, Primary, 1);
        assert_eq!((w.text().name().as_str(), w.text().chosen_text(&w.app.ctx).as_deref()), ("um.gsc", Some("teste")));
        w.click(&w.seen.iter().find(|s| s.0.ends_with("maps/um.gsc:3")).unwrap().0.clone(), Primary, 1);
        assert_eq!(w.text().chosen_text(&w.app.ctx).as_deref(), Some("teste"));
        assert_eq!(w.text().chosen(&w.app.ctx).map(|c| w.text().text[..c.0].lines().count()), Some(3));

        // Localizar e substituir no editor.
        w.key(egui::Key::F, CTRL);
        assert!(w.shows("1 de 3"), "{:?}", w.seen);
        w.key(egui::Key::F3, Modifiers::NONE);
        assert!(w.shows("2 de 3"));
        w.key(egui::Key::Enter, Modifiers::SHIFT);
        assert!(w.shows("1 de 3"));
        w.write("TESTE");
        assert!(w.shows("1 de 3"), "{:?}", w.seen);
        w.click("Diferenciar maiúsculas", Primary, 1);
        assert!(w.shows("Nada") && !w.shows("1 de 3"));
        w.click("Diferenciar maiúsculas", Primary, 1);
        w.click("Substituir…", Primary, 1);
        let before = w.text().text.clone();
        w.click("Substituir", Primary, 1);
        assert!(w.shows("1 de 2") && w.text().text.contains("level. = 1;"), "{} {:?}", w.text().text, w.seen);
        w.click("Substituir todas", Primary, 1);
        assert!(w.shows("Trocadas: 2") && !w.text().text.contains("teste"), "{}", w.text().text);
        w.key(egui::Key::H, CTRL);
        w.key(egui::Key::Escape, Modifiers::NONE);
        assert!(!w.shows("Substituir todas") && w.text().focused(&w.app.ctx));
        w.key(egui::Key::Z, CTRL);
        assert!(w.text().text.contains("teste") && w.text().text != before);
        w.key(egui::Key::Z, CTRL);
        assert_eq!(w.text().text, before);
        w.click("Fechar todas as abas", Primary, 1);
        w.key(egui::Key::Escape, Modifiers::NONE);
        assert!(w.app.panel.is_none());

        // Comparar com uma cópia em que um script mudou, um saiu e outro entrou.
        let other = base.join("outro/mod.ff");
        std::fs::create_dir_all(base.join("outro")).unwrap();
        std::fs::copy(&ff, &other).unwrap();
        std::fs::write(base.join("a/maps/um.gsc"), script.replace("= 1;", "= 2;")).unwrap();
        std::fs::write(base.join("a/maps/novo.gsc"), "x()\n{\n}\n").unwrap();
        let folder = old.rsplit_once('/').unwrap().0.to_owned();
        let change = ChangeOptions { archive: other.clone(), inputs: vec![base.join("a/maps/um.gsc"), base.join("a/maps/novo.gsc")], folder, remove: vec![old.clone()], existing: Existing::Replace, ..Default::default() };
        change_package(&change, &ProgressTracker::noop("teste"), &CancelToken::new()).unwrap();
        w.app.compare_with(other.clone());
        w.settle();
        let mine = format!("{}\\mod.ff", base.file_name().unwrap().to_string_lossy());
        assert!(w.shows(&format!("{mine} e outro\\mod.ff")) && w.shows("Diferenças: 3") && w.shows("Mudaram: 1") && w.shows(&format!("Só em {mine}: 1")) && w.shows("Só em outro\\mod.ff: 1"), "{:?}", w.seen);
        w.click(&old.replace("dois", "um"), Primary, 1);
        assert!(w.shows("Ver o de outro\\mod.ff") && w.app.view.is_some());
        w.click("Ver o de outro\\mod.ff", Primary, 1);
        assert!(matches!(&w.app.view.as_ref().unwrap().reply.as_ref().unwrap().content, Content::Script(_) | Content::Text { .. }));
        w.click("Voltar à lista", Primary, 1);
        assert!(w.app.panel.is_none());

        // O pacote muda de nome no disco, e continua aberto.
        std::fs::write(base.join("outro.ff"), "x").unwrap();
        w.click("Ferramentas ⏷", Primary, 1);
        w.click_menu("Renomear pacote…");
        w.write("outro");
        assert!(w.shows("Já existe um arquivo chamado outro.ff."), "{:?}", w.seen);
        w.write("_nome");
        w.click("Mudar", Primary, 1);
        assert!(!ff.exists() && w.app.doc.as_ref().unwrap().path == base.join("outro_nome.ff") && w.app.status.starts_with("Nome novo: outro_nome.ff."), "{}", w.app.status);
        assert!(w.app.history.next(false).is_none());

        // Numa pasta do disco, F2 muda o nome do arquivo, e desfazer volta.
        w.app.browse(base.join("a/info"));
        w.settle();
        w.click_row("lista.txt", Secondary, 1);
        w.click_menu("Renomear…");
        w.write("nova");
        w.key(egui::Key::Enter, Modifiers::NONE);
        assert!(base.join("a/info/nova.txt").is_file() && w.chosen() == ["nova.txt"], "{}", w.app.status);
        w.key(egui::Key::Z, CTRL);
        assert!(base.join("a/info/lista.txt").is_file() && !base.join("a/info/nova.txt").exists());

        // Uma pasta que muda de nome leva junto a aba do arquivo que está dentro dela, com o que falta salvar.
        w.app.open_text(base.join("a/info/lista.txt"), None);
        w.settle();
        w.write("novo ");
        w.app.browse(base.join("a"));
        w.settle();
        w.click_row("info", Primary, 1);
        w.key(egui::Key::F2, Modifiers::NONE);
        w.write("dados");
        w.key(egui::Key::Enter, Modifiers::NONE);
        assert!(base.join("a/dados/lista.txt").is_file(), "{}", w.app.status);
        assert!(w.text().file == base.join("a/dados/lista.txt") && w.text().changed() && w.text().text.contains("novo "));
        drop(w);
        std::fs::remove_dir_all(&base).unwrap();
    }

    #[test]
    fn monta_um_projeto_e_muda_os_sons() {
        let base = std::env::temp_dir().join(format!("codrar-projeto-{}", std::process::id()));
        let _alone = alone(&base);
        let dir = base.join("projeto");
        std::fs::create_dir_all(dir.join("maps")).unwrap();
        std::fs::write(dir.join("maps/um.gsc"), "main()\n{\n}\n").unwrap();
        wav(&dir.join("sound/Aviso Novo.wav"), 1);
        wav(&base.join("audios/musica.wav"), 11);
        wav(&base.join("audios/porta.wav"), 1);
        use PointerButton::Primary;
        let mut w = window(None);

        // O projeto vira os pacotes, e as escolhas ficam guardadas na pasta dele.
        w.app.open_project(Some(dir.clone()));
        w.settle();
        assert!(w.shows("Na pasta: 1 .gsc, 1 .wav") && w.shows("Sons novos: 1"), "{:?}", w.seen);
        w.click("Escolher como tocam…", Primary, 1);
        assert!(w.shows("Som novo") && w.shows("ent playsound( \"aviso_novo\" );"), "{:?}", w.seen);
        w.click("Guardar", Primary, 1);
        w.settle();
        w.click("Montar", Primary, 1);
        let done = dir.join("_pronto");
        assert!(w.app.dialog.is_none() || matches!(w.app.dialog, Some(Dialog::Notes { .. })), "{}", w.app.status);
        w.app.dialog = None;
        w.settle();
        assert!(done.join("mod.ff").is_file() && done.join("mod_codrar.all.sabl").is_file() && w.app.folder == done && w.app.status.starts_with("Pronto: mod.ff, mod_codrar.all.sabl."), "{}", w.app.status);
        assert_eq!(project::Project::load(&dir).unwrap().sounds["sound/Aviso Novo.wav"].name, "aviso_novo");

        // Áudios soltos num .ff viram sons novos, com as escolhas da pessoa.
        w.app.open(done.join("mod.ff"));
        w.settle();
        std::fs::write(base.join("dois.gsc"), "init()\n{\n}\n").unwrap();
        w.drop_files(&[&base.join("dois.gsc"), &base.join("audios")]);
        // O script entra primeiro, e os áudios esperam a escolha da pessoa.
        assert!(w.app.doc.as_ref().unwrap().listing.entries.iter().any(|e| e.path.ends_with("dois.gsc")));
        assert!(w.shows("2 sons novos") && w.shows("musica") && w.shows("porta") && w.shows("Usar as escolhas do primeiro em todos"), "{:?}", w.seen);
        w.click("Adicionar", Primary, 1);
        assert!(w.app.status.starts_with("Sons novos: 2."), "{}", w.app.status);
        w.app.dialog = None;
        w.settle();
        assert!(!done.join("mod_codrar.all.sabs").exists());

        // A lista de sons mostra os três, e muda o volume e a repetição de um deles.
        w.app.open_sounds();
        w.settle();
        assert!(["aviso_novo", "musica", "porta"].iter().all(|n| w.shows(n)) && w.shows("3 de 3 sons"), "{:?}", w.seen);
        w.click("porta", Primary, 1);
        w.click("Repetir", Primary, 1);
        w.click("Guardar mudanças", Primary, 1);
        w.app.dialog = None;
        w.settle();
        let now = sounds::list(&done.join("mod.ff")).unwrap();
        let looping: Vec<(&str, bool)> = now.iter().map(|s| (s.name.as_str(), s.looping)).collect();
        assert_eq!(looping, [("aviso_novo", false), ("musica", false), ("porta", true)]);
        assert!(w.app.panel.is_some() && w.app.status.starts_with("Sons mudados: 1."), "{}", w.app.status);
        w.app.undo(false);
        w.settle();
        assert!(sounds::list(&done.join("mod.ff")).unwrap().iter().all(|s| !s.looping));
        w.app.undo(true);
        w.settle();
        w.app.apply();
        w.settle();
        w.app.dialog = None;
        assert!(pending::packages().is_empty() && done.join("mod_codrar.all.sabs").is_file(), "{}", w.app.status);

        // No banco, cada som aparece com o nome dele.
        let bank = list_archive(&done.join("mod_codrar.all.sabl"), None).unwrap();
        let names: Vec<&str> = bank.entries.iter().map(|e| e.path.as_str()).collect();
        assert!(names.len() == 2 && names.iter().all(|n| n.contains("codrar/")), "{names:?}");
        drop(w);
        std::fs::remove_dir_all(&base).unwrap();
    }

    #[test]
    fn muda_o_volume_e_recebe_arquivos_soltos() {
        let base = std::env::temp_dir().join(format!("codrar-volume-{}", std::process::id()));
        let _alone = alone(&base);
        std::fs::create_dir_all(&base).unwrap();
        for f in ["musica.wav", "outra.wav"] {
            wav(&base.join(f), 1);
        }
        use PointerButton::Primary;
        let ff = base.join("mod.ff");
        project::create_blank(&ff, Game::BlackOps2).unwrap();
        let mut w = window(Some(ff.clone()));
        w.app.cfg.edit_mode = false;

        // Com o modo de edição desligado, a pessoa escolhe, e ele liga sozinho.
        w.drop_files(&[&base.join("musica.wav")]);
        assert!(w.shows("O que fazer com musica.wav?") && w.shows("Só abrir"), "{:?}", w.seen);
        w.click("Colocar em mod.ff", Primary, 1);
        assert!(w.app.cfg.edit_mode && w.shows("Som novo"), "{:?}", w.seen);
        w.click("Mais alto", Primary, 1);
        w.click("Adicionar", Primary, 1);
        w.app.dialog = None;
        w.settle();
        assert!((sounds::list(&ff).unwrap()[0].volume[0] - 0.75).abs() < 0.001);
        // Na lista de sons, os botões vão além de 100%.
        w.app.open_sounds();
        w.settle();
        w.click("musica", Primary, 1);
        for _ in 0..4 {
            w.click("Mais alto", Primary, 1);
        }
        assert!(w.shows("Acima de 100%, o próprio áudio é amplificado."), "{:?}", w.seen);
        w.click("Guardar mudanças", Primary, 1);
        assert!(matches!(&w.app.dialog, Some(Dialog::Notes { .. })), "{}", w.app.status);
        w.app.dialog = None;
        w.settle();
        assert!((sounds::list(&ff).unwrap()[0].volume[0] - 1.0).abs() < 0.001);
        w.app.apply();
        w.settle();
        w.app.dialog = None;

        // No arquivo de som, o botão muda o próprio áudio.
        let bank = base.join("mod_codrar.all.sabl");
        w.app.open(bank.clone());
        w.settle();
        let item = w.app.doc.as_ref().unwrap().listing.entries[0].path.clone();
        let peak = || i32::from(cod::audio::decode(&read_entry(&bank, &item, None, 1 << 30).unwrap().0).unwrap().into_pcm().unwrap().samples.iter().map(|s| s.unsigned_abs()).max().unwrap());
        let first = peak();
        assert!((first - 18000).abs() < 200, "{first}");
        w.app.go(item.rsplit_once('/').unwrap().0.to_owned(), Some(&item));
        w.settle();
        assert!(w.shows("Volume no jogo") && w.shows("Guardar volume"), "{:?}", w.seen);
        w.click("Guardar volume", Primary, 1);
        assert!(peak() == first);
        for _ in 0..2 {
            w.click("Mais baixo", Primary, 1);
        }
        w.click("Guardar volume", Primary, 1);
        assert!((peak() - first / 2).abs() < 100 && w.app.status.starts_with("Sons mudados: 1."), "{} {}", peak(), w.app.status);
        assert!(w.app.selected.contains(&item) && w.app.view.as_ref().unwrap().gain == 1.0);
        w.key(egui::Key::Z, CTRL);
        assert_eq!(peak(), first);

        // Um áudio com outro nome troca o som escolhido. Sem som escolhido, a janela explica.
        w.app.go(item.rsplit_once('/').unwrap().0.to_owned(), Some(&item));
        w.settle();
        w.drop_files(&[&base.join("outra.wav")]);
        let name = item.rsplit('/').next().unwrap();
        assert!(w.shows(&format!("Trocar {name}")) && !w.shows("Colocar em mod_codrar.all.sabl"), "{:?}", w.seen);
        w.click(&format!("Trocar {name}"), Primary, 1);
        assert!((peak() - 9000).abs() < 100, "{} {}", peak(), w.app.status);
        w.app.dialog = None;
        w.app.selected.clear();
        w.drop_files(&[&base.join("outra.wav")]);
        assert!(w.seen.iter().any(|s| s.0.starts_with("Para trocar um som deste pacote")), "{:?}", w.seen);
        w.click("Cancelar", Primary, 1);
        drop(w);
        pending::packages().iter().for_each(|p| pending::set(p, None));
        std::fs::remove_dir_all(&base).unwrap();
    }

    #[test]
    fn carrega_uma_pasta_inteira() {
        let base = std::env::temp_dir().join(format!("codrar-pasta-{}", std::process::id()));
        let _alone = alone(&base);
        let dir = base.join("meu mod");
        std::fs::create_dir_all(dir.join("dentro")).unwrap();
        wav(&dir.join("dentro/porta.wav"), 1);
        std::fs::write(dir.join("notas.txt"), "oi").unwrap();
        std::fs::write(base.join("receita.cfg"), "bolo").unwrap();
        for f in ["um.ff", "dentro/dois.ff"] {
            project::create_blank(&dir.join(f), Game::WorldAtWar).unwrap();
        }
        let (t, c) = (ProgressTracker::noop("teste"), CancelToken::new());
        change_package(&ChangeOptions { archive: dir.join("dentro/dois.ff"), inputs: vec![base.join("receita.cfg")], folder: "rawfile".into(), ..Default::default() }, &t, &c).unwrap();
        use PointerButton::Primary;
        let mut w = window(None);

        // Enquanto a pasta está sobre a janela, ela avisa o que vai acontecer.
        let hovered_files = vec![egui::HoveredFile::default()];
        let ctx = w.app.ctx.clone();
        let _ = ctx.run_ui(egui::RawInput { hovered_files, ..Default::default() }, |ui| w.app.draw(ui));
        // A pasta solta na janela aparece como está no disco: a lista de sempre e, ao lado, a árvore.
        w.drop_files(&[&dir]);
        assert!(w.app.panel.is_none() && w.app.doc.is_none() && w.app.folder == dir && w.names() == ["dentro", "notas.txt", "um.ff"], "{:?}", w.names());
        let side = |w: &mut Window, name: &str, times: usize| {
            w.seen.retain(|s| s.0 != name || s.1.x < 260.0 && s.1.y < 330.0);
            w.click(name, Primary, times);
        };
        assert!(w.shows("PASTA CARREGADA") && !w.shows("dois.ff") && w.shows("Fechar meu mod") && w.shows("NA PASTA INTEIRA"), "{:?}", w.seen);
        // A seta só mostra o que há dentro, e a lista não muda.
        side(&mut w, "Mostrar dentro", 1);
        assert!(w.shows("dois.ff") && !w.shows("rawfile") && w.app.folder == dir, "{:?}", w.seen);
        side(&mut w, "Mostrar dois.ff", 1);
        assert!(w.shows("rawfile") && w.app.doc.is_none(), "{:?}", w.seen);
        // Uma pasta de dentro do pacote abre o pacote nela.
        side(&mut w, "rawfile", 1);
        assert!(w.app.doc.as_ref().unwrap().path == dir.join("dentro/dois.ff") && w.dir() == "rawfile" && w.names() == ["receita.cfg"], "{:?}", w.seen);
        side(&mut w, "dois.ff", 1);
        assert!(w.dir().is_empty() && w.names() == ["rawfile"], "{:?}", w.names());
        side(&mut w, "dentro", 1);
        assert!(w.app.doc.is_none() && w.names() == ["dois.ff", "porta.wav"], "{:?}", w.names());
        side(&mut w, "Fechar dentro", 1);
        assert!(!w.shows("rawfile"), "{:?}", w.seen);
        // Andando pela lista, a árvore vai junto.
        w.click_row("dois.ff", Primary, 2);
        w.click_row("rawfile", Primary, 2);
        assert!(w.dir() == "rawfile" && w.shows("Fechar dois.ff"), "{:?}", w.seen);

        // Os tipos mostram a pasta inteira, separada por pacote.
        side(&mut w, "meu mod", 1);
        assert!(w.app.doc.is_none() && w.app.folder == dir);
        w.click("Áudio", Primary, 1);
        assert!(w.shows("Procurar em meu mod") && w.shows("Arquivos soltos") && w.shows("dentro/porta.wav") && !w.shows("notas.txt"), "{:?}", w.seen);
        w.click("dentro/porta.wav", Primary, 1);
        assert!(w.app.sound().is_some() && w.shows("Volume no jogo"));
        w.click("Todos", Primary, 1);
        assert!(w.app.panel.is_none() && w.names() == ["dentro", "notas.txt", "um.ff"]);
        w.click("Procurar na pasta inteira", Primary, 1);
        assert!(w.shows("Procurar em meu mod") && !w.shows("rawfile/receita.cfg"), "{:?}", w.seen);
        w.write("receita");
        let head = format!("dentro{}dois.ff", std::path::MAIN_SEPARATOR);
        assert!(w.shows(&head) && w.shows("rawfile/receita.cfg"), "{:?}", w.seen);
        w.click("rawfile/receita.cfg", Primary, 1);
        assert!(w.shows("receita.cfg · dois.ff"), "{:?}", w.seen);
        w.click("rawfile/receita.cfg", Primary, 2);
        assert!(w.app.panel.is_none() && w.app.doc.as_ref().unwrap().path == dir.join("dentro/dois.ff") && w.chosen() == ["receita.cfg"], "{:?}", w.seen);

        assert!(w.app.lent("rawfile/receita.cfg").is_none());
        w.app.open(dir.join("um.ff"));
        w.settle();
        assert_eq!(w.app.lent("rawfile/receita.cfg"), Some(dir.join("dentro/dois.ff")));
        // Com um pacote aberto, a pasta pergunta, mesmo no modo de edição.
        w.app.cfg.edit_mode = true;
        w.drop_files(&[&dir]);
        assert!(w.shows("O que fazer com meu mod?") && w.shows("Colocar em um.ff") && w.shows("Carregar a pasta"), "{:?}", w.seen);
        w.click("Cancelar", Primary, 1);

        // O que aparece na pasta depois também entra na árvore, e ler de novo não tira a pessoa do lugar.
        std::fs::create_dir_all(dir.join("nova")).unwrap();
        project::create_blank(&dir.join("nova/tres.ff"), Game::WorldAtWar).unwrap();
        side(&mut w, "meu mod", 1);
        side(&mut w, "nova", 1);
        assert!(w.names() == ["tres.ff"] && w.shows("Mostrar tres.ff"), "{:?}", w.seen);
        w.click("Ler de novo", Primary, 1);
        assert!(w.app.folder == dir.join("nova") && w.app.loaded.as_ref().unwrap().library.packages.iter().filter(|p| !p.is_loose()).count() == 3);
        w.click("Esquecer a pasta", Primary, 1);
        assert!(w.app.loaded.is_none() && library::loaded().is_none() && !w.shows("PASTA CARREGADA") && w.names() == ["tres.ff"]);

        // Vários arquivos soltos sem nada aberto: dá para ver todos juntos ou compactar.
        w.app.browse(base.clone());
        w.settle();
        w.drop_files(&[&dir.join("um.ff"), &dir.join("dentro/dois.ff")]);
        assert!(w.shows("O que fazer com estes 2 arquivos?") && w.shows("Compactar…"), "{:?}", w.seen);
        w.click("Abrir todos juntos", Primary, 1);
        assert!(w.shows("um.ff") && w.shows("dentro") && w.shows("Mostrar dentro") && !w.shows("Mostrar nova"), "{:?}", w.seen);
        w.app.forget_folder();
        drop(w);
        std::fs::remove_dir_all(&base).unwrap();
    }
}
