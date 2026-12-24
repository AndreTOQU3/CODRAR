//! O esqueleto de um modelo, e as malhas dele no lugar em que uma animação as põe.
use super::*;
use crate::anim::{Anim, Turn};

#[derive(Clone, Debug)]
pub struct Joint {
    pub name: String,
    /// O osso de cima, que sempre vem antes na lista.
    pub above: Option<usize>,
    /// O giro e a posição em relação ao osso de cima, com o modelo parado.
    pub turn: Turn,
    pub at: [f32; 3],
    /// Leva um ponto da malha para o lugar dele em relação ao osso.
    pub back: Matrix,
    /// É de um modelo preso em outro: parado, ele segue o osso de cima.
    pub held: bool,
}

/// Até quatro ossos que levam um vértice, e quanto cada um pesa.
pub type Hold = ([u8; 4], [f32; 4]);

pub(crate) const ONE: Matrix = [[1.0, 0.0, 0.0, 0.0], [0.0, 1.0, 0.0, 0.0], [0.0, 0.0, 1.0, 0.0], [0.0, 0.0, 0.0, 1.0]];

/// O caminho de volta de um lugar.
pub fn inverse(m: &Matrix) -> Matrix {
    let cross = |a: [f32; 4], b: [f32; 4]| [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]];
    let rows = [cross(m[1], m[2]), cross(m[2], m[0]), cross(m[0], m[1])];
    let size: f32 = (0..3).map(|k| rows[0][k] * m[0][k]).sum();
    if size.abs() < 1e-20 {
        return ONE;
    }
    let mut out = ONE;
    for c in 0..3 {
        for r in 0..3 {
            out[c][r] = rows[r][c] / size;
        }
    }
    out[3] = std::array::from_fn(|r| if r == 3 { 1.0 } else { -(0..3).map(|k| out[k][r] * m[3][k]).sum::<f32>() });
    out
}

/// O giro de um lugar, sem o tamanho.
pub(crate) fn turn_of(m: &Matrix) -> Turn {
    let mut a = [[0f32; 3]; 3];
    for c in 0..3 {
        let long = (0..3).map(|r| m[c][r] * m[c][r]).sum::<f32>().sqrt().max(1e-12);
        a[c] = std::array::from_fn(|r| m[c][r] / long);
    }
    let trace = a[0][0] + a[1][1] + a[2][2];
    if trace > 0.0 {
        let s = (trace + 1.0).sqrt() * 2.0;
        return [(a[1][2] - a[2][1]) / s, (a[2][0] - a[0][2]) / s, (a[0][1] - a[1][0]) / s, s / 4.0];
    }
    let i = if a[0][0] > a[1][1] && a[0][0] > a[2][2] { 0 } else if a[1][1] > a[2][2] { 1 } else { 2 };
    let (j, k) = ((i + 1) % 3, (i + 2) % 3);
    let s = (1.0 + a[i][i] - a[j][j] - a[k][k]).max(1e-12).sqrt() * 2.0;
    let mut q = [0.0; 4];
    q[i] = s / 4.0;
    q[j] = (a[i][j] + a[j][i]) / s;
    q[k] = (a[i][k] + a[k][i]) / s;
    q[3] = (a[j][k] - a[k][j]) / s;
    q
}

/// O esqueleto de um recurso `xmodel`.
pub(super) fn from_zone(zone: &Zone, root: Spot) -> Vec<Joint> {
    let number = |path: &str| zone.go(root, path).map_or(0, |s| zone.number(s)).max(0) as usize;
    let (bones, roots) = (number("numBones"), number("numRootBones"));
    let float = |b: &[u8], i: usize| f32::from_le_bytes([b[i * 4], b[i * 4 + 1], b[i * 4 + 2], b[i * 4 + 3]]);
    let mut out: Vec<Joint> = Vec::with_capacity(bones);
    for i in 0..bones {
        let Some(base) = zone.go(root, &format!("baseMat[{i}]")).and_then(|s| zone.raw(s, 32)) else { return vec![] };
        let global = ([0, 1, 2, 3].map(|k| float(base, k)), [4, 5, 6].map(|k| float(base, k)));
        let above = i.checked_sub(roots).and_then(|n| i.checked_sub(zone.go(root, &format!("parentList[{n}]")).map_or(0, |s| zone.number(s)).max(0) as usize)).filter(|&a| a < i);
        let local = i.checked_sub(roots).and_then(|n| {
            let q = zone.go(root, &format!("quats[{n}]")).and_then(|s| zone.raw(s, 8))?;
            let t = zone.go(root, &format!("trans[{}]", n * 3)).and_then(|s| zone.raw(s, 12))?;
            Some((std::array::from_fn(|k| f32::from(i16::from_le_bytes([q[k * 2], q[k * 2 + 1]])) / 32767.0), [0, 1, 2].map(|k| float(t, k))))
        });
        let (turn, at) = local.unwrap_or(global);
        let name = zone.go(root, &format!("boneNames[{i}]")).map_or_else(String::new, |s| zone.script(s));
        out.push(Joint { name, above, turn, at, back: inverse(&place(global.0, global.1)), held: false });
    }
    out
}

