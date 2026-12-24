//! Animações: um XAnim dentro de uma zona, no arquivo solto da extração ou num .glb.
mod blend;

use crate::fastfile::Game;
use crate::lang::tr;
use crate::mesh::Matrix;
use crate::zone::{Spot, Zone};
use crate::*;

pub type Turn = [f32; 4];

/// O nome, num .glb, do osso que guarda o caminho que o personagem anda.
pub const ROOT: &str = "codrar_path";

#[derive(Clone, Default, Debug, PartialEq)]
pub struct Anim {
    /// O último quadro. O primeiro é o zero.
    pub last: u16,
    /// Quadros por segundo.
    pub rate: f32,
    pub looped: bool,
    pub tracks: Vec<Track>,
    /// O caminho do personagem inteiro, que o jogo soma à posição dele.
    pub path: Option<Track>,
    /// Avisos para os scripts e as armas, com o quadro de cada um.
    pub notes: Vec<(String, u16)>,
    /// O que é animado, como no jogo: 1 e 6 para armas e objetos, 2 para personagens.
    pub kind: u8,
    /// A mão esquerda segue a arma. Só no BO1 e no BO2.
    pub grip: bool,
}

/// O movimento de um osso em relação ao osso de cima. Sem giros, o osso fica sem giro nenhum. Sem passos, fica onde está no modelo.
#[derive(Clone, Default, Debug, PartialEq)]
pub struct Track {
    pub bone: String,
    pub turns: Vec<(u16, Turn)>,
    pub steps: Vec<(u16, [f32; 3])>,
}

fn unit(q: Turn) -> Turn {
    let long = q.iter().map(|x| x * x).sum::<f32>().sqrt();
    if long > 1e-6 { q.map(|x| x / long) } else { [0.0, 0.0, 0.0, 1.0] }
}

/// Os dois quadros guardados em volta de um momento, e quanto ele está perto do segundo.
fn around<T: Copy>(keys: &[(u16, T)], frame: f32) -> Option<(T, T, f32)> {
    let after = keys.partition_point(|k| f32::from(k.0) <= frame);
    let (a, b) = (keys.get(after.saturating_sub(1))?, keys.get(after).or(keys.last())?);
    let long = f32::from(b.0) - f32::from(a.0);
    Some((a.1, b.1, if long > 0.0 { ((frame - f32::from(a.0)) / long).clamp(0.0, 1.0) } else { 0.0 }))
}

impl Track {
    pub fn turn(&self, frame: f32) -> Option<Turn> {
        let (a, b, f) = around(&self.turns, frame)?;
        // O caminho mais curto entre os dois giros.
        let same = if (0..4).map(|k| a[k] * b[k]).sum::<f32>() < 0.0 { -1.0 } else { 1.0 };
        Some(unit(std::array::from_fn(|k| a[k] + (b[k] * same - a[k]) * f)))
    }
    pub fn step(&self, frame: f32) -> Option<[f32; 3]> {
        let (a, b, f) = around(&self.steps, frame)?;
        Some(std::array::from_fn(|k| a[k] + (b[k] - a[k]) * f))
    }
    /// O lugar do osso num momento. O jogo soma a posição à do modelo parado, `at`, e o giro vale sozinho.
    pub fn place(&self, frame: f32, at: [f32; 3]) -> Matrix {
        let step = self.step(frame).unwrap_or_default();
        crate::mesh::place(self.turn(frame).unwrap_or([0.0, 0.0, 0.0, 1.0]), std::array::from_fn(|k| at[k] + step[k]))
    }
}

/// Uma lista do jogo, lida em ordem.
struct Feed<'a>(&'a [u8]);

