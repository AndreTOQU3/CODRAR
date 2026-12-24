//! Uma animação tocando na prévia, e a janela que muda como ela é ou troca o movimento dela.
use crate::app::{App, Dialog, Msg, Pick, View, decimal, file_name};
use crate::edit::{Act, Edit, Write};
use crate::solid::{game_of, lacking, stage};
use crate::theme;
use crate::tools::Form;
use crate::views::muted;
use eframe::egui::{self, vec2};
use rustyrar_core::cod::anim::Anim;
use rustyrar_core::cod::fastfile::Game;
use rustyrar_core::cod::mesh::{Look, Mode, draw};
use rustyrar_core::cod::{lang::tr, t};
use rustyrar_core::scene::{Cast, Show};
use rustyrar_core::*;
use std::collections::HashSet;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::path::{Path, PathBuf};
use std::sync::Arc;

/// Em que ponto está a animação da prévia.
pub struct Play {
    pub frame: f32,
    pub on: bool,
    pub speed: f32,
    /// O personagem anda, em vez de ficar no lugar.
    pub walk: bool,
}

impl Default for Play {
    fn default() -> Self {
        Self { frame: 0.0, on: true, speed: 1.0, walk: false }
    }
}

pub enum Ask {
    Picture,
    Glb,
    Edit,
    Cast(Cast),
    House,
    /// Volta aos modelos que o CODRAR escolhe.
    Auto,
    Folder(Game),
}

/// Uma lista de modelos que pode ser longa.
fn models(ui: &mut egui::Ui, id: &str, now: &str, all: &[String], none: bool) -> Option<String> {
    let mut out = None;
    let nothing = tr("Nada", "Nothing");
    egui::ComboBox::from_id_salt(id).width(230.0).truncate().selected_text(if now.is_empty() { nothing } else { now }).show_ui(ui, |ui| {
        if none && ui.selectable_label(now.is_empty(), nothing).clicked() {
            out = Some(String::new());
        }
        for m in all {
            if ui.selectable_label(m == now, m).clicked() {
                out = Some(m.clone());
            }
        }
    });
    out.filter(|m| m != now)
}

fn seconds(a: &Anim) -> String {
    decimal(format!("{:.2}", a.seconds()))
}

