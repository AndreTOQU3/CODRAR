//! Traz itens de outro .ff com tudo o que eles usam: um modelo vem com os materiais e as imagens dele. Nada é
//! convertido: o Linker copia os itens de uma zona para a outra.
use super::*;
use crate::change::{Existing, Graft};
use crate::formats::cod_fmt;
use crate::pending;

/// Código de `ipak_read`, a chave que diz ao BO2 em que .ipak procurar as imagens de um .ff.
const IPAK_READ: u64 = 114_113;
/// Este .ipak o BO2 sempre lê.
const ALWAYS: &str = "base";

/// Os .ipak que um .ff do BO2 manda o jogo ler.
pub(in crate::formats::fastfile) fn read_list(zone: &Zone) -> Vec<String> {
    let one = |i: usize| -> Vec<String> {
        let v: serde_json::Value = serde_json::from_str(&zone.json(i)).unwrap_or_default();
        v["keyValuePairs"].as_array().into_iter().flatten().filter(|p| p["keyHash"] == IPAK_READ).filter_map(|p| Some(p["value"].as_str()?.to_lowercase())).collect()
    };
    (0..zone.assets.len()).filter(|&i| zone.assets[i].kind == "keyvaluepairs").flat_map(one).collect()
}

/// A linha da lista da zona que manda ler um .ipak.
fn pak_line(pak: &str) -> String {
    format!(">level.@{IPAK_READ:08x},{pak}")
}

/// Tudo o que os itens usam, e eles mesmos. O que `has` reconhece já existe do outro lado e não precisa vir.
fn closure(zone: &Zone, from: &[usize], has: &dyn Fn(usize) -> bool) -> HashSet<usize> {
    let mut seen: HashSet<usize> = from.iter().copied().collect();
    let mut todo = from.to_vec();
    while let Some(i) = todo.pop() {
        for &u in &zone.assets[i].uses {
            if !has(u) && seen.insert(u) {
                todo.push(u);
            }
        }
    }
    seen
}

/// Tipos que só fazem sentido no .ff em que estão: a lista de sons, os dados do pacote e as partes de um mapa.
pub fn stays(kind: &str) -> bool {
    matches!(kind, "som" | "soundbank" | "keyvaluepairs" | "clipmap" | "comworld" | "gfxworld" | "gameworldsp" | "gameworldmp" | "skinnedverts" | "xglobals")
}