impl Feed<'_> {
    fn bytes(&mut self, n: usize) -> Result<&[u8]> {
        let (a, b) = self.0.split_at_checked(n).ok_or_else(broken)?;
        self.0 = b;
        Ok(a)
    }
    fn byte(&mut self) -> Result<u8> {
        Ok(self.bytes(1)?[0])
    }
    fn short(&mut self) -> Result<u16> {
        self.bytes(2).map(|b| u16::from_le_bytes([b[0], b[1]]))
    }
    fn signed(&mut self) -> Result<f32> {
        Ok(f32::from(self.short()? as i16) / 32767.0)
    }
    fn float(&mut self) -> Result<f32> {
        self.bytes(4).map(|b| f32::from_le_bytes([b[0], b[1], b[2], b[3]]))
    }
    fn floats(&mut self) -> Result<[f32; 3]> {
        Ok([self.float()?, self.float()?, self.float()?])
    }
    fn text(&mut self) -> Result<String> {
        let n = self.0.iter().position(|&c| c == 0).ok_or_else(broken)?;
        let t = crate::text::decode(self.bytes(n)?);
        self.byte()?;
        Ok(t)
    }
    /// Um giro só no plano do chão tem dois números. O completo tem quatro.
    fn turn(&mut self, flat: bool) -> Result<Turn> {
        Ok(unit(if flat { [0.0, 0.0, self.signed()?, self.signed()?] } else { [self.signed()?, self.signed()?, self.signed()?, self.signed()?] }))
    }
    /// Um lugar a partir de um mínimo, em passos de `size`.
    fn spot(&mut self, small: bool, least: [f32; 3], size: [f32; 3]) -> Result<[f32; 3]> {
        let mut out = least;
        for k in 0..3 {
            out[k] += size[k] * if small { f32::from(self.byte()?) } else { f32::from(self.short()?) };
        }
        Ok(out)
    }
}

fn broken() -> Error {
    Error::Invalid(tr("Animação com dados cortados.", "Animation with truncated data.").into())
}

impl Anim {
    /// Quanto dura, em segundos.
    pub fn seconds(&self) -> f32 {
        if self.rate > 0.0 { f32::from(self.last) / self.rate } else { 0.0 }
    }

    /// A animação de um recurso `xanim` da zona.
    pub fn from_zone(zone: &Zone, asset: usize) -> Result<Self> {
        let root = zone.root(asset);
        let number = |from: Spot, path: &str| zone.go(from, path).map_or(0, |s| zone.number(s));
        let list = |name: &str, count: &str, size: usize| {
            let n = number(root, count).max(0) as usize * size;
            Feed(zone.go(root, &format!("{name}[0]")).and_then(|s| zone.raw(s, n)).unwrap_or_default())
        };
        let last = number(root, "numframes") as u16;
        let (mut bytes, mut shorts, mut ints) = (list("dataByte", "dataByteCount", 1), list("dataShort", "dataShortCount", 2), list("dataInt", "dataIntCount", 4));
        let (mut more_bytes, mut more_shorts) = (list("randomDataByte", "randomDataByteCount", 1), list("randomDataShort", "randomDataShortCount", 2));
        let mut indices = list(if last < 256 { "indices._1" } else { "indices._2" }, "indexCount", if last < 256 { 1 } else { 2 });
        let counts: [usize; 10] = std::array::from_fn(|i| number(root, &format!("boneCount[{i}]")) as usize);
        let mut out = Self {
            last,
            rate: zone.go(root, "framerate").map_or(30.0, |s| zone.float(s)),
            looped: number(root, "bLoop") != 0,
            kind: number(root, "assetType") as u8,
            grip: number(root, "bLeftHandGripIK") != 0,
            ..Default::default()
        };
        for i in 0..counts[9] {
            let bone = zone.go(root, &format!("names[{i}]")).map_or_else(String::new, |s| zone.script(s));
            out.tracks.push(Track { bone, ..Default::default() });
        }
        // Os quadros guardados de um osso. Quando são muitos, ficam numa lista à parte, com um resumo no lugar.
        let mut frames = |bytes: &mut Feed, shorts: &mut Feed, count: u16| -> Result<Vec<u16>> {
            let n = usize::from(count) + 1;
            if last < 256 {
                return (0..n).map(|_| bytes.byte().map(u16::from)).collect();
            }
            if count < 64 {
                return (0..n).map(|_| shorts.short()).collect();
            }
            shorts.bytes(((usize::from(count) - 1) / 256 + 2) * 2)?;
            (0..n).map(|_| indices.short()).collect()
        };
        let mut bone = counts[0];
        for (flat, stored) in [(true, true), (false, true), (true, false), (false, false)] {
            for _ in 0..counts[1 + usize::from(!stored) * 2 + usize::from(!flat)] {
                let turns = if stored {
                    let count = shorts.short()?;
                    let at = frames(&mut bytes, &mut shorts, count)?;
                    at.into_iter().map(|f| Ok((f, more_shorts.turn(flat)?))).collect::<Result<_>>()?
                } else {
                    vec![(0, shorts.turn(flat)?)]
                };
                out.tracks.get_mut(bone).ok_or_else(broken)?.turns = turns;
                bone += 1;
            }
        }
        for (kind, &n) in counts.iter().enumerate().take(8).skip(5) {
            for _ in 0..n {
                let bone = usize::from(bytes.byte()?);
                let steps = if kind == 7 {
                    vec![(0, ints.floats()?)]
                } else {
                    let count = shorts.short()?;
                    let at = frames(&mut bytes, &mut shorts, count)?;
                    let (least, size) = (ints.floats()?, ints.floats()?);
                    let from = if kind == 5 { &mut more_bytes } else { &mut more_shorts };
                    at.into_iter().map(|f| Ok((f, from.spot(kind == 5, least, size)?))).collect::<Result<_>>()?
                };
                out.tracks.get_mut(bone).ok_or_else(broken)?.steps = steps;
            }
        }
        for i in 0..number(root, "notifyCount") {
            let Some(name) = zone.go(root, &format!("notify[{i}].name")) else { continue };
            let time = zone.go(root, &format!("notify[{i}].time")).map_or(0.0, |s| zone.float(s));
            out.notes.push((zone.script(name), (time * f32::from(last)).round() as u16));
        }
        // O próprio jogo põe este aviso no fim de todas.
        out.notes.pop_if(|n| n.0 == "end" && n.1 == last);
        out.path = Self::path(zone, root, last);
        Ok(out)
    }

