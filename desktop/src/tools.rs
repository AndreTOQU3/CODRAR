//! O menu Ferramentas: criar pacotes do zero, montar um projeto de mod, mudar nomes e escolher como tocam os sons novos.
use crate::app::{App, Dialog, Kind, Msg, Outcome, Pick, Task, decimal, file_name};
use crate::edit::{self, Act, Edit, counted};
use crate::views::{choice, menu_label, muted};
use crate::{suggest, theme};
use eframe::egui::{self, Align, Key, Layout, RichText, vec2};
use rustyrar_core::cod::fastfile::Game;
use rustyrar_core::cod::{lang::tr, t};
use rustyrar_core::project::{self, NEW_SOUNDS, Plan, Project, Voice};
use rustyrar_core::rename::{companions, rename_package};
use rustyrar_core::sounds::{self, NewSound};
use rustyrar_core::*;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

pub const GAMES: [(Game, &str); 3] = [(Game::WorldAtWar, "World at War"), (Game::BlackOps, "Black Ops"), (Game::BlackOps2, "Black Ops II")];

/// As janelas das ferramentas.
pub enum Form {
    Blank(Blank),
    Project(Box<ProjectForm>),
    Item(ItemName),
    Package(PackageName),
    Sounds(NewSounds),
    Model(Box<crate::figure::Figure>),
    Choose(Box<crate::figure::Choose>),
    Motion(Box<crate::motion::Motion>),
}

/// Um pacote novo, sem nada dentro.
pub struct Blank {
    game: Game,
    ext: &'static str,
    name: String,
    folder: PathBuf,
}

/// Um projeto aberto na janela dele.
pub struct ProjectForm {
    /// Vazia enquanto a pessoa não escolhe a pasta.
    dir: PathBuf,
    project: Project,
    /// O que a pasta tem. Vazio enquanto é lida.
    plan: Option<Result<Plan, String>>,
}

/// Um item de um pacote, ou um arquivo do disco, que muda de nome.
pub struct ItemName {
    path: String,
    name: String,
    fresh: bool,
}

/// Um pacote que muda de nome, com os outros do mesmo mod.
pub struct PackageName {
    path: PathBuf,
    name: String,
    others: Vec<(PathBuf, bool)>,
    fresh: bool,
}

/// Áudios que vão virar sons do jogo.
pub struct NewSounds {
    game: Game,
    /// O .ff que recebe os sons. Vazio num projeto.
    archive: PathBuf,
    rows: Vec<RowSound>,
    /// Nomes que já são de sons deste pacote, e se foram criados pelo CODRAR.
    taken: HashMap<String, bool>,
    /// O projeto para onde a janela volta.
    project: Option<Box<ProjectForm>>,
}

pub struct RowSound {
    sound: NewSound,
    seconds: f32,
    /// O lugar dele no projeto.
    key: String,
}

/// O que uma escolha de pasta preenche.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Slot {
    Blank,
    Project,
    Output,
    Base,
}

/// Os trabalhos destas janelas.
#[derive(Clone)]
pub enum Work {
    Blank(PathBuf, Game),
    Build(PathBuf, Box<Project>),
    /// Os pacotes e o nome novo deles.
    Rename(Vec<PathBuf>, String),
}

impl Work {
    pub fn title(&self) -> String {
        match self {
            Self::Blank(p, _) => t!("Criando {}", "Creating {}", file_name(p)),
            Self::Build(dir, _) => t!("Montando {}", "Building {}", file_name(dir)),
            Self::Rename(all, _) => t!("Mudando o nome de {}", "Renaming {}", edit::named(all)),
        }
    }

    pub fn run(&self, tracker: &ProgressTracker, cancel: &CancelToken) -> Result<Outcome, RustyRarError> {
        match self {
            Self::Blank(path, game) => {
                project::create_blank(path, *game)?;
                Ok(Outcome { text: t!("Pacote criado: {}. O Modo de edição está ligado.", "Package created: {}. Edit mode is on.", file_name(path)), made: vec![path.clone()], ..Default::default() })
            }
            Self::Build(dir, p) => {
                p.save(dir)?;
                let b = p.build(dir, tracker, cancel)?;
                let made: Vec<PathBuf> = b.packages.iter().map(|x| x.0.clone()).chain(b.companions).collect();
                let items: u64 = b.packages.iter().map(|x| x.1.added + x.1.replaced).sum();
                let names = made.iter().map(|p| file_name(p)).collect::<Vec<_>>().join(", ");
                let time = decimal(format!("{:.1} s", b.elapsed_ms as f64 / 1000.0));
                let mut text = t!("Pronto: {names}. Itens do projeto: {items}.", "Done: {names}. Project items: {items}.");
                if b.copied > 0 {
                    text += &t!(" Copiados do mod de base: {}.", " Copied from the base mod: {}.", b.copied);
                }
                text += &t!(" Tempo: {time}", " Time: {time}");
                Ok(Outcome { text, notes: b.notes, folder: made.first().and_then(|p| p.parent()).map(Path::to_path_buf), made, ..Default::default() })
            }
            Self::Rename(all, name) => {
                let (mut out, n) = (Outcome::default(), all.len() as f64);
                for (i, p) in all.iter().enumerate() {
                    tracker.begin(i as f64 / n, (i + 1) as f64 / n);
                    match rename_package(p, name, tracker, cancel) {
                        Ok(to) => out.moved.push((p.clone(), to)),
                        // Os que já mudaram de nome continuam assim.
                        Err(e) if !out.moved.is_empty() => out.notes.push(t!("{} ficou com o nome antigo: {e}", "{} kept its old name: {e}", file_name(p))),
                        Err(e) => return Err(e),
                    }
                }
                let names = out.moved.iter().map(|x| file_name(&x.1)).collect::<Vec<_>>().join(", ");
                out.text = t!("Nome novo: {names}.", "New name: {names}.");
                Ok(out)
            }
        }
    }
}

type Then = Option<Box<dyn FnOnce(&mut App)>>;

fn do_it(f: impl FnOnce(&mut App) + 'static) -> Then {
    Some(Box::new(f))
}

fn red(ui: &mut egui::Ui, text: impl Into<String>) {
    ui.add(egui::Label::new(RichText::new(text).color(theme::now().danger)).wrap());
}

