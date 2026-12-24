//! A janela que põe num .ff um modelo novo: feito em outro programa e guardado num .glb, ou de outro jogo.
use crate::app::{App, Dialog, Msg, Pick, decimal, file_name};
use crate::edit::{Act, Edit};
use crate::views::muted;
use crate::{solid, suggest, theme};
use eframe::egui::{self, RichText, vec2};
use rustyrar_core::cod::fastfile::Game;
use rustyrar_core::cod::{lang::tr, t};
use rustyrar_core::*;
use rustyrar_core::cod::mesh::{Look, Model, Texture, rig::{Fit, Way}};
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::mpsc::{Receiver, channel};

/// Uma unidade do jogo é uma polegada.
const INCHES: f32 = 39.370_08;

pub struct Figure {
    archive: PathBuf,
    pub new: NewModel,
    /// O arquivo está em metros, como sai do Blender. Senão, já está nas unidades do jogo.
    metres: bool,
    /// Em porcentagem.
    size: f32,
    /// Largura, comprimento e altura no arquivo.
    sides: [f32; 3],
    /// Triângulos no arquivo, e as opções: quantos pedir, quantos ficam e o desenho.
    triangles: usize,
    levels: Vec<(usize, usize, Picture)>,
    level: usize,
    materials: usize,
    /// Os modelos que o .ff já tem.
    taken: HashSet<String>,
    /// O modelo que ele vem trocar: o nome, a altura e quantos ossos tem.
    old: Option<(String, f32, usize)>,
    /// Quando o modelo antigo tem ossos, o encaixe do novo neles.
    limbs: Option<Limbs>,
}

/// Os modelos de um .ff, para a pessoa escolher um.
pub struct Choose {
    from: PathBuf,
    names: Vec<String>,
    search: String,
    chosen: Option<String>,
    /// O modelo do pacote aberto que ele vem trocar.
    over: Option<String>,
}

impl Choose {
    pub fn new(from: PathBuf, over: Option<String>, names: Vec<String>) -> Self {
        Self { from, names, search: String::new(), chosen: None, over }
    }
}

/// O nome de um modelo pelo caminho dele num .ff.
fn inside(item: &str) -> &str {
    item.strip_prefix("xmodel/").unwrap_or(item).trim_end_matches(".json")
}

fn is_ff(p: &Path) -> bool {
    p.extension().is_some_and(|e| e.eq_ignore_ascii_case("ff"))
}

/// Um modelo novo nos ossos de um modelo do jogo.
struct Limbs {
    on: bool,
    old: Arc<scene::Scene>,
    textures: Arc<Vec<Option<Texture>>>,
    /// Quantos triângulos pedir, e a malha com eles.
    levels: Vec<(usize, Arc<Model>)>,
    body: bool,
    /// É só uma cabeça, ou um corpo sem ela.
    head: bool,
    lacks_head: bool,
    /// Os ossos do modelo antigo.
    bones: usize,
    pick: Picked,
    shown: Option<(Picked, Result<Shown, String>)>,
    wait: Option<(Picked, Receiver<Result<Shown, String>>)>,
}

/// O que a pessoa escolheu para o encaixe. O volume está em porcentagem.
#[derive(Clone, Copy, PartialEq)]
struct Picked {
    level: usize,
    size: f32,
    turn: usize,
    cut: bool,
}

struct Shown {
    /// O modelo do jogo e o novo, lado a lado.
    picture: Picture,
    way: Way,
    bones: usize,
    turns: usize,
}

impl Picked {
    fn fit(self) -> Fit {
        Fit { size: self.size / 100.0, turn: self.turn, cut: self.cut }
    }
}

/// O lado de cada desenho, em pontos.
const SIDE: usize = 440;

impl Limbs {
    fn new(old: scene::Scene, new: &Model, textures: Vec<Option<Texture>>, game_made: bool) -> Self {
        let body = old.model.is_body();
        let count = new.lods[0].triangles();
        let mut levels: Vec<(usize, Arc<Model>)> = vec![];
        for goal in NewModel::LIMBS {
            // Um arquivo leve entra como está.
            if levels.is_empty() || goal < count {
                levels.push((goal, Arc::new(new.leaner(goal))));
            }
        }
        // Um personagem aparece muitas vezes ao mesmo tempo, e uma arma, uma só. De um pedaço do corpo, sobra só parte da malha.
        let level = if body && !old.model.is_piece() { levels.iter().position(|l| l.0 <= NewModel::LIMBS[1]).unwrap_or(levels.len() - 1) } else { 0 };
        // Uma arma de outro jogo costuma trazer o silenciador e o pente grande, em ossos que a daqui não tem.
        let pick = Picked { level, size: 100.0, turn: 0, cut: old.model.is_piece() || game_made && !body };
        Self { on: true, head: old.model.is_head(), lacks_head: old.model.lacks_head(), bones: old.model.bones, old: Arc::new(old), textures: Arc::new(textures), levels, body, pick, shown: None, wait: None }
    }