    /// O caminho do personagem inteiro.
    fn path(zone: &Zone, root: Spot, last: u16) -> Option<Track> {
        let part = zone.go(root, "deltaPart[0]")?;
        let mut out = Track { bone: ROOT.into(), ..Default::default() };
        let number = |from: Spot, path: &str| zone.go(from, path).map_or(0, |s| zone.number(s));
        // Os quadros vêm logo depois da estrutura, em um ou dois bytes cada.
        let frames = |from: Spot, path: &str, count: usize| -> Option<Vec<u16>> {
            let wide = if last < 256 { 1 } else { 2 };
            let b = zone.raw(zone.go(from, path)?, (count + 1) * wide)?;
            Some(b.chunks_exact(wide).map(|b| if wide == 1 { u16::from(b[0]) } else { u16::from_le_bytes([b[0], b[1]]) }).collect())
        };
        // No BO2, `quat` é o giro completo e `quat2` o que só gira no chão.
        let flat = if zone.game == Game::BlackOps2 { "quat2" } else { "quat" };
        for (name, flat) in [(flat, true), ("quat", false)] {
            let Some(q) = zone.go(part, &format!("{name}[0]")).filter(|_| out.turns.is_empty()) else { continue };
            let (count, size) = (number(q, "size") as usize, if flat { 4 } else { 8 });
            let (at, data) = if count == 0 {
                (vec![0], zone.go(q, "u.frame0").and_then(|s| zone.raw(s, size)))
            } else {
                (frames(q, "u.frames.indices", count).unwrap_or_default(), zone.go(q, "u.frames.frames[0]").and_then(|s| zone.raw(s, size * (count + 1))))
            };
            let mut data = Feed(data.unwrap_or_default());
            out.turns = at.into_iter().map_while(|f| Some((f, data.turn(flat).ok()?))).collect();
        }
        if let Some(t) = zone.go(part, "trans[0]") {
            let (count, small) = (number(t, "size") as usize, number(t, "smallTrans") != 0);
            if count == 0 {
                out.steps.extend(zone.go(t, "u.frame0").and_then(|s| zone.raw(s, 12)).and_then(|b| Feed(b).floats().ok()).map(|v| (0, v)));
            } else {
                let of = |name: &str| zone.go(t, &format!("u.frames.{name}")).and_then(|s| zone.raw(s, 12)).and_then(|b| Feed(b).floats().ok()).unwrap_or_default();
                let (least, size) = (of("mins"), of("size"));
                let wide = if small { 3 } else { 6 };
                let data = zone.go(t, if small { "u.frames.frames._1[0]" } else { "u.frames.frames._2[0]" }).and_then(|s| zone.raw(s, wide * (count + 1)));
                let mut data = Feed(data.unwrap_or_default());
                let at = frames(t, "u.frames.indices", count).unwrap_or_default();
                out.steps = at.into_iter().map_while(|f| Some((f, data.spot(small, least, size).ok()?))).collect();
            }
        }
        Some(out)
    }

