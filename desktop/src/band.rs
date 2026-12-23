//! O retângulo de seleção da lista, como no Windows: segurar Alt e arrastar, ou arrastar de um ponto vazio.
use crate::app::App;
use crate::theme;
use eframe::egui::{self, Key, Pos2, Rect, Stroke, StrokeKind, pos2};
use std::collections::HashSet;

pub struct Band {
    /// Onde o botão foi apertado: a distância da borda e a linha, com a fração dela. Assim a rolagem não muda o ponto.
    from: (f32, f32),
    /// O último lugar em que o mouse foi visto.
    to: Pos2,
    /// A seleção de antes. Com Shift o retângulo soma a ela, e com Ctrl inverte os itens que pega.
    before: HashSet<String>,
    add: bool,
    flip: bool,
    /// Já foi arrastado. Até aqui, ainda podia ser um clique.
    open: bool,
    /// As linhas que ele pega.
    rows: Option<(usize, usize)>,
    /// Até onde a lista rola no próximo quadro, com o mouse na borda dela.
    pub scroll: Option<f32>,
}

/// Onde as linhas da lista estão na tela.
pub struct Grid {
    pub body: Rect,
    /// Uma linha que aparece, o começo dela e a distância até a seguinte.
    pub row: usize,
    pub top: f32,
    pub pitch: f32,
    /// Quanto a lista está rolada, e o máximo.
    pub offset: f32,
    pub most: f32,
}

impl App {
    /// `pressed` diz que o mouse foi apertado num lugar em que o retângulo pode começar. Devolve se há um.
    pub fn select_band(&mut self, ui: &egui::Ui, g: &Grid, pressed: bool) -> bool {
        let (at, began, down, dragging, esc, m, dt) = ui.input(|i| {
            let p = &i.pointer;
            (p.interact_pos(), p.primary_pressed(), p.primary_down(), p.is_decidedly_dragging(), i.key_pressed(Key::Escape), i.modifiers, i.stable_dt.min(0.1))
        });
        let line = |y: f32| g.row as f32 + (y - g.top) / g.pitch;
        if let Some(p) = at.filter(|p| pressed && began && g.body.contains(*p)) {
            let from = (p.x - g.body.left(), line(p.y));
            self.band = Some(Band { from, to: p, before: self.selected.clone(), add: m.shift, flip: m.command, open: false, rows: None, scroll: None });
        }
        let Some(mut b) = self.band.take() else { return false };
        b.to = at.unwrap_or(b.to);
        let first = dragging && !b.open;
        b.open |= dragging;
        if b.open && esc {
            self.selected = b.before;
            return true;
        }
        if first {
            // O teclado passa a valer para a lista, e não mais para o texto do editor.
            ui.memory_mut(|m| m.focused().into_iter().for_each(|id| m.surrender_focus(id)));
        }
        if b.open {
            let (start, end) = (b.from.1, line(b.to.y));
            let last = self.rows.len().saturating_sub(1);
            let top = start.min(end).max(0.0) as usize;
            let rows = (top < self.rows.len()).then(|| (top, (start.max(end) as usize).min(last)));
            if first || rows != b.rows {
                b.rows = rows;
                self.selected = if b.add || b.flip { b.before.clone() } else { HashSet::new() };
                if let Some((a, z)) = rows {
                    for r in &self.rows[a..=z] {
                        if !(b.flip && self.selected.remove(&r.path)) {
                            self.selected.insert(r.path.clone());
                        }
                    }
                    // O teclado segue de onde o mouse parou.
                    self.anchor = if end < start { a } else { z };
                }
                ui.ctx().request_repaint();
            }
            let corner = pos2(g.body.left() + b.from.0, g.top + (start - g.row as f32) * g.pitch);
            let accent = theme::now().accent;
            ui.painter().with_clip_rect(g.body).rect(Rect::from_two_pos(corner, b.to), 0.0, accent.gamma_multiply(0.18), Stroke::new(1.0, accent), StrokeKind::Inside);
            // Quanto mais longe da borda, mais depressa a lista rola.
            let past = (b.to.y + 6.0 - g.body.bottom()).max(0.0) - (g.body.top() + 6.0 - b.to.y).max(0.0);
            let to = (g.offset + past.clamp(-90.0, 90.0) * 12.0 * dt).clamp(0.0, g.most);
            b.scroll = (past != 0.0 && to != g.offset).then_some(to);
            if b.scroll.is_some() {
                ui.ctx().request_repaint();
            }
        }
        if down {
            self.band = Some(b);
        } else if let Some((a, _)) = b.rows.filter(|r| r.0 == r.1 && self.selected.len() == 1) {
            // Com um item só, a prévia aparece como num clique.
            let row = self.rows[a].clone();
            self.preview(&row);
        }
        true
    }
}