    /// Prende e desenha fora da linha da janela, que não pode parar enquanto isso.
    fn follow(&mut self, ctx: &egui::Context) {
        if let Some((pick, from)) = &self.wait && let Ok(r) = from.try_recv() {
            self.shown = Some((*pick, r));
            self.wait = None;
        }
        if self.wait.is_some() || self.shown.as_ref().is_some_and(|s| s.0 == self.pick) {
            return;
        }
        let (tx, rx) = channel();
        let (pick, ctx, old, textures, new, body) = (self.pick, ctx.clone(), self.old.clone(), self.textures.clone(), self.levels[self.pick.level].1.clone(), self.body);
        std::thread::spawn(move || {
            _ = tx.send(shown(&old, &new, &textures, pick, body));
            ctx.request_repaint();
        });
        self.wait = Some((pick, rx));
    }
}

fn shown(old: &scene::Scene, new: &Model, textures: &[Option<Texture>], pick: Picked, body: bool) -> Result<Shown, String> {
    let r = new.onto(&old.model, pick.fit()).map_err(|e| e.to_string())?;
    let (center, far) = old.model.bounds();
    // Os dois cabem inteiros, vistos à mesma distância.
    let (other, wide) = r.model.bounds();
    let apart = (0..3).map(|k| (center[k] - other[k]).powi(2)).sum::<f32>().sqrt();
    let frame = Some((center, far.max(wide + apart)));
    let look = Look { yaw: if body { 0.4 } else { 1.1 }, pitch: 0.12, ..Default::default() };
    let head = old.model.is_head();
    let side = |m: &Model, t: &[Option<Texture>]| {
        let mut m = m.posed(0, &m.places(None, false), frame);
        if head {
            // No jogo, uma cabeça sozinha está deitada.
            let up = |p: [f32; 3]| [p[1], p[2], p[0]];
            m.frame = m.frame.map(|(c, far)| (up(c), far));
            m.lods.iter_mut().flat_map(|l| &mut l.parts).flat_map(|p| &mut p.vertices).for_each(|v| (v.at, v.normal) = (up(v.at), up(v.normal)));
        }
        solid::small_picture(&m, t, &look, SIDE)
    };
    let (a, b) = (side(&old.model, &old.textures), side(&r.model, textures));
    let rgba: Vec<u8> = a.rgba.chunks_exact(SIDE * 4).zip(b.rgba.chunks_exact(SIDE * 4)).flat_map(|(a, b)| [a, b].concat()).collect();
    Ok(Shown { picture: Picture::Raw(egui::ColorImage::from_rgba_unmultiplied([SIDE * 2, SIDE], &rgba)), way: r.way, bones: r.bones, turns: r.turns })
}