    /// O arquivo solto, como sai na extração. A versão 17 é do WaW, e a 19 do BO1 e do BO2.
    pub fn from_raw(b: &[u8], game: Game) -> Result<Self> {
        let mut f = Feed(b);
        let version = f.short()?;
        ensure(version == 17 || version == 19, tr("Não é uma animação deste jogo.", "Not an animation of this game."))?;
        let (frames, bones, flags, kind) = (f.short()?, usize::from(f.short()?), f.byte()?, f.byte()?);
        let mut out = Self { rate: f32::from(f.short()?), looped: flags & 1 != 0, kind, ..Default::default() };
        // No BO2 o 4 é o giro completo do caminho. No BO1 é a mão na arma, que no BO2 é o 8.
        let full = game == Game::BlackOps2 && flags & 4 != 0;
        out.grip = version == 19 && flags & if game == Game::BlackOps2 { 8 } else { 4 } != 0;
        out.last = if out.looped { frames } else { frames.checked_sub(1).ok_or_else(broken)? };
        let last = out.last;
        let at = |f: &mut Feed, n: u16| -> Result<Vec<u16>> {
            if n > last {
                return Ok((0..=last).collect());
            }
            (0..n).map(|_| if last < 256 { f.byte().map(u16::from) } else { f.short() }).collect()
        };
        let turns = |f: &mut Feed, flat: bool| -> Result<Vec<(u16, Turn)>> {
            let n = f.short()?;
            let at = if n == 1 { vec![0] } else { at(f, n)? };
            at.into_iter()
                .map(|k| {
                    let v = if flat { [0.0, 0.0, f.signed()?] } else { [f.signed()?, f.signed()?, f.signed()?] };
                    // O quarto número não é guardado: ele completa o comprimento 1.
                    let w = (1.0 - v.iter().map(|x| x * x).sum::<f32>()).max(0.0).sqrt();
                    Ok((k, unit([v[0], v[1], v[2], w])))
                })
                .collect()
        };
        let steps = |f: &mut Feed| -> Result<Vec<(u16, [f32; 3])>> {
            let n = f.short()?;
            if n < 2 {
                return if n == 0 { Ok(vec![]) } else { Ok(vec![(0, f.floats()?)]) };
            }
            let at = at(f, n)?;
            let small = f.byte()? != 0;
            let (least, size) = (f.floats()?, f.floats()?.map(|x| x / if small { 255.0 } else { 65535.0 }));
            at.into_iter().map(|k| Ok((k, f.spot(small, least, size)?))).collect()
        };
        if flags & 2 != 0 {
            out.path = Some(Track { bone: ROOT.into(), turns: turns(&mut f, !full)?, steps: steps(&mut f)? });
        }
        let marks = bones.div_ceil(8);
        // Os primeiros só dizem com que sinal o jogo guarda os giros, que é o mesmo giro.
        f.bytes(marks)?;
        let flats = f.bytes(marks)?.to_vec();
        let names = (0..bones).map(|_| f.text()).collect::<Result<Vec<_>>>()?;
        for (i, bone) in names.into_iter().enumerate() {
            let on = |m: &[u8]| m[i / 8] >> (i % 8) & 1 != 0;
            out.tracks.push(Track { bone, turns: turns(&mut f, on(&flats))?, steps: steps(&mut f)? });
        }
        for _ in 0..f.byte()? {
            out.notes.push((f.text()?, f.short()?));
        }
        Ok(out)
    }

