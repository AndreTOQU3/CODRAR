//! Desenho de um modelo numa imagem, sem placa de vídeo: serve igual no OpenGL, no Direct3D e nos testes.
use super::Model;
use crate::image::Image;
use rayon::prelude::*;

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Mode {
    #[default]
    Texture,
    /// Só a forma, sem as cores.
    Solid,
    /// A forma com as linhas dos triângulos.
    Lines,
}

/// De onde se olha para o modelo.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Look {
    /// Giro em volta do modelo e altura do olhar, em radianos.
    pub yaw: f32,
    pub pitch: f32,
    /// 1 mostra o modelo inteiro, 2 chega duas vezes mais perto.
    pub zoom: f32,
    /// Quanto o modelo sai do meio, em metades da altura da imagem.
    pub pan: [f32; 2],
    pub lod: usize,
    pub mode: Mode,
    /// Pelos olhos do jogador: do ponto zero para a frente, como uma arma no jogo.
    pub eyes: bool,
}

impl Default for Look {
    fn default() -> Self {
        Self { yaw: 0.6, pitch: 0.3, zoom: 1.0, pan: [0.0; 2], lod: 0, mode: Mode::Texture, eyes: false }
    }
}

impl Look {
    /// O olhar de partida: de lado para um modelo, de frente para um quadro.
    pub fn of(model: &Model) -> Self {
        if model.size()[0] > 0.001 { Self::default() } else { Self { yaw: 0.0, pitch: 0.0, ..Self::default() } }
    }
}

/// Uma imagem pronta para cobrir o modelo, com versões menores para ver de longe.
#[derive(Clone)]
pub struct Texture {
    levels: Vec<Level>,
}

#[derive(Clone)]
struct Level {
    w: usize,
    h: usize,
    px: Vec<[u8; 4]>,
}

/// Acima disso a imagem entra já reduzida: a prévia não tem tantos pixels.
const LARGEST: usize = 1024;

impl Texture {
    pub fn new(image: &Image) -> Self {
        let mut level = Level { w: image.width.max(1), h: image.height.max(1), px: image.rgba.as_chunks::<4>().0.to_vec() };
        level.px.resize(level.w * level.h, [0; 4]);
        let mut levels = vec![];
        loop {
            let smaller = (level.w > 1 || level.h > 1).then(|| level.reduced());
            if level.w.max(level.h) <= LARGEST {
                levels.push(level);
            }
            match smaller {
                Some(l) => level = l,
                None => return Self { levels },
            }
        }
    }

    /// A imagem de volta.
    pub fn image(&self) -> Image {
        let l = &self.levels[0];
        Image { width: l.w, height: l.h, rgba: l.px.as_flattened().to_vec(), label: String::new() }
    }

    /// A cor num ponto, com a imagem repetida para os lados.
    fn at(&self, level: usize, u: f32, v: f32) -> [f32; 4] {
        let l = &self.levels[level.min(self.levels.len() - 1)];
        let place = |t: f32, n: usize| {
            let x = (t - t.floor()) * n as f32 - 0.5;
            let i = x.floor();
            let first = if i < 0.0 { n - 1 } else { (i as usize).min(n - 1) };
            (first, if first + 1 == n { 0 } else { first + 1 }, x - i)
        };
        let ((x0, x1, fx), (y0, y1, fy)) = (place(u, l.w), place(v, l.h));
        let px = |x: usize, y: usize| l.px[y * l.w + x];
        let (a, b, c, d) = (px(x0, y0), px(x1, y0), px(x0, y1), px(x1, y1));
        std::array::from_fn(|k| {
            let top = f32::from(a[k]) * (1.0 - fx) + f32::from(b[k]) * fx;
            let low = f32::from(c[k]) * (1.0 - fx) + f32::from(d[k]) * fx;
            top * (1.0 - fy) + low * fy
        })
    }
}