impl FastFile {
    pub(in crate::formats) fn graft(&self, job: &Job, g: &Graft, existing: Existing) -> Result<Report, RustyRarError> {
        let (from, wanted) = (&g.from, &g.items);
        let refuse = |m: String| Err(RustyRarError::Other(m));
        let mut report = Report::default();
        job.tracker.set_current_file(tr("Lendo os dois pacotes", "Reading both packages"));
        let live = pending::live(from);
        if ff::detect(&live)? != self.game {
            return refuse(tr("Os dois .ff são de jogos diferentes.", "The two .ff files are from different games.").into());
        }
        let (donor, zone) = rayon::join(|| FastFile::open(&live), || self.zone());
        let (donor, zone) = (donor?, zone?);
        let source = donor.zone()?;
        job.cancel.check()?;

        let whole: HashSet<(&str, String)> = zone.assets.iter().filter(|a| !a.reference).map(|a| (a.kind, a.name.to_lowercase())).collect();
        let has = |i: usize| whole.contains(&(source.assets[i].kind, source.assets[i].name.to_lowercase()));
        let shown = cod_fmt::unrepeated_all(donor.items.iter().map(|i| i.display.clone()));
        let (mut picked, mut known) = (Vec::new(), Vec::new());
        for w in wanted {
            // Uma pasta vale por todos os itens dela que têm conteúdo.
            let within = |s: &str| s.len() > w.len() && s.as_bytes()[w.len()] == b'/' && s.as_bytes()[..w.len()].eq_ignore_ascii_case(w.as_bytes());
            let all: Vec<usize> = match shown.iter().position(|s| s.eq_ignore_ascii_case(w)) {
                Some(i) => vec![i],
                None => (0..shown.len()).filter(|&i| within(&shown[i]) && !donor.items[i].reference).collect(),
            };
            if all.is_empty() {
                return Err(RustyRarError::EntryNotFound(w.clone()));
            }
            for i in all {
                let (item, w) = (&donor.items[i], &shown[i]);
                if stays(&item.kind) {
                    return refuse(t!("{w} faz parte dos sons, dos dados ou do mapa do outro .ff e não pode ser copiado sozinho.", "{w} is part of the sounds, data or map of the other .ff and cannot be copied on its own."));
                }
                if item.reference {
                    return refuse(t!("Este .ff só cita {w}: o conteúdo está em outro pacote do jogo.", "This .ff only mentions {w}: the content is in another game package."));
                }
                if has(i) { known.push(i) } else { picked.push(i) }
            }
        }
        for list in [&mut picked, &mut known] {
            list.sort_unstable();
            list.dedup();
        }
        if !known.is_empty() {
            match existing {
                Existing::Ask => return Err(RustyRarError::Replaces { names: known.iter().map(|&i| shown[i].clone()).collect(), others: !picked.is_empty() }),
                Existing::Replace => return self.regraft(job, g, &zone, &source, &known),
                Existing::Skip if picked.is_empty() => return Ok(report),
                Existing::Skip => {}
            }
        }

        // No WaW, cada som é um item, e a arma guarda só o nome dele.
        let mut voices = Vec::new();
        if self.game == ff::Game::WorldAtWar {
            let named: HashMap<&str, usize> = (0..source.assets.len()).filter(|&i| source.assets[i].kind == "sound" && !source.assets[i].reference && !has(i)).map(|i| (source.assets[i].name.as_str(), i)).collect();
            for &i in picked.iter().filter(|&&i| source.assets[i].kind == "weapon") {
                voices.extend(source.json(i).split('"').filter_map(|s| named.get(s)).filter(|k| !picked.contains(k)));
            }
            voices.sort_unstable();
            voices.dedup();
        }
        let asked = picked.len();
        picked.extend(&voices);
        // O que este .ff já cita, o jogo já acha em outro pacote.
        let cites: HashSet<(&str, String)> = zone.assets.iter().filter(|a| a.reference).map(|a| (a.kind, a.name.to_lowercase())).collect();
        let settled = |i: usize| has(i) || cites.contains(&(source.assets[i].kind, source.assets[i].name.to_lowercase()));
        let coming = closure(&source, &picked, &settled);
        donor.loose_pixels(&source, &coming, &mut report);
        let extra = if self.game == ff::Game::BlackOps2 { self.paks(&zone, &source, &donor, &coming, &mut report) } else { Vec::new() };
        let old = |i: usize| zone.assets.iter().position(|a| a.reference && a.kind == source.assets[i].kind && a.name.eq_ignore_ascii_case(&source.assets[i].name));
        let pieces: Vec<Piece> = picked.iter().map(|&i| Piece { kind: source.assets[i].kind.to_owned(), name: source.assets[i].name.clone(), old: old(i) }).collect();

        let work = TempDir::new()?;
        let stem = file_stem(job.path);
        let none = HashSet::new();
        let lines: Vec<String> = extra.iter().map(|p| pak_line(p)).collect();
        let named = donor.named()?;
        let built = self.link(job, &zone, &stem, &pieces, &none, &none, work.path(), Some(Donor { ff: &named, more: &[], first: false, lines: &lines, aside: false }))?;
        job.tracker.set_current_file(tr("Conferindo o pacote novo", "Checking the new package"));
        ff::fix_rebuilt(&self.path, &built)?;
        job.tracker.stage(0.6, 0.75);
        let new = Zone::open(&built, &|done, total| {
            job.tracker.fraction(done, total);
            !job.cancel.is_cancelled()
        })?;
        job.cancel.check()?;
        // A tabela que cita os .ipak ganhou linhas: ela é conferida à parte.
        let table: HashSet<usize> = if extra.is_empty() { HashSet::new() } else { (0..zone.assets.len()).filter(|&i| zone.assets[i].kind == "keyvaluepairs").collect() };
        // Uma referência que passou a ter conteúdo não some: ela foi trocada.
        let filled: HashSet<(&str, &str)> = new.assets.iter().filter(|a| !a.reference).map(|a| (a.kind, a.name.as_str())).collect();
        let traded = (0..zone.assets.len()).filter(|&i| zone.assets[i].reference && filled.contains(&(zone.assets[i].kind, zone.assets[i].name.as_str())));
        let apart: HashSet<usize> = table.into_iter().chain(traded).collect();
        self.compare(job, &zone, &new, &pieces, &[], &apart, "", "")?;
        let now = read_list(&new);
        if self.game == ff::Game::BlackOps2 && !read_list(&zone).iter().chain(&extra).all(|p| now.iter().any(|n| n.eq_ignore_ascii_case(p))) {
            return refuse(tr("A lista de .ipak do pacote novo não passou na conferência. O original não foi mudado.", "The .ipak list of the new package did not pass the check. The original was not changed.").into());
        }
        // O que veio precisa ser igual ao que está no outro .ff.
        let at = |z: &Zone, i: usize| -> Option<usize> {
            let a = &source.assets[i];
            z.assets.iter().position(|b| b.kind == a.kind && b.reference == a.reference && b.name == a.name)
        };
        let sounds = HashSet::new();
        let wrong: Vec<String> = coming.par_iter().filter(|&&i| !source.assets[i].reference).filter(|&&i| at(&new, i).is_none_or(|j| !source.same(i, &new, j, &sounds))).map(|&i| shown[i].clone()).collect();
        if !wrong.is_empty() {
            return refuse(t!("{} não chegou inteiro ao pacote novo. O original não foi mudado.", "{} did not arrive complete in the new package. The original was not changed.", wrong[0]));
        }

        report.added = asked as u64;
        let along = coming.iter().filter(|i| !picked.contains(i) && !source.assets[**i].reference).count();
        match along {
            0 => {}
            1 => report.note(tr("Veio junto 1 item que eles usam.", "1 item they use came along.")),
            n => report.note(t!("Vieram junto {n} itens que eles usam, como materiais e imagens.", "{n} items they use came along, such as materials and images.")),
        }
        if !known.is_empty() {
            let some = known.iter().take(3).map(|&i| shown[i].as_str()).collect::<Vec<_>>().join(", ");
            report.note(t!("Já estavam no pacote e ficaram como eram: {some}{}.", "Already in the package and left as they were: {some}{}.", if known.len() > 3 { "…" } else { "" }));
        }
        let cited: Vec<&str> = coming.iter().filter(|&&i| source.assets[i].reference).map(|&i| shown[i].as_str()).collect();
        if !cited.is_empty() {
            let some = cited.iter().take(3).copied().collect::<Vec<_>>().join(", ");
            report.note(t!("O outro .ff só cita {some}{}: o jogo precisa achar isso em outro pacote carregado no mapa.", "The other .ff only mentions {some}{}: the game must find it in another package loaded in the map.", if cited.len() > 3 { "…" } else { "" }));
        }
        if !voices.is_empty() {
            report.note(t!("Vieram também {} sons das armas.", "{} weapon sounds came as well.", voices.len()));
        } else if pieces.iter().any(|p| p.kind == "weapon") {
            report.note(tr(
                "Os sons de uma arma são procurados pelo nome no mapa. Se ele não tiver os mesmos sons, ela funciona sem eles.",
                "The sounds of a weapon are looked up by name in the map. If it does not have the same sounds, the weapon works without them.",
            ));
        }
        drop(new);
        job.tracker.set_current_file(tr("Gravando o pacote novo", "Writing the new package"));
        fs::copy(&built, job.out)?;
        if ff::zone_name(&self.path).is_some() {
            report.unsigned();
        }
        Ok(report)
    }

