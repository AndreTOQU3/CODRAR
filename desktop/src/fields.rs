//! Uma arma em campos. O arquivo dela é um texto só, em pares `chave\valor`, e aqui cada par vira uma linha com nome.
//! O texto do editor continua sendo o que vale: mudar um campo troca só o valor dele.
use crate::theme;
use crate::views::muted;
use eframe::egui::{self, Align, Key, Layout, Modifiers, RichText, Sense};
use egui_extras::{Column, TableBuilder};
use rustyrar_core::cod::{lang::tr, t};
use std::collections::{HashMap, HashSet};
use std::ops::Range;
use std::sync::LazyLock;

const HEIGHT: f32 = 28.0;
/// Quebras de linha aparecem com esta letra, que não existe nos textos dos jogos.
const BREAK: char = '⏎';

/// Os campos que mais gente muda, na ordem em que aparecem. Sem chave, é o título de um grupo.
const MAIN: &[(&str, &str, &str)] = &[
    ("", "Geral", "General"),
    ("displayName", "Nome (código do texto)", "Name (text code)"),
    ("weaponClass", "Classe", "Class"),
    ("inventoryType", "Lugar no inventário", "Inventory slot"),
    ("fireType", "Tipo de disparo", "Fire type"),
    ("gunModel", "Modelo na mão", "Viewmodel"),
    ("worldModel", "Modelo no chão", "World model"),
    ("hudIcon", "Ícone", "Icon"),
    ("", "Dano", "Damage"),
    ("damage", "Dano de perto", "Damage up close"),
    ("minDamage", "Dano de longe", "Damage far away"),
    ("maxDamageRange", "O dano de perto vale até", "Full damage up to"),
    ("minDamageRange", "O dano de longe vale a partir de", "Lowest damage from"),
    ("playerDamage", "Dano em jogadores", "Damage to players"),
    ("meleeDamage", "Dano da coronhada ou faca", "Melee damage"),
    ("shotCount", "Projéteis por tiro", "Pellets per shot"),
    ("penetrateType", "Atravessa paredes", "Wall penetration"),
    ("locHead", "Multiplicador na cabeça", "Head multiplier"),
    ("locNeck", "Multiplicador no pescoço", "Neck multiplier"),
    ("explosionInnerDamage", "Dano no centro da explosão", "Damage at explosion center"),
    ("explosionOuterDamage", "Dano na borda da explosão", "Damage at explosion edge"),
    ("explosionRadius", "Raio da explosão", "Explosion radius"),
    ("", "Munição", "Ammo"),
    ("clipSize", "Balas no pente", "Clip size"),
    ("maxAmmo", "Munição máxima", "Max ammo"),
    ("startAmmo", "Munição inicial", "Starting ammo"),
    ("unlimitedAmmo", "Munição infinita", "Unlimited ammo"),
    ("ammoName", "Nome da munição", "Ammo name"),
    ("clipName", "Nome do pente", "Clip name"),
    ("", "Tempos, em segundos", "Times, in seconds"),
    ("fireTime", "Entre um tiro e outro", "Between shots"),
    ("burstFireDelay", "Entre uma rajada e outra", "Between bursts"),
    ("rechamberTime", "Puxar o ferrolho", "Rechamber"),
    ("reloadTime", "Recarregar", "Reload"),
    ("reloadEmptyTime", "Recarregar vazia", "Reload when empty"),
    ("reloadAddTime", "Quando a munição entra, ao recarregar", "When ammo is added, reloading"),
    ("raiseTime", "Sacar", "Raise"),
    ("dropTime", "Guardar", "Put away"),
    ("meleeTime", "Coronhada ou faca", "Melee"),
    ("", "Movimento e mira", "Movement and aiming"),
    ("moveSpeedScale", "Velocidade ao andar", "Walking speed"),
    ("adsMoveSpeedScale", "Velocidade ao mirar", "Aiming speed"),
    ("sprintDurationScale", "Duração da corrida", "Sprint duration"),
    ("aimDownSight", "Dá para mirar", "Can aim down sights"),
    ("adsTransInTime", "Tempo para mirar", "Time to aim"),
    ("adsTransOutTime", "Tempo para parar de mirar", "Time to stop aiming"),
    ("adsZoomFov", "Campo de visão ao mirar", "Field of view when aiming"),
    ("adsZoomFov1", "Campo de visão ao mirar", "Field of view when aiming"),
    ("adsSpread", "Espalhamento ao mirar", "Spread when aiming"),
    ("hipSpreadStandMin", "Espalhamento mínimo sem mirar", "Lowest hip spread"),
    ("hipSpreadMax", "Espalhamento máximo sem mirar", "Highest hip spread"),
    ("", "Recuo", "Recoil"),
    ("adsViewKickPitchMin", "Para cima, mirando (mínimo)", "Up, aiming (lowest)"),
    ("adsViewKickPitchMax", "Para cima, mirando (máximo)", "Up, aiming (highest)"),
    ("adsViewKickYawMin", "Para os lados, mirando (mínimo)", "Sideways, aiming (lowest)"),
    ("adsViewKickYawMax", "Para os lados, mirando (máximo)", "Sideways, aiming (highest)"),
    ("hipViewKickPitchMin", "Para cima, sem mirar (mínimo)", "Up, from the hip (lowest)"),
    ("hipViewKickPitchMax", "Para cima, sem mirar (máximo)", "Up, from the hip (highest)"),
    ("hipViewKickYawMin", "Para os lados, sem mirar (mínimo)", "Sideways, from the hip (lowest)"),
    ("hipViewKickYawMax", "Para os lados, sem mirar (máximo)", "Sideways, from the hip (highest)"),
    ("", "Projéteis, sons e efeitos", "Projectiles, sounds and effects"),
    ("projectileSpeed", "Velocidade do projétil", "Projectile speed"),
    ("projectileModel", "Modelo do projétil", "Projectile model"),
    ("projExplosionEffect", "Efeito da explosão", "Explosion effect"),
    ("fuseTime", "Tempo até explodir", "Time to explode"),
    ("fireSoundPlayer", "Som do tiro, para quem atira", "Fire sound, for the shooter"),
    ("fireSound", "Som do tiro, para os outros", "Fire sound, for the others"),
    ("viewFlashEffect", "Clarão do tiro, para quem atira", "Muzzle flash, for the shooter"),
    ("worldFlashEffect", "Clarão do tiro, para os outros", "Muzzle flash, for the others"),
    ("tracerType", "Rastro da bala", "Tracer"),
];