impl Limbs {
    /// Os controles do encaixe e o desenho dele.
    fn show(&mut self, ui: &mut egui::Ui) {
        self.follow(ui.ctx());
        let size = vec2(420.0, 210.0);
        egui::Frame::new().fill(ui.visuals().extreme_bg_color).corner_radius(6).show(ui, |ui| match &mut self.shown {
            Some((_, Ok(s))) => {
                if let Picture::Raw(i) = &mut s.picture {
                    s.picture = Picture::Ready(ui.ctx().load_texture("encaixe", std::mem::take(i), egui::TextureOptions::LINEAR));
                }
                if let Picture::Ready(t) = &s.picture {
                    let tint = if self.wait.is_some() { egui::Color32::from_white_alpha(90) } else { egui::Color32::WHITE };
                    ui.add(egui::Image::new(&*t).fit_to_exact_size(size).tint(tint));
                }
            }
            Some((_, Err(e))) => {
                let e = e.clone();
                ui.allocate_ui(size, |ui| ui.colored_label(ui.visuals().error_fg_color, e));
            }
            None => {
                ui.allocate_ui_with_layout(size, egui::Layout::centered_and_justified(egui::Direction::TopDown), |ui| ui.add(egui::Spinner::new()));
            }
        });
        ui.label(muted(tr("À esquerda, o modelo do jogo. À direita, o novo no lugar dele.", "On the left, the game model. On the right, the new one in its place.")));
        ui.add_space(4.0);
        egui::Grid::new("encaixe").num_columns(2).spacing([14.0, 8.0]).show(ui, |ui| {
            if self.levels.len() > 1 {
                ui.label(tr("Triângulos", "Triangles"));
                let names: Vec<(usize, String)> = self.levels.iter().enumerate().map(|(i, l)| (i, solid::thousands(l.1.lods[0].triangles()))).collect();
                let names: Vec<(usize, &str)> = names.iter().map(|(i, n)| (*i, n.as_str())).collect();
                crate::views::choice(ui, "triangulos_ossos", &mut self.pick.level, &names);
                ui.end_row();
            }
            let r = ui.label(if self.body { tr("Volume", "Volume") } else { tr("Tamanho", "Size") });
            ui.horizontal(|ui| {
                ui.add(egui::DragValue::new(&mut self.pick.size).range(20.0..=400.0).speed(1.0).max_decimals(0).suffix("%")).labelled_by(r.id);
                if let Some((_, Ok(s))) = &self.shown && s.turns > 1 {
                    let turns = s.turns;
                    if ui.button(tr("Virar", "Turn")).on_hover_text(tr("Mostra o modelo virado para outro lado", "Shows the model facing another way")).clicked() {
                        self.pick.turn = (self.pick.turn + 1) % turns;
                    }
                    if self.pick.turn > 0 && ui.button(tr("Posição automática", "Automatic position")).clicked() {
                        self.pick.turn = 0;
                    }
                }
            });
            ui.end_row();
        });
        if self.head {
            ui.label(muted(tr("Este modelo do jogo é só a cabeça: a do arquivo entra no lugar dela, e o corpo fica como está.", "This game model is only the head: the one in the file takes its place, and the body stays as it is.")));
        } else if self.body {
            if self.lacks_head {
                ui.label(muted(tr("A cabeça deste personagem é outro modelo e continua a aparecer no jogo. Troque ela também, ou marque a opção abaixo para ficar só com o corpo.", "This character's head is another model and still appears in the game. Replace it too, or check the option below to keep only the body.")));
            }
            ui.checkbox(&mut self.pick.cut, tr("Só as partes do corpo que o modelo do jogo tem", "Only the body parts that the game model has")).on_hover_text(tr("No jogo, a cabeça de um zumbi e as mãos do jogador são modelos separados do corpo.", "In the game, a zombie's head and the player's hands are separate models from the body."));
        }
        if !self.body && matches!(&self.shown, Some((_, Ok(s))) if s.way == Way::Names) {
            ui.checkbox(&mut self.pick.cut, tr("Só as peças que o modelo do jogo tem", "Only the pieces that the game model has")).on_hover_text(tr("O silenciador e o pente grande de uma arma podem vir no mesmo modelo, em ossos que a arma daqui não tem.", "A weapon's silencer and large magazine can come in the same model, on bones that the weapon here does not have."));
        }
        if let Some((_, Ok(s))) = &self.shown {
            ui.label(muted(match s.way {
                Way::Names => tr("Os ossos do arquivo têm os nomes dos do jogo.", "The bones in the file have the names of the game bones."),
                Way::Body => tr("O CODRAR reconheceu os ossos do arquivo e pôs o corpo na pose do jogo.", "CODRAR recognized the bones in the file and put the body in the game pose."),
                Way::Made => tr("O arquivo não tem ossos: o CODRAR fez um esqueleto pela forma do corpo.", "The file has no bones: CODRAR made a skeleton from the shape of the body."),
                Way::Near => tr("O arquivo não tem ossos que sirvam: cada peça segue a parte do modelo antigo que está mais perto.", "The file has no usable bones: each piece follows the nearest part of the old model."),
            }));
            if s.way == Way::Near && self.body {
                ui.colored_label(ui.visuals().warn_fg_color, tr("Para um personagem ficar bom, use um .glb com esqueleto ou de braços abertos.", "For a character to look right, use a .glb with a skeleton or with its arms out."));
            }
            ui.label(muted(t!("A malha segue {} dos {} ossos. As animações do jogo continuam.", "The mesh follows {} of the {} bones. The game animations keep working.", s.bones, self.bones)));
        }
    }
}

/// O desenho do modelo, que só vira textura quando a janela aparece.
enum Picture {
    Raw(egui::ColorImage),
    Ready(egui::TextureHandle),
}

impl Figure {
    /// Como se o .ff já tivesse um modelo com este nome, de um metro e três ossos.
    #[cfg(test)]
    pub fn pretend(&mut self, on: bool) {
        let name = self.new.name.clone();
        self.taken = on.then(|| name.clone()).into_iter().collect();
        self.old = on.then_some((name, INCHES, 3));
        self.limbs = None;
    }

