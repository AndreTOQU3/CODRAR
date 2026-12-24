//! A prévia de um modelo em 3D: arrastar gira, a roda do mouse aproxima e o botão direito move.
use crate::app::{App, Msg, Pick, decimal};
use crate::theme;
use crate::views::muted;
use eframe::egui::{self, Color32, PointerButton, Sense, vec2};
use rustyrar_core::cod::fastfile::Game;
use rustyrar_core::cod::image::Image;
use rustyrar_core::cod::lang::tr;
use rustyrar_core::cod::mesh::{Look, Mode, Model, Texture, draw};
use rustyrar_core::cod::t;
use rustyrar_core::games;
use rustyrar_core::scene::Scene;
use std::path::Path;

/// O que a pessoa pediu na prévia de um modelo.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Ask {
    /// Mostrar os dados do modelo em texto, em vez da forma.
    Data,
    /// Pôr outro modelo no lugar deste.
    Swap,
    Picture,
    Folder(Game),
}

/// O nome de um modelo de um .ff, a partir do caminho dele.
pub fn model_name(entry: &str) -> Option<String> {
    Some(entry.strip_prefix("xmodel/")?.trim_end_matches(".json").to_owned())
}

/// Junta os milhares: 12345 vira 12.345.
pub fn thousands(n: usize) -> String {
    let digits = n.to_string();
    let mut out = String::new();
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i) % 3 == 0 {
            out.push_str(tr(".", ","));
        }
        out.push(c);
    }
    out
}

/// O jogo de um pacote, lido do começo do arquivo.
pub fn game_of(file: &Path) -> Option<Game> {
    let ff = file.extension().is_some_and(|e| e.eq_ignore_ascii_case("ff"));
    ff.then(|| rustyrar_core::cod::fastfile::detect(&rustyrar_core::pending::live(file)).ok()).flatten()
}

/// Quantas texturas faltam e por quê. A lista inteira aparece ao parar o mouse em cima.
pub fn lacking(ui: &mut egui::Ui, scene: &Scene) {
    let Some((_, why)) = scene.missing.first() else { return };
    let n = scene.missing.len();
    let count = if n == 1 { tr("Falta 1 textura", "1 texture is missing").to_owned() } else { t!("Faltam {n} texturas", "{n} textures are missing") };
    let same = scene.missing.iter().all(|m| m.1 == *why);
    let text = if same { format!("{count}: {}.", why.text()) } else { t!("{count}. Pare o mouse aqui para ver o motivo de cada uma.", "{count}. Hover here to see the reason for each.") };
    let names = scene.missing.iter().take(12).map(|(name, w)| format!("{name}: {}", w.text())).collect::<Vec<_>>().join("\n");
    ui.label(muted(text).small()).on_hover_text(names);
}

/// De onde se vê o desenho que já está pronto, o tamanho dele e o que ele mostra.
pub type Drawn = (Look, [usize; 2], u64);