    /// Troca itens que já existem: primeiro o conteúdo deles sai, ficando só o nome, e depois os do outro .ff entram.
    fn regraft(&self, job: &Job, g: &Graft, zone: &Zone, source: &Zone, known: &[usize]) -> Result<Report, RustyRarError> {
        let same = |i: usize| {
            let a = &source.assets[i];
            zone.assets.iter().position(|b| !b.reference && b.kind == a.kind && b.name.eq_ignore_ascii_case(&a.name))
        };
        let old: Vec<usize> = known.iter().filter_map(|&i| same(i)).collect();
        let leaving: HashSet<usize> = old.iter().copied().collect();
        let work = TempDir::new()?;
        let stem = file_stem(job.path);
        let bare = self.link(job, zone, &stem, &[], &leaving, &leaving, work.path(), None)?;
        ff::fix_rebuilt(&self.path, &bare)?;
        let middle = FastFile::open(&bare)?;
        let mut report = middle.graft(&Job { path: &bare, ..*job }, g, Existing::Skip)?;
        // O caminho todo é conferido de novo, do pacote de antes ao novo.
        // Um .ff do BO2 só abre com o nome com que foi montado.
        let check = work.path().join("pronto");
        fs::create_dir_all(&check)?;
        let check = check.join(format!("{stem}.ff"));
        crate::change::duplicate(job.out, &check)?;
        let new = Zone::open(&check, &|_, _| !job.cancel.is_cancelled())?;
        let pieces: Vec<Piece> = old.iter().map(|&i| Piece { kind: zone.assets[i].kind.to_owned(), name: zone.assets[i].name.clone(), old: Some(i) }).collect();
        let filled: HashSet<(&str, &str)> = new.assets.iter().filter(|a| !a.reference).map(|a| (a.kind, a.name.as_str())).collect();
        let apart: HashSet<usize> = (0..zone.assets.len()).filter(|&i| zone.assets[i].kind == "keyvaluepairs" || zone.assets[i].reference && filled.contains(&(zone.assets[i].kind, zone.assets[i].name.as_str()))).collect();
        self.compare(job, zone, &new, &pieces, &[], &apart, "", "")?;
        report.replaced = old.len() as u64;
        report.added = report.added.saturating_sub(report.replaced);
        if ff::zone_name(&self.path).is_some() {
            report.unsigned();
        }
        Ok(report)
    }