    /// De onde o modelo vem, para mostrar.
    fn source(&self) -> String {
        let file = file_name(&self.new.glb);
        self.new.item.as_ref().map_or(file.clone(), |i| format!("{} ({file})", inside(i)))
    }

    fn scale(&self) -> f32 {
        self.size / 100.0 * if self.metres { INCHES } else { 1.0 }
    }
}

/// Um nome de modelo a partir do nome do arquivo.
fn name_from(stem: &str) -> String {
    let stem = stem.to_lowercase();
    let stem = stem.strip_suffix("_lod0").unwrap_or(&stem);
    let plain = |c: char| match c {
        'á' | 'à' | 'â' | 'ã' => 'a',
        'é' | 'ê' => 'e',
        'í' => 'i',
        'ó' | 'ô' | 'õ' => 'o',
        'ú' => 'u',
        'ç' => 'c',
        c if c.is_ascii_alphanumeric() => c,
        _ => '_',
    };
    let name: String = stem.chars().map(plain).take(48).collect();
    let name = name.trim_matches('_');
    if name.is_empty() { "modelo".into() } else { name.into() }
}

/// Fecha a janela e pede a inserção.
fn insert(f: &mut Figure, swap: bool) -> Box<dyn FnOnce(&mut App)> {
    f.new.replace = swap;
    let mut e = Edit::new(Act::Model, f.new.name.clone(), &f.archive);
    e.change = Some(ChangeOptions { archive: f.archive.clone(), model: Some(f.new.clone()), ..Default::default() });
    Box::new(move |s| {
        s.dialog = None::<Dialog>;
        s.warn(e);
    })
}

impl App {
    /// Um .glb que o .ff aberto ainda não tem.
    pub fn new_model(&self, file: &Path) -> bool {
        let Some(d) = self.doc.as_ref().filter(|_| self.fast_file()) else { return false };
        let name = file_name(file).to_lowercase();
        name.ends_with(".glb") && file.is_file() && !d.listing.entries.iter().any(|e| {
            let has = e.path.rsplit('/').next().unwrap_or_default().to_lowercase();
            has == name || e.path.starts_with("xmodel/") && has.trim_end_matches(".json") == name.trim_end_matches(".glb").trim_end_matches("_lod0") && self.came_from_here(file)
        })
    }

    /// Um modelo do pacote que foi extraído, com os materiais que ele já tem, volta direto para o lugar dele.
    fn came_from_here(&self, glb: &Path) -> bool {
        let Some(d) = &self.doc else { return false };
        let inside: HashSet<String> = d.listing.entries.iter().filter_map(|e| Some(e.path.strip_prefix("material/")?.trim_end_matches(".json").trim_start_matches("mc/").to_lowercase())).collect();
        NewModel::materials(glb).is_some_and(|all| !all.is_empty() && all.iter().all(|m| inside.contains(m.trim_start_matches("mc/").to_lowercase().as_str())))
    }

    /// Os itens de outro .ff têm modelos de outro jogo. Devolve o modelo, ou por que eles não podem vir.
    pub fn crossing(&self, from: &Path, to: &Path, items: &[String]) -> Option<Result<String, String>> {
        let model = |i: &&String| i.starts_with("xmodel/") || *i == "xmodel";
        if !is_ff(from) || !is_ff(to) || !items.iter().any(|i| model(&i)) || suggest::game_of(from)? == suggest::game_of(to)? {
            return None;
        }
        Some(match items {
            [one] if one.ends_with(".json") => Ok(one.clone()),
            _ => Err(tr("Os modelos de outro jogo vêm um por vez, para você ver como cada um fica. Escolha só um.", "Models from another game come one at a time, so you can see how each one looks. Choose only one.").into()),
        })
    }

    /// Um .glb, ou um .ff, que primeiro mostra os modelos que tem.
    pub fn model_file(&mut self, file: PathBuf, over: Option<String>) {
        if !is_ff(&file) {
            return self.model_from(file, None, over);
        }
        self.start(tr("Lendo os modelos do pacote", "Reading the models in the package").into(), move |_, _| {
            Msg::Models(scene::models(&file).map(|all| {
                let mut names: Vec<String> = all.iter().map(|m| inside(m).to_owned()).collect();
                names.sort();
                Box::new(Choose::new(file, over, names))
            }))
        });
    }

