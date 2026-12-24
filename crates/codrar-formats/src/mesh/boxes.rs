//! As caixas invisíveis que fazem um modelo barrar o jogador. Os jogos têm algumas prontas, sempre com o centro na origem.
use super::*;
use std::collections::BTreeMap;

/// Uma caixa de `side` × `side` × `tall`, com o centro em `at`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Solid {
    pub side: u16,
    pub tall: u16,
    pub at: [f32; 3],
}

/// O lado das casinhas em que a forma é medida.
const FINE: f32 = 8.0;
/// Até aqui o jogador sobe só de andar.
const STEP: f32 = 10.0;
/// Acima disso o jogador passa por baixo.
const HEAD: f32 = 72.0;
/// Até aqui ele consegue pular para cima do objeto, e o topo precisa ficar no lugar certo.
const JUMP: f32 = 56.0;
const MOST: usize = 32;

#[derive(Default, Clone, Copy)]
struct Column {
    layers: u16,
    top: f32,
}

impl Model {
    /// As caixas que cobrem o modelo depois de aumentado `scale` vezes. Um objeto que o jogador passa por cima, ou do tamanho de um mapa, não tem nenhuma.
    pub fn solids(&self, scale: f32) -> Vec<Solid> {
        let low = self.corners()[0][2] * scale;
        let full = self.columns(scale, low);
        let [Some(west), Some(east)] = [full.keys().map(|k| k.0).min(), full.keys().map(|k| k.0).max()] else { return vec![] };
        let [Some(south), Some(north)] = [full.keys().map(|k| k.1).min(), full.keys().map(|k| k.1).max()] else { return vec![] };
        let mut out = Vec::new();
        for side in [32, 64] {
            out = tile(&full, [west, south, east + 1, north + 1], side);
            if out.len() <= MOST {
                break;
            }
        }
        // Num modelo do tamanho de um mapa, caixas maiores fechariam as passagens.
        if out.len() > MOST {
            return vec![];
        }
        out.iter_mut().for_each(|s| s.at[2] += low);
        out
    }

    /// Onde o modelo toca cada casinha do chão, sem o que fica fino e alto, como braços abertos.
    fn columns(&self, scale: f32, low: f32) -> BTreeMap<(i32, i32), Column> {
        let mut all: BTreeMap<(i32, i32), Column> = BTreeMap::new();
        for p in self.lods.first().map_or(&[][..], |l| &l.parts) {
            for t in &p.triangles {
                let [a, b, c] = t.map(|i| p.vertices[usize::from(i)].at.map(|x| x * scale));
                let long = |a: [f32; 3], b: [f32; 3]| (0..3).map(|k| (a[k] - b[k]).powi(2)).sum::<f32>().sqrt();
                let n = (long(a, b).max(long(b, c)).max(long(a, c)) / (FINE / 2.0)).ceil().clamp(1.0, 2048.0) as usize;
                for i in 0..=n {
                    for j in 0..=n - i {
                        let (u, v) = (i as f32 / n as f32, j as f32 / n as f32);
                        let at: [f32; 3] = std::array::from_fn(|k| a[k] + (b[k] - a[k]) * u + (c[k] - a[k]) * v);
                        let z = at[2] - low;
                        // Um piso não barra, nem com um teto por cima.
                        if z >= STEP {
                            let e = all.entry(((at[0] / FINE).floor() as i32, (at[1] / FINE).floor() as i32)).or_default();
                            e.layers |= if z < HEAD { 1 << (z / FINE) as u16 } else { 0 };
                            e.top = e.top.max(z);
                        }
                    }
                }
            }
        }
        // Embaixo da cintura, qualquer coisa barra. Acima, só o que ocupa boa parte da altura.
        all.retain(|_, c| c.layers > 0 && (c.layers.trailing_zeros() < 5 || c.layers.count_ones() >= 3));
        all
    }
}

/// Cobre as casinhas com caixas de lado `side`, e junta as vizinhas da mesma altura em caixas maiores.
fn tile(full: &BTreeMap<(i32, i32), Column>, area: [i32; 4], side: u16) -> Vec<Solid> {
    let step = f32::from(side);
    let [x0, y0, x1, y1] = area.map(|v| v as f32 * FINE);
    // Uma sobra pequena não pede mais uma fileira. As casinhas das pontas contam inteiras, e por isso uma sai da conta.
    let count = |long: f32| ((long - FINE - step / 3.0) / step).ceil().max(1.0) as usize;
    let (nx, ny) = (count(x1 - x0), count(y1 - y0));
    let from = [(x0 + x1 - nx as f32 * step) / 2.0, (y0 + y1 - ny as f32 * step) / 2.0];
    let mut cells: BTreeMap<(usize, usize), (usize, f32)> = BTreeMap::new();
    for (&(x, y), c) in full {
        let place = |v: i32, from: f32, n: usize| (((v as f32 + 0.5) * FINE - from) / step).floor().clamp(0.0, n as f32 - 1.0) as usize;
        let e = cells.entry((place(x, from[0], nx), place(y, from[1], ny))).or_default();
        *e = (e.0 + 1, e.1.max(c.top));
    }
    // Uma quina que mal entra numa caixa não a pede inteira.
    let most = cells.values().map(|c| c.0).max().unwrap_or(0);
    let few = ((step / FINE).powi(2) * 0.2).min(most as f32 * 0.5);
    cells.retain(|_, c| c.0 as f32 >= few);

    let mut out = Vec::new();
    for size in [16usize, 8, 4, 2, 1] {
        let wide = usize::from(side) * size;
        if wide > 512 {
            continue;
        }
        let spots: Vec<(usize, usize)> = cells.keys().copied().collect();
        for (x, y) in spots {
            let group: Option<Vec<f32>> = (x..x + size).flat_map(|i| (y..y + size).map(move |j| (i, j))).map(|k| cells.get(&k).map(|c| c.1)).collect();
            let Some(tops) = group else { continue };
            let (low, high) = tops.iter().fold((f32::MAX, 0.0f32), |(l, h), &t| (l.min(t), h.max(t)));
            // Uma caixa grande não pode afundar muito, para não aparecer no andar de baixo.
            let fits = low > JUMP || wide <= 64 && low >= 32.0 && high - low <= 8.0;
            if size > 1 && !fits {
                continue;
            }
            let mid = |k: usize, i: usize| from[k] + (i as f32 + size as f32 / 2.0) * step;
            stack(&mut out, wide as u16, high, [mid(0, x), mid(1, y)]);
            (x..x + size).for_each(|i| (y..y + size).for_each(|j| {
                cells.remove(&(i, j));
            }));
        }
    }
    out
}