pub fn pane(ui: &mut egui::Ui, v: &mut View, show: &Arc<Show>) -> Option<Ask> {
    let mut ask = None;
    let a = &show.anim;
    let turns = if a.looped { tr("repete", "loops") } else { tr("toca uma vez", "plays once") };
    ui.label(muted(t!("{} quadros · {} por segundo · {} s · {turns}", "{} frames · {} per second · {} s · {turns}", a.last, a.rate, seconds(a))));
    let names = a.notes.iter().map(|(n, f)| format!("{f}  {n}")).collect::<Vec<_>>().join("\n");
    let notes = match a.notes.len() {
        0 => String::new(),
        1 => tr(" · 1 aviso", " · 1 note").into(),
        n => t!(" · {n} avisos", " · {n} notes"),
    };
    let line = ui.label(muted(match a.tracks.len() {
        1 => t!("1 osso{notes}", "1 bone{notes}"),
        n => t!("{n} ossos{notes}", "{n} bones{notes}"),
    }));
    if !names.is_empty() {
        line.on_hover_text(t!("Quadro e nome dos avisos que a animação manda para os sons, efeitos e scripts:\n{names}", "Frame and name of the notes the animation sends to sounds, effects and scripts:\n{names}"));
    }
    ui.horizontal_wrapped(|ui| {
        if show.scene.is_some() && ui.button(tr("Salvar em .glb", "Save as .glb")).on_hover_text(tr("O modelo com a animação, para abrir no Blender", "The model with the animation, to open in Blender")).clicked() {
            ask = Some(Ask::Glb);
        }
        if ui.button(tr("Mudar…", "Change…")).on_hover_text(tr("Troca o movimento por um do Blender, muda a velocidade ou cria outra animação", "Swaps the movement for one from Blender, changes the speed or creates another animation")).clicked() {
            ask = Some(Ask::Edit);
        }
        if show.scene.is_some() && ui.button(tr("Salvar imagem", "Save picture")).clicked() {
            ask = Some(Ask::Picture);
        }
    });
    let place = show.house.as_deref().map(|h| t!("Modelos de {}", "Models from {}", file_name(h)));
    if let Some(scene) = &show.scene {
        egui::Grid::new("elenco").num_columns(2).spacing([8.0, 4.0]).show(ui, |ui| {
            ui.label(muted(if show.first_person { tr("Mãos", "Hands") } else { tr("Modelo", "Model") }));
            if let Some(body) = models(ui, "corpo", &show.cast.body, &show.bodies, false) {
                ask = Some(Ask::Cast(Cast { body, ..show.cast.clone() }));
            }
            ui.end_row();
            if !show.held.is_empty() {
                ui.label(muted(tr("Na mão", "Held")));
                if let Some(m) = models(ui, "na_mao", show.cast.held.as_deref().unwrap_or_default(), &show.held, true) {
                    ask = Some(Ask::Cast(Cast { held: Some(m).filter(|m| !m.is_empty()), ..show.cast.clone() }));
                }
                ui.end_row();
            }
            if show.first_person {
                ui.label(muted(tr("Vista", "View")));
                ui.horizontal(|ui| {
                    for (eyes, name) in [(true, tr("Do jogador", "Player's")), (false, tr("De fora", "From outside"))] {
                        if ui.selectable_label(v.look.eyes == eyes, name).clicked() {
                            v.look = Look { mode: v.look.mode, eyes, ..Look::default() };
                        }
                    }
                });
                ui.end_row();
            }
        });
        ui.horizontal_wrapped(|ui| {
            if ui.button(tr("Modelos de outro .ff…", "Models from another .ff…")).clicked() {
                ask = Some(Ask::House);
            }
            if v.house.is_some() && ui.button(tr("Automático", "Automatic")).clicked() {
                ask = Some(Ask::Auto);
            }
            if let Some(p) = &place {
                ui.label(muted(p).small());
            }
        });
        if !show.fits {
            ui.label(muted(tr("Este modelo não tem a maior parte dos ossos da animação.", "This model lacks most of the bones of the animation.")).small());
        }
        ui.horizontal_wrapped(|ui| {
            for (m, name) in [(Mode::Texture, tr("Textura", "Texture")), (Mode::Solid, tr("Forma", "Shape")), (Mode::Lines, tr("Linhas", "Lines"))] {
                if ui.selectable_label(v.look.mode == m, name).clicked() {
                    v.look.mode = m;
                }
            }
            if a.path.is_some() {
                ui.separator();
                ui.checkbox(&mut v.play.walk, tr("Andar", "Walk")).on_hover_text(tr("Mostra o personagem saindo do lugar, como o jogo faz", "Shows the character moving from its place, as the game does"));
            }
        });
        lacking(ui, scene);
    } else {
        ui.add_space(6.0);
        ui.label(muted(place.map_or_else(|| tr("Nenhum modelo deste pacote tem os ossos desta animação.", "No model in this package has the bones of this animation.").to_owned(), |p| t!("{p}: nenhum tem os ossos desta animação.", "{p}: none has the bones of this animation."))));
        ui.horizontal(|ui| {
            if ui.button(tr("Modelos de outro .ff…", "Models from another .ff…")).clicked() {
                ask = Some(Ask::House);
            }
            if v.house.is_some() && ui.button(tr("Automático", "Automatic")).clicked() {
                ask = Some(Ask::Auto);
            }
        });
    }
    if let (false, Some(game)) = (show.fits, game_of(&v.request.0).filter(|&g| games::root(g).is_none() && games::of(&v.request.0).is_none())) {
        if ui.button(tr("Escolher a pasta do jogo…", "Choose the game folder…")).on_hover_text(tr("Os personagens ficam nos pacotes do jogo", "The characters are in the game packages")).clicked() {
            ask = Some(Ask::Folder(game));
        }
    }
    let Some(scene) = &show.scene else { return ask };

    let last = f32::from(a.last);
    let play = &mut v.play;
    play.frame = play.frame.min(last);
    let moving = play.on && a.last > 0;
    if moving {
        play.frame += ui.input(|i| i.stable_dt).min(0.1) * a.rate * play.speed;
        if play.frame > last {
            play.frame %= last;
        }
        ui.ctx().request_repaint();
    }
    let mut key = DefaultHasher::new();
    (Arc::as_ptr(show) as usize, play.frame.to_bits(), play.walk).hash(&mut key);
    let (frame, walk) = (play.frame, play.walk);
    let size = ui.available_size() - vec2(0.0, if a.last > 0 { 32.0 } else { 0.0 });
    stage(ui, size, &mut v.look, &mut v.texture, &mut v.drawn, key.finish(), moving, Look::default(), |look, w, h| {
        show.at(frame, walk, 0).map_or_else(|| vec![0; w * h * 4], |m| draw(&m, &scene.textures, look, w, h))
    });
    if a.last > 0 {
        ui.horizontal(|ui| {
            let play = &mut v.play;
            if ui.button(if play.on { "⏸" } else { "▶" }).on_hover_text(if play.on { tr("Pausar", "Pause") } else { tr("Tocar", "Play") }).clicked() {
                play.on = !play.on;
            }
            ui.spacing_mut().slider_width = (ui.available_width() - 150.0).max(60.0);
            if ui.add(egui::Slider::new(&mut play.frame, 0.0..=last).show_value(false)).changed() {
                play.on = false;
            }
            ui.label(muted(format!("{:.0}/{}", play.frame, a.last)));
            egui::ComboBox::from_id_salt("velocidade").width(56.0).selected_text(decimal(format!("{}×", play.speed))).show_ui(ui, |ui| {
                for s in [0.1, 0.25, 0.5, 1.0, 2.0] {
                    ui.selectable_value(&mut play.speed, s, decimal(format!("{s}×")));
                }
            });
        });
    }
    ask
}