/// As opções de cada campo por jogo, e os campos de sim ou não.
static KNOWN: LazyLock<(HashMap<(u8, &str), Vec<&str>>, HashSet<&str>)> = LazyLock::new(|| {
    let (mut options, mut flags) = (HashMap::new(), HashSet::new());
    for l in include_str!("fields.txt").lines().filter(|l| !l.starts_with('#')) {
        let mut p = l.split('|');
        match p.next() {
            Some("0") => flags.extend(p),
            Some(g) => drop(p.next().map(|k| options.insert((g.as_bytes()[0], k), p.collect()))),
            None => {}
        }
    }
    (options, flags)
});

#[derive(Default, Clone, Copy, PartialEq)]
enum Show {
    #[default]
    Main,
    All,
    Changed,
}

/// Uma linha da lista: o título de um grupo ou um campo.
#[derive(Clone, Copy)]
enum Row {
    Title(&'static str),
    Field(usize),
}

#[derive(Default)]
pub struct Fields {
    text: String,
    /// Onde estão a chave e o valor de cada campo.
    pairs: Vec<(Range<usize>, Range<usize>)>,
    /// O texto salvo, e os valores dele.
    saved: String,
    old: HashMap<String, String>,
    show: Show,
    filter: String,
    past: Vec<String>,
    future: Vec<String>,
    /// O campo que mudou por último: escrever nele várias letras é uma mudança só.
    last: Option<usize>,
    /// O cursor está num dos campos.
    inside: bool,
}

/// O texto é uma arma ou outro item em pares `chave\valor`.
pub fn fits(text: &str) -> bool {
    text.split_once('\\').is_some_and(|(head, _)| head.ends_with("FILE") && head.bytes().all(|c| c.is_ascii_uppercase())) && text.matches('\\').count() % 2 == 0
}

fn parse(text: &str) -> Vec<(Range<usize>, Range<usize>)> {
    // Uma quebra de linha no fim do arquivo não faz parte do último valor.
    let end = text.trim_end_matches('\n').len();
    let mut cuts: Vec<usize> = text[..end].match_indices('\\').map(|x| x.0).collect();
    cuts.push(end);
    cuts.windows(3).step_by(2).map(|w| (w[0] + 1..w[1], w[1] + 1..w[2])).collect()
}

fn label(key: &str) -> Option<&'static str> {
    MAIN.iter().find(|m| !m.0.is_empty() && m.0.eq_ignore_ascii_case(key)).map(|m| tr(m.1, m.2))
}