    /// A lista dos modelos de um .ff.
    pub fn choose_form(&mut self, ui: &mut egui::Ui, c: &mut Choose) -> (bool, Option<Box<dyn FnOnce(&mut App)>>) {
        let (mut keep, mut then): (bool, Option<Box<dyn FnOnce(&mut App)>>) = (true, None);
        ui.heading(tr("Escolha o modelo", "Choose the model"));
        ui.label(muted(match &c.over {
            Some(o) => t!("O modelo de {} que fica no lugar de {o}.", "The model of {} that takes the place of {o}.", file_name(&c.from)),
            None => t!("O modelo de {} que entra no pacote aberto.", "The model of {} that goes into the open package.", file_name(&c.from)),
        }));
        ui.add_space(6.0);
        ui.add(egui::TextEdit::singleline(&mut c.search).hint_text(tr("Filtrar por nome", "Filter by name")).desired_width(f32::INFINITY));
        ui.add_space(4.0);
        let words: Vec<String> = c.search.to_lowercase().split_whitespace().map(str::to_owned).collect();
        let shown: Vec<&String> = c.names.iter().filter(|n| words.iter().all(|w| n.to_lowercase().contains(w.as_str()))).collect();
        let mut go = false;
        egui::Frame::new().fill(ui.visuals().extreme_bg_color).corner_radius(6).inner_margin(6).show(ui, |ui| {
            egui::ScrollArea::vertical().max_height(300.0).min_scrolled_height(300.0).auto_shrink(false).show_rows(ui, 22.0, shown.len(), |ui, rows| {
                for n in &shown[rows] {
                    let r = ui.selectable_label(c.chosen.as_ref() == Some(*n), n.as_str());
                    if r.clicked() || r.double_clicked() {
                        c.chosen = Some((*n).clone());
                    }
                    go |= r.double_clicked();
                }
            });
        });
        ui.label(muted(if c.names.is_empty() { tr("Este .ff não tem modelos inteiros.", "This .ff has no complete models.").to_owned() } else { t!("{} modelos", "{} models", shown.len()) }));
        ui.add_space(8.0);
        ui.horizontal(|ui| {
            let ready = c.chosen.as_ref().is_some_and(|n| shown.contains(&n));
            go |= ui.add_enabled(ready, theme::primary(tr("Continuar", "Continue"))).clicked();
            if ui.button(tr("Cancelar", "Cancel")).clicked() {
                keep = false;
            }
        });
        if let Some(n) = c.chosen.as_ref().filter(|_| go) {
            keep = false;
            let (from, item, over) = (c.from.clone(), format!("xmodel/{n}.json"), c.over.clone());
            then = Some(Box::new(move |s| {
                s.dialog = None;
                s.model_of(from, item, over);
            }));
        }
        (keep, then)
    }

    /// Um modelo de um .ff. Do mesmo jogo e sem trocar nenhum, ele vem inteiro, com os materiais como são.
    fn model_of(&mut self, from: PathBuf, item: String, over: Option<String>) {
        let Some(to) = self.doc.as_ref().map(|d| d.path.clone()) else { return };
        if over.is_none() && self.crossing(&from, &to, std::slice::from_ref(&item)).is_none() {
            return self.bring(&to, from, vec![item]);
        }
        self.model_from(from, Some(item), over);
    }

    /// O arquivo que fica no lugar de um modelo do pacote.
    pub fn pick_swap(&mut self, name: String) {
        if self.edit_off() {
            return;
        }
        self.pick(move || {
            let d = rfd::FileDialog::new().set_title(t!("Modelo que fica no lugar de {name}", "Model that takes the place of {name}"));
            let file = d.add_filter(tr("Modelo", "Model"), &["glb", "ff"]).pick_file()?;
            Some(Msg::Picked(Some(Pick::Swap(file, name))))
        });
    }

    pub fn pick_model(&mut self) {
        if self.edit_off() {
            return;
        }
        self.pick(move || {
            let d = rfd::FileDialog::new().set_title(tr("Modelo que entra no pacote", "Model that goes into the package"));
            Some(Msg::Picked(Some(Pick::Model(d.add_filter(tr("Modelo", "Model"), &["glb", "ff"]).pick_file()?))))
        });
    }

