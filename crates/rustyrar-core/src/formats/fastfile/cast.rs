//! Quem aparece numa animação: o modelo que tem os ossos dela e, nas de arma, a arma na mão.
use super::*;
use crate::scene::{Cast, Show};
use codrar_formats::anim::Anim;

/// Onde procurar um corpo quando o pacote da animação não tem um: zumbis, jogadores e cachorros de cada jogo.
pub(in crate::formats) fn houses(game: ff::Game, anim: &str) -> &'static [&'static str] {
    match game {
        ff::Game::WorldAtWar => &["nazi_zombie_factory.ff", "common_mp.ff", "common.ff"],
        // Os jogadores deste vêm sem cabeça, e estes soldados vêm inteiros.
        ff::Game::BlackOps if player(anim) => &["creek_1.ff", "zombie_theater.ff", "common_mp.ff"],
        ff::Game::BlackOps => &["zombie_theater.ff", "common_mp.ff", "creek_1.ff"],
        ff::Game::BlackOps2 => &["so_zclassic_zm_transit.ff", "zm_nuked.ff", "faction_seals_mp.ff", "common_mp.ff"],
    }
}

/// Se é uma animação do corpo do jogador, visto pelos outros.
fn player(anim: &str) -> bool {
    let low = anim.to_ascii_lowercase();
    low.starts_with("pb_") || low.starts_with("pt_")
}

impl FastFile {
    pub fn game(&self) -> ff::Game {
        self.game
    }

    /// Os nomes dos ossos de cada modelo que está inteiro neste pacote.
    fn bodies(zone: &Zone) -> Vec<(usize, HashSet<String>)> {
        let whole = |i: usize| {
            let root = zone.root(i);
            let n = zone.go(root, "numBones").map_or(0, |s| zone.number(s));
            let names: HashSet<String> = (0..n).filter_map(|b| Some(zone.script(zone.go(root, &format!("boneNames[{b}]"))?))).filter(|s| !s.is_empty()).collect();
            (i, names)
        };
        zone.assets.iter().enumerate().filter(|(_, a)| a.kind == "xmodel" && !a.reference).map(|(i, _)| whole(i)).collect()
    }

    /// As armas que usam a animação: o modelo das mãos e o da arma.
    fn users(zone: &Zone, name: &str) -> Vec<(Option<usize>, Option<usize>)> {
        let mut out = vec![];
        for (i, _) in zone.assets.iter().enumerate().filter(|(_, a)| a.kind == "weapon" && !a.reference) {
            let root = zone.root(i);
            let uses = (0..88).map_while(|k| zone.go(root, &format!("szXAnims[{k}]"))).any(|s| zone.string(s) == name);
            if !uses {
                continue;
            }
            let def = if zone.game == ff::Game::WorldAtWar { "" } else { "weapDef." };
            let model = |field: &str| zone.go(root, &format!("{def}{field}")).and_then(|s| zone.target(s)).filter(|&m| !zone.assets[m].reference);
            out.push((model("handXModel"), model("gunXModel[0]")));
        }
        out
    }