impl Level {
    /// A metade do tamanho, com a média de cada quatro pixels.
    fn reduced(&self) -> Self {
        let (w, h) = ((self.w / 2).max(1), (self.h / 2).max(1));
        let px = (0..w * h).map(|i| {
            let (x, y) = (i % w * 2, i / w * 2);
            let four = [(x, y), (x + 1, y), (x, y + 1), (x + 1, y + 1)].map(|(x, y)| self.px[y.min(self.h - 1) * self.w + x.min(self.w - 1)]);
            std::array::from_fn(|k| (four.iter().map(|p| u32::from(p[k])).sum::<u32>() / 4) as u8)
        });
        Self { w, h, px: px.collect() }
    }
}

/// Um canto de um triângulo, já visto de onde se olha: posição, imagem e luz.
#[derive(Clone, Copy)]
struct Corner {
    at: [f32; 3],
    uv: [f32; 2],
    light: f32,
}

/// Um triângulo na imagem. Tudo o que muda ao longo dele vem dividido pela distância, para a perspectiva sair certa.
struct Flat {
    x: [f32; 3],
    y: [f32; 3],
    near: [f32; 3],
    u: [f32; 3],
    v: [f32; 3],
    light: [f32; 3],
    /// O dobro da área, com sinal.
    area: f32,
    material: usize,
    level: usize,
    top: usize,
    bottom: usize,
}

const NEAR: f32 = 0.02;

/// Desenha o modelo em RGBA com a transparência já aplicada nas cores. `textures` segue a ordem dos materiais.
pub fn draw(model: &Model, textures: &[Option<Texture>], look: &Look, w: usize, h: usize) -> Vec<u8> {
    let mut color = vec![[0u8; 4]; w * h];
    let Some(lod) = model.lods.get(look.lod).or(model.lods.last()).filter(|_| w > 0 && h > 0) else { return color.concat() };
    // Nos olhos do jogador, as medidas ficam em unidades do jogo.
    let (center, radius) = if look.eyes { ([0.0; 3], 25.0) } else { model.bounds() };
    let ((sy, cy), (sp, cp)) = if look.eyes { ((0.0, -1.0), (0.0, 1.0)) } else { (look.yaw.sin_cos(), look.pitch.sin_cos()) };
    // Direções da imagem: para a direita, para cima e para longe.
    let right = [-sy, cy, 0.0];
    let away = [-cy * cp, -sy * cp, -sp];
    let up = [-cy * sp, -sy * sp, cp];
    let dot = |a: [f32; 3], b: [f32; 3]| a[0] * b[0] + a[1] * b[1] + a[2] * b[2];
    // Com a abertura de 40 graus, o modelo inteiro cabe a esta distância, em raios dele.
    let open = 20f32.to_radians().tan();
    let distance = if look.eyes { 0.0 } else { 1.04 / 20f32.to_radians().sin() };
    // Com 65 graus de largura numa tela 4:3, como nos jogos.
    let focus = look.zoom.max(0.01) / if look.eyes { 32.5f32.to_radians().tan() * 0.75 } else { open };
    let half = [w as f32 / 2.0, h as f32 / 2.0];
    let unit = if look.eyes { half[1].min(half[0] * 0.75) } else { half[0].min(half[1]) };
    let lamp = [0, 1, 2].map(|k| -away[k] * 0.86 + up[k] * 0.42 + right[k] * 0.29);

    let mut flats: Vec<Flat> = lod
        .parts
        .par_iter()
        .flat_map_iter(|part| {
            let corners: Vec<Corner> = part
                .vertices
                .iter()
                .map(|v| {
                    let p = [0, 1, 2].map(|k| (v.at[k] - center[k]) / radius);
                    let n = v.normal;
                    let long = dot(n, n).sqrt().max(1e-6);
                    let light = 0.42 + 0.72 * (dot(n, lamp) / long).abs() + 0.12 * (n[2] / long).max(0.0);
                    Corner { at: [dot(p, right), dot(p, up), dot(p, away) + distance], uv: v.uv, light }
                })
                .collect();
            let texture = textures.get(part.material).and_then(Option::as_ref);
            let mut out = Vec::with_capacity(part.triangles.len());
            for t in &part.triangles {
                let t = t.map(|i| corners[usize::from(i)]);
                let (shape, n) = clip(t);
                for k in 2..n {
                    out.extend(flatten([shape[0], shape[k - 1], shape[k]], texture, part.material, focus, look.pan, unit, half, h));
                }
            }
            out
        })
        .collect();
    let blends = |f: &Flat| look.mode == Mode::Texture && model.materials.get(f.material).is_some_and(|m| m.blend);
    // Primeiro o que é sólido, depois o que deixa ver através, de trás para a frente.
    let deep = |f: &Flat| f.near.iter().sum::<f32>();
    flats.sort_by(|a, b| blends(a).cmp(&blends(b)).then(if blends(a) { deep(a).total_cmp(&deep(b)) } else { std::cmp::Ordering::Equal }));

    let rows = h.div_ceil(rayon::current_num_threads().max(1) * 4).max(8);
    color.par_chunks_mut(w * rows).enumerate().for_each(|(band, color)| {
        let (first, last) = (band * rows, band * rows + color.len() / w);
        let mut depth = vec![0f32; color.len()];
        for f in flats.iter().filter(|f| f.top < last && f.bottom >= first) {
            let material = model.materials.get(f.material);
            let texture = textures.get(f.material).and_then(Option::as_ref).filter(|_| look.mode == Mode::Texture);
            fill(f, texture, material.is_some_and(|m| m.cutout), blends(f), look.mode == Mode::Lines, (first, last), w, color, &mut depth);
        }
    });
    color.into_flattened()
}