    /// Lê o .glb, ou o modelo `item` de um .ff, e abre a janela em que a pessoa escolhe o nome e o tamanho.
    pub fn model_from(&mut self, glb: PathBuf, item: Option<String>, over: Option<String>) {
        let Some(d) = self.doc.as_ref().filter(|_| self.fast_file()) else { return };
        let archive = d.path.clone();
        let taken: HashSet<String> = d.listing.entries.iter().filter_map(|e| Some(e.path.strip_prefix("xmodel/")?.trim_end_matches(".json").to_lowercase())).collect();
        self.start(tr("Lendo o modelo", "Reading the model").into(), move |tracker, _| {
            let read = || -> Result<Figure, RustyRarError> {
                let game = suggest::game_of(&archive).unwrap_or(Game::BlackOps2);
                tracker.set_current_file(item.as_deref().map_or_else(|| file_name(&glb), |i| inside(i).to_owned()));
                let mut new = NewModel { glb, item, name: String::new(), scale: 1.0, faces: 0, replace: false, game: None, upright: true, solid: true, bones: None };
                let mut shown = new.read()?;
                let model = &shown.model;
                // Uma caixa ou uma máquina para o jogador. Um personagem e uma arma, não.
                new.solid = new.item.is_none() || model.bones < 2;
                let [low, high] = model.corners();
                let sides = [0, 1, 2].map(|k| high[k] - low[k]);
                let (triangles, materials) = (model.lods[0].triangles(), model.lods[0].parts.iter().map(|p| p.material).collect::<HashSet<_>>().len());
                // Um arquivo com o nome de um modelo do pacote veio para trocar esse modelo.
                let name = over.unwrap_or_else(|| match &new.item {
                    Some(i) => name_from(inside(i).rsplit('/').next().unwrap_or_default()),
                    None => name_from(&new.glb.file_stem().unwrap_or_default().to_string_lossy()),
                });
                let current = Some(&name).filter(|n| taken.contains(*n)).and_then(|n| scene::from_package(&archive, &format!("xmodel/{n}.json")).ok());
                let old = current.as_ref().map(|s| {
                    let [low, high] = s.model.corners();
                    (name.clone(), high[2] - low[2], s.model.bones)
                });
                tracker.set_current_file(tr("Diminuindo os triângulos", "Reducing the triangles"));
                let limbs = current.filter(|s| s.model.bones > 1).map(|s| -> Result<Limbs, RustyRarError> {
                    // Os ossos dizem a frente e o lugar: a malha volta a ser a do arquivo.
                    let raw = NewModel { bones: Some(Fit { size: 1.0, turn: 0, cut: false }), ..new.clone() }.read()?.model;
                    Ok(Limbs::new(s, &raw, shown.textures.clone(), new.item.is_some()))
                }).transpose()?;
                let game_made = new.item.is_some();
                let goals: Vec<usize> = NewModel::FACES.into_iter().filter(|&g| g < triangles && !game_made).collect();
                tracker.set_current_file(tr("Diminuindo os triângulos", "Reducing the triangles"));
                let mut levels: Vec<(usize, usize, Picture)> = Vec::new();
                let mut add = |s: &scene::Scene, goal: usize| {
                    let count = s.model.lods[0].triangles();
                    // Um nível que não ficou mais leve do que o anterior não é uma opção.
                    if levels.last().is_none_or(|l| count < l.1 * 9 / 10) {
                        // De frente.
                        let i = solid::picture(&s.model, &s.textures, &cod::mesh::Look { yaw: 0.4, pitch: 0.12, ..Default::default() });
                        levels.push((goal, count, Picture::Raw(egui::ColorImage::from_rgba_unmultiplied([i.width, i.height], &i.rgba))));
                    }
                };
                if triangles <= NewModel::FACES[0] || game_made {
                    add(&shown, triangles);
                }
                for (goal, lighter) in goals.iter().zip(shown.lighter(&goals)) {
                    shown.model = lighter;
                    add(&shown, *goal);
                }
                Ok(Figure {
                    new: {
                        (new.name, new.game) = (name, games::root(game).or_else(|| games::of(&archive)));
                        new
                    },
                    archive,
                    // Nada que alguém ponha num mapa tem mais de 20 metros por acaso: aí o arquivo já está nas unidades do jogo.
                    metres: !game_made && sides.into_iter().fold(0.0, f32::max) <= 20.0,
                    size: 100.0,
                    sides,
                    triangles,
                    levels,
                    level: 0,
                    materials,
                    taken,
                    old,
                    limbs,
                })
            };
            Msg::Figure(read().map(Box::new))
        });
    }