    /// O arquivo solto, do jeito que `from_raw` lê e o Linker monta.
    pub fn to_raw(&self, game: Game) -> Vec<u8> {
        let last = self.last;
        let full = game == Game::BlackOps2 && self.path.as_ref().is_some_and(|p| !flat(&p.turns));
        let grip = match game {
            Game::WorldAtWar => 0,
            Game::BlackOps => 4,
            Game::BlackOps2 => 8,
        };
        let flags = u8::from(self.looped) | u8::from(self.path.is_some()) << 1 | u8::from(full) << 2 | if self.grip { grip } else { 0 };
        let mut out = vec![];
        let short = |out: &mut Vec<u8>, n: u16| out.extend(n.to_le_bytes());
        short(&mut out, if game == Game::WorldAtWar { 17 } else { 19 });
        short(&mut out, if self.looped { last } else { last.saturating_add(1) });
        short(&mut out, self.tracks.len() as u16);
        out.extend([flags, self.kind]);
        short(&mut out, self.rate.round().clamp(1.0, 1000.0) as u16);
        // Os quadros guardados. Quando são todos, não precisam ser ditos.
        let frames = |out: &mut Vec<u8>, at: &[u16]| {
            short(out, at.len() as u16);
            if at.len() > 1 && at.len() <= usize::from(last) {
                at.iter().for_each(|&f| if last < 256 { out.push(f as u8) } else { short(out, f) });
            }
        };
        let turns = |out: &mut Vec<u8>, keys: &[(u16, Turn)], flat: bool| {
            frames(out, &keys.iter().map(|k| k.0).collect::<Vec<_>>());
            for (_, q) in keys {
                let sign = if q[3] < 0.0 { -32767.0 } else { 32767.0 };
                q[if flat { 2 } else { 0 }..3].iter().for_each(|x| out.extend(((x * sign).round() as i16).to_le_bytes()));
            }
        };
        let steps = |out: &mut Vec<u8>, keys: &[(u16, [f32; 3])]| {
            frames(out, &keys.iter().map(|k| k.0).collect::<Vec<_>>());
            if let [one] = keys {
                one.1.iter().for_each(|x| out.extend(x.to_le_bytes()));
            }
            if keys.len() < 2 {
                return;
            }
            let least: [f32; 3] = std::array::from_fn(|k| keys.iter().map(|s| s.1[k]).fold(f32::MAX, f32::min));
            let size: [f32; 3] = std::array::from_fn(|k| keys.iter().map(|s| s.1[k]).fold(f32::MIN, f32::max) - least[k]);
            // Um byte por número basta quando o osso quase não sai do lugar.
            let small = size.iter().all(|&x| x < 0.5);
            out.push(u8::from(small));
            least.iter().chain(&size).for_each(|x| out.extend(x.to_le_bytes()));
            for (k, v) in keys.iter().flat_map(|s| s.1.iter().enumerate()) {
                let part = if size[k] > 0.0 { ((v - least[k]) / size[k]).clamp(0.0, 1.0) } else { 0.0 };
                if small { out.push((part * 255.0).round() as u8) } else { short(out, (part * 65535.0).round() as u16) }
            }
        };
        if let Some(p) = &self.path {
            turns(&mut out, &p.turns, !full);
            steps(&mut out, &p.steps);
        }
        let marks = self.tracks.len().div_ceil(8);
        let mut flats = vec![0u8; marks];
        self.tracks.iter().enumerate().filter(|(_, t)| flat(&t.turns)).for_each(|(i, _)| flats[i / 8] |= 1 << (i % 8));
        out.extend(vec![0; marks]);
        out.extend(&flats);
        for t in &self.tracks {
            out.extend(t.bone.bytes());
            out.push(0);
        }
        for t in &self.tracks {
            turns(&mut out, &t.turns, flat(&t.turns));
            steps(&mut out, &t.steps);
        }
        out.push(self.notes.len().min(255) as u8);
        for (name, at) in self.notes.iter().take(255) {
            out.extend(name.bytes());
            out.push(0);
            short(&mut out, (*at).min(last));
        }
        out
    }
}

/// Se todos os giros são só no plano do chão.
fn flat(turns: &[(u16, Turn)]) -> bool {
    turns.iter().all(|(_, q)| q[0].abs() < 2e-5 && q[1].abs() < 2e-5)
}

/// Põe os quadros de um movimento noutra duração.
fn stretch<T: Copy>(keys: &[(u16, T)], from: u16, to: u16) -> Vec<(u16, T)> {
    let mut out: Vec<(u16, T)> = Vec::with_capacity(keys.len());
    for &(f, v) in keys {
        let f = moved(f, from, to);
        // Dois quadros que caem no mesmo lugar viram um só.
        if out.last().is_none_or(|l| l.0 < f) { out.push((f, v)) } else if let Some(l) = out.last_mut() { l.1 = v }
    }
    out
}

/// O quadro que fica na mesma altura da animação quando a duração muda.
fn moved(f: u16, from: u16, to: u16) -> u16 {
    if from == 0 { 0 } else { ((u32::from(f.min(from)) * u32::from(to) + u32::from(from) / 2) / u32::from(from)) as u16 }
}