/// Uma coluna de caixas até a altura `top`, com a base no chão ou um pouco abaixo dele.
fn stack(out: &mut Vec<Solid>, side: u16, top: f32, [x, y]: [f32; 2]) {
    if top > JUMP {
        let tall = match side {
            32 => 128,
            64 if top > 128.0 => 256,
            64 => 128,
            _ => side,
        };
        return out.push(Solid { side, tall, at: [x, y, f32::from(tall) / 2.0] });
    }
    let tall = f32::from(side);
    for n in 0..((top - 8.0) / tall).ceil().max(1.0) as usize {
        out.push(Solid { side, tall: side, at: [x, y, top - tall * (n as f32 + 0.5)] });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Blocos dados por dois cantos.
    fn blocks(all: &[[[f32; 3]; 2]]) -> Model {
        let part = |b: &[[f32; 3]; 2]| Part {
            material: 0,
            vertices: (0..8).map(|i| Vertex { at: std::array::from_fn(|k| b[i >> k & 1][k]), normal: [0.0; 3], uv: [0.0; 2] }).collect(),
            triangles: [[0, 1, 2], [1, 3, 2], [4, 5, 6], [5, 7, 6], [0, 1, 4], [1, 5, 4], [2, 3, 6], [3, 7, 6], [0, 2, 4], [2, 6, 4], [1, 3, 5], [3, 7, 5]].to_vec(),
            ..Default::default()
        };
        Model { lods: vec![Lod { distance: 0.0, parts: all.iter().map(part).collect() }], materials: vec![Material::default()], ..Default::default() }
    }

    #[test]
    fn cobre_o_modelo_com_caixas_do_jogo() {
        let solid = |side, tall, at| Solid { side, tall, at };
        // Uma pessoa de braços abertos é uma caixa só, com a base no chão.
        let person = blocks(&[[[-6.0, -10.0, 0.0], [6.0, 10.0, 72.0]], [[-2.0, -36.0, 52.0], [2.0, 36.0, 57.0]]]);
        assert_eq!(person.solids(1.0), [solid(32, 128, [0.0, 0.0, 64.0])]);
        // Um tapete não barra ninguém, e o topo de um caixote fica na altura dele.
        assert_eq!(blocks(&[[[-60.0, -60.0, 0.0], [60.0, 60.0, 4.0]]]).solids(1.0), []);
        assert_eq!(blocks(&[[[-16.0, -16.0, 0.0], [15.9, 15.9, 30.0]]]).solids(1.0), [solid(32, 32, [0.0, 0.0, 14.0])]);
        // Um portal deixa passar pelo meio.
        let gate = blocks(&[[[-8.0, -80.0, 0.0], [8.0, -56.0, 120.0]], [[-8.0, 56.0, 0.0], [8.0, 80.0, 120.0]], [[-8.0, -80.0, 100.0], [8.0, 80.0, 120.0]]]);
        let s = gate.solids(1.0);
        assert!(s.len() == 2 && s.iter().all(|b| b.at[1].abs() > 45.0), "{s:?}");
        // Um bloco grande e cheio usa caixas grandes, e nada passa do limite.
        let house = blocks(&[[[0.0, 0.0, 0.0], [255.9, 255.9, 200.0]]]);
        let s = house.solids(1.0);
        assert!(!s.is_empty() && s.len() <= MOST, "{s:?}");
        assert_eq!(house.solids(20.0), []);
        // Numa casa com piso e teto, só as paredes barram.
        let [w, f] = [255.9, 120.0];
        let room = blocks(&[[[0.0, 0.0, 0.0], [w, w, 4.0]], [[0.0, 0.0, f], [w, w, f + 4.0]], [[0.0, 0.0, 0.0], [8.0, w, f]], [[w - 8.0, 0.0, 0.0], [w, w, f]]]);
        let s = room.solids(1.0);
        assert!(!s.is_empty() && s.iter().all(|b| (b.at[0] - 128.0).abs() > 60.0), "{s:?}");
    }
}