    /// A janela quando o modelo novo usa os ossos do antigo.
    fn limbs_form(&mut self, ui: &mut egui::Ui, f: &mut Figure) -> (bool, Option<Box<dyn FnOnce(&mut App)>>) {
        let (mut keep, mut then): (bool, Option<Box<dyn FnOnce(&mut App)>>) = (true, None);
        let Some(l) = &mut f.limbs else { return (true, None) };
        l.show(ui);
        let ready = matches!(&l.shown, Some((p, Ok(_))) if *p == l.pick);
        f.new.bones = Some(l.pick.fit());
        f.new.faces = l.levels[l.pick.level].0;
        f.new.scale = 1.0;
        ui.add_space(4.0);
        ui.label(muted(tr("O modelo aparece em todo lugar que já usa esse nome. Depois, abra uma animação do pacote e escolha este modelo para ver como ele se mexe.", "The model appears everywhere that already uses this name. Afterwards, open an animation in the package and choose this model to see how it moves.")));
        ui.add_space(8.0);
        ui.horizontal(|ui| {
            if ui.add_enabled(ready, theme::primary(tr("Substituir", "Replace"))).clicked() {
                keep = false;
                then = Some(insert(f, true));
            }
            if ui.button(tr("Cancelar", "Cancel")).clicked() {
                keep = false;
            }
        });
        (keep, then)
    }

