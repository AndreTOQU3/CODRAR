//! A conferência de um .ff: o que ele cita e não existe, as imagens sem pixels, o que ninguém usa e quanto cada item ocupa.
use super::*;
use crate::formats::cod_fmt;
use crate::health::{Health, Line, Pixels};
use crate::library::Library;
use crate::pending;
use crate::texts::{self, Text};

/// Os .ipak que o jogo já lê por conta própria no modo zumbi e no multijogador.
const COMMON: [&str; 6] = ["base", "zm", "mp", "patch_zm", "patch_mp", "en_base"];

/// O que os scripts pedem pelo nome não aparece como ligação entre os itens. Estes tipos valem por si.
fn stands_alone(kind: &str) -> bool {
    !matches!(kind, "xmodel" | "xanim" | "material" | "image" | "techniqueset" | "fx" | "physpreset" | "physconstraints" | "destructibledef" | "xmodelpieces" | "lightdef" | "tracer" | "camo" | "attachment" | "attachmentunique" | "loadedsound" | "sound")
}

/// Os textos que acompanham um mod: os dos .iwd ao lado dele e os soltos nas pastas dele.
fn outside(place: &Path, tracker: &ProgressTracker, cancel: &CancelToken) -> Vec<Text> {
    let mut out = Vec::new();
    let Some(here) = place.parent().filter(|d| d.ancestors().any(|a| a.file_name().is_some_and(|n| n.eq_ignore_ascii_case("mods")))) else { return out };
    let list = |d: &Path| fs::read_dir(d).into_iter().flatten().flatten().map(|f| f.path()).collect::<Vec<_>>();
    let (mut todo, mut seen) = (Vec::new(), 0);
    for p in list(here) {
        if p.is_dir() {
            todo.push(p);
        } else if p.extension().is_some_and(|e| e.eq_ignore_ascii_case("iwd")) {
            if let Ok(texts) = texts::load(&p, None, false, tracker, cancel) {
                out.extend(texts.iter().map(|t| Text { path: String::new(), text: t.text.clone() }));
            }
        }
    }
    while let Some(d) = todo.pop() {
        for p in list(&d) {
            seen += 1;
            // Uma pasta enorme não é só de um mod.
            if seen > 20_000 || cancel.is_cancelled() {
                return out;
            }
            if p.is_dir() {
                todo.push(p);
            } else if p.extension().and_then(|e| e.to_str()).is_some_and(|e| ["gsc", "csc", "csv", "lua", "menu", "txt", "cfg"].contains(&e.to_ascii_lowercase().as_str())) && p.metadata().is_ok_and(|m| m.len() < 8 << 20) {
                // Um script compilado tem os nomes em texto puro.
                out.extend(fs::read(&p).ok().map(|d| Text { path: String::new(), text: String::from_utf8_lossy(&d).into_owned() }));
            }
        }
    }
    out
}