    /// A animação `i`, com os modelos que podem mostrá-la. `wanted` diz quais usar, e `other` é o pacote onde procurar em vez deste.
    pub fn show(&self, i: usize, wanted: Option<&Cast>, other: Option<&FastFile>) -> Result<Show, RustyRarError> {
        self.unavailable(&self.items[i])?;
        let own = self.zone()?;
        let anim = Anim::from_zone(&own, i)?;
        let name = own.assets[i].name.clone();
        let house = other.unwrap_or(self);
        let zone = house.zone()?;
        let bones: HashSet<&str> = anim.tracks.iter().map(|t| t.bone.as_str()).collect();
        let bodies = Self::bodies(&zone);
        // Pedaços do nome em comum, para escolher entre dois modelos com os mesmos ossos.
        let parts = |s: &str| -> HashSet<String> { s.to_lowercase().split(['_', '/']).filter(|p| p.len() > 1).map(str::to_owned).collect() };
        let own_parts = parts(&name);
        let low = name.to_lowercase();
        let (undead, player) = (low.contains("zombie"), player(&low));
        let common = |zone: &Zone, m: usize| {
            let model = zone.assets[m].name.to_lowercase();
            let kind = (undead && model.contains("zom") && !model.contains("player")) || (player && model.contains("player"));
            parts(&model).intersection(&own_parts).count() + usize::from(kind) * 2 + usize::from(model.ends_with("_fb"))
        };
        let rank = |zone: &Zone, bodies: &[(usize, HashSet<String>)], wanted: &dyn Fn(&str) -> bool| -> Vec<(usize, usize)> {
            let mut list: Vec<(usize, usize, usize, usize)> = bodies.iter().map(|(m, b)| (*m, b.iter().filter(|b| wanted(b)).count(), common(zone, *m), b.len())).filter(|x| x.1 > 0).collect();
            // Mais ossos da animação, depois um nome mais parecido, e por fim o que tem menos ossos sobrando.
            let step = (list.iter().map(|x| x.1).max().unwrap_or(0) / 5).max(1);
            list.sort_by(|a, b| (b.1.div_ceil(step), b.2, b.1, a.3).cmp(&(a.1.div_ceil(step), a.2, a.1, b.3)).then_with(|| zone.assets[a.0].name.cmp(&zone.assets[b.0].name)));
            list.into_iter().map(|x| (x.0, x.1)).collect()
        };
        let find = |n: &str| bodies.iter().position(|b| zone.assets[b.0].name.eq_ignore_ascii_case(n));
        let title = |m: usize| zone.assets[m].name.clone();

        let first_person = anim.kind != 2 && ["tag_weapon", "j_wrist_ri"].iter().all(|b| bones.contains(b));
        let users = if first_person { Self::users(&zone, &name) } else { vec![] };
        let has = |m: usize, bone: &str| bodies.iter().any(|b| b.0 == m && b.1.contains(bone));
        let mut body = rank(&zone, &bodies, &|b| bones.contains(b));
        if first_person {
            // As mãos são as que têm braços: uma arma também tem ossos da animação.
            body.retain(|m| has(m.0, "j_wrist_ri"));
        }
        // Um modelo com bem menos ossos não é de quem faz o movimento.
        if bones.contains("j_mainroot") {
            // Braços sozinhos também têm muitos ossos de um personagem.
            body.retain(|m| has(m.0, "j_mainroot"));
        }
        // Mãos sem malha só servem para marcar o lugar.
        body.sort_by_key(|b| zone.assets[b.0].name.contains("no_model"));
        // Quem tem pernas é um personagem inteiro, e não as mãos do jogador.
        let whole = |m: usize| first_person && has(m, "j_knee_ri");
        body.sort_by_key(|b| whole(b.0));
        let most = body.iter().map(|b| b.1).max().unwrap_or(0);
        body.retain(|b| b.1 * 2 > most);
        if let Some(h) = users.iter().find_map(|u| u.0) {
            body.sort_by_key(|b| b.0 != h);
        }
        let chosen = wanted.and_then(|w| find(&w.body)).map(|k| bodies[k].0).or(body.first().map(|b| b.0));

        // As armas deste pacote vêm antes das do outro: a que usa a animação e, depois, as que têm os ossos dela.
        let mut held: Vec<(&FastFile, &Zone, usize)> = vec![];
        if first_person {
            let hand = chosen.and_then(|c| bodies.iter().find(|b| b.0 == c)).map(|b| &b.1);
            let spare = |b: &str| bones.contains(b) && hand.is_none_or(|h| !h.contains(b));
            let mine = other.map(|_| Self::bodies(&own)).unwrap_or_default();
            let used = |z, users: &[(Option<usize>, Option<usize>)], ff| users.iter().find_map(|u| u.1).map(|g| (ff, z, g));
            held.extend(other.and_then(|_| used(&*own, &Self::users(&own, &name), self)));
            held.extend(used(&zone, &users, house));
            held.extend(rank(&own, &mine, &spare).into_iter().filter(|m| !mine.iter().any(|b| b.0 == m.0 && b.1.contains("j_wrist_ri"))).map(|m| (self, &*own, m.0)));
            held.extend(rank(&zone, &bodies, &spare).into_iter().filter(|m| Some(m.0) != chosen && !body.iter().any(|b| b.0 == m.0)).map(|m| (house, &*zone, m.0)));
            // Com o mesmo nome nos dois, vale o deste.
            for h in &mut held {
                if let Some(m) = mine.iter().find(|m| own.assets[m.0].name.eq_ignore_ascii_case(&h.1.assets[h.2].name)) {
                    *h = (self, &*own, m.0);
                }
            }
            let mut seen = HashSet::new();
            held.retain(|h| seen.insert(h.1.assets[h.2].name.to_lowercase()));
        }
        let named = |h: &(&FastFile, &Zone, usize)| h.1.assets[h.2].name.clone();
        let gun = match wanted {
            Some(w) => w.held.as_deref().and_then(|n| held.iter().find(|h| named(h).eq_ignore_ascii_case(n)).copied().or_else(|| find(n).map(|k| (house, &*zone, bodies[k].0)))),
            None => held.first().copied(),
        };

        let mut scene = None;
        if let Some(b) = chosen {
            let mut s = house.dressed(&zone, Model::from_zone(&zone, b)?);
            if let Some((ff, z, g)) = gun {
                s.hold(ff.dressed(z, Model::from_zone(z, g)?));
            }
            scene = Some(s);
        }
        let cast = Cast { body: chosen.map(title).unwrap_or_default(), held: gun.as_ref().map(named) };
        let names = body.iter().take(300).map(|m| title(m.0)).collect();
        let fits = if first_person { chosen.is_some_and(|c| !whole(c)) } else { most * 2 > bones.len() };
        Ok(Show { fits, house: other.map(|o| o.path.clone()), ..Show::new(name, own.game, anim, scene, cast, names, held.iter().take(300).map(named).collect(), first_person) })
    }
}