    /// Manda o jogo ler mais arquivos .ipak junto com este .ff.
    pub(in crate::formats) fn read_more(&self, job: &Job, paks: &[String]) -> Result<Report, RustyRarError> {
        if self.game != ff::Game::BlackOps2 {
            return Err(RustyRarError::Other(tr("Só um .ff do Black Ops II diz ao jogo quais .ipak ler.", "Only a Black Ops II .ff tells the game which .ipak files to read.").into()));
        }
        let zone = self.zone()?;
        let old = read_list(&zone);
        let mut new: Vec<&String> = paks.iter().filter(|p| !old.iter().any(|o| o.eq_ignore_ascii_case(p))).collect();
        new.sort();
        new.dedup();
        if new.is_empty() {
            return Ok(Report::default());
        }
        let work = TempDir::new()?;
        let none = HashSet::new();
        let lines: Vec<String> = new.iter().map(|p| pak_line(p)).collect();
        let named = self.named()?;
        let built = self.link(job, &zone, &file_stem(job.path), &[], &none, &none, work.path(), Some(Donor { ff: &named, more: &[], first: false, lines: &lines, aside: false }))?;
        job.tracker.set_current_file(tr("Conferindo o pacote novo", "Checking the new package"));
        ff::fix_rebuilt(&self.path, &built)?;
        let fresh = Zone::open(&built, &|_, _| !job.cancel.is_cancelled())?;
        let table: HashSet<usize> = (0..zone.assets.len()).filter(|&i| zone.assets[i].kind == "keyvaluepairs").collect();
        self.compare(job, &zone, &fresh, &[], &[], &table, "", "")?;
        let now = read_list(&fresh);
        if !old.iter().chain(new.iter().copied()).all(|p| now.iter().any(|n| n.eq_ignore_ascii_case(p))) {
            return Err(RustyRarError::Other(tr("A lista de .ipak do pacote novo não passou na conferência. O original não foi mudado.", "The .ipak list of the new package did not pass the check. The original was not changed.").into()));
        }
        fs::copy(&built, job.out)?;
        let mut report = Report { added: new.len() as u64, ..Report::default() };
        if ff::zone_name(&self.path).is_some() {
            report.unsigned();
        }
        Ok(report)
    }