/// Um movimento que veio de um .glb.
struct Fresh {
    file: PathBuf,
    data: Vec<u8>,
    names: Vec<String>,
    which: usize,
    anim: Anim,
    /// Ossos da animação do jogo que ele tem.
    bones: usize,
}

/// A janela que muda uma animação.
pub struct Motion {
    archive: PathBuf,
    show: Arc<Show>,
    name: String,
    rate: u16,
    looped: bool,
    notes: String,
    fresh: Option<Fresh>,
    /// O movimento do .glb, em vez do que já está no pacote.
    swap: bool,
    taken: HashSet<String>,
    error: Option<String>,
}

fn notes_text(a: &Anim) -> String {
    a.notes.iter().map(|(n, f)| format!("{f} {n}")).collect::<Vec<_>>().join("\n")
}

impl Motion {
    pub fn new(archive: &Path, show: Arc<Show>, taken: HashSet<String>) -> Self {
        let a = &show.anim;
        Self { archive: archive.to_path_buf(), name: show.name.clone(), rate: a.rate.round() as u16, looped: a.looped, notes: notes_text(a), fresh: None, swap: false, taken, error: None, show }
    }

    #[cfg(test)]
    pub fn fill(&mut self, name: &str, rate: u16, notes: &str) {
        (self.name, self.rate, self.notes) = (name.into(), rate, notes.into());
    }

    fn read(&self, file: PathBuf, data: Vec<u8>, which: usize) -> Result<Fresh, String> {
        let model = self.show.scene.as_ref().map(|s| &s.model);
        let names = Anim::names(&data).map_err(|e| e.to_string())?;
        let mut anim = Anim::from_glb(&data, which, f32::from(self.rate.max(1)), model.map(|m| m.rests()).as_ref()).map_err(|e| e.to_string())?;
        let bones = anim.replacing(&self.show.anim, model);
        if bones == 0 {
            return Err(tr("Nenhum osso deste .glb tem o nome de um osso desta animação. Salve a animação em .glb pela prévia e mude esse arquivo no Blender.", "No bone in this .glb has the name of a bone of this animation. Save the animation as .glb from the preview and change that file in Blender.").into());
        }
        Ok(Fresh { file, data, names, which, anim, bones })
    }

    fn take(&mut self, read: Result<Fresh, String>) {
        match read {
            Ok(f) => {
                self.notes = notes_text(&f.anim);
                (self.fresh, self.swap, self.error) = (Some(f), true, None);
            }
            Err(e) => self.error = Some(crate::app::sentence(&e)),
        }
    }

    fn source(&self) -> &Anim {
        self.fresh.as_ref().filter(|_| self.swap).map_or(&self.show.anim, |f| &f.anim)
    }

