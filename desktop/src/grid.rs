//! Uma tabela .csv em grade. O texto do editor continua sendo o que vale: cada célula é um trecho dele, e mudar uma troca
//! só esse trecho.
use crate::drag;
use crate::theme;
use crate::views::muted;
use eframe::egui::text::{CCursor, CCursorRange};
use eframe::egui::{self, Align, Event, Key, Layout, Modifiers, RichText, Sense};
use egui_extras::{Column, TableBuilder};
use rustyrar_core::cod::{lang::tr, t};
use std::borrow::Cow;
use std::ops::Range;

/// Mais colunas do que isso deixariam a janela lenta, e nenhuma tabela dos jogos chega perto.
const MOST: usize = 256;
const HEIGHT: f32 = 22.0;

#[derive(Default)]
pub struct Grid {
    /// O texto de onde saíram as linhas.
    text: String,
    rows: Vec<Vec<Range<usize>>>,
    columns: usize,
    widths: Vec<f32>,
    /// A célula com o cursor, e a outra ponta do que está selecionado.
    at: (usize, usize),
    end: (usize, usize),
    /// O que está sendo escrito na célula do cursor.
    writing: Option<String>,
    focus: bool,
    follow: bool,
    past: Vec<String>,
    future: Vec<String>,
}

/// As células de cada linha, com as aspas. Uma célula entre aspas pode ter vírgulas e quebras de linha.
fn parse(text: &str) -> Vec<Vec<Range<usize>>> {
    let b = text.as_bytes();
    let (mut rows, mut row, mut start, mut i) = (Vec::new(), Vec::new(), 0, 0);
    while i <= b.len() {
        if i == start && b.get(i) == Some(&b'"') {
            // Até as aspas que fecham. Aspas dobradas são uma letra.
            let mut j = i + 1;
            while j < b.len() {
                match b[j] {
                    b'"' if b.get(j + 1) == Some(&b'"') => j += 2,
                    b'"' => break,
                    _ => j += 1,
                }
            }
            // Sem as aspas do fim, elas são só uma letra da célula.
            if j < b.len() {
                i = j + 1;
            }
        }
        match b.get(i) {
            Some(b',') => {
                row.push(start..i);
                start = i + 1;
            }
            Some(b'\n') | None => {
                // Depois da última quebra de linha não há outra linha.
                if i < b.len() || start < i || !row.is_empty() {
                    row.push(start..i);
                    rows.push(std::mem::take(&mut row));
                }
                start = i + 1;
            }
            _ => {}
        }
        i += 1;
    }
    rows
}

/// O conteúdo de uma célula, sem as aspas de fora.
fn value(raw: &str) -> Cow<'_, str> {
    match raw.strip_prefix('"').and_then(|r| r.strip_suffix('"')) {
        Some(inner) if inner.contains("\"\"") => inner.replace("\"\"", "\"").into(),
        Some(inner) => inner.into(),
        None => raw.into(),
    }
}

/// O contrário de `value`.
fn quoted(v: &str) -> String {
    if v.contains([',', '\n', '"']) { format!("\"{}\"", v.replace('"', "\"\"")) } else { v.to_owned() }
}

impl Grid {
    fn read(&mut self, text: &str) {
        if self.text == text && !self.rows.is_empty() {
            return;
        }
        self.text = text.to_owned();
        self.rows = parse(text);
        if self.rows.is_empty() {
            self.rows.push(vec![0..0]);
        }
        self.columns = self.rows.iter().map(Vec::len).max().unwrap_or(1).min(MOST);
        if self.widths.len() != self.columns {
            let width = |c: usize| {
                let most = self.rows.iter().take(400).filter_map(|r| r.get(c)).map(|r| r.len()).max().unwrap_or(0);
                (most as f32 * 7.6 + 18.0).clamp(54.0, 260.0)
            };
            self.widths = (0..self.columns).map(width).collect();
        }
        let last = (self.rows.len() - 1, self.columns - 1);
        for p in [&mut self.at, &mut self.end] {
            *p = (p.0.min(last.0), p.1.min(last.1));
        }
    }