/// Uma pasta escolhida, com o botão que troca por outra.
fn folder_row(ui: &mut egui::Ui, path: &Path, empty: &str) -> bool {
    ui.horizontal(|ui| {
        let clicked = ui.button(tr("Escolher…", "Choose…")).clicked();
        let shown = path.display().to_string();
        if shown.is_empty() {
            ui.add(egui::Label::new(muted(empty)).truncate());
        } else {
            ui.add(egui::Label::new(&shown).truncate()).on_hover_text(&shown);
        }
        clicked
    })
    .inner
}

fn seconds(s: f32) -> String {
    let t = s.round() as u32;
    if s < 60.0 { decimal(format!("{s:.1} s")) } else { format!("{}:{:02}", t / 60, t % 60) }
}

impl App {
    /// O menu Ferramentas, da barra de cima.
    pub fn tools_menu(&mut self, ui: &mut egui::Ui) {
        ui.menu_button(menu_label(tr("Ferramentas", "Tools")), |ui| {
            ui.set_min_width(290.0);
            let (open, ff) = (self.doc.is_some(), self.fast_file());
            let need = tr("Abra um pacote", "Open a package");
            let need_ff = tr("Abra um .ff", "Open a .ff");
            let mode = tr("Ligue o Modo de edição", "Turn on Edit mode");
            let rows = [
                (0, tr("Novo pacote…", "New package…"), "Ctrl+N", None),
                (1, tr("Projeto de mod…", "Mod project…"), "", None),
                (2, tr("Buscar nos textos…", "Search in texts…"), "Ctrl+Shift+F", (!open).then_some(need)),
                (3, tr("Comparar com outro pacote…", "Compare with another package…"), "", (!open).then_some(need)),
                (4, tr("Sons do pacote…", "Package sounds…"), "", (!ff).then_some(need_ff)),
                (5, tr("Adicionar sons novos…", "Add new sounds…"), "", if !ff { Some(need_ff) } else { (!self.cfg.edit_mode).then_some(mode) }),
                (10, tr("Adicionar modelo novo (.glb)…", "Add new model (.glb)…"), "", if !ff { Some(need_ff) } else { (!self.cfg.edit_mode).then_some(mode) }),
                (7, tr("Procurar no jogo inteiro…", "Search the whole game…"), "Ctrl+Shift+G", None),
                (8, tr("Conferir o mod…", "Check the mod…"), "", (!ff).then_some(need_ff)),
                (9, tr("Verificar os scripts…", "Check the scripts…"), "", None),
                (6, tr("Renomear pacote…", "Rename package…"), "", (!open).then_some(need)),
            ];
            let mut chosen = None;
            for (k, label, keys, why) in rows {
                if matches!(k, 2 | 4 | 7 | 6) {
                    ui.separator();
                }
                let r = ui.add_enabled(why.is_none() && self.job.is_none(), egui::Button::new(label).shortcut_text(keys));
                if r.on_disabled_hover_text(why.unwrap_or_default()).clicked() {
                    chosen = Some(k);
                    ui.close();
                }
            }
            match chosen {
                Some(0) => self.new_package(),
                Some(1) => self.open_project(None),
                Some(2) => self.open_finder(),
                Some(3) => self.pick_other(),
                Some(4) => self.open_sounds(),
                Some(5) => self.pick_sounds(),
                Some(10) => self.pick_model(),
                Some(7) => self.open_shelf(),
                Some(8) => self.open_checkup(),
                Some(9) => self.verify_scripts(),
                Some(_) => self.rename_opened(),
                None => {}
            }
        });
    }

    /// O pacote aberto é um .ff.
    pub fn fast_file(&self) -> bool {
        self.doc.as_ref().is_some_and(|d| d.listing.format == ArchiveFormat::FastFile)
    }

    /// O jogo do que está aberto, para as janelas já virem com ele.
    pub fn likely_game(&self) -> Game {
        self.doc.as_ref().and_then(|d| suggest::game_of(&d.path)).or_else(|| suggest::game_of(&self.folder.join("x"))).unwrap_or(Game::BlackOps2)
    }

    /// A pasta do disco em que a pessoa está.
    pub fn disk_folder(&self) -> PathBuf {
        self.doc.as_ref().and_then(|d| d.path.parent()).unwrap_or(&self.folder).to_path_buf()
    }

    fn choose_folder(&mut self, slot: Slot, title: &'static str, from: PathBuf) {
        self.pick(move || {
            let mut d = rfd::FileDialog::new().set_title(title);
            if from.is_dir() {
                d = d.set_directory(from);
            }
            Some(Msg::Picked(Some(Pick::Tool(slot, d.pick_folder()?))))
        });
    }

    /// Uma pasta foi escolhida para a janela que está aberta.
    pub fn folder_chosen(&mut self, slot: Slot, path: PathBuf) {
        match &mut self.dialog {
            Some(Dialog::Tool(Form::Blank(b))) if slot == Slot::Blank => b.folder = path,
            Some(Dialog::Tool(Form::Project(p))) => match slot {
                Slot::Project => self.open_project(Some(path)),
                Slot::Output => {
                    // Dentro do projeto, o caminho fica curto e continua certo se a pasta mudar de lugar.
                    p.project.output = path.strip_prefix(&p.dir).map(Path::to_path_buf).ok().filter(|r| !r.as_os_str().is_empty()).unwrap_or(path);
                    self.read_plan();
                }
                Slot::Base => {
                    p.project.base = Some(path);
                    self.read_plan();
                }
                Slot::Blank => {}
            },
            _ => {}
        }
    }

    // ---- pacote novo ----

    pub fn new_package(&mut self) {
        self.dialog = Some(Dialog::Tool(Form::Blank(Blank { game: self.likely_game(), ext: "ff", name: "mod".into(), folder: self.disk_folder() })));
    }