    /// A animação que sai daqui, ou o que falta para ela valer.
    pub fn result(&self) -> Result<Anim, String> {
        let name = &self.name;
        if name.is_empty() || name.len() > 63 || !name.bytes().all(|c| c.is_ascii_alphanumeric() || matches!(c, b'_' | b'-' | b'.')) {
            return Err(tr("O nome só pode ter letras sem acento, números, _, - e ponto.", "The name can only have plain letters, numbers, _, - and dots.").into());
        }
        if !name.eq_ignore_ascii_case(&self.show.name) && self.taken.contains(&name.to_lowercase()) {
            return Err(tr("Este .ff já tem uma animação com esse nome.", "This .ff already has an animation with that name.").into());
        }
        let mut a = self.source().clone();
        a.notes = self
            .notes
            .lines()
            .map(str::trim)
            .filter(|l| !l.is_empty())
            .map(|l| {
                let (frame, note) = l.split_once(char::is_whitespace).unwrap_or((l, ""));
                let frame = frame.parse::<u16>().ok().filter(|&f| f <= a.last && !note.trim().is_empty());
                frame.map(|f| (note.trim().to_owned(), f)).ok_or_else(|| t!("Aviso “{l}”: escreva o quadro, de 0 a {}, e o nome.", "Note “{l}”: write the frame, from 0 to {}, and the name.", a.last))
            })
            .collect::<Result<_, _>>()?;
        if a.notes.len() > 254 {
            return Err(tr("O jogo aceita até 254 avisos.", "The game takes up to 254 notes.").into());
        }
        a.notes.sort_by_key(|n| n.1);
        (a.rate, a.looped) = (f32::from(self.rate), self.looped);
        Ok(a)
    }
}

impl App {
    pub fn motion_asked(&mut self, ask: Ask, show: &Arc<Show>) {
        match ask {
            Ask::Picture => self.save_media(true),
            Ask::Folder(game) => self.pick_game(game),
            Ask::Cast(c) => {
                if let Some(v) = &mut self.view {
                    // O pacote que o CODRAR achou sozinho continua sendo o dos modelos.
                    (v.cast, v.house) = (Some(c), v.house.take().or_else(|| show.house.clone()));
                }
                self.request_preview();
            }
            Ask::Auto => {
                if let Some(v) = &mut self.view {
                    (v.cast, v.house) = (None, None);
                }
                self.request_preview();
            }
            Ask::House => self.pick(|| {
                let d = rfd::FileDialog::new().set_title(tr("Pacote com os modelos", "Package with the models"));
                Some(Msg::Picked(Some(Pick::House(d.add_filter("FastFile", &["ff"]).pick_file()?))))
            }),
            Ask::Glb => {
                let show = show.clone();
                self.pick(move || {
                    let path = rfd::FileDialog::new().set_title(tr("Salvar como", "Save as")).add_filter("glTF", &["glb"]).set_file_name(format!("{}.glb", show.name)).save_file()?;
                    let data = show.to_glb().unwrap_or_default();
                    Some(Msg::Saved(std::fs::write(&path, data).map(|()| path).map_err(|e| e.to_string())))
                });
            }
            Ask::Edit => {
                if self.foreign() || self.edit_off() {
                    return;
                }
                let Some(d) = &self.doc else { return };
                let taken = d.listing.entries.iter().filter_map(|e| Some(e.path.strip_prefix("xanim/")?.to_lowercase())).collect();
                self.dialog = Some(Dialog::Tool(Form::Motion(Box::new(Motion::new(&d.path, show.clone(), taken)))));
            }
        }
    }

    pub fn house_chosen(&mut self, file: PathBuf) {
        if let Some(v) = &mut self.view {
            (v.cast, v.house) = (None, Some(file));
        }
        self.request_preview();
    }

    /// O .glb escolhido na janela da animação.
    pub fn motion_from(&mut self, file: PathBuf) {
        if let Some(Dialog::Tool(Form::Motion(m))) = &mut self.dialog {
            let read = std::fs::read(&file).map_err(|e| e.to_string()).and_then(|b| m.read(file, b, 0));
            m.take(read);
        }
    }