/// `inside` é um item de um .ff, e `sample` a amostra de um material.
#[allow(clippy::too_many_arguments)]
pub fn pane(ui: &mut egui::Ui, look: &mut Look, texture: &mut Option<egui::TextureHandle>, drawn: &mut Option<Drawn>, file: &Path, inside: bool, sample: bool, scene: &Scene) -> Option<Ask> {
    let mut ask = None;
    let model = &scene.model;
    let lod = &model.lods[look.lod.min(model.lods.len() - 1)];
    let bones = match model.bones {
        0 => String::new(),
        1 => tr(" · 1 osso", " · 1 bone").to_owned(),
        n => t!(" · {n} ossos", " · {n} bones"),
    };
    if sample {
        ui.label(muted(scene.model.materials[0].image.clone().unwrap_or_default())).on_hover_text(tr("A imagem com as cores deste material", "The image with the colors of this material"));
    } else {
        let triangles = if lod.triangles() == 1 { tr("1 triângulo", "1 triangle").to_owned() } else { t!("{} triângulos", "{} triangles", thousands(lod.triangles())) };
        ui.label(muted(t!("{triangles} · {} vértices{bones}", "{triangles} · {} vertices{bones}", thousands(lod.vertices()))));
        let size = model.size().map(|n| decimal(if n < 10.0 { format!("{n:.1}") } else { format!("{n:.0}") }));
        ui.label(muted(t!("{} × {} × {} polegadas do jogo", "{} × {} × {} game inches", size[0], size[1], size[2])));
        ui.horizontal_wrapped(|ui| {
            for (m, name, tip) in [
                (Mode::Texture, tr("Textura", "Texture"), tr("O modelo com as imagens dele", "The model with its images")),
                (Mode::Solid, tr("Forma", "Shape"), tr("Só a forma, sem as cores", "Only the shape, without colors")),
                (Mode::Lines, tr("Linhas", "Lines"), tr("A forma com os triângulos que a compõem", "The shape with the triangles it is made of")),
            ] {
                if ui.selectable_label(look.mode == m, name).on_hover_text(tip).clicked() {
                    look.mode = m;
                }
            }
        });
    }
    if model.lods.len() > 1 {
        ui.horizontal(|ui| {
            ui.label(muted(tr("Nível", "Level"))).on_hover_text(tr("O jogo troca por versões mais simples conforme o modelo fica longe", "The game switches to simpler versions as the model gets farther away"));
            for i in 0..model.lods.len() {
                let far = model.lods[i].distance;
                let tip = if far > 0.0 { t!("Até {far:.0} polegadas de distância", "Up to {far:.0} inches away") } else { String::new() };
                let r = ui.selectable_label(look.lod == i, (i + 1).to_string());
                if if tip.is_empty() { r } else { r.on_hover_text(tip) }.clicked() {
                    look.lod = i;
                }
            }
        });
    }
    ui.horizontal_wrapped(|ui| {
        if ui.button(tr("Salvar imagem", "Save picture")).on_hover_text(tr("Grava o que está aparecendo em PNG, com o fundo transparente", "Saves what is showing as PNG, with a transparent background")).clicked() {
            ask = Some(Ask::Picture);
        }
        if inside && ui.button(tr("Ver os dados", "See the data")).on_hover_text(tr("Mostra o texto deste item, como sai na extração", "Shows the text of this item, as it is extracted")).clicked() {
            ask = Some(Ask::Data);
        }
        if inside && !sample && ui.button(tr("Trocar…", "Replace…")).on_hover_text(tr("Põe um modelo de um arquivo .glb no lugar deste", "Puts a model from a .glb file in the place of this one")).clicked() {
            ask = Some(Ask::Swap);
        }
        if ui.button(tr("Ver inteiro", "Fit")).clicked() {
            *look = Look { mode: look.mode, lod: look.lod, ..Look::of(model) };
        }
    });
    if !scene.missing.is_empty() {
        lacking(ui, scene);
        if let Some(game) = game_of(file).filter(|&g| games::root(g).is_none() && games::of(file).is_none()) {
            if ui.button(tr("Escolher a pasta do jogo…", "Choose the game folder…")).clicked() {
                ask = Some(Ask::Folder(game));
            }
        }
    }

    let size = ui.available_size();
    stage(ui, size, look, texture, drawn, 0, false, Look::of(model), |look, w, h| draw(model, &scene.textures, look, w, h));
    ask
}

/// O lugar em que o modelo aparece, com o giro, o movimento e a aproximação. `key` muda quando o desenho precisa ser refeito.
#[allow(clippy::too_many_arguments)]
pub fn stage(ui: &mut egui::Ui, size: egui::Vec2, look: &mut Look, texture: &mut Option<egui::TextureHandle>, drawn: &mut Option<Drawn>, key: u64, moving: bool, fresh: Look, draw: impl FnOnce(&Look, usize, usize) -> Vec<u8>) {
    let (area, r) = ui.allocate_exact_size(size.max(vec2(40.0, 40.0)), Sense::click_and_drag());
    let half = area.height().max(1.0) / 2.0;
    let unit = half.min(area.width().max(1.0) / 2.0);
    if r.dragged_by(PointerButton::Primary) && !look.eyes {
        let d = r.drag_delta();
        look.yaw -= d.x / unit * 1.4;
        look.pitch = (look.pitch + d.y / unit * 1.4).clamp(-1.55, 1.55);
    } else if r.dragged() {
        let d = r.drag_delta();
        look.pan[0] += d.x / unit;
        look.pan[1] -= d.y / unit;
    }
    if r.contains_pointer() {
        let wheel = ui.input(|i| i.smooth_scroll_delta.y);
        if wheel != 0.0 {
            look.zoom = (look.zoom * (wheel / 250.0).exp()).clamp(0.2, 40.0);
        }
    }
    if r.double_clicked() {
        *look = Look { mode: look.mode, lod: look.lod, eyes: look.eyes, ..fresh };
    }
    // Parado, o desenho sai com o dobro do tamanho: as bordas ficam lisas ao reduzir.
    let sharp = if r.dragged() || moving { 1.0 } else { 2.0 };
    let pixels = [area.width(), area.height()].map(|n| ((n * ui.ctx().pixels_per_point() * sharp).round().max(1.0) as usize).min(ui.input(|i| i.max_texture_side)));
    if texture.is_none() || *drawn != Some((*look, pixels, key)) {
        let px: Vec<Color32> = draw(look, pixels[0], pixels[1]).as_chunks::<4>().0.iter().map(|p| Color32::from_rgba_premultiplied(p[0], p[1], p[2], p[3])).collect();
        let picture = egui::ColorImage::new(pixels, px);
        match texture {
            Some(t) => t.set(picture, egui::TextureOptions::LINEAR),
            None => *texture = Some(ui.ctx().load_texture("modelo", picture, egui::TextureOptions::LINEAR)),
        }
        *drawn = Some((*look, pixels, key));
        if r.dragged() {
            ui.ctx().request_repaint();
        }
    }
    let p = ui.painter_at(area);
    p.rect_filled(area, 6.0, theme::now().bg);
    if let Some(t) = texture {
        p.image(t.id(), area, egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)), Color32::WHITE);
    }
    let help = if look.eyes { tr("Pelos olhos do jogador, como no jogo", "Through the player's eyes, as in the game") } else { tr("Arraste para girar, use a roda para aproximar", "Drag to turn, use the wheel to zoom") };
    if area.height() > 120.0 {
        p.text(area.center_bottom() - vec2(0.0, 6.0), egui::Align2::CENTER_BOTTOM, help, egui::FontId::proportional(12.0), theme::now().muted);
    }
}