    fn blank_form(&mut self, ui: &mut egui::Ui, b: &mut Blank) -> (bool, Then) {
        let (mut keep, mut then) = (true, None);
        ui.heading(tr("Novo pacote", "New package"));
        ui.label(muted(tr("O pacote começa vazio. Depois é só inserir os arquivos nele.", "The package starts empty. Then just insert files into it.")));
        ui.add_space(4.0);
        egui::Grid::new("pacote_novo").num_columns(2).spacing([14.0, 8.0]).show(ui, |ui| {
            ui.label(tr("Jogo", "Game"));
            choice(ui, "jogo", &mut b.game, &GAMES);
            ui.end_row();
            ui.label(tr("Tipo", "Type"));
            let types = [("ff", tr(".ff: scripts, menus, armas, sons…", ".ff: scripts, menus, weapons, sounds…")), ("ipak", tr(".ipak: imagens do Black Ops II", ".ipak: Black Ops II images"))];
            if b.game != Game::BlackOps2 {
                b.ext = "ff";
            }
            choice(ui, "tipo", &mut b.ext, if b.game == Game::BlackOps2 { &types } else { &types[..1] });
            ui.end_row();
            ui.label(tr("Nome", "Name"));
            let suffix = RichText::new(format!(".{}", b.ext)).color(theme::now().muted);
            ui.add(egui::TextEdit::singleline(&mut b.name).suffix(suffix).desired_width(260.0));
            ui.end_row();
            ui.label(tr("Pasta", "Folder"));
            if folder_row(ui, &b.folder, "") {
                let from = b.folder.clone();
                then = do_it(move |s| s.choose_folder(Slot::Blank, tr("Pasta do pacote novo", "Folder for the new package"), from));
            }
            ui.end_row();
        });
        if b.game == Game::BlackOps2 && b.ext == "ff" {
            ui.label(muted(tr("Ele funciona no Plutonium. Para mudar o nome dele depois, use Ferramentas > Renomear pacote: renomeado pelo Windows, ele não abre mais.", "It works in Plutonium. To change its name later, use Tools > Rename package: if renamed in Windows, it no longer opens.")).small());
        }
        let path = b.folder.join(format!("{}.{}", b.name, b.ext));
        let why = match project::package_name(&b.name) {
            Err(e) => Some(if b.name.is_empty() { String::new() } else { e.to_string() }),
            Ok(()) if path.exists() => Some(tr("Já existe um arquivo com este nome nesta pasta.", "There is already a file with this name in this folder.").to_owned()),
            Ok(()) => None,
        };
        if let Some(why) = why.as_ref().filter(|w| !w.is_empty()) {
            red(ui, why);
        }
        ui.add_space(6.0);
        ui.horizontal(|ui| {
            if ui.add_enabled(why.is_none(), theme::primary(tr("Criar", "Create"))).clicked() {
                keep = false;
                let game = b.game;
                then = do_it(move |s| s.run(Task::Tool(Work::Blank(path, game))));
            }
            keep &= !ui.button(tr("Cancelar", "Cancel")).clicked();
        });
        (keep, then)
    }

    // ---- projeto de mod ----

    /// Abre a janela do projeto: o da pasta dada, ou o último.
    pub fn open_project(&mut self, dir: Option<PathBuf>) {
        let dir = dir.or_else(|| self.cfg.project.clone().filter(|p| p.is_dir())).unwrap_or_default();
        let fresh = Project { game: self.likely_game(), name: "mod".into(), output: tr("_pronto", "_done").into(), base: None, sounds: Default::default() };
        let mut plan = None;
        let project = if dir.join(project::FILE).is_file() {
            Project::load(&dir).unwrap_or_else(|e| {
                // Não passa por cima de um arquivo que a pessoa pode querer consertar.
                plan = Some(Err(e.to_string()));
                fresh.clone()
            })
        } else {
            fresh
        };
        let broken = plan.is_some();
        if !dir.as_os_str().is_empty() {
            self.cfg.project = Some(dir.clone());
            self.cfg.save();
        }
        self.dialog = Some(Dialog::Tool(Form::Project(Box::new(ProjectForm { dir, project, plan }))));
        if !broken {
            self.read_plan();
        }
    }

    /// Lê de novo o que há na pasta do projeto, fora da linha da janela.
    fn read_plan(&mut self) {
        let Some(Dialog::Tool(Form::Project(p))) = &mut self.dialog else { return };
        if p.dir.as_os_str().is_empty() {
            return;
        }
        p.plan = None;
        let (dir, project) = (p.dir.clone(), p.project.clone());
        self.spawn(move || {
            let plan = project.plan(&dir).map_err(|e| e.to_string());
            Msg::Plan(dir, Box::new(project), plan)
        });
    }

    pub fn plan_read(&mut self, dir: &Path, project: &Project, plan: Result<Plan, String>) {
        if let Some(Dialog::Tool(Form::Project(p))) = &mut self.dialog {
            // Só vale para o que está escolhido agora.
            if p.dir == dir && (p.project.game, &p.project.output, &p.project.base) == (project.game, &project.output, &project.base) {
                p.plan = Some(plan);
            }
        }
    }