    pub fn motion_form(&mut self, ui: &mut egui::Ui, m: &mut Motion) -> (bool, Option<Box<dyn FnOnce(&mut App)>>) {
        let (mut keep, mut then): (bool, Option<Box<dyn FnOnce(&mut App)>>) = (true, None);
        ui.heading(tr("Mudar a animação", "Change the animation"));
        ui.label(muted(t!("{} em {}", "{} in {}", m.show.name, file_name(&m.archive))));
        ui.add_space(6.0);
        egui::Grid::new("animacao").num_columns(2).spacing([14.0, 8.0]).show(ui, |ui| {
            let r = ui.label(tr("Nome", "Name"));
            ui.add(egui::TextEdit::singleline(&mut m.name).desired_width(320.0)).labelled_by(r.id);
            ui.end_row();
            ui.label(tr("Movimento", "Movement"));
            ui.horizontal(|ui| {
                if ui.selectable_label(!m.swap, tr("O de agora", "The current one")).clicked() && m.swap {
                    m.swap = false;
                    m.notes = notes_text(&m.show.anim);
                }
                if let Some(f) = &m.fresh {
                    if ui.selectable_label(m.swap, file_name(&f.file)).clicked() && !m.swap {
                        m.swap = true;
                        m.notes = notes_text(&f.anim);
                    }
                }
                if ui.button(tr("Escolher .glb…", "Choose .glb…")).clicked() {
                    self.pick(|| {
                        let d = rfd::FileDialog::new().set_title(tr("Arquivo com a animação", "File with the animation"));
                        Some(Msg::Picked(Some(Pick::Motion(d.add_filter("glTF", &["glb"]).pick_file()?))))
                    });
                }
            });
            ui.end_row();
            if let Some(f) = m.fresh.as_ref().filter(|f| m.swap && f.names.len() > 1) {
                ui.label(tr("Animação do arquivo", "Animation in the file"));
                let mut which = f.which;
                let names: Vec<(usize, &str)> = f.names.iter().enumerate().map(|(i, n)| (i, n.as_str())).collect();
                if crate::views::choice(ui, "qual_animacao", &mut which, &names) {
                    let read = m.read(f.file.clone(), f.data.clone(), which);
                    m.take(read);
                }
                ui.end_row();
            }
            let r = ui.label(tr("Quadros por segundo", "Frames per second"));
            ui.horizontal(|ui| {
                ui.add(egui::DragValue::new(&mut m.rate).range(1..=240)).labelled_by(r.id);
                let long = f32::from(m.source().last) / f32::from(m.rate.max(1));
                ui.label(muted(t!("{} quadros, {} s", "{} frames, {} s", m.source().last, decimal(format!("{long:.2}")))));
            });
            ui.end_row();
            ui.label("");
            ui.checkbox(&mut m.looped, tr("Repetir sem parar", "Loop forever"));
            ui.end_row();
            let r = ui.label(tr("Avisos", "Notes")).on_hover_text(tr("O que a animação manda para os sons, efeitos e scripts, e em que quadro", "What the animation sends to sounds, effects and scripts, and at which frame"));
            egui::ScrollArea::vertical().max_height(130.0).min_scrolled_height(130.0).show(ui, |ui| {
                ui.add(egui::TextEdit::multiline(&mut m.notes).code_editor().desired_rows(3).desired_width(320.0).hint_text(tr("quadro e nome, um por linha", "frame and name, one per line"))).labelled_by(r.id);
            });
            ui.end_row();
        });
        ui.add_space(4.0);
        if let Some(f) = m.fresh.as_ref().filter(|_| m.swap) {
            let all = m.show.anim.tracks.len();
            ui.label(muted(t!("O arquivo mexe {} dos {all} ossos desta animação. Os outros continuam como eram.", "The file moves {} of the {all} bones of this animation. The others stay as they were.", f.bones)));
        }
        let new = !m.name.eq_ignore_ascii_case(&m.show.name);
        ui.label(muted(if new {
            tr("Com outro nome, ela entra como uma animação nova e a de agora fica. Uma arma ou script precisa pedir o nome novo.", "With another name, it goes in as a new animation and the current one stays. A weapon or script must ask for the new name.")
        } else {
            tr("Ela entra no lugar da de agora. Mude o nome para criar outra.", "It replaces the current one. Change the name to create another.")
        }));
        let result = m.result();
        if let Some(why) = m.error.as_ref().or(result.as_ref().err()) {
            ui.colored_label(ui.visuals().error_fg_color, why);
        }
        ui.add_space(8.0);
        ui.horizontal(|ui| {
            let changed = new || result.as_ref().is_ok_and(|a| *a != m.show.anim);
            let go = ui.add_enabled(result.is_ok() && changed, theme::primary(if new { tr("Criar", "Create") } else { tr("Substituir", "Replace") }));
            if let (true, Ok(a)) = (go.clicked(), &result) {
                keep = false;
                let name = if new { m.name.clone() } else { m.show.name.clone() };
                let mut e = Edit::new(if new { Act::Create } else { Act::Edit }, name.clone(), &m.archive);
                e.write = vec![Write { archive: m.archive.clone(), entry: Some(format!("xanim/{name}")), name, data: a.to_raw(m.show.game), compile: None, new }];
                e.change = Some(ChangeOptions { archive: m.archive.clone(), folder: "xanim".into(), exact: true, existing: if new { Existing::Ask } else { Existing::Replace }, ..Default::default() });
                then = Some(Box::new(move |s| {
                    s.dialog = None::<Dialog>;
                    s.warn(e);
                }));
            }
            if ui.button(tr("Cancelar", "Cancel")).clicked() {
                keep = false;
            }
        });
        (keep, then)
    }
}