/// A imagem que está aparecendo, grande e com o fundo transparente.
pub fn picture(model: &Model, textures: &[Option<Texture>], look: &Look) -> Image {
    small_picture(model, textures, look, 1600)
}

/// A mesma imagem, de outro tamanho.
pub fn small_picture(model: &Model, textures: &[Option<Texture>], look: &Look, side: usize) -> Image {
    let big = draw(model, textures, look, side * 2, side * 2);
    let at = |x: usize, y: usize| &big[(y * side * 2 + x) * 4..][..4];
    let mut rgba = Vec::with_capacity(side * side * 4);
    for i in 0..side * side {
        let (x, y) = (i % side * 2, i / side * 2);
        let four = [at(x, y), at(x + 1, y), at(x, y + 1), at(x + 1, y + 1)];
        let sum: [u32; 4] = std::array::from_fn(|k| four.iter().map(|p| u32::from(p[k])).sum());
        // As cores vêm multiplicadas pela transparência, e o PNG as guarda sem isso.
        rgba.extend([0, 1, 2].map(|k| (sum[k] * 255).checked_div(sum[3]).unwrap_or(0).min(255) as u8));
        rgba.push((sum[3] / 4) as u8);
    }
    Image { width: side, height: side, rgba, label: "PNG".into() }
}

impl App {
    pub fn model_asked(&mut self, ask: Ask) {
        match ask {
            Ask::Picture => self.save_media(true),
            Ask::Data => self.model_data(true),
            Ask::Swap => {
                if self.foreign() {
                    return;
                }
                if let Some(name) = self.view.as_ref().and_then(|v| model_name(v.request.1.as_deref()?)) {
                    self.pick_swap(name);
                }
            }
            Ask::Folder(game) => self.pick_game(game),
        }
    }

    /// Troca entre a forma e os dados em texto do modelo.
    pub fn model_data(&mut self, data: bool) {
        if let Some(v) = &mut self.view {
            v.data = data;
            (v.texture, v.drawn) = (None, None);
        }
        self.request_preview();
    }

    /// Pede a pasta de um jogo, a que tem `zone` dentro.
    pub fn pick_game(&mut self, game: Game) {
        self.pick(move || {
            let dir = rfd::FileDialog::new().set_title(tr("Pasta do jogo, a que tem a pasta zone", "Game folder, the one with the zone folder")).pick_folder()?;
            Some(Msg::Picked(Some(Pick::Game(game, dir))))
        });
    }

    pub fn game_chosen(&mut self, game: Game, dir: &Path) {
        if !self.set_game(game, dir) {
            self.status = tr("Esta não é a pasta de um jogo: faltam os pacotes na pasta zone dentro dela.", "This is not a game folder: the packages are missing from its zone folder.").into();
            return;
        }
        self.shelf_ready(game);
        // O pacote aberto é lido de novo, agora com as texturas do jogo ao alcance.
        rustyrar_core::close_cod_archive();
        if self.view.is_some() {
            self.request_preview();
        }
    }

    /// Guarda onde está um jogo, para as próximas vezes.
    pub fn set_game(&mut self, game: Game, dir: &Path) -> bool {
        // Vale a pasta do jogo ou qualquer uma dentro de `zone`.
        let root = if dir.join("zone").is_dir() { Some(dir.to_path_buf()) } else { games::of(&dir.join("x")) };
        let Some(root) = root.filter(|r| games::is_game(r)) else { return false };
        if self.cfg.games.get(&game) != Some(&root) {
            self.cfg.games.insert(game, root.clone());
            self.cfg.save();
        }
        games::set(game, Some(root));
        true
    }
}