    fn project_form(&mut self, ui: &mut egui::Ui, p: &mut ProjectForm) -> (bool, Then) {
        let (mut keep, mut then) = (true, None);
        ui.heading(tr("Projeto de mod", "Mod project"));
        ui.label(muted(tr("Uma pasta com os arquivos do mod vira os pacotes prontos de uma vez.", "A folder with the mod's files becomes the finished packages in one go.")));
        ui.add_space(4.0);
        let chosen = !p.dir.as_os_str().is_empty();
        let mut again = false;
        egui::Grid::new("projeto").num_columns(2).spacing([14.0, 8.0]).show(ui, |ui| {
            ui.label(tr("Pasta do projeto", "Project folder"));
            if folder_row(ui, &p.dir, tr("Escolha a pasta em que ficam os arquivos do mod", "Choose the folder with the mod's files")) {
                let from = if chosen { p.dir.clone() } else { self.disk_folder() };
                then = do_it(move |s| s.choose_folder(Slot::Project, tr("Pasta do projeto", "Project folder"), from));
            }
            ui.end_row();
            if !chosen {
                return;
            }
            ui.label(tr("Jogo", "Game"));
            again |= choice(ui, "jogo_projeto", &mut p.project.game, &GAMES);
            ui.end_row();
            ui.label(tr("Nome dos pacotes", "Package name"));
            ui.add(egui::TextEdit::singleline(&mut p.project.name).hint_text("mod").desired_width(260.0));
            ui.end_row();
            ui.label(tr("Destino", "Destination"));
            if folder_row(ui, &p.project.output, "") {
                let from = p.dir.clone();
                then = do_it(move |s| s.choose_folder(Slot::Output, tr("Pasta dos pacotes prontos", "Folder for the finished packages"), from));
            }
            ui.end_row();
            ui.label(tr("Completar um mod", "Add to a mod")).on_hover_text(tr("Opcional: os pacotes prontos levam também tudo o que esse mod já tem. Ele não é mudado.", "Optional: the finished packages also carry everything that mod already has. It is not changed."));
            ui.horizontal(|ui| {
                if p.project.base.is_some() && ui.button("✕").on_hover_text(tr("Não usar nenhum mod", "Use no mod")).clicked() {
                    p.project.base = None;
                    again = true;
                }
                if folder_row(ui, p.project.base.as_deref().unwrap_or(Path::new("")), tr("Opcional: a pasta de um mod pronto", "Optional: the folder of a finished mod")) {
                    let from = p.project.base.clone().unwrap_or_else(|| self.disk_folder());
                    then = do_it(move |s| s.choose_folder(Slot::Base, tr("Mod que o projeto completa", "Mod the project adds to"), from));
                }
            });
            ui.end_row();
        });
        let mut ready = false;
        if chosen {
            ui.separator();
            match &p.plan {
                None => {
                    ui.horizontal(|ui| {
                        ui.spinner();
                        ui.label(muted(tr("Lendo a pasta…", "Reading the folder…")));
                    });
                }
                Some(Err(e)) => red(ui, e),
                Some(Ok(plan)) => {
                    ready = !plan.is_empty();
                    let kinds: Vec<String> = project::kinds(plan).iter().map(|(ext, n)| if ext.is_empty() { t!("{n} sem extensão", "{n} without extension") } else { format!("{n} .{ext}") }).collect();
                    ui.horizontal_wrapped(|ui| {
                        ui.label(if ready { t!("Na pasta: {}", "In the folder: {}", kinds.join(", ")) } else { tr("A pasta ainda não tem arquivos do mod.", "The folder has no mod files yet.").to_owned() });
                        again |= ui.button(tr("Ler de novo", "Read again")).clicked();
                    });
                    if let Some(left) = plan.left_out() {
                        ui.label(muted(left).small());
                    }
                    if !plan.new.is_empty() {
                        ui.horizontal(|ui| {
                            ui.label(t!("Sons novos: {}", "New sounds: {}", plan.new.len()));
                            if ui.button(tr("Escolher como tocam…", "Choose how they play…")).clicked() {
                                keep = false;
                                let form = ProjectForm { dir: p.dir.clone(), project: p.project.clone(), plan: Some(Ok(plan.clone())) };
                                then = do_it(move |s| s.project_sounds(form));
                            }
                        });
                    }
                }
            }
            let place = match p.project.game {
                Game::BlackOps2 => tr("Todo áudio vira um som novo, com o nome do arquivo.", "Every audio file becomes a new sound, named after the file.").to_owned(),
                _ => t!("Áudios novos ficam na pasta {}. Os da pasta sound trocam os do jogo.", "New sounds go in the {} folder. Those in the sound folder replace the game's.", tr(NEW_SOUNDS[0], NEW_SOUNDS[1])),
            };
            let paths = tr("Guarde cada arquivo no caminho que ele tem no jogo, como scripts/meu.gsc e images/foto.png.", "Keep each file at the path it has in the game, like scripts/mine.gsc and images/photo.png.");
            ui.label(muted(format!("{paths} {place}")).small());
            if let Err(e) = project::package_name(&p.project.name) {
                ready = false;
                if !p.project.name.is_empty() {
                    red(ui, e.to_string());
                }
            }
        }
        ui.add_space(6.0);
        ui.horizontal(|ui| {
            if ui.add_enabled(ready, theme::primary(tr("Montar", "Build"))).clicked() {
                keep = false;
                let work = Work::Build(p.dir.clone(), Box::new(p.project.clone()));
                then = do_it(move |s| s.run(Task::Tool(work)));
            }
            if chosen && ui.button(tr("Abrir a pasta", "Open the folder")).clicked() {
                let _ = std::process::Command::new("explorer.exe").arg(&p.dir).spawn();
            }
            keep &= !ui.button(tr("Fechar", "Close")).clicked();
        });
        if again && keep {
            then = do_it(|s| s.read_plan());
        }
        (keep, then)
    }

    // ---- nomes ----

    /// F2: muda o nome do item escolhido.
    pub fn rename_item(&mut self) {
        if self.edit_off() || self.job.is_some() || self.loading.is_some() {
            return;
        }
        let chosen: Vec<_> = self.rows.iter().filter(|r| self.selected.contains(&r.path)).cloned().collect();
        let [row] = &chosen[..] else {
            self.status = tr("Escolha um item de cada vez para mudar o nome.", "Choose one item at a time to rename.").into();
            return;
        };
        if !self.editable() {
            self.status = tr("Este formato só pode ser lido.", "This format can only be read.").into();
        } else if self.doc.is_none() && row.kind == Kind::Package {
            self.rename_file(PathBuf::from(&row.path));
        } else {
            let name = row.path.rsplit(['/', '\\']).next().unwrap_or(&row.path).to_owned();
            self.dialog = Some(Dialog::Tool(Form::Item(ItemName { path: row.path.clone(), name, fresh: true })));
        }
    }

    pub fn rename_opened(&mut self) {
        if let Some(path) = self.doc.as_ref().map(|d| d.path.clone()) {
            self.rename_file(path);
        }
    }

    fn rename_file(&mut self, path: PathBuf) {
        let name = path.file_stem().unwrap_or_default().to_string_lossy().into_owned();
        let others = companions(&path).into_iter().map(|p| (p, true)).collect();
        self.dialog = Some(Dialog::Tool(Form::Package(PackageName { path, name, others, fresh: true })));
    }