    pub fn model_form(&mut self, ui: &mut egui::Ui, f: &mut Figure) -> (bool, Option<Box<dyn FnOnce(&mut App)>>) {
        let (mut keep, mut then): (bool, Option<Box<dyn FnOnce(&mut App)>>) = (true, None);
        let swap = f.taken.contains(&f.new.name);
        ui.heading(if swap { tr("Trocar o modelo", "Replace the model") } else { tr("Modelo novo", "New model") });
        ui.label(muted(if swap { t!("{} fica no lugar de {}, em {}.", "{} takes the place of {}, in {}.", f.source(), f.new.name, file_name(&f.archive)) } else { t!("{} vira um modelo de {}, com material e textura.", "{} becomes a model of {}, with material and texture.", f.source(), file_name(&f.archive)) }));
        ui.add_space(6.0);
        let held = swap && f.old.as_ref().is_some_and(|o| o.0 == f.new.name);
        if let Some(l) = f.limbs.as_mut().filter(|_| held) {
            ui.checkbox(&mut l.on, tr("Usar os ossos do modelo do jogo (experimental)", "Use the bones of the game model (experimental)")).on_hover_text(tr("Para armas e personagens: o modelo novo se mexe com as animações do antigo.", "For weapons and characters: the new model moves with the animations of the old one."));
            ui.add_space(6.0);
        }
        if f.limbs.as_ref().is_some_and(|l| l.on && held) {
            return self.limbs_form(ui, f);
        }
        f.new.bones = None;
        ui.horizontal_top(|ui| {
            let picture = &mut f.levels[f.level].2;
            if let Picture::Raw(i) = picture {
                *picture = Picture::Ready(ui.ctx().load_texture("modelo_novo", std::mem::take(i), egui::TextureOptions::LINEAR));
            }
            if let Picture::Ready(t) = picture {
                egui::Frame::new().fill(ui.visuals().extreme_bg_color).corner_radius(6).show(ui, |ui| ui.add(egui::Image::new(&*t).fit_to_exact_size(vec2(190.0, 190.0))));
                ui.add_space(8.0);
            }
            ui.vertical(|ui| {
                egui::Grid::new("modelo_novo").num_columns(2).spacing([14.0, 8.0]).show(ui, |ui| {
                    let r = ui.label(tr("Nome", "Name"));
                    ui.add(egui::TextEdit::singleline(&mut f.new.name).desired_width(210.0)).labelled_by(r.id);
                    ui.end_row();
                    // Os três jogos usam as mesmas medidas.
                    if f.new.item.is_none() {
                        ui.label(tr("Medidas em", "Measured in"));
                        let kinds = [(true, tr("Metros (Blender)", "Metres (Blender)")), (false, tr("Unidades do jogo", "Game units"))];
                        crate::views::choice(ui, "medida", &mut f.metres, &kinds);
                        ui.end_row();
                        let r = ui.label(tr("Tamanho", "Size"));
                        ui.add(egui::DragValue::new(&mut f.size).range(0.1..=100_000.0).speed(1.0).max_decimals(1).suffix("%")).labelled_by(r.id);
                        ui.end_row();
                    }
                    if f.levels.len() > 1 || f.levels[0].1 < f.triangles {
                        ui.label(tr("Triângulos", "Triangles"));
                        let names: Vec<(usize, String)> = f.levels.iter().enumerate().map(|(i, l)| (i, if l.1 == f.triangles { t!("{} (todos)", "{} (all)", solid::thousands(l.1)) } else { solid::thousands(l.1) })).collect();
                        let names: Vec<(usize, &str)> = names.iter().map(|(i, n)| (*i, n.as_str())).collect();
                        crate::views::choice(ui, "triangulos", &mut f.level, &names);
                        ui.end_row();
                    }
                });
                ui.add_space(4.0);
                let m = f.sides.map(|s| decimal(format!("{:.2}", s * f.scale() / INCHES)));
                ui.label(t!("No jogo: {} m de altura, {} × {} m", "In the game: {} m tall, {} × {} m", m[2], m[0], m[1]));
                let old = f.old.as_ref().filter(|o| o.0 == f.new.name).map(|o| o.1).filter(|h| *h > 0.0 && f.sides[2] > 0.0 && f.new.item.is_none());
                if let Some(tall) = old {
                    ui.horizontal(|ui| {
                        ui.label(muted(t!("O modelo atual tem {} m de altura.", "The current model is {} m tall.", decimal(format!("{:.2}", tall / INCHES)))));
                        if ui.small_button(tr("Usar essa altura", "Use that height")).clicked() {
                            f.size = tall / f.sides[2] * 100.0 / if f.metres { INCHES } else { 1.0 };
                        }
                    });
                }
                ui.label(muted(tr("Um jogador tem cerca de 1,80 m.", "A player is about 1.80 m tall.")));
                ui.label(muted(t!("Triângulos: {} · Materiais: {}", "Triangles: {} · Materials: {}", solid::thousands(f.levels[f.level].1), f.materials)));
                if f.levels[f.level].1 < f.triangles {
                    ui.label(muted(t!("O arquivo tem {}: o CODRAR diminuiu.", "The file has {}: CODRAR reduced it.", solid::thousands(f.triangles))));
                }
            });
        });
        ui.add_space(6.0);
        ui.checkbox(&mut f.new.solid, tr("Colisão automática", "Automatic collision"));
        ui.label(muted(tr("Caixas invisíveis impedem o jogador de passar por dentro. Os zumbis ainda passam.", "Invisible boxes keep the player from walking through it. Zombies still can.")));
        ui.add_space(6.0);
        f.new.scale = f.scale();
        f.new.faces = f.levels[f.level].0;
        let why = f.new.check().err().map(|e| e.to_string());
        if let Some(why) = &why {
            ui.colored_label(ui.visuals().error_fg_color, why);
        }
        if swap {
            ui.label(muted(tr("O modelo aparece em todo lugar que já usa esse nome. Os scripts não mudam.", "The model appears everywhere that already uses this name. The scripts do not change.")));
            if f.new.item.is_some() && f.old.as_ref().is_some_and(|o| o.0 == f.new.name && o.2 > 1) {
                ui.colored_label(ui.visuals().warn_fg_color, tr("Assim ele fica com os ossos do outro jogo: as animações daqui só movem os que têm o mesmo nome.", "This way it keeps the bones of the other game: the animations here only move the ones with the same name."));
            } else if let Some(o) = f.old.as_ref().filter(|o| o.0 == f.new.name && o.2 > 1) {
                ui.colored_label(ui.visuals().warn_fg_color, t!("O modelo atual tem {} ossos, e assim o novo não terá: as animações dele param.", "The current model has {} bones, and this way the new one will not: its animations stop.", o.2));
            }
        } else {
            ui.label(muted(tr("Num script (a primeira linha vai no init):", "In a script (the first line goes in init):")));
            let code = format!("precachemodel( \"{0}\" );\nobj = spawn( \"script_model\", origin );\nobj setmodel( \"{0}\" );", f.new.name);
            ui.add(egui::Label::new(RichText::new(code).monospace()).selectable(true));
        }
        ui.label(muted(if f.new.item.is_some() { tr("Os materiais são convertidos: as cores, o relevo e o brilho. As animações do outro jogo não vêm junto.", "The materials are converted: colors, relief and shine. The animations of the other game do not come along.") } else { tr("O modelo entra parado. Para uma arma ou um personagem, troque um modelo que já tem ossos: abra ele e use “Trocar…”.", "The model is static. For a weapon or a character, replace a model that already has bones: open it and use “Replace…”.") }));
        ui.add_space(8.0);
        ui.horizontal(|ui| {
            if ui.add_enabled(why.is_none(), theme::primary(if swap { tr("Substituir", "Replace") } else { tr("Adicionar", "Add") })).clicked() {
                keep = false;
                then = Some(insert(f, swap));
            }
            if ui.button(tr("Cancelar", "Cancel")).clicked() {
                keep = false;
            }
        });
        (keep, then)
    }
}