fn number(v: &str) -> Option<f64> {
    v.trim().parse().ok().filter(|n: &f64| n.is_finite())
}

impl Fields {
    fn read(&mut self, text: &str, saved: &str) {
        if self.text != text {
            self.text = text.to_owned();
            self.pairs = parse(text);
        }
        if self.saved != saved {
            self.saved = saved.to_owned();
            self.old = parse(saved).into_iter().map(|(k, v)| (saved[k].to_owned(), saved[v].to_owned())).collect();
        }
    }

    fn key(&self, i: usize) -> &str {
        &self.text[self.pairs[i].0.clone()]
    }

    fn value(&self, i: usize) -> &str {
        &self.text[self.pairs[i].1.clone()]
    }

    /// O valor salvo, se o campo mudou.
    fn before(&self, i: usize) -> Option<&str> {
        self.old.get(self.key(i)).map(String::as_str).filter(|o| *o != self.value(i))
    }

    fn game(&self) -> u8 {
        let has = |k: &str| (0..self.pairs.len()).any(|i| self.key(i) == k);
        if has("barrelType") { b'6' } else if has("reloadQuickAnim") { b'5' } else { b'4' }
    }

    fn rows(&self) -> Vec<Row> {
        let words: Vec<String> = self.filter.to_lowercase().split_whitespace().map(str::to_owned).collect();
        let fits = |i: usize| {
            let all = format!("{} {} {}", self.key(i), label(self.key(i)).unwrap_or_default(), self.value(i)).to_lowercase();
            words.iter().all(|w| all.contains(w))
        };
        if self.show != Show::Main {
            return (0..self.pairs.len()).filter(|&i| (self.show == Show::All || self.before(i).is_some()) && fits(i)).map(Row::Field).collect();
        }
        let at: HashMap<&str, usize> = (0..self.pairs.len()).map(|i| (self.key(i), i)).collect();
        let mut out: Vec<Row> = Vec::new();
        for (key, pt, en) in MAIN {
            if key.is_empty() {
                // Um grupo sem campos não aparece.
                if matches!(out.last(), Some(Row::Title(_))) {
                    out.pop();
                }
                out.push(Row::Title(tr(pt, en)));
            } else if let Some(&i) = at.get(key).filter(|&&i| fits(i)) {
                out.push(Row::Field(i));
            }
        }
        if matches!(out.last(), Some(Row::Title(_))) {
            out.pop();
        }
        out
    }

    /// Troca o valor de um campo.
    fn set(&mut self, text: &mut String, i: usize, new: &str) -> bool {
        // A barra separa os campos, então não cabe num valor.
        let new = new.replace('\\', "").replace(BREAK, "\n");
        if self.value(i) == new {
            return false;
        }
        if self.last != Some(i) {
            self.past.push(text.clone());
            if self.past.len() > 200 {
                self.past.remove(0);
            }
        }
        (self.last, self.future) = (Some(i), Vec::new());
        text.replace_range(self.pairs[i].1.clone(), &new);
        self.text.clone_from(text);
        self.pairs = parse(text);
        true
    }