    /// O campo do nome, com a parte antes da extensão já selecionada.
    fn name_field(ui: &mut egui::Ui, name: &mut String, fresh: &mut bool, suffix: &str) -> bool {
        let mut enter = false;
        ui.horizontal(|ui| {
            ui.label(tr("Nome", "Name"));
            let mut out = egui::TextEdit::singleline(name).suffix(RichText::new(suffix).color(theme::now().muted)).desired_width(f32::INFINITY).show(ui);
            let r = &out.response.response;
            enter = r.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
            if !r.has_focus() && !enter {
                r.request_focus();
            }
            if std::mem::take(fresh) {
                let stem = name.rfind('.').filter(|&i| i > 0).map_or(name.chars().count(), |i| name[..i].chars().count());
                let range = egui::text::CCursorRange::two(egui::text::CCursor::new(0), egui::text::CCursor::new(stem));
                out.state.cursor.set_char_range(Some(range));
                out.state.store(ui.ctx(), r.id);
            }
        });
        enter
    }

    fn item_form(&mut self, ui: &mut egui::Ui, n: &mut ItemName) -> (bool, Then) {
        let (mut keep, mut then) = (true, None);
        let split = n.path.rfind(['/', '\\']).map_or(0, |i| i + 1);
        let (dir, old) = n.path.split_at(split);
        ui.heading(tr("Mudar o nome", "Rename"));
        ui.add(egui::Label::new(muted(old)).truncate()).on_hover_text(&n.path);
        let enter = Self::name_field(ui, &mut n.name, &mut n.fresh, "");
        let new = n.name.trim();
        let to = format!("{dir}{new}");
        let bad = |c: char| c.is_control() || r#"<>:"|?*/\"#.contains(c);
        let there = |p: &str| match &self.doc {
            Some(d) => d.listing.entries.iter().any(|e| e.path.eq_ignore_ascii_case(p) || e.path.get(..p.len() + 1).is_some_and(|x| x.to_lowercase() == format!("{}/", p.to_lowercase()))),
            None => Path::new(p).exists(),
        };
        let why = if dir.is_empty() && self.fast_file() {
            Some(tr("Num .ff, a primeira pasta é o tipo do item. Ela não pode mudar.", "In a .ff, the first folder is the type of the item. It cannot change."))
        } else if new.is_empty() || new == old {
            Some("")
        } else if new.contains(bad) || new.ends_with('.') || new == ".." {
            Some(tr("Este nome tem uma letra que não pode ser usada.", "This name has a character that cannot be used."))
        } else if !new.eq_ignore_ascii_case(old) && there(&to) {
            Some(tr("Já existe um item com este nome aqui.", "There is already an item with this name here."))
        } else {
            None
        };
        match why {
            Some(w) if !w.is_empty() => red(ui, w),
            _ if self.doc.is_some() => {
                ui.label(muted(tr("O que cita este item pelo nome antigo, como um script ou uma tabela, precisa ser mudado também.", "Anything that mentions this item by its old name, such as a script or a table, has to be changed as well.")));
            }
            _ => {}
        }
        ui.add_space(6.0);
        ui.horizontal(|ui| {
            if (ui.add_enabled(why.is_none(), theme::primary(tr("Mudar", "Rename"))).clicked() || enter) && why.is_none() {
                keep = false;
                let from = n.path.clone();
                then = do_it(move |s| s.rename_now(from, to));
            }
            keep &= !ui.button(tr("Cancelar", "Cancel")).clicked();
        });
        (keep, then)
    }

    fn rename_now(&mut self, from: String, to: String) {
        let what = counted(&[from.clone()]);
        if let Some(d) = &self.doc {
            let mut e = Edit::new(Act::Rename, what, &d.path);
            e.change = Some(ChangeOptions { archive: d.path.clone(), rename: vec![(from, to)], password: d.password.clone(), ..Default::default() });
            return self.warn(e);
        }
        let mut e = Edit::new(Act::Rename, what, &self.folder);
        e.rename = Some((from.into(), to.into()));
        self.run(Task::Edit(Box::new(e)));
    }

    fn package_form(&mut self, ui: &mut egui::Ui, n: &mut PackageName) -> (bool, Then) {
        let (mut keep, mut then) = (true, None);
        let ext = |p: &Path| p.extension().map(|e| format!(".{}", e.to_string_lossy())).unwrap_or_default();
        ui.heading(tr("Mudar o nome do pacote", "Rename the package"));
        ui.add(egui::Label::new(muted(file_name(&n.path))).truncate()).on_hover_text(n.path.display().to_string());
        let enter = Self::name_field(ui, &mut n.name, &mut n.fresh, &ext(&n.path));
        for (p, on) in &mut n.others {
            ui.checkbox(on, t!("Mudar também {}", "Also rename {}", file_name(p)));
        }
        let all: Vec<PathBuf> = std::iter::once(&n.path).chain(n.others.iter().filter(|o| o.1).map(|o| &o.0)).cloned().collect();
        let old = n.path.file_stem().unwrap_or_default().to_string_lossy();
        let new = n.name.trim().to_owned();
        let bad = |c: char| c.is_control() || r#"<>:"|?*/\"#.contains(c);
        let ff = all.iter().any(|p| ext(p).eq_ignore_ascii_case(".ff"));
        let why = if new.is_empty() || new == old {
            Some(String::new())
        } else if let Some(p) = all.iter().find(|p| pending::version(p).is_some()) {
            Some(t!("Aplique ou descarte antes as alterações de {}.", "Apply or discard the changes in {} first.", file_name(p)))
        } else if let Some(e) = if ff { project::package_name(&new).err() } else { None } {
            Some(e.to_string())
        } else if new.contains(bad) || new.ends_with('.') {
            Some(tr("Este nome tem uma letra que não pode ser usada.", "This name has a character that cannot be used.").to_owned())
        } else {
            let there = all.iter().map(|p| p.with_file_name(format!("{new}{}", ext(p)))).find(|p| p.exists() && !new.eq_ignore_ascii_case(&old));
            there.map(|p| t!("Já existe um arquivo chamado {}.", "There is already a file named {}.", file_name(&p)))
        };
        match &why {
            Some(w) if !w.is_empty() => red(ui, w),
            _ => {
                ui.label(muted(tr("O nome muda no disco na hora, sem passar por Aplicar alterações. Para voltar, mude o nome de novo.", "The name changes on the disk right away, without Apply changes. To go back, rename it again.")));
            }
        }
        ui.add_space(6.0);
        ui.horizontal(|ui| {
            if (ui.add_enabled(why.is_none(), theme::primary(tr("Mudar", "Rename"))).clicked() || enter) && why.is_none() {
                keep = false;
                then = do_it(move |s| s.run(Task::Tool(Work::Rename(all, new))));
            }
            keep &= !ui.button(tr("Cancelar", "Cancel")).clicked();
        });
        (keep, then)
    }

