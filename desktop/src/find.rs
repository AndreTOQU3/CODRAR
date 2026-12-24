//! Localizar e substituir no texto que está aberto no editor.
use crate::app::App;
use crate::editor::Editor;
use crate::theme;
use crate::views::muted;
use eframe::egui::{self, Align, Id, Key, Layout, Modifiers, RichText};
use rustyrar_core::cod::{lang::tr, t};
use std::sync::Arc;

/// Mais do que isso não é contado nem trocado de uma vez.
const MOST: usize = 100_000;

/// Com isto, o Esc chega a quem desenha o campo. Sem isto, o egui só tira o cursor dele.
pub const ESCAPE: egui::EventFilter = egui::EventFilter { tab: false, horizontal_arrows: true, vertical_arrows: true, escape: true };

/// A barra de localizar, que vale para todas as abas.
#[derive(Default)]
pub struct Find {
    pub open: bool,
    text: String,
    with: String,
    case: bool,
    word: bool,
    /// Com o campo de substituir.
    replace: bool,
    focus: bool,
    /// O último resultado de Substituir todas.
    done: Option<usize>,
}

/// Começo e fim de cada lugar em que o texto aparece, em letras.
pub type Spots = Arc<Vec<(usize, usize)>>;

fn ids() -> [Id; 2] {
    [Id::unique("localizar"), Id::unique("substituir")]
}

/// Onde `needle` aparece, sem que um lugar passe por cima do outro.
fn spots(text: &str, needle: &str, case: bool, word: bool) -> Vec<(usize, usize)> {
    // Letra por letra, para as posições continuarem as mesmas.
    let low = |s: &str| -> String {
        let one = |c: char| {
            let mut l = c.to_lowercase();
            match (l.next(), l.next()) {
                (Some(l), None) => l,
                _ => c,
            }
        };
        s.chars().map(one).collect()
    };
    let (hay, needle) = if case { (std::borrow::Cow::Borrowed(text), needle.to_owned()) } else { (low(text).into(), low(needle)) };
    if needle.is_empty() {
        return Vec::new();
    }
    let size = needle.chars().count();
    let part = |c: char| c.is_alphanumeric() || c == '_';
    let (mut out, mut from, mut at) = (Vec::new(), 0, 0);
    for (i, _) in hay.match_indices(&needle) {
        let whole = !hay[..i].ends_with(part) && !hay[i + needle.len()..].starts_with(part);
        if word && !whole {
            continue;
        }
        at += hay[from..i].chars().count();
        from = i;
        out.push((at, at + size));
        if out.len() == MOST {
            break;
        }
    }
    out
}

/// Guarda os lugares de um quadro para o outro enquanto o texto não muda.
#[derive(Default)]
struct Search;

impl egui::cache::ComputerMut<(&str, &str, bool, bool), Spots> for Search {
    fn compute(&mut self, (text, needle, case, word): (&str, &str, bool, bool)) -> Spots {
        Arc::new(spots(text, needle, case, word))
    }
}

/// O texto com cada um dos lugares trocado.
fn replaced(text: &str, spots: &[(usize, usize)], with: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut next = spots.iter().peekable();
    for (i, c) in text.chars().enumerate() {
        while next.peek().is_some_and(|s| i >= s.1) {
            next.next();
        }
        match next.peek() {
            Some(s) if i == s.0 => out.push_str(with),
            Some(s) if i > s.0 => {}
            _ => out.push(c),
        }
    }
    out
}

impl Find {
    /// Para a captura.
    pub fn show(&mut self, text: &str) {
        (self.open, self.replace, self.text) = (true, true, text.into());
    }

    fn spots(&self, ui: &egui::Ui, text: &str) -> Spots {
        ui.memory_mut(|m| m.caches.cache::<egui::cache::FrameCache<Spots, Search>>().get((text, self.text.as_str(), self.case, self.word)).clone())
    }
}

impl App {
    /// O cursor está no texto do editor ou na barra de localizar.
    fn finding(&self) -> bool {
        self.tabs.current().is_some_and(|e| e.focused(&self.ctx)) || ids().iter().any(|id| self.ctx.memory(|m| m.has_focus(*id)))
    }