    /// Avisa das imagens que ficam ao lado do outro .ff, num .iwd ou soltas: elas não vêm com os itens.
    fn loose_pixels(&self, source: &Zone, coming: &HashSet<usize>, report: &mut Report) {
        let place = pending::original(&self.path);
        if crate::games::of(&place).is_some_and(|r| crate::games::is_game(&r)) {
            return;
        }
        let files = self.companions.get_or_init(|| self.scan_companions());
        let mut names: Vec<String> = Vec::new();
        let mut count = 0;
        for a in coming.iter().map(|&i| &source.assets[i]).filter(|a| a.kind == "image" && !a.reference) {
            let key = format!("images/{}.iwi", a.name.to_lowercase());
            let from = files.loose.get(&key).or_else(|| files.iwd.get(&key).map(|x| &x.0).filter(|p| p.parent() == place.parent()));
            let Some(from) = from else { continue };
            count += 1;
            let name = if files.loose.contains_key(&key) { tr("na pasta images", "in the images folder").to_owned() } else { t!("em {}", "in {}", from.file_name().unwrap_or_default().to_string_lossy()) };
            if !names.contains(&name) {
                names.push(name);
            }
        }
        if count > 0 {
            names.sort();
            report.note(t!("Os pixels de {count} imagens estão {}, junto do outro .ff. Copie essas imagens para o seu mod também.", "The pixels of {count} images are {}, next to the other .ff. Copy those images to your mod as well.", names.join(", ")));
        }
    }

    /// Os .ipak que este .ff precisa mandar o jogo ler, para as imagens que chegam aparecerem.
    fn paks(&self, zone: &Zone, source: &Zone, donor: &FastFile, coming: &HashSet<usize>, report: &mut Report) -> Vec<String> {
        let files = donor.companions.get_or_init(|| donor.scan_companions());
        let mut read = read_list(zone);
        read.push(ALWAYS.into());
        let (mut lost, mut missing): (Vec<&str>, Vec<HashSet<String>>) = (vec![], vec![]);
        for a in coming.iter().map(|&i| &source.assets[i]).filter(|a| a.kind == "image" && !a.reference) {
            let key = format!("images/{}.iwi", a.name.to_lowercase());
            if files.loose.contains_key(&key) || files.iwd.contains_key(&key) {
                continue;
            }
            let Some(hits) = files.ipak.get(&ipak::name_hash(&a.name)) else {
                // Uma imagem sem .ipak tem os pixels no próprio .ff, ou eles não estão neste computador.
                if a.size < 1024 {
                    lost.push(&a.name);
                }
                continue;
            };
            let names: HashSet<String> = hits.iter().filter_map(|h| Some(h.0.file_stem()?.to_str()?.to_lowercase())).collect();
            if !read.iter().any(|r| names.contains(r)) {
                missing.push(names);
            }
        }
        let mut extra: Vec<String> = Vec::new();
        while !missing.is_empty() {
            // O que resolve mais imagens de uma vez, e o de nome menor se empatar.
            let mut count: HashMap<&String, usize> = HashMap::new();
            missing.iter().flatten().for_each(|n| *count.entry(n).or_default() += 1);
            let Some(best) = count.into_iter().max_by(|a, b| a.1.cmp(&b.1).then_with(|| (b.0.len(), b.0).cmp(&(a.0.len(), a.0)))).map(|x| x.0.clone()) else { break };
            missing.retain(|m| !m.contains(&best));
            extra.push(best);
        }
        if !extra.is_empty() {
            let names = extra.iter().map(|p| format!("{p}.ipak")).collect::<Vec<_>>().join(", ");
            report.note(t!("As imagens ficam em {names}. O pacote agora manda o jogo ler isso também, então nada precisa ser copiado.", "The images are in {names}. The package now tells the game to read that as well, so nothing needs to be copied."));
        }
        if !lost.is_empty() {
            report.note(t!("Os pixels de {} imagens não foram achados nos .ipak, como {}.", "The pixels of {} images were not found in the .ipak files, such as {}.", lost.len(), lost[0]));
        }
        extra
    }
}