/// Corta a parte de um triângulo que fica atrás de quem olha. Sobram até quatro cantos.
fn clip(t: [Corner; 3]) -> ([Corner; 4], usize) {
    let mut out = [t[0], t[1], t[2], t[2]];
    if t.iter().all(|c| c.at[2] >= NEAR) {
        return (out, 3);
    }
    let mut n = 0;
    for i in 0..3 {
        let (a, b) = (t[i], t[(i + 1) % 3]);
        if a.at[2] >= NEAR {
            out[n] = a;
            n += 1;
        }
        if (a.at[2] >= NEAR) != (b.at[2] >= NEAR) {
            let f = (NEAR - a.at[2]) / (b.at[2] - a.at[2]);
            let mix = |x: f32, y: f32| x + (y - x) * f;
            out[n] = Corner {
                at: std::array::from_fn(|k| mix(a.at[k], b.at[k])),
                uv: std::array::from_fn(|k| mix(a.uv[k], b.uv[k])),
                light: mix(a.light, b.light),
            };
            n += 1;
        }
    }
    (out, n)
}

#[allow(clippy::too_many_arguments)]
fn flatten(t: [Corner; 3], texture: Option<&Texture>, material: usize, focus: f32, pan: [f32; 2], unit: f32, half: [f32; 2], h: usize) -> Option<Flat> {
    let near = t.map(|c| 1.0 / c.at[2]);
    let x: [f32; 3] = std::array::from_fn(|k| half[0] + (t[k].at[0] * near[k] * focus + pan[0]) * unit);
    let y: [f32; 3] = std::array::from_fn(|k| half[1] - (t[k].at[1] * near[k] * focus + pan[1]) * unit);
    let area = (x[1] - x[0]) * (y[2] - y[0]) - (x[2] - x[0]) * (y[1] - y[0]);
    let (top, bottom) = (y.iter().copied().fold(f32::MAX, f32::min), y.iter().copied().fold(f32::MIN, f32::max));
    let (left, right) = (x.iter().copied().fold(f32::MAX, f32::min), x.iter().copied().fold(f32::MIN, f32::max));
    if area == 0.0 || !area.is_finite() || bottom < 0.0 || top >= h as f32 || right < 0.0 || left >= half[0] * 2.0 {
        return None;
    }
    // O tamanho da imagem que combina com o do triângulo na tela.
    let level = texture.map_or(0, |i| {
        let uv = t.map(|c| c.uv);
        let on = ((uv[1][0] - uv[0][0]) * (uv[2][1] - uv[0][1]) - (uv[2][0] - uv[0][0]) * (uv[1][1] - uv[0][1])).abs() * (i.levels[0].w * i.levels[0].h) as f32;
        (0.5 * (on / area.abs()).max(1.0).log2()).round() as usize
    });
    Some(Flat {
        x,
        y,
        near,
        u: std::array::from_fn(|k| t[k].uv[0] * near[k]),
        v: std::array::from_fn(|k| t[k].uv[1] * near[k]),
        light: std::array::from_fn(|k| t[k].light * near[k]),
        area,
        material,
        level,
        top: top.max(0.0) as usize,
        bottom: bottom as usize,
    })
}