    /// Ctrl+F e Ctrl+H no editor. Devolve se eles eram dele.
    pub fn open_find(&mut self, replace: bool) -> bool {
        if !self.finding() {
            return false;
        }
        let text = self.tabs.current().and_then(|e| e.chosen_text(&self.ctx));
        let at = self.tabs.at;
        if let Some(e) = self.tabs.all.get_mut(at) {
            e.keep(&self.ctx);
        }
        let f = &mut self.tabs.find;
        if let Some(t) = text {
            f.text = t;
        }
        (f.open, f.focus, f.done) = (true, true, None);
        f.replace |= replace;
        true
    }

    /// A barra em cima do texto. Devolve os lugares achados, para o texto mostrar.
    pub fn find_bar(&mut self, ui: &mut egui::Ui, e: &mut Editor, can: bool) -> Spots {
        let f = &mut self.tabs.find;
        if !f.open {
            return Spots::default();
        }
        let [find, with] = ids();
        let mut list = f.spots(ui, &e.text);
        let current = list.iter().position(|s| Some(*s) == e.chosen(ui.ctx()));
        let (mut step, mut close, mut one, mut all) = (0isize, false, false, false);
        let busy = self.dialog.is_some() || self.job.is_some();
        // Antes dos campos: um campo de uma linha solta o cursor com Enter e com Esc.
        let here = !busy && ui.memory(|m| m.has_focus(find) || m.has_focus(with));
        ui.input_mut(|i| {
            if !busy {
                step -= isize::from(i.consume_key(Modifiers::SHIFT, Key::F3));
                step += isize::from(i.consume_key(Modifiers::NONE, Key::F3));
            }
            if here {
                step -= isize::from(i.consume_key(Modifiers::SHIFT, Key::Enter));
                close = i.consume_key(Modifiers::NONE, Key::Escape);
            }
        });
        if here && ui.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Enter)) {
            if ui.memory(|m| m.has_focus(with)) { one = true } else { step += 1 }
        }
        let bar = ui.horizontal(|ui| {
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let word = tr("Fechar a busca", "Close find");
                let r = ui.button("✕").on_hover_text("Esc");
                r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, word));
                close |= r.clicked();
                if can && f.replace {
                    let any = !list.is_empty();
                    all = ui.add_enabled(any, egui::Button::new(tr("Substituir todas", "Replace all"))).clicked();
                    one |= ui.add_enabled(any, egui::Button::new(tr("Substituir", "Replace"))).on_hover_text("Enter").clicked();
                } else if can && ui.button(tr("Substituir…", "Replace…")).on_hover_text("Ctrl+H").clicked() {
                    f.replace = true;
                }
                ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                    let fields = if can && f.replace { 2.0 } else { 1.0 };
                    let width = ((ui.available_width() - 300.0) / fields).clamp(90.0, 260.0);
                    let r = ui.add(egui::TextEdit::singleline(&mut f.text).id(find).event_filter(ESCAPE).hint_text(tr("Localizar", "Find")).desired_width(width));
                    if std::mem::take(&mut f.focus) {
                        r.request_focus();
                        select_all(ui.ctx(), find, &f.text);
                    }
                    let mut changed = r.changed();
                    for (on, label, tip) in [(&mut f.case, "Aa", tr("Diferenciar maiúsculas", "Match case")), (&mut f.word, "ab|", tr("Palavra inteira", "Whole word"))] {
                        let r = ui.selectable_label(*on, label).on_hover_text(tip);
                        r.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, *on, tip));
                        if r.clicked() {
                            *on = !*on;
                            changed = true;
                        }
                    }
                    for (d, icon, tip) in [(-1, "⬆", tr("Anterior (Shift+F3)", "Previous (Shift+F3)")), (1, "⬇", tr("Próximo (F3)", "Next (F3)"))] {
                        let r = ui.add_enabled(!list.is_empty(), egui::Button::new(icon)).on_hover_text(tip);
                        r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, tip));
                        if r.clicked() {
                            step += d;
                        }
                    }
                    let text = match (f.done, current) {
                        (Some(n), _) if !changed => t!("Trocadas: {n}", "Replaced: {n}"),
                        _ if f.text.is_empty() => String::new(),
                        (_, Some(i)) => t!("{} de {}", "{} of {}", i + 1, list.len()),
                        _ if list.is_empty() => tr("Nada", "None").to_owned(),
                        _ => t!("{} lugares", "{} places", list.len()),
                    };
                    let color = if list.is_empty() && !f.text.is_empty() && f.done.is_none() { theme::now().danger } else { theme::now().muted };
                    ui.label(RichText::new(text).color(color));
                    if can && f.replace {
                        ui.label(muted(tr("por", "with")));
                        ui.add(egui::TextEdit::singleline(&mut f.with).id(with).event_filter(ESCAPE).hint_text(tr("Substituir por", "Replace with")).desired_width(width));
                    }
                    if changed {
                        f.done = None;
                        list = f.spots(ui, &e.text);
                        // Enquanto a pessoa escreve, o texto já rola até o primeiro lugar a partir do cursor.
                        let from = e.chosen(ui.ctx()).map_or(0, |c| c.0);
                        if let Some(s) = list.iter().find(|s| s.0 >= from).or(list.first()) {
                            e.choose(s.0, s.1);
                        }
                    }
                });
            });
        });
        // Depois de um clique num botão da barra, o teclado volta para ela.
        let bar = bar.response.rect;
        if !close && ui.memory(|m| m.focused().is_none()) && ui.input(|i| i.pointer.primary_released() && i.pointer.interact_pos().is_some_and(|p| bar.contains(p))) {
            ui.memory_mut(|m| m.request_focus(find));
        }
        if all && !list.is_empty() {
            let text = replaced(&e.text, &list, &f.with);
            f.done = Some(list.len());
            e.rewrite(ui.ctx(), text);
            list = f.spots(ui, &e.text);
        } else if one && !list.is_empty() {
            f.done = None;
            match current {
                Some(i) => {
                    let s = list[i];
                    let after = s.0 + f.with.chars().count();
                    e.rewrite(ui.ctx(), replaced(&e.text, &[s], &f.with));
                    list = f.spots(ui, &e.text);
                    if let Some(n) = list.iter().find(|x| x.0 >= after).or(list.first()) {
                        e.choose(n.0, n.1);
                    } else {
                        e.choose(after, after);
                    }
                }
                // A primeira vez só mostra o que vai ser trocado.
                None => step = 1,
            }
        }
        if step != 0 && !list.is_empty() {
            f.done = None;
            let (from, to) = e.chosen(ui.ctx()).unwrap_or_default();
            let i = if step > 0 {
                let next = if from == to { from } else { from + 1 };
                list.partition_point(|s| s.0 < next) % list.len()
            } else {
                (list.partition_point(|s| s.0 < from) + list.len() - 1) % list.len()
            };
            e.choose(list[i].0, list[i].1);
        }
        if close {
            (f.open, f.done) = (false, None);
            if let Some(s) = e.chosen(ui.ctx()) {
                e.choose(s.0, s.1);
            }
            e.focus();
            return Spots::default();
        }
        list
    }
}