impl Track {
    fn stretched(&self, from: u16, to: u16) -> Self {
        Self { bone: self.bone.clone(), turns: stretch(&self.turns, from, to), steps: stretch(&self.steps, from, to) }
    }
}

impl Anim {
    /// Esta animação veio de um .glb e entra no lugar de `old`: o que o .glb não diz continua como era.
    /// Devolve quantos ossos de `old` ela mexe.
    pub fn replacing(&mut self, old: &Self, model: Option<&crate::mesh::Model>) -> usize {
        let same = |a: &str, b: &str| a.eq_ignore_ascii_case(b);
        let still = |t: &Track| {
            // Um osso a mais que só fica onde o modelo já o põe.
            let Some(j) = model.and_then(|m| m.skeleton.iter().find(|j| same(&j.name, &t.bone))) else { return true };
            let turn = t.turn(0.0).unwrap_or([0.0, 0.0, 0.0, 1.0]);
            t.turns.len() < 2 && t.steps.is_empty() && (0..4).map(|k| turn[k] * j.turn[k]).sum::<f32>().abs() > 0.9999
        };
        let has: Vec<bool> = self.tracks.iter().map(|t| old.tracks.iter().any(|o| same(&o.bone, &t.bone))).collect();
        let count = has.iter().filter(|h| **h).count();
        let mut has = has.into_iter();
        self.tracks.retain(|t| has.next().unwrap_or_default() || !still(t));
        for o in &old.tracks {
            if !self.tracks.iter().any(|t| same(&t.bone, &o.bone)) {
                self.tracks.push(o.stretched(old.last, self.last));
            }
        }
        if self.path.is_none() {
            self.path = old.path.as_ref().map(|p| p.stretched(old.last, self.last));
        }
        self.notes = old.notes.iter().map(|(n, f)| (n.clone(), moved(*f, old.last, self.last))).collect();
        (self.kind, self.grip, self.looped) = (old.kind, old.grip, old.looped);
        count
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn track(bone: &str, end: u16) -> Track {
        Track { bone: bone.into(), turns: vec![(0, [0.0, 0.0, 0.0, 1.0]), (end, [0.0, 0.0, 0.6, 0.8])], steps: vec![(0, [0.0; 3]), (end, [0.0, 4.0, 0.0])] }
    }

    #[test]
    fn grava_e_le_nos_tres_jogos() {
        for (game, last) in [(Game::WorldAtWar, 40), (Game::BlackOps, 300), (Game::BlackOps2, 300)] {
            let a = Anim { last, rate: 30.0, looped: game == Game::BlackOps, tracks: vec![track("j_um", last), Track { bone: "j_dois".into(), ..Default::default() }], notes: vec![("som".into(), 7)], kind: 1, ..Default::default() };
            let b = Anim::from_raw(&a.to_raw(game), game).unwrap();
            assert_eq!((b.last, b.rate, b.looped, &b.notes, b.tracks.len()), (a.last, a.rate, a.looped, &a.notes, 2));
            let t = b.tracks.iter().find(|t| t.bone == "j_um").unwrap();
            let half = f32::from(last) / 2.0;
            assert!((t.step(half).unwrap()[1] - 2.0).abs() < 0.01 && (t.turn(half).unwrap()[2] - a.tracks[0].turn(half).unwrap()[2]).abs() < 0.001);
        }
    }

    #[test]
    fn o_que_o_glb_nao_diz_continua() {
        let old = Anim { last: 10, rate: 30.0, looped: true, tracks: vec![track("j_um", 10), track("j_dois", 10)], notes: vec![("som".into(), 5)], kind: 6, grip: true, path: Some(track("", 10)) };
        // O dobro da duração, só um dos ossos e um osso a mais que não se mexe.
        let mut new = Anim { last: 20, rate: 30.0, tracks: vec![track("J_Um", 20), Track { bone: "a_mais".into(), ..Default::default() }], ..Default::default() };
        assert_eq!(new.replacing(&old, None), 1);
        let names: Vec<&str> = new.tracks.iter().map(|t| t.bone.as_str()).collect();
        assert_eq!(names, ["J_Um", "j_dois"]);
        assert_eq!((new.tracks[1].turns[1].0, new.path.unwrap().steps[1].0, new.notes, new.kind, new.looped, new.grip), (20, 20, vec![("som".into(), 10)], 6, true, true));
    }
}