impl FastFile {
    pub(in crate::formats) fn health(&self, library: Option<&Library>, tracker: &ProgressTracker, cancel: &CancelToken) -> Result<Health, RustyRarError> {
        tracker.set_current_file(tr("Lendo o pacote", "Reading the package"));
        let zone = self.zone()?;
        let n = zone.assets.len();
        let shown = cod_fmt::unrepeated_all(self.items.iter().map(|i| i.display.clone()));
        let mut lines: Vec<Line> = (0..self.items.len())
            .map(|i| {
                let a = zone.assets.get(i);
                Line {
                    path: shown[i].clone(),
                    size: a.map_or_else(|| self.items[i].sound.as_ref().map_or(0, |s| s.1.len() as u64), |a| a.size),
                    cited: self.items[i].reference,
                    uses: a.map(|a| a.uses.clone()).unwrap_or_default(),
                    ..Line::default()
                }
            })
            .collect();
        for i in 0..n {
            for u in zone.assets[i].uses.clone() {
                if u != i && !lines[u].used_by.contains(&i) {
                    lines[u].used_by.push(i);
                }
            }
        }
        cancel.check()?;

        // Em que pacotes do jogo está cada item. Os outros .ff da pasta também contam.
        if let Some(l) = library {
            for (line, homes) in lines.iter_mut().zip(l.homes(&shown)) {
                line.game = homes;
            }
        }
        let place = pending::original(&self.path);
        let mut near: Vec<PathBuf> = place.parent().and_then(|d| fs::read_dir(d).ok()).into_iter().flatten().flatten().map(|f| f.path()).collect();
        near.retain(|p| p != &place && p.extension().is_some_and(|e| e.eq_ignore_ascii_case("ff")) && ff::detect(p).is_ok_and(|g| g == self.game));
        if library.is_none_or(|l| !place.starts_with(&l.root)) {
            let wanted: HashMap<String, usize> = lines.iter().enumerate().filter(|(_, l)| l.cited && l.game.is_empty()).map(|(i, l)| (l.path.to_lowercase(), i)).collect();
            for p in near.iter().filter(|_| !wanted.is_empty()) {
                let name = p.file_name().unwrap_or_default().to_string_lossy();
                for (item, _) in cod_fmt::paths(p, cancel).unwrap_or_default().iter().filter(|x| !x.1) {
                    if let Some(&i) = wanted.get(&item.to_lowercase()) {
                        lines[i].near = Some(name.to_string());
                    }
                }
            }
        }

        // Os nomes que os textos do pacote citam.
        tracker.set_current_file(tr("Lendo os textos do pacote", "Reading the texts of the package"));
        let all = texts::load(&place, None, false, tracker, cancel)?;
        let beside = if library.is_none_or(|l| !place.starts_with(&l.root)) { outside(&place, tracker, cancel) } else { Vec::new() };
        let names: HashMap<String, usize> = (0..n).filter(|&i| !zone.assets[i].reference && !stands_alone(zone.assets[i].kind)).map(|i| (zone.assets[i].name.to_lowercase(), i)).collect();
        let apart = |c: char| !(c.is_ascii_alphanumeric() || matches!(c, '_' | '/' | '$' | '~' | '&' | '-' | '.' | '+' | '#'));
        let told: Vec<HashSet<usize>> = all
            .par_iter()
            .chain(&beside)
            .map(|t| {
                let text = t.text.to_lowercase();
                text.split(apart).filter_map(|w| names.get(w).or_else(|| names.get(w.rsplit_once('.')?.0))).copied().filter(|&i| shown[i] != t.path).collect()
            })
            .collect();
        for i in told.into_iter().flatten() {
            lines[i].told = true;
        }
        cancel.check()?;

        // As imagens cujos pixels não estão aqui.
        tracker.set_current_file(tr("Conferindo as imagens", "Checking the images"));
        let files = self.companions.get_or_init(|| self.scan_companions());
        let read = if self.game == ff::Game::BlackOps2 { insert::read_list(&zone) } else { Vec::new() };
        let pixels = |i: usize| -> Pixels {
            let a = &zone.assets[i];
            if a.kind != "image" || a.reference || a.size >= 4096 || a.name.starts_with(['$', ',']) || zone.dds(i).is_some() {
                return Pixels::Here;
            }
            let key = format!("images/{}.iwi", a.name.to_lowercase());
            if files.loose.contains_key(&key) || files.iwd.contains_key(&key) {
                return Pixels::Here;
            }
            let Some(hits) = files.ipak.get(&ipak::name_hash(&a.name)) else { return Pixels::Lost };
            let mut names: Vec<String> = hits.iter().filter_map(|h| Some(h.0.file_stem()?.to_str()?.to_lowercase())).collect();
            names.sort();
            names.dedup();
            if names.iter().any(|x| COMMON.contains(&x.as_str()) || read.iter().any(|r| r == x)) { Pixels::Here } else { Pixels::Unread(names) }
        };
        let found: Vec<Pixels> = (0..n).into_par_iter().map(pixels).collect();
        for (line, p) in lines.iter_mut().zip(found) {
            line.pixels = p;
        }
        for (i, line) in lines.iter_mut().enumerate().take(n) {
            line.alone = !line.cited && line.used_by.is_empty() && !line.told && !stands_alone(zone.assets[i].kind);
        }
        // Um item só usado por quem ninguém usa também não faz falta.
        loop {
            let more: Vec<usize> = (0..n).filter(|&i| !lines[i].alone && !lines[i].cited && !lines[i].told && !stands_alone(zone.assets[i].kind) && !lines[i].used_by.is_empty() && lines[i].used_by.iter().all(|&u| lines[u].alone)).collect();
            if more.is_empty() {
                break;
            }
            more.into_iter().for_each(|i| lines[i].alone = true);
        }
        tracker.finish();
        Ok(Health { lines, checked: library.is_some() })
    }
}