/// Seleciona o que já está escrito num campo, para a pessoa escrever por cima.
fn select_all(ctx: &egui::Context, id: Id, text: &str) {
    use egui::text::{CCursor, CCursorRange};
    let mut state = egui::TextEdit::load_state(ctx, id).unwrap_or_default();
    state.cursor.set_char_range(Some(CCursorRange::two(CCursor::new(0), CCursor::new(text.chars().count()))));
    egui::TextEdit::store_state(ctx, id, state);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn acha_e_troca_sem_perder_o_lugar() {
        let text = "Ação ação AÇÃO reação\nİ ação";
        let all = spots(text, "ação", false, false);
        assert_eq!(all, [(0, 4), (5, 9), (10, 14), (17, 21), (24, 28)]);
        assert_eq!(spots(text, "ação", true, false), [(5, 9), (17, 21), (24, 28)]);
        assert_eq!(spots(text, "ação", true, true), [(5, 9), (24, 28)]);
        assert_eq!(spots("aaaa", "aa", true, false), [(0, 2), (2, 4)]);
        assert!(spots(text, "", false, false).is_empty() && spots("", "a", false, false).is_empty());
        assert_eq!(replaced(text, &all, "x"), "x x x rex\nİ x");
        assert_eq!(replaced("aaaa", &spots("aaaa", "aa", true, false), ""), "");
        assert_eq!(replaced("a.b", &[(1, 2)], "..."), "a...b");
    }
}