    /// Um trabalho destas janelas deu certo.
    pub fn tool_done(&mut self, work: &Work, made: Vec<PathBuf>, moved: Vec<(PathBuf, PathBuf)>, text: String) {
        match work {
            Work::Blank(path, _) => {
                self.cfg.edit_mode = true;
                self.cfg.save();
                self.open(path.clone());
                self.say_after(text);
            }
            Work::Build(..) => {
                self.text_outdated(&made);
                let Some(first) = made.first() else { return };
                if let Some(dir) = first.parent() {
                    self.browse_to(dir.to_path_buf(), first);
                    self.say_after(text);
                }
            }
            Work::Rename(..) => {
                for (from, to) in &moved {
                    self.history.gone(from);
                    self.tabs.all.iter_mut().filter(|e| e.file == *from).for_each(|e| e.file.clone_from(to));
                    self.cfg.recent.iter_mut().filter(|p| *p == from).for_each(|p| p.clone_from(to));
                }
                self.cfg.save();
                let Some((from, to)) = moved.first() else { return };
                match &self.doc {
                    Some(d) if d.path == *from => self.open_with(to.clone(), d.password.clone()),
                    _ => self.browse_to(to.parent().unwrap_or(to).to_path_buf(), to),
                }
                self.say_after(text);
            }
        }
    }

    // ---- sons novos ----

    /// Escolher no disco os áudios que viram sons do .ff aberto.
    pub fn pick_sounds(&mut self) {
        if self.edit_off() {
            return;
        }
        self.pick(move || {
            let d = rfd::FileDialog::new().set_title(tr("Áudios que viram sons novos", "Audio files that become new sounds"));
            let files = d.add_filter(tr("Áudio", "Audio"), &["wav", "mp3", "flac", "ogg", "oga", "m4a", "aac", "wma", "xwma", "aif", "aiff"]).pick_files()?;
            Some(Msg::Picked(Some(Pick::Sounds(files))))
        });
    }

    /// Dos arquivos que entram num .ff, os áudios que ainda não são sons dele. Uma pasta só de áudios conta como eles.
    pub fn new_audio(&self, inputs: &[PathBuf]) -> (Vec<PathBuf>, Vec<PathBuf>) {
        let Some(d) = self.doc.as_ref().filter(|_| self.fast_file()) else { return (Vec::new(), inputs.to_vec()) };
        let stem = |p: &str| p.rsplit('/').next().unwrap_or(p).split('.').next().unwrap_or_default().to_lowercase();
        let inside: HashSet<String> = d.listing.entries.iter().filter(|e| e.method.as_deref() == Some("Som embutido")).map(|e| stem(&e.path)).collect();
        let (mut new, mut rest) = (Vec::new(), Vec::new());
        for p in inputs {
            let files = if p.is_dir() { only_audio(p) } else { Some(vec![p.clone()]).filter(|_| sounds::is_audio(p)) };
            let Some(files) = files else {
                rest.push(p.clone());
                continue;
            };
            let (old, fresh): (Vec<_>, Vec<_>) = files.into_iter().partition(|f| inside.contains(&stem(&file_name(f))));
            rest.extend(old);
            new.extend(fresh);
        }
        (new, rest)
    }

    /// Lê os áudios e abre a janela em que a pessoa escolhe como cada um toca.
    pub fn sounds_from(&mut self, files: Vec<PathBuf>) {
        let Some(d) = self.doc.as_ref().filter(|_| !files.is_empty()) else { return };
        let archive = d.path.clone();
        self.start(tr("Lendo os áudios", "Reading the audio files").into(), move |tracker, cancel| {
            let read = || -> Result<NewSounds, RustyRarError> {
                let game = suggest::game_of(&archive).unwrap_or(Game::BlackOps2);
                let mut rows = Vec::new();
                for (i, f) in files.iter().enumerate() {
                    cancel.check()?;
                    tracker.set_current_file(file_name(f));
                    let (sound, seconds) = NewSound::of(f)?;
                    rows.push(RowSound { sound, seconds, key: String::new() });
                    tracker.fraction(i as u64 + 1, files.len() as u64 + 1);
                }
                let taken = sounds::list(&archive)?.into_iter().map(|s| (s.name.to_lowercase(), sounds::made_here(&s))).collect();
                Ok(NewSounds { game, archive, rows, taken, project: None })
            };
            Msg::Audio(read().map(Box::new))
        });
    }

    /// A mesma janela, para os sons de um projeto.
    fn project_sounds(&mut self, form: ProjectForm) {
        self.start(tr("Lendo os áudios", "Reading the audio files").into(), move |_, _| {
            let Some(Ok(plan)) = &form.plan else { return Msg::Audio(Err(RustyRarError::Cancelled)) };
            let rows = form.project.new_sounds(plan).and_then(|all| {
                all.into_iter().map(|(key, sound)| Ok(RowSound { seconds: NewSound::of(&sound.file)?.1, sound, key })).collect::<Result<Vec<_>, RustyRarError>>()
            });
            Msg::Audio(rows.map(|rows| Box::new(NewSounds { game: form.project.game, archive: PathBuf::new(), rows, taken: HashMap::new(), project: Some(Box::new(form)) })))
        });
    }