    fn turn(&mut self, text: &mut String, redo: bool) -> bool {
        let (from, to) = if redo { (&mut self.future, &mut self.past) } else { (&mut self.past, &mut self.future) };
        let Some(old) = from.pop() else { return false };
        to.push(std::mem::replace(text, old));
        self.last = None;
        self.text.clone_from(text);
        self.pairs = parse(text);
        true
    }

    /// Desenha os campos. Devolve se o texto mudou.
    pub fn show(&mut self, ui: &mut egui::Ui, id: egui::Id, text: &mut String, saved: &str, can: bool) -> bool {
        self.read(text, saved);
        let p = theme::now();
        let mut changed = false;
        if can && (self.inside || ui.memory(|m| m.has_focus(id))) {
            let (undo, redo) = ui.input_mut(|i| {
                let redo = i.consume_key(Modifiers::COMMAND | Modifiers::SHIFT, Key::Z) || i.consume_key(Modifiers::COMMAND, Key::Y);
                (i.consume_key(Modifiers::COMMAND, Key::Z), redo)
            });
            if undo || redo {
                changed |= self.turn(text, redo);
            }
        }
        ui.horizontal(|ui| {
            let many = (0..self.pairs.len()).filter(|&i| self.before(i).is_some()).count();
            for (s, name) in [(Show::Main, tr("Principais", "Main").to_owned()), (Show::All, t!("Todos: {}", "All: {}", self.pairs.len())), (Show::Changed, t!("Mudados: {many}", "Changed: {many}"))] {
                ui.selectable_value(&mut self.show, s, name);
            }
            ui.add(egui::TextEdit::singleline(&mut self.filter).id(id.with("filtro")).hint_text(tr("Filtrar campos", "Filter fields")).desired_width(220.0));
        });
        let back = ui.interact(ui.available_rect_before_wrap(), id, Sense::click());
        if back.clicked() {
            ui.memory_mut(|m| m.request_focus(id));
        }
        let rows = self.rows();
        if rows.is_empty() {
            ui.centered_and_justified(|ui| ui.label(muted(tr("Nenhum campo aqui.", "No fields here."))));
            self.inside = false;
            return changed;
        }
        let game = self.game();
        let (mut new, mut inside, mut clicked) = (None, false, false);
        TableBuilder::new(ui).id_salt(id).striped(true).auto_shrink(false).min_scrolled_height(0.0).cell_layout(Layout::left_to_right(Align::Center)).column(Column::initial(330.0).at_least(120.0).clip(true).resizable(true)).column(Column::remainder().clip(true)).body(|body| {
            body.rows(HEIGHT, rows.len(), |mut line| {
                let i = match rows[line.index()] {
                    Row::Title(name) => {
                        line.col(|ui| drop(ui.label(RichText::new(name).strong().color(p.accent))));
                        line.col(|_| {});
                        return;
                    }
                    Row::Field(i) => i,
                };
                let (key, value) = (self.key(i), self.value(i));
                let before = self.before(i);
                line.col(|ui| {
                    ui.add_space(6.0);
                    if let Some(name) = label(key) {
                        ui.label(name);
                        ui.add(egui::Label::new(muted(key).small()).truncate());
                    } else {
                        ui.add(egui::Label::new(RichText::new(key).monospace()).truncate());
                    }
                });
                line.col(|ui| {
                    ui.add_enabled_ui(can, |ui| {
                        let flag = KNOWN.1.contains(key) && matches!(value, "" | "0" | "1");
                        if flag {
                            let mut on = value == "1";
                            let name = if on { tr("Sim", "Yes") } else { tr("Não", "No") };
                            if ui.checkbox(&mut on, name).changed() {
                                (new, clicked) = (Some((i, u8::from(on).to_string())), true);
                            }
                        } else if let Some(options) = KNOWN.0.get(&(game, key)) {
                            egui::ComboBox::from_id_salt(id.with(("opcoes", key))).selected_text(value).width(220.0).show_ui(ui, |ui| {
                                for o in options {
                                    if ui.selectable_label(*o == value, *o).clicked() {
                                        (new, clicked) = (Some((i, (*o).to_owned())), true);
                                    }
                                }
                            });
                        } else {
                            let mut shown = value.replace('\n', &BREAK.to_string());
                            // Um campo que era número e deixou de ser não entra no pacote.
                            let wrong = before.is_some_and(|b| number(b).is_some()) && number(value).is_none();
                            let numeric = number(value).is_some() || wrong;
                            let mut edit = egui::TextEdit::singleline(&mut shown).id(id.with(("campo", key))).font(egui::TextStyle::Monospace).desired_width(if numeric { 110.0 } else { (ui.available_width() - 150.0).max(110.0) });
                            if wrong {
                                edit = edit.text_color(p.danger);
                            }
                            let r = ui.add(edit);
                            inside |= r.has_focus();
                            if r.changed() {
                                new = Some((i, shown));
                            }
                            if wrong {
                                ui.label(RichText::new(tr("precisa ser um número", "must be a number")).small().color(p.danger));
                            } else if key == "fireTime" && let Some(s) = number(value).filter(|s| *s > 0.0) {
                                ui.label(muted(t!("{:.0} tiros por minuto", "{:.0} shots per minute", 60.0 / s)).small());
                            }
                        }
                        if let Some(b) = before {
                            let was = if b.is_empty() { tr("vazio", "empty").to_owned() } else { b.replace('\n', " ") };
                            if ui.small_button("↺").on_hover_text(t!("Voltar para o valor salvo: {was}", "Back to the saved value: {was}")).clicked() {
                                (new, clicked) = (Some((i, b.to_owned())), true);
                            }
                            ui.add(egui::Label::new(muted(t!("era {was}", "was {was}")).small()).truncate());
                        }
                    });
                });
            });
        });
        self.inside = inside;
        if let Some((i, v)) = new {
            changed |= self.set(text, i, &v);
            if clicked {
                // Um clique é uma mudança inteira, e o Ctrl+Z seguinte é dos campos, e não do pacote.
                self.last = None;
                ui.memory_mut(|m| m.request_focus(id));
            }
        }
        changed
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn muda_so_o_valor_do_campo() {
        let saved = "WEAPONFILE\\displayName\\ARMA\\hideTags\\tag_a\ntag_b\\damage\\20\\vazio\\";
        assert!(fits(saved) && !fits("WEAPONFILE\\so_a_chave") && !fits("main()\n{\n}") && !fits("a\\b\\c"));
        let mut text = saved.to_owned();
        let mut f = Fields::default();
        f.read(&text, saved);
        assert_eq!((0..4).map(|i| (f.key(i), f.value(i))).collect::<Vec<_>>(), [("displayName", "ARMA"), ("hideTags", "tag_a\ntag_b"), ("damage", "20"), ("vazio", "")]);
        // Escrever várias letras no mesmo campo é uma mudança só.
        assert!(f.set(&mut text, 2, "9") && f.set(&mut text, 2, "99\\") && f.set(&mut text, 1, "x⏎y") && !f.set(&mut text, 1, "x\ny"));
        assert_eq!((text.as_str(), f.before(2)), ("WEAPONFILE\\displayName\\ARMA\\hideTags\\x\ny\\damage\\99\\vazio\\", Some("20")));
        assert!(f.turn(&mut text, false) && f.turn(&mut text, false) && !f.turn(&mut text, false) && text == saved && f.before(2).is_none());
        assert!(f.turn(&mut text, true) && text.contains("damage\\99"));
        f.read("AFILE\\a\\1\\b\\2\n", "");
        assert_eq!((f.value(0), f.value(1)), ("1", "2"));
        assert!(KNOWN.1.contains("silenced") && KNOWN.0[&(b'6', "fireType")].contains(&"3-Round Burst"));
    }
}