/// Os ossos de cada vértice: primeiro os que seguem um osso só, em grupos, e depois os que seguem até quatro.
pub(super) fn holds(zone: &Zone, surface: Spot, vertices: usize) -> Vec<Hold> {
    let number = |path: &str| zone.go(surface, path).map_or(0, |s| zone.number(s)).max(0) as usize;
    // O lugar de um osso na lista do jogo, que tem 64 bytes para cada um.
    let bone = |at: usize| (at / 64).min(255) as u8;
    let mut out: Vec<Hold> = Vec::with_capacity(vertices);
    for i in 0..number("vertListCount") {
        let hold = ([bone(number(&format!("vertList[{i}].boneOffset"))), 0, 0, 0], [1.0, 0.0, 0.0, 0.0]);
        out.extend(std::iter::repeat_n(hold, number(&format!("vertList[{i}].vertCount")).min(vertices)));
    }
    let counts: [usize; 4] = std::array::from_fn(|k| number(&format!("vertInfo.vertCount[{k}]")));
    let total: usize = counts.iter().enumerate().map(|(k, n)| n * (k * 2 + 1)).sum();
    let data = zone.go(surface, "vertInfo.vertsBlend[0]").and_then(|s| zone.raw(s, total * 2)).unwrap_or_default();
    let mut list = data.as_chunks::<2>().0.iter().map(|b| usize::from(u16::from_le_bytes(*b)));
    for (extra, &n) in counts.iter().enumerate() {
        for _ in 0..n {
            let mut hold: Hold = ([0; 4], [1.0, 0.0, 0.0, 0.0]);
            hold.0[0] = bone(list.next().unwrap_or(0));
            for k in 1..=extra {
                hold.0[k] = bone(list.next().unwrap_or(0));
                hold.1[k] = list.next().unwrap_or(0) as f32 / 65536.0;
                hold.1[0] -= hold.1[k];
            }
            out.push(hold);
        }
    }
    out.resize(vertices, ([0; 4], [1.0, 0.0, 0.0, 0.0]));
    out
}

impl Model {
    /// O lugar de cada osso num momento. Sem animação, o modelo parado. `walk` leva junto o caminho que o personagem anda.
    pub fn places(&self, anim: Option<(&Anim, f32)>, walk: bool) -> Vec<Matrix> {
        if anim.is_none() {
            // As mãos guardam posições zeradas, para a animação dar as certas: o modelo parado sai da malha.
            return self.skeleton.iter().fold(vec![], |mut out, j| {
                let above = j.above.filter(|_| j.held).and_then(|a| out.get(a));
                out.push(above.map_or_else(|| inverse(&j.back), |a| multiply(a, &place(j.turn, j.at))));
                out
            });
        }
        let mut out: Vec<Matrix> = Vec::with_capacity(self.skeleton.len());
        let tracks: std::collections::HashMap<&str, usize> = anim.iter().flat_map(|a| a.0.tracks.iter().enumerate()).map(|(i, t)| (t.bone.as_str(), i)).collect();
        let path = anim.filter(|_| walk).and_then(|(a, f)| a.path.as_ref().map(|p| p.place(f, [0.0; 3])));
        for j in &self.skeleton {
            let local = match (anim, tracks.get(j.name.as_str())) {
                (Some((a, f)), Some(&t)) => a.tracks[t].place(f, j.at),
                _ => place(j.turn, j.at),
            };
            out.push(match (j.above.and_then(|a| out.get(a)), &path) {
                (Some(above), _) => multiply(above, &local),
                (None, Some(p)) => multiply(p, &local),
                (None, None) => local,
            });
        }
        out
    }