    fn sounds_form(&mut self, ui: &mut egui::Ui, n: &mut NewSounds) -> (bool, Then) {
        let (mut keep, mut then) = (true, None);
        let count = n.rows.len();
        ui.heading(if count == 1 { tr("Som novo", "New sound").to_owned() } else { t!("{count} sons novos", "{count} new sounds") });
        let place = if n.project.is_some() { tr("no projeto", "in the project").to_owned() } else { t!("em {}", "in {}", file_name(&n.archive)) };
        ui.label(muted(t!("O nome é o que os scripts usam para tocar o som. Ele fica {place}.", "The name is what scripts use to play the sound. It goes {place}.")));
        ui.add_space(4.0);
        let bo2 = n.game == Game::BlackOps2;
        let most = ui.ctx().content_rect().height() - 330.0;
        let mut gone = None;
        egui::ScrollArea::vertical().max_height(most.max(90.0)).show(ui, |ui| {
            egui::Grid::new("sons_novos").num_columns(9).striped(true).spacing([10.0, 6.0]).show(ui, |ui| {
                let titles = [
                    (tr("Arquivo", "File"), ""),
                    (tr("Nome no jogo", "Name in the game"), ""),
                    (tr("Onde toca", "Where it plays"), tr("3D sai de um lugar do mapa e some com a distância. 2D toca igual em todo lugar, como uma música.", "3D comes from a place in the map and fades with distance. 2D plays the same everywhere, like music.")),
                    (tr("Fica", "Stays"), tr("Na memória, para sons curtos. No disco, para sons longos, que são lidos enquanto tocam.", "In memory, for short sounds. On the disk, for long sounds, which are read as they play.")),
                    ("Volume", tr("Em 100%, o som toca como está no arquivo. Acima disso, o áudio é amplificado, até 400%.", "At 100%, the sound plays as it is in the file. Above that, the audio is amplified, up to 400%.")),
                    (tr("Cheio até", "Full up to"), tr("Até esta distância, o som é ouvido no volume cheio.", "Up to this distance, the sound is heard at full volume.")),
                    (tr("Some em", "Gone at"), tr("A partir desta distância, o som não é mais ouvido.", "From this distance on, the sound is no longer heard.")),
                    (tr("Repete", "Loops"), tr("O som recomeça até um script parar.", "The sound restarts until a script stops it.")),
                    ("", ""),
                ];
                for (i, (title, tip)) in titles.into_iter().enumerate() {
                    if i == 3 && !bo2 {
                        continue;
                    }
                    let r = ui.label(muted(title).small());
                    if !tip.is_empty() {
                        r.on_hover_text(tip);
                    }
                }
                ui.end_row();
                for (i, row) in n.rows.iter_mut().enumerate() {
                    let s = &mut row.sound;
                    ui.allocate_ui_with_layout(vec2(150.0, 24.0), Layout::left_to_right(Align::Center), |ui| {
                        ui.set_min_width(150.0);
                        let name = format!("{} · {}", seconds(row.seconds), file_name(&s.file));
                        ui.add(egui::Label::new(&name).truncate()).on_hover_text(s.file.display().to_string());
                    });
                    let wrong = sounds::check_name(&s.name).is_err() || n.taken.get(&s.name.to_lowercase()) == Some(&false);
                    let mut field = egui::TextEdit::singleline(&mut s.name).id_salt(("nome_som", i));
                    if wrong {
                        field = field.text_color(theme::now().danger);
                    }
                    ui.add_sized([210.0, 26.0], field);
                    small_choice(ui, ("lugar", i), &mut s.play.placed, &[(true, "3D"), (false, "2D")]);
                    if bo2 {
                        small_choice(ui, ("fica", i), &mut s.streamed, &[(false, tr("Memória", "Memory")), (true, tr("Disco", "Disk"))]);
                    }
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 3.0;
                        volume_field(ui, &mut s.play.volume);
                        if let Some(v) = volume_steps(ui, s.play.volume) {
                            s.play.volume = v;
                        }
                    });
                    ui.add_enabled(s.play.placed, egui::DragValue::new(&mut s.play.near).range(0.0..=60000.0).speed(10.0).max_decimals(0));
                    let least = s.play.near + 1.0;
                    ui.add_enabled(s.play.placed, egui::DragValue::new(&mut s.play.far).range(least..=65000.0).speed(10.0).max_decimals(0));
                    ui.checkbox(&mut s.play.looping, "");
                    if n.project.is_none() && count > 1 && ui.button("✕").on_hover_text(tr("Tirar da lista", "Remove from the list")).clicked() {
                        gone = Some(i);
                    }
                    ui.end_row();
                }
            });
        });
        if let Some(i) = gone {
            n.rows.remove(i);
        }
        let mut why = None;
        for r in &n.rows {
            if let Err(e) = sounds::check_name(&r.sound.name) {
                why = Some(e.to_string());
            } else if n.taken.get(&r.sound.name.to_lowercase()) == Some(&false) {
                why = Some(t!("Este pacote já tem um som chamado {}. Escolha outro nome.", "This package already has a sound named {}. Choose another name.", r.sound.name));
            }
            if why.is_some() {
                break;
            }
        }
        let mut names: Vec<String> = n.rows.iter().map(|r| r.sound.name.to_lowercase()).collect();
        names.sort_unstable();
        let twin = names.windows(2).find(|w| w[0] == w[1]).map(|w| w[0].clone());
        let old = names.iter().find(|x| n.taken.get(*x) == Some(&true));
        if let Some(why) = &why {
            red(ui, why);
        } else if let Some(name) = twin {
            ui.label(muted(t!("Mais de um áudio com o nome {name}: o jogo sorteia um deles a cada vez.", "More than one audio file named {name}: the game picks one of them each time.")));
        } else if let Some(name) = old {
            ui.label(muted(t!("O som {name}, que já foi criado antes, será trocado.", "The sound {name}, created before, will be replaced.")));
        }
        let example = n.rows.first().map_or("som", |r| r.sound.name.as_str());
        let code = match n.rows.first().map(|r| (r.sound.play.placed, r.sound.play.looping)) {
            Some((true, true)) => format!("ent playloopsound( \"{example}\" );"),
            Some((true, false)) => format!("ent playsound( \"{example}\" );"),
            _ => format!("player playlocalsound( \"{example}\" );"),
        };
        ui.horizontal(|ui| {
            ui.label(muted(tr("Num script:", "In a script:")));
            ui.add(egui::Label::new(RichText::new(&code).monospace()).selectable(true));
        });
        ui.add_space(6.0);
        let mut done = false;
        ui.horizontal(|ui| {
            let word = if n.project.is_some() { tr("Guardar", "Save") } else { tr("Adicionar", "Add") };
            done = ui.add_enabled(why.is_none() && !n.rows.is_empty(), theme::primary(word)).clicked();
            if count > 1 && ui.button(tr("Usar as escolhas do primeiro em todos", "Use the first one's choices for all")).clicked() {
                let first = n.rows[0].sound.clone();
                for r in &mut n.rows[1..] {
                    (r.sound.play, r.sound.streamed) = (first.play.clone(), first.streamed);
                }
            }
            if ui.button(tr("Cancelar", "Cancel")).clicked() {
                keep = false;
                if let Some(p) = n.project.take() {
                    then = do_it(move |s| s.dialog = Some(Dialog::Tool(Form::Project(p))));
                }
            }
        });
        if done {
            keep = false;
            let rows = std::mem::take(&mut n.rows);
            if let Some(mut p) = n.project.take() {
                p.project.sounds = rows.into_iter().map(|r| (r.key, Voice { name: r.sound.name, streamed: r.sound.streamed, play: r.sound.play })).collect();
                then = do_it(move |s| {
                    let saved = p.project.save(&p.dir);
                    s.dialog = Some(match saved {
                        Ok(()) => Dialog::Tool(Form::Project(p)),
                        Err(e) => Dialog::Error(crate::app::sentence(&e.to_string())),
                    });
                });
            } else {
                let names: Vec<String> = rows.iter().map(|r| r.sound.name.clone()).collect();
                let mut e = Edit::new(Act::Sound, if names.len() == 1 { names[0].clone() } else { t!("{} sons", "{} sounds", names.len()) }, &n.archive);
                let password = self.doc.as_ref().and_then(|d| d.password.clone());
                e.change = Some(ChangeOptions { archive: n.archive.clone(), sounds: rows.into_iter().map(|r| r.sound).collect(), password, ..Default::default() });
                then = do_it(move |s| s.warn(e));
            }
        }
        (keep, then)
    }

    /// Desenha a janela de uma ferramenta. Devolve se ela continua aberta e o que fazer depois.
    pub fn tool_form(&mut self, ui: &mut egui::Ui, form: &mut Form) -> (bool, Then) {
        // Com a altura dos botões, os rótulos ficam no meio da linha.
        ui.spacing_mut().interact_size.y = 28.0;
        match form {
            Form::Blank(b) => self.blank_form(ui, b),
            Form::Project(p) => self.project_form(ui, p),
            Form::Item(n) => self.item_form(ui, n),
            Form::Package(n) => self.package_form(ui, n),
            Form::Sounds(n) => self.sounds_form(ui, n),
            Form::Model(f) => self.model_form(ui, f),
            Form::Choose(c) => self.choose_form(ui, c),
            Form::Motion(f) => self.motion_form(ui, f),
        }
    }
}