#[allow(clippy::too_many_arguments)]
fn fill(f: &Flat, texture: Option<&Texture>, cutout: bool, blend: bool, lines: bool, (first, last): (usize, usize), w: usize, color: &mut [[u8; 4]], depth: &mut [f32]) {
    let one = 1.0 / f.area;
    let side = |a: usize, b: usize| ((f.y[a] - f.y[b]) * one, (f.x[b] - f.x[a]) * one);
    // Quanto cada canto pesa num ponto: muda por igual a cada pixel para o lado e para baixo.
    let steps = [side(1, 2), side(2, 0), side(0, 1)];
    let weight = |k: usize, x: f32, y: f32| {
        let a = (k + 1) % 3;
        (x - f.x[a]) * steps[k].0 + (y - f.y[a]) * steps[k].1
    };
    let thick = steps.map(|s| (s.0 * s.0 + s.1 * s.1).sqrt() * 0.9);
    let (left, right) = (f.x.iter().copied().fold(f32::MAX, f32::min), f.x.iter().copied().fold(f32::MIN, f32::max));
    let columns = (left.max(0.0) as usize)..(right.min(w as f32 - 1.0).max(0.0) as usize + 1);
    for y in f.top.max(first)..(f.bottom + 1).min(last) {
        let start = [0, 1, 2].map(|k| weight(k, columns.start as f32 + 0.5, y as f32 + 0.5));
        // O trecho da linha que fica dentro do triângulo.
        let (mut from, mut to) = (0f32, (columns.end - columns.start) as f32);
        for k in 0..3 {
            let step = steps[k].0;
            if step > 0.0 {
                from = from.max(-start[k] / step);
            } else if step < 0.0 {
                to = to.min(-start[k] / step + 1.0);
            } else if start[k] < 0.0 {
                to = 0.0;
            }
        }
        for i in from.ceil() as usize..to.max(0.0) as usize {
            let at = (y - first) * w + columns.start + i;
            let b = [0, 1, 2].map(|k| start[k] + steps[k].0 * i as f32);
            if at >= color.len() || columns.start + i >= w || b.iter().any(|&v| v < 0.0) {
                continue;
            }
            let mix = |v: &[f32; 3]| v[0] * b[0] + v[1] * b[1] + v[2] * b[2];
            let near = mix(&f.near);
            if near <= depth[at] {
                continue;
            }
            let far = 1.0 / near;
            let mut c = match texture {
                Some(t) => t.at(f.level, mix(&f.u) * far, mix(&f.v) * far),
                None => [176.0, 174.0, 184.0, if blend { 90.0 } else { 255.0 }],
            };
            if cutout && c[3] < 128.0 {
                continue;
            }
            let mut light = mix(&f.light) * far;
            if lines && (0..3).any(|k| b[k] < thick[k]) {
                light *= 0.35;
            }
            for v in &mut c[..3] {
                *v = (*v * light).min(255.0);
            }
            if blend {
                let a = c[3] / 255.0;
                let under = color[at];
                color[at] = std::array::from_fn(|k| (if k == 3 { 255.0 * a } else { c[k] * a } + f32::from(under[k]) * (1.0 - a)) as u8);
            } else {
                color[at] = [c[0] as u8, c[1] as u8, c[2] as u8, 255];
                depth[at] = near;
            }
        }
    }
}