    /// A posição de cada osso no modelo do jogo, que as animações somam.
    pub fn rests(&self) -> std::collections::HashMap<String, [f32; 3]> {
        self.skeleton.iter().filter(|j| !j.name.is_empty()).map(|j| (j.name.clone(), j.at)).collect()
    }

    /// O nível `lod` com os ossos nestes lugares. `frame` guarda o tamanho e o meio, para a imagem não pular.
    pub fn posed(&self, lod: usize, places: &[Matrix], frame: Option<([f32; 3], f32)>) -> Self {
        let moves: Vec<Matrix> = self.skeleton.iter().zip(places).map(|(j, p)| multiply(p, &j.back)).collect();
        let parts = self.lods.get(lod).or(self.lods.last()).map_or(&[][..], |l| &l.parts);
        let part = |p: &Part| {
            let bend = |(v, h): (&Vertex, &Hold)| {
                let mut m = [[0f32; 3]; 4];
                for k in (0..4).filter(|&k| h.1[k] > 0.0) {
                    let Some(b) = moves.get(usize::from(h.0[k])) else { continue };
                    for c in 0..4 {
                        for r in 0..3 {
                            m[c][r] += b[c][r] * h.1[k];
                        }
                    }
                }
                let go = |v: [f32; 3], w: f32| std::array::from_fn(|r| m[0][r] * v[0] + m[1][r] * v[1] + m[2][r] * v[2] + m[3][r] * w);
                Vertex { at: go(v.at, 1.0), normal: go(v.normal, 0.0), uv: v.uv }
            };
            let vertices = if p.skin.len() == p.vertices.len() && !moves.is_empty() { p.vertices.iter().zip(&p.skin).map(bend).collect() } else { p.vertices.clone() };
            Part { material: p.material, vertices, triangles: p.triangles.clone(), skin: vec![] }
        };
        let materials = self.materials.iter().map(|m| Material { embedded: None, glow: None, ..m.clone() }).collect();
        Self { lods: vec![Lod { distance: 0.0, parts: parts.iter().map(part).collect() }], materials, bones: self.bones, skeleton: vec![], frame }
    }

    /// Prende outro modelo neste, como a arma na mão: os ossos de mesmo nome andam juntos.
    pub fn attach(&mut self, other: Self) {
        let (first, materials) = (self.skeleton.len(), self.materials.len());
        if first + other.skeleton.len() > 256 {
            return;
        }
        let hand = self.skeleton.iter().position(|j| j.name == "tag_weapon");
        for j in other.skeleton {
            let twin = self.skeleton[..first].iter().position(|o| o.name == j.name && !j.name.is_empty());
            let still = |above| Joint { name: String::new(), above, turn: [0.0, 0.0, 0.0, 1.0], at: [0.0; 3], back: j.back, held: true };
            self.skeleton.push(match (twin, j.above) {
                (Some(t), _) => still(Some(t)),
                (None, Some(a)) => Joint { above: Some(first + a), held: true, ..j },
                (None, None) => still(hand),
            });
        }
        self.bones = self.skeleton.len();
        self.materials.extend(other.materials);
        let (Some(mine), Some(theirs)) = (self.lods.first_mut(), other.lods.into_iter().next()) else { return };
        mine.parts.extend(theirs.parts.into_iter().map(|mut p| {
            p.material += materials;
            for h in &mut p.skin {
                h.0 = h.0.map(|b| (usize::from(b) + first).min(255) as u8);
            }
            p
        }));
        self.lods.truncate(1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gira_e_volta() {
        for q in [[0.0f32, 0.0, 0.0, 1.0], [0.5, 0.5, 0.5, 0.5], [0.0, 1.0, 0.0, 0.0], [0.6, 0.0, -0.8, 0.0], [0.1, -0.7, 0.3, 0.6403124]] {
            let m = place(q, [3.0, -4.0, 5.0]);
            let t = turn_of(&m);
            assert!((0..4).map(|k| q[k] * t[k]).sum::<f32>().abs() > 0.9999, "{q:?} {t:?}");
            let one = multiply(&m, &inverse(&m));
            assert!((0..4).all(|c| (0..4).all(|r| (one[c][r] - ONE[c][r]).abs() < 1e-4)), "{one:?}");
        }
    }
}