    fn cell(&self, (r, c): (usize, usize)) -> Cow<'_, str> {
        self.rows.get(r).and_then(|x| x.get(c)).map_or(Cow::Borrowed(""), |x| value(&self.text[x.clone()]))
    }

    /// Linhas e colunas selecionadas, do começo ao fim.
    fn area(&self) -> (Range<usize>, Range<usize>) {
        let span = |a: usize, b: usize| a.min(b)..a.max(b) + 1;
        (span(self.at.0, self.end.0), span(self.at.1, self.end.1))
    }

    /// O texto com outras células. As linhas e colunas que faltam são criadas.
    fn with(&self, cells: &[((usize, usize), &str)]) -> String {
        let mut rows: Vec<Option<Vec<String>>> = vec![None; self.rows.len().max(cells.iter().map(|x| x.0.0 + 1).max().unwrap_or(0))];
        for ((r, c), v) in cells {
            let row = rows[*r].get_or_insert_with(|| self.rows.get(*r).map(|x| x.iter().map(|s| self.text[s.clone()].to_owned()).collect()).unwrap_or_default());
            if row.len() <= *c {
                row.resize(c + 1, String::new());
            }
            // Uma célula que não mudou fica com as aspas que já tinha.
            if value(&row[*c]) != *v {
                row[*c] = quoted(v);
            }
        }
        let mut out = String::with_capacity(self.text.len() + 64);
        let mut end = 0;
        for (r, new) in rows.into_iter().enumerate() {
            match self.rows.get(r).map(|x| x[0].start..x[x.len() - 1].end) {
                Some(old) => {
                    out.push_str(&self.text[end..old.start]);
                    out.push_str(&new.map_or_else(|| self.text[old.clone()].to_owned(), |n| n.join(",")));
                    end = old.end;
                }
                None => {
                    if r == self.rows.len() {
                        out.push_str(&self.text[end..]);
                        end = self.text.len();
                    }
                    if !out.is_empty() && !out.ends_with('\n') {
                        out.push('\n');
                    }
                    out.push_str(&new.unwrap_or_default().join(","));
                    out.push('\n');
                }
            }
        }
        out.push_str(&self.text[end..]);
        out
    }

    /// As linhas inteiras de `rows`, com a quebra do fim.
    fn lines(&self, rows: &Range<usize>) -> Range<usize> {
        let start = self.rows[rows.start][0].start;
        start..self.rows.get(rows.end).map_or(self.text.len(), |r| r[0].start)
    }

    fn without(&self, rows: &Range<usize>) -> String {
        let cut = self.lines(rows);
        format!("{}{}", &self.text[..cut.start], &self.text[cut.end..])
    }

    /// O texto com uma linha nova depois de `row`: vazia, ou igual a ela.
    fn after(&self, row: usize, copy: bool) -> String {
        let line = self.lines(&(row..row + 1));
        let old = self.text[line.clone()].trim_end_matches('\n');
        let new = if copy { old.to_owned() } else { ",".repeat(self.rows[row].len() - 1) };
        // Uma linha vazia de uma coluna só continua sendo uma linha.
        format!("{}{old}\n{new}\n{}", &self.text[..line.start], &self.text[line.end..])
    }

    fn change(&mut self, text: &mut String, new: String) -> bool {
        if *text == new {
            return false;
        }
        self.past.push(std::mem::replace(text, new));
        if self.past.len() > 200 {
            self.past.remove(0);
        }
        self.future.clear();
        self.read(text);
        true
    }

    fn turn(&mut self, text: &mut String, redo: bool) -> bool {
        let (from, to) = if redo { (&mut self.future, &mut self.past) } else { (&mut self.past, &mut self.future) };
        let Some(old) = from.pop() else { return false };
        to.push(std::mem::replace(text, old));
        self.read(text);
        true
    }

    fn go(&mut self, r: isize, c: isize, extend: bool) {
        let from = if extend { self.end } else { self.at };
        let to = (from.0.saturating_add_signed(r).min(self.rows.len() - 1), from.1.saturating_add_signed(c).min(self.columns - 1));
        self.end = to;
        if !extend {
            self.at = to;
        }
        self.follow = true;
    }

    pub fn focus(&mut self) {
        self.focus = true;
    }

    /// Vai para uma linha do texto, contada a partir de 1.
    pub fn go_to(&mut self, text: &str, line: usize) {
        self.read(text);
        let at: usize = text.split_inclusive('\n').take(line.saturating_sub(1)).map(str::len).sum();
        let row = self.rows.partition_point(|r| r[0].start <= at).saturating_sub(1);
        (self.at, self.end, self.follow, self.focus) = ((row, 0), (row, 0), true, true);
    }

    /// A linha do texto onde está a célula do cursor, contada a partir de 1.
    pub fn line(&self) -> usize {
        let start = self.rows.get(self.at.0).map_or(0, |r| r[0].start);
        self.text[..start].matches('\n').count() + 1
    }

    fn copied(&self) -> String {
        let (rows, columns) = self.area();
        // Uma célula com quebra de linha ou tabulação vai entre aspas, como os programas de planilha esperam.
        let one = |p| {
            let v = self.cell(p);
            if v.contains(['\n', '\t']) { format!("\"{}\"", v.replace('"', "\"\"")) } else { v.into_owned() }
        };
        rows.map(|r| columns.clone().map(|c| one((r, c))).collect::<Vec<_>>().join("\t")).collect::<Vec<_>>().join("\n")
    }

    fn pasted(&self, clip: &str) -> String {
        let clip = clip.trim_end_matches('\n');
        let (rows, columns) = self.area();
        let start = (rows.start, columns.start);
        let block: Vec<Vec<&str>> = clip.split('\n').map(|l| l.split('\t').collect()).collect();
        let one = block.len() == 1 && block[0].len() == 1;
        let cells: Vec<((usize, usize), &str)> = if one {
            // Um valor só vale para tudo o que está selecionado.
            rows.flat_map(|r| columns.clone().map(move |c| ((r, c), clip))).collect()
        } else {
            block.iter().enumerate().flat_map(|(r, l)| l.iter().enumerate().map(move |(c, v)| ((start.0 + r, start.1 + c), *v))).filter(|x| x.0.1 < MOST).collect()
        };
        self.with(&cells)
    }

    /// Guarda o que estava sendo escrito.
    fn commit(&mut self, text: &mut String) -> bool {
        let Some(new) = self.writing.take() else { return false };
        let new = self.with(&[(self.at, &new)]);
        self.focus = true;
        self.change(text, new)
    }

    /// Desenha a grade. Devolve se o texto mudou.
    pub fn show(&mut self, ui: &mut egui::Ui, id: egui::Id, text: &mut String, can: bool, free: bool) -> bool {
        self.read(text);
        let mut changed = false;
        let has = ui.memory(|m| m.has_focus(id));
        if has && free && self.writing.is_none() {
            changed |= self.keys(ui, text, can);
        }
        let (rows, columns) = self.area();
        ui.horizontal(|ui| {
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if can {
                    let mut new = None;
                    if ui.small_button(tr("Apagar linha", "Delete row")).clicked() {
                        new = Some(self.without(&rows));
                    }
                    if ui.small_button(tr("Duplicar linha", "Duplicate row")).clicked() {
                        new = Some(self.after(rows.end - 1, true));
                    }
                    if ui.small_button(tr("+ Linha", "+ Row")).on_hover_text(tr("Uma linha vazia abaixo desta", "An empty row below this one")).clicked() {
                        new = Some(self.after(rows.end - 1, false));
                    }
                    if let Some(new) = new {
                        // O que estava sendo escrito não pode ir para outra linha.
                        self.writing = None;
                        changed |= self.change(text, new);
                        self.focus = true;
                    }
                }
                ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                    let at = if rows.len() * columns.len() > 1 {
                        t!("{} × {} células", "{} × {} cells", rows.len(), columns.len())
                    } else {
                        t!("Linha {}, coluna {}", "Row {}, column {}", self.at.0, self.at.1)
                    };
                    ui.label(muted(at).small()).on_hover_text(tr("Contadas a partir de 0, como o tableLookup dos scripts.", "Counted from 0, like tableLookup in the scripts."));
                    let full = self.cell(self.at).into_owned();
                    ui.add(egui::Label::new(RichText::new(full).monospace().small()).truncate());
                });
            });
        });
        let p = theme::now();
        let area = ui.available_rect_before_wrap();
        ui.painter().rect_filled(area, 6.0, p.bg);
        let back = ui.interact(area, id, Sense::click());
        if std::mem::take(&mut self.focus) && free && self.writing.is_none() || back.clicked() {
            ui.memory_mut(|m| m.request_focus(id));
        }
        ui.memory_mut(|m| m.set_focus_lock_filter(id, egui::EventFilter { tab: true, horizontal_arrows: true, vertical_arrows: true, escape: false }));
        let (rows, columns) = self.area();
        let (mut clicked, mut open, mut done) = (None, false, None);
        let follow = std::mem::take(&mut self.follow);
        let extend = ui.input(|i| i.modifiers.shift);
        let cell_id = id.with("celula");
        ui.style_mut().interaction.selectable_labels = false;
        ui.spacing_mut().item_spacing = egui::vec2(1.0, 0.0);
        egui::ScrollArea::horizontal().id_salt(id.with("lado")).auto_shrink(false).show(ui, |ui| {
            let mut table = TableBuilder::new(ui).id_salt(id).striped(true).auto_shrink(false).min_scrolled_height(0.0).sense(Sense::click()).cell_layout(Layout::left_to_right(Align::Center)).column(Column::exact(46.0));
            for w in &self.widths {
                table = table.column(Column::initial(*w).at_least(30.0).clip(true).resizable(true));
            }
            if follow {
                table = table.scroll_to_row(self.end.0, None);
            }
            table
                .header(HEIGHT, |mut h| {
                    h.col(|_| {});
                    for c in 0..self.columns {
                        h.col(|ui| {
                            ui.add_space(4.0);
                            ui.label(muted(c.to_string()).small());
                        });
                    }
                })
                .body(|body| {
                    body.rows(HEIGHT, self.rows.len(), |mut line| {
                        let r = line.index();
                        line.col(|ui| {
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                ui.add_space(6.0);
                                ui.label(RichText::new(r.to_string()).monospace().small().color(if r == self.at.0 { p.text } else { p.muted }));
                            });
                        });
                        for c in 0..self.columns {
                            let here = (r, c) == self.at;
                            let (_, response) = line.col(|ui| {
                                let rect = ui.max_rect();
                                if rows.contains(&r) && columns.contains(&c) {
                                    ui.painter().rect_filled(rect, 0.0, p.accent.gamma_multiply(if here { 0.35 } else { 0.2 }));
                                }
                                if here {
                                    if follow {
                                        ui.scroll_to_rect(rect, None);
                                    }
                                    if let Some(w) = &mut self.writing {
                                        if !ui.memory(|m| m.has_focus(cell_id)) {
                                            // Quem começa a escrever começa no fim do que já está ali.
                                            let mut state = egui::text_edit::TextEditState::default();
                                            state.cursor.set_char_range(Some(CCursorRange::one(CCursor::new(w.chars().count()))));
                                            egui::TextEdit::store_state(ui.ctx(), cell_id, state);
                                        }
                                        let edit = egui::TextEdit::singleline(w).id(cell_id).event_filter(egui::EventFilter { tab: true, ..crate::find::ESCAPE }).font(egui::TextStyle::Monospace).frame(egui::Frame::NONE).margin(egui::vec2(4.0, 2.0)).desired_width(f32::INFINITY);
                                        let keys = ui.input_mut(|i| [i.consume_key(Modifiers::NONE, Key::Tab), i.consume_key(Modifiers::NONE, Key::Escape)]);
                                        let s = ui.add(edit);
                                        if keys[0] {
                                            done = Some((true, 0, 1));
                                        } else if keys[1] {
                                            done = Some((false, 0, 0));
                                        } else if s.lost_focus() {
                                            let enter = ui.input(|i| i.key_pressed(Key::Enter));
                                            done = Some((true, isize::from(enter), 0));
                                        } else if !s.has_focus() {
                                            s.request_focus();
                                        }
                                        return;
                                    }
                                    ui.painter().rect_stroke(rect.shrink(0.5), 2.0, egui::Stroke::new(1.5, p.accent), egui::StrokeKind::Inside);
                                }
                                ui.add_space(4.0);
                                let v = self.cell((r, c));
                                if !v.is_empty() {
                                    let v = if v.contains('\n') { v.replace('\n', "⏎") } else { v.into_owned() };
                                    ui.add(egui::Label::new(RichText::new(v).monospace()).truncate());
                                }
                            });
                            if response.clicked() {
                                clicked = Some((r, c));
                                open |= response.double_clicked();
                            }
                        }
                    });
                });
        });
        if let Some((keep, r, c)) = done {
            if keep {
                changed |= self.commit(text);
            } else {
                self.writing = None;
                self.focus = true;
            }
            if (r, c) != (0, 0) {
                self.go(r, c, false);
            }
            ui.ctx().request_repaint();
        }
        if let Some(to) = clicked {
            changed |= self.commit(text);
            self.end = to;
            if !extend {
                self.at = to;
            }
            if open && can {
                self.writing = Some(self.cell(to).into_owned());
            } else {
                ui.memory_mut(|m| m.request_focus(id));
            }
        }
        changed
    }

    /// As teclas de quem está na grade, e não dentro de uma célula.
    fn keys(&mut self, ui: &egui::Ui, text: &mut String, can: bool) -> bool {
        let events = ui.input_mut(|i| {
            let (mine, rest) = std::mem::take(&mut i.events).into_iter().partition(|e| matches!(e, Event::Key { pressed: true, .. } | Event::Text(_) | Event::Paste(_) | Event::Copy | Event::Cut));
            i.events = rest;
            mine as Vec<Event>
        });
        let mut changed = false;
        let mut left = Vec::new();
        for e in events {
            match e {
                Event::Key { key, modifiers: m, .. } => {
                    let page = if m.command { isize::MAX / 2 } else { 15 };
                    match key {
                        Key::ArrowDown => self.go(1, 0, m.shift),
                        Key::ArrowUp => self.go(-1, 0, m.shift),
                        Key::ArrowRight => self.go(0, 1, m.shift),
                        Key::ArrowLeft => self.go(0, -1, m.shift),
                        Key::PageDown => self.go(15, 0, m.shift),
                        Key::PageUp => self.go(-15, 0, m.shift),
                        Key::Home => self.go(if m.command { -page } else { 0 }, isize::MIN / 2, m.shift),
                        Key::End => self.go(if m.command { page } else { 0 }, isize::MAX / 2, m.shift),
                        Key::Tab => self.go(0, if m.shift { -1 } else { 1 }, false),
                        Key::A if m.command => {
                            self.at = (0, 0);
                            self.end = (self.rows.len() - 1, self.columns - 1);
                        }
                        Key::C if m.command => drop(drag::copy_text(&self.copied())),
                        Key::X if m.command && can => {
                            if drag::copy_text(&self.copied()).is_ok() {
                                changed |= self.clear(text);
                            }
                        }
                        Key::V if m.command && can => {
                            if let Some(clip) = drag::clipboard_text() {
                                let new = self.pasted(&clip);
                                changed |= self.change(text, new);
                            }
                        }
                        Key::Z if m.command => changed |= self.turn(text, m.shift),
                        Key::Y if m.command => changed |= self.turn(text, true),
                        Key::Delete | Key::Backspace if can => changed |= self.clear(text),
                        Key::Enter | Key::F2 if can => {
                            self.end = self.at;
                            self.writing = Some(self.cell(self.at).into_owned());
                        }
                        // Ctrl+S, Esc e as outras são da janela.
                        _ => left.push(Event::Key { key, physical_key: None, pressed: true, repeat: false, modifiers: m }),
                    }
                }
                // Escrever sobre uma célula troca o conteúdo dela.
                Event::Text(t) if can => {
                    self.end = self.at;
                    self.writing.get_or_insert_default().push_str(&t);
                }
                _ => {}
            }
        }
        ui.input_mut(|i| i.events.extend(left));
        changed
    }

    fn clear(&mut self, text: &mut String) -> bool {
        let (rows, columns) = self.area();
        let there = |p: &(usize, usize)| p.1 < self.rows[p.0].len();
        let cells: Vec<((usize, usize), &str)> = rows.flat_map(|r| columns.clone().map(move |c| (r, c))).filter(there).map(|p| (p, "")).collect();
        let new = self.with(&cells);
        self.change(text, new)
    }

    #[cfg(test)]
    pub fn place(&self) -> (usize, usize) {
        self.at
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn grid(text: &str) -> Grid {
        let mut g = Grid::default();
        g.read(text);
        g
    }

    #[test]
    fn le_e_muda_so_a_celula() {
        let text = "a,b,c\n\"x, y\",\"diz \"\"oi\"\"\",\n\n1,\"dois\nlinhas\",3";
        let g = grid(text);
        assert_eq!(g.rows.iter().map(Vec::len).collect::<Vec<_>>(), [3, 3, 1, 3]);
        assert_eq!((g.cell((1, 0)), g.cell((1, 1)), g.cell((1, 2)), g.cell((3, 1)), g.cell((9, 9))), ("x, y".into(), "diz \"oi\"".into(), "".into(), "dois\nlinhas".into(), "".into()));
        // Regravar o mesmo valor não mexe nas aspas.
        assert_eq!(g.with(&[((1, 0), "x, y"), ((3, 1), "dois\nlinhas")]), text);
        assert_eq!(g.with(&[((0, 1), "B")]), text.replacen("a,b", "a,B", 1));
        assert_eq!(g.with(&[((1, 1), "um, dois")]), text.replace("\"diz \"\"oi\"\"\"", "\"um, dois\""));
        // Uma célula depois do fim da linha, e uma linha depois do fim da tabela.
        assert_eq!(g.with(&[((2, 2), "z")]), text.replace("\n\n", "\n,,z\n"));
        assert_eq!(g.with(&[((5, 1), "z")]), format!("{text}\n\n,z\n"));
    }

    #[test]
    fn linhas_blocos_e_desfazer() {
        let mut text = "a,b\n1,2\n3,4\n".to_owned();
        let mut g = grid(&text);
        assert_eq!((g.without(&(1..2)), g.without(&(1..3)), g.after(0, true), g.after(2, false)), ("a,b\n3,4\n".into(), "a,b\n".into(), "a,b\na,b\n1,2\n3,4\n".into(), "a,b\n1,2\n3,4\n,\n".into()));
        assert_eq!(grid("a,b").after(0, false), "a,b\n,\n");
        (g.at, g.end) = ((1, 0), (2, 1));
        assert_eq!(g.copied(), "1\t2\n3\t4");
        assert_eq!(g.pasted("x"), "a,b\nx,x\nx,x\n");
        assert_eq!(g.pasted("p\tq\tr\ns\tt\n"), "a,b\np,q,r\ns,t\n");
        let new = g.pasted("x");
        assert!(g.change(&mut text, new) && g.clear(&mut text) && text == "a,b\n,\n,\n");
        assert!(g.turn(&mut text, false) && g.turn(&mut text, false) && !g.turn(&mut text, false) && text == "a,b\n1,2\n3,4\n");
        assert!(g.turn(&mut text, true) && text == "a,b\nx,x\nx,x\n");
        assert_eq!(grid("").rows.len(), 1);
        assert_eq!(grid("\"sem fim,2\n3").rows.len(), 2);
    }
}