impl Form {
    /// A pasta do projeto ainda está sendo lida.
    pub fn busy(&self) -> bool {
        matches!(self, Self::Project(p) if p.plan.is_none() && !p.dir.as_os_str().is_empty())
    }

    pub fn width(&self) -> f32 {
        match self {
            Self::Project(_) => 600.0,
            Self::Sounds(_) => 920.0,
            Self::Model(_) => 560.0,
            _ => 440.0,
        }
    }
}

/// Os áudios de uma pasta que só tem áudios.
fn only_audio(dir: &Path) -> Option<Vec<PathBuf>> {
    let mut out = Vec::new();
    let mut names: Vec<PathBuf> = std::fs::read_dir(dir).ok()?.flatten().map(|e| e.path()).collect();
    names.sort();
    for p in names {
        if p.is_dir() {
            out.extend(only_audio(&p)?);
        } else if sounds::is_audio(&p) {
            out.push(p);
        } else if !matches!(file_name(&p).to_lowercase().as_str(), "desktop.ini" | "thumbs.db") {
            return None;
        }
    }
    (!out.is_empty()).then_some(out)
}

pub fn small_choice<T: PartialEq + Copy>(ui: &mut egui::Ui, id: impl std::hash::Hash + std::fmt::Debug, value: &mut T, names: &[(T, &str)]) -> bool {
    let before = *value;
    let now = names.iter().find(|n| n.0 == before).map_or("", |n| n.1);
    egui::ComboBox::from_id_salt(id).width(64.0).selected_text(now).show_ui(ui, |ui| {
        for (v, name) in names {
            ui.selectable_value(value, *v, *name);
        }
    });
    *value != before
}

/// Os degraus dos botões de volume, em porcentagem.
const STEPS: [f32; 11] = [10.0, 25.0, 50.0, 75.0, 100.0, 125.0, 150.0, 200.0, 250.0, 300.0, 400.0];

/// Os botões que deixam um som mais baixo ou mais alto. Devolve o volume novo.
pub fn volume_steps(ui: &mut egui::Ui, volume: f32) -> Option<f32> {
    let now = volume * 100.0;
    let mut to = None;
    // Muitos sons do jogo tocam abaixo de 10%. Ali, um degrau inteiro seria demais.
    let low = |v: f32| (v * 10.0).round().max(1.0) / 10.0;
    let down = if now <= 10.0 { (now > 0.1).then(|| low(now / 1.5)) } else { STEPS.iter().rev().copied().find(|&s| s < now - 0.5) };
    let up = if now > 0.05 && now < 6.5 { Some(low((now * 1.5).max(now + 0.1))) } else { STEPS.iter().copied().find(|&s| s > now + 0.5) };
    for (icon, name, next) in [("🔉", tr("Mais baixo", "Quieter"), down), ("🔊", tr("Mais alto", "Louder"), up)] {
        let r = ui.add_enabled(next.is_some(), egui::Button::new(icon)).on_hover_text(name);
        r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, name));
        if r.clicked() {
            to = next.map(|s| s / 100.0);
        }
    }
    to
}

/// O volume, de 0 a 4, mostrado em porcentagem. Acima de 1, o próprio áudio é amplificado.
pub fn volume_field(ui: &mut egui::Ui, volume: &mut f32) -> bool {
    let mut shown = (*volume * 1000.0).round() / 10.0;
    let changed = ui.add(egui::DragValue::new(&mut shown).range(0.0..=400.0).speed(0.5).max_decimals(1).custom_formatter(|v, _| decimal(format!("{}", (v * 10.0).round() / 10.0))).custom_parser(|s| s.trim().trim_end_matches('%').replace(',', ".").parse().ok()).suffix("%")).changed();
    if changed {
        *volume = shown / 100.0;
    }
    changed
}
