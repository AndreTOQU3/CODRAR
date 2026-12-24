//! Um esqueleto simples para uma pessoa ou um boneco que veio sem ossos, de braços abertos: a forma da malha diz onde
//! ficam os ombros, o quadril, o pescoço e o resto.
use super::*;
use std::collections::{HashMap, VecDeque};

type Point = [f32; 3];

const NAMES: [(&str, Option<usize>); 17] = [
    ("Hips", None),
    ("Spine", Some(0)),
    ("Chest", Some(1)),
    ("Neck", Some(2)),
    ("Head", Some(3)),
    ("LeftArm", Some(2)),
    ("LeftForeArm", Some(5)),
    ("LeftHand", Some(6)),
    ("RightArm", Some(2)),
    ("RightForeArm", Some(8)),
    ("RightHand", Some(9)),
    ("LeftUpLeg", Some(0)),
    ("LeftLeg", Some(11)),
    ("LeftFoot", Some(12)),
    ("RightUpLeg", Some(0)),
    ("RightLeg", Some(14)),
    ("RightFoot", Some(15)),
];

/// Um braço: o meio dele em cada distância do corpo.
struct Arm {
    line: Vec<Option<Point>>,
    /// Até onde o braço vai para a frente e para trás, e para baixo e para cima, em cada distância.
    room: Vec<[(f32, f32); 2]>,
    step: f32,
    shoulder: f32,
    tip: f32,
}

impl Arm {
    fn at(&self, u: f32) -> Point {
        let k = ((u / self.step) as usize).min(self.line.len() - 1);
        (0..self.line.len()).flat_map(|d| [k.checked_sub(d), Some(k + d)]).flatten().find_map(|i| *self.line.get(i)?).unwrap_or_default()
    }
}

struct Shape {
    tall: f32,
    middle: f32,
    /// O alto da abertura das pernas, o quadril e o pescoço.
    crotch: f32,
    hip: f32,
    neck: f32,
    arms: [Arm; 2],
    joints: Vec<Point>,
    /// Metade da largura do corpo em cada altura.
    wide: Vec<f32>,
    floor: f32,
    /// Quanto as pontas dos pés passam para a frente.
    toes: f32,
}

fn smooth(from: f32, to: f32, x: f32) -> f32 {
    let t = ((x - from) / (to - from)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// Pontos espalhados por igual na superfície: uma malha tem muitos vértices num lugar e quase nenhum em outro.
fn scatter(m: &Lod) -> Vec<Point> {
    let corners = |p: &Part, t: &[u16; 3]| t.map(|i| p.vertices[usize::from(i)].at);
    let area = |[a, b, c]: [Point; 3]| {
        let (u, v): (Point, Point) = (std::array::from_fn(|k| b[k] - a[k]), std::array::from_fn(|k| c[k] - a[k]));
        [u[1] * v[2] - u[2] * v[1], u[2] * v[0] - u[0] * v[2], u[0] * v[1] - u[1] * v[0]].iter().map(|x| x * x).sum::<f32>().sqrt()
    };
    let total: f32 = m.parts.iter().flat_map(|p| p.triangles.iter().map(move |t| area(corners(p, t)))).sum::<f32>().max(1e-12);
    let (mut out, mut debt, mut seed) = (vec![], 0.0, 0x2545_F491u32);
    let mut chance = || {
        seed ^= seed << 13;
        seed ^= seed >> 17;
        seed ^= seed << 5;
        (seed >> 8) as f32 / 16_777_216.0
    };
    for p in &m.parts {
        for t in &p.triangles {
            let [a, b, c] = corners(p, t);
            debt += area([a, b, c]) / total * 60_000.0;
            while debt >= 1.0 {
                debt -= 1.0;
                let (mut u, mut v) = (chance(), chance());
                if u + v > 1.0 {
                    (u, v) = (1.0 - u, 1.0 - v);
                }
                out.push(std::array::from_fn(|k| a[k] + (b[k] - a[k]) * u + (c[k] - a[k]) * v));
            }
        }
    }
    out
}

/// O trecho sem falhas em volta de `from`.
fn run(mut list: Vec<f32>, from: f32, gap: f32) -> (f32, f32) {
    list.sort_unstable_by(f32::total_cmp);
    let k = list.partition_point(|&x| x < from);
    let (mut low, mut high) = (from, from);
    for &x in list[..k].iter().rev() {
        if low - x > gap {
            break;
        }
        low = x;
    }
    for &x in &list[k..] {
        if x - high > gap {
            break;
        }
        high = x;
    }
    (low, high)
}

const SLICES: usize = 100;

/// A malha olha para o X, com a esquerda no Y e o alto no Z.
fn measure(points: &[Point]) -> Option<Shape> {
    let side = |k: usize| points.iter().fold((f32::MAX, f32::MIN), |b, p| (b.0.min(p[k]), b.1.max(p[k])));
    let ((left, right), (floor, top)) = (side(1), side(2));
    let (tall, middle) = (top - floor, (left + right) / 2.0);
    if points.len() < 1000 || tall <= 0.0 {
        return None;
    }
    let mut slices: Vec<Vec<Point>> = vec![vec![]; SLICES];
    for p in points {
        slices[(((p[2] - floor) / tall * SLICES as f32) as usize).min(SLICES - 1)].push(*p);
    }
    let slice = |z: f32| (((z - floor) / tall * SLICES as f32) as usize).min(SLICES - 1);
    let height = |k: usize| floor + (k as f32 + 0.5) / SLICES as f32 * tall;

    let arm = |sign: f32| -> Option<Arm> {
        let out = |p: &Point| sign * (p[1] - middle);
        let high: Vec<&Point> = points.iter().filter(|p| p[2] > floor + tall * 0.25 && out(p) > 0.0).collect();
        let end = high.iter().max_by(|a, b| out(a).total_cmp(&out(b)))?;
        let tip = out(end);
        // De braços fechados, a ponta mais longe não é a mão.
        if tip < tall * 0.24 {
            return None;
        }
        let bins = 48;
        let step = tip / bins as f32;
        let mut near: Vec<Vec<&Point>> = vec![vec![]; bins];
        high.iter().for_each(|p| near[((out(p) / step) as usize).min(bins - 1)].push(p));
        let (mut line, mut thick, mut room) = (vec![None; bins], vec![0f32; bins], vec![[(0f32, 0f32); 2]; bins]);
        let mut at = **end;
        for k in (0..bins).rev() {
            let (low, up) = run(near[k].iter().filter(|p| (p[0] - at[0]).abs() < tall * 0.12).map(|p| p[2]).collect(), at[2], tall * 0.025);
            thick[k] = up - low;
            let own: Vec<&&Point> = near[k].iter().filter(|p| (p[2] - at[2]).abs() < tall * 0.08 && (p[0] - at[0]).abs() < tall * 0.1).collect();
            if own.len() >= 4 {
                let mean: Point = std::array::from_fn(|i| own.iter().map(|p| p[i]).sum::<f32>() / own.len() as f32);
                // O caminho do braço não dá pulos.
                at = std::array::from_fn(|i| at[i] + (mean[i] - at[i]) * if k + 1 == bins { 1.0 } else { 0.6 });
                line[k] = Some([at[0], middle + sign * (k as f32 + 0.5) * step, at[2]]);
                room[k] = [0, 2].map(|i| run(own.iter().map(|p| p[i]).collect(), at[i], tall * 0.02));
            }
        }
        let mut usual: Vec<f32> = thick[bins * 45 / 100..bins * 8 / 10].to_vec();
        usual.sort_unstable_by(f32::total_cmp);
        let usual = usual[usual.len() / 2].max(tall * 0.01);
        // Onde a grossura cresce muito, começa o corpo.
        let k = (0..bins * 6 / 10).rev().find(|&k| thick[k] > usual * 1.8 + tall * 0.025)?;
        let shoulder = ((k + 1) as f32 * step).min(tip * 0.6);
        Some(Arm { line, room, step, shoulder, tip })
    };
    let arms = [arm(1.0)?, arm(-1.0)?];
    let shoulder = (arms[0].at(arms[0].shoulder)[2] + arms[1].at(arms[1].shoulder)[2]) / 2.0;
    if shoulder < floor + tall * 0.3 {
        return None;
    }

    // As pernas: o maior trecho com nada no meio do corpo.
    let open = |k: usize| slices[k].iter().filter(|p| (p[1] - middle).abs() < tall * 0.008).count() <= slices[k].len() / 200;
    let (mut best, mut since) = ((0, 0), None);
    for k in 2..slice(shoulder).max(3) {
        match (open(k), since) {
            (true, None) => since = Some(k),
            (true, Some(s)) if k - s > best.1 - best.0 => best = (s, k),
            (false, Some(_)) => since = None,
            _ => {}
        }
    }
    // Uma saia ou uma calça larga esconde a abertura.
    let crotch = height(best.1).max(floor);
    let crotch = if best.1 - best.0 >= 5 && crotch - floor > (shoulder - floor) * 0.45 { crotch } else { floor + (shoulder - floor) * 0.58 };
    let hip = crotch + tall * 0.035;

    let wide: Vec<f32> = (0..SLICES).map(|k| {
        let (low, high) = run(slices[k].iter().map(|p| p[1]).collect(), middle, tall * 0.03);
        let (a, b) = (middle - low, high - middle);
        if a > 0.0 && b > 0.0 { a.min(b) } else { a.max(b) }
    }).collect();
    // O pescoço é a primeira parte fina acima dos ombros: depois dela, a cabeça alarga.
    // A busca começa onde os ombros são mais largos.
    let around = slice(shoulder - tall * 0.04)..=slice(shoulder + tall * 0.04);
    let from = around.rev().max_by(|&a, &b| wide[a].total_cmp(&wide[b])).unwrap_or(0);
    let to = slice(shoulder + (top - shoulder) * 0.4);
    let mut thin = from;
    for k in from..=to.max(from) {
        if wide[k] < wide[thin] {
            thin = k;
        } else if wide[k] > wide[thin] * 1.3 && k > thin + 1 {
            break;
        }
    }
    let neck = height(thin);

    let depth = |z: f32, y: Option<f32>| {
        let own: Vec<f32> = slices[slice(z)].iter().filter(|p| y.is_none_or(|y| (p[1] - middle) * y > 0.0) && (p[1] - middle).abs() < wide[slice(z)].max(tall * 0.1)).map(|p| p[0]).collect();
        if own.is_empty() { 0.0 } else { own.iter().sum::<f32>() / own.len() as f32 }
    };
    let center = |z: f32| [depth(z, None), middle, z];
    let pelvis = hip + tall * 0.02;
    let part = |f: f32| pelvis + (neck - pelvis) * f;
    let mut joints = vec![center(pelvis), center(part(0.3)), center(part(0.62)), center(neck - tall * 0.01), center(neck + tall * 0.02)];
    for a in &arms {
        // As medidas de um braço de gente: do ombro ao cotovelo, do cotovelo ao pulso e do pulso à ponta.
        let long = a.tip - a.shoulder;
        joints.extend([0.0, 0.42, 0.75].map(|f| a.at(a.shoulder + long * f)));
    }
    let ankle = floor + (crotch - floor) * 0.13;
    for sign in [1.0, -1.0] {
        let leg = |z: f32| {
            let own: Vec<&Point> = slices[slice(z)].iter().filter(|p| (p[1] - middle) * sign > 0.0 && (p[1] - middle).abs() < tall * 0.25).collect();
            let mean = |k: usize| own.iter().map(|p| p[k]).sum::<f32>() / own.len().max(1) as f32;
            if own.is_empty() { [0.0, middle + sign * tall * 0.06, z] } else { [mean(0), mean(1), z] }
        };
        let thigh = leg(crotch - tall * 0.02);
        joints.extend([[thigh[0], thigh[1], hip], leg((hip + ankle) / 2.0), leg(ankle)]);
    }
    let mean = |from: f32, to: f32| {
        let own: Vec<f32> = points.iter().filter(|p| (floor + tall * from..floor + tall * to).contains(&p[2])).map(|p| p[0]).collect();
        own.iter().sum::<f32>() / own.len().max(1) as f32
    };
    let toes = mean(0.0, 0.035) - mean(0.08, 0.15);
    Some(Shape { tall, middle, crotch, hip, neck, arms, joints, wide, floor, toes })
}

/// De que parte do corpo é um ponto.
#[derive(Clone, Copy, PartialEq)]
enum Zone3 {
    Torso,
    Head,
    Arm(usize),
}

impl Shape {
    fn zone(&self, p: Point) -> Option<Zone3> {
        for (s, sign) in [1.0, -1.0].into_iter().enumerate() {
            let (a, u) = (&self.arms[s], sign * (p[1] - self.middle));
            let c = a.at(u);
            let k = ((u.max(0.0) / a.step) as usize).min(a.room.len() - 1);
            // Uma folga pequena: o que passa disso, como um enfeite perto do braço, não é dele.
            let within = |i: usize, c: f32, (low, high): (f32, f32)| (p[i] - c).abs() < self.tall * 0.12 && (low - self.tall * 0.012..=high + self.tall * 0.012).contains(&p[i]);
            if u > a.shoulder && within(0, c[0], a.room[k][0]) && within(2, c[2], a.room[k][1]) {
                return Some(Zone3::Arm(s));
            }
        }
        if p[2] > self.neck {
            return Some(Zone3::Head);
        }
        let k = (((p[2] - self.floor) / self.tall * SLICES as f32) as usize).min(SLICES - 1);
        let near = self.arms[0].shoulder.min(self.arms[1].shoulder) + self.tall * 0.02;
        let wide = (self.wide[k] + self.tall * 0.02).min(near.max(self.tall * 0.12));
        // Abaixo da cintura, as pernas e uma saia são do corpo.
        ((p[1] - self.middle).abs() <= wide || p[2] < self.hip).then_some(Zone3::Torso)
    }

    /// Quanto cada osso leva um ponto.
    fn hold(&self, p: Point, zone: Zone3) -> Vec<(usize, f32)> {
        let t = self.tall;
        let z = |j: usize| self.joints[j][2];
        match zone {
            Zone3::Head => {
                let h = smooth(self.neck - t * 0.01, self.neck + t * 0.03, p[2]);
                vec![(4, h.max(0.3)), (3, 1.0 - h.max(0.3))]
            }
            Zone3::Arm(s) => {
                let (a, first) = (&self.arms[s], 5 + s * 3);
                let u = (p[1] - self.middle).abs();
                let long = a.tip - a.shoulder;
                let at = |f: f32| a.shoulder + long * f;
                let body = 1.0 - smooth(a.shoulder - t * 0.04, a.shoulder + t * 0.05, u);
                let (elbow, wrist) = (smooth(at(0.42) - long * 0.09, at(0.42) + long * 0.09, u), smooth(at(0.75) - long * 0.06, at(0.75) + long * 0.06, u));
                vec![(2, body), (first, (1.0 - body) * (1.0 - elbow)), (first + 1, (1.0 - body) * elbow * (1.0 - wrist)), (first + 2, elbow * wrist)]
            }
            Zone3::Torso => {
                let leg = 1.0 - smooth(self.crotch - t * 0.01, self.hip + t * 0.05, p[2]);
                let left = if p[2] < self.crotch { f32::from(u8::from(p[1] > self.middle)) } else { smooth(-t * 0.03, t * 0.03, p[1] - self.middle) };
                let (knee, foot) = (1.0 - smooth(z(12) - t * 0.03, z(12) + t * 0.03, p[2]), 1.0 - smooth(z(13) - t * 0.012, z(13) + t * 0.02, p[2]));
                let mut out = vec![];
                for (first, w) in [(11, left * leg), (14, (1.0 - left) * leg)] {
                    out.extend([(first, w * (1.0 - knee)), (first + 1, w * knee * (1.0 - foot)), (first + 2, w * knee * foot)]);
                }
                // Do quadril ao pescoço, cada osso vale mais no meio do trecho dele.
                let mids = [z(0) + t * 0.01, (z(1) + z(2)) / 2.0, (z(2) + z(3)) / 2.0, z(3) + t * 0.02];
                let up = p[2].clamp(mids[0], mids[3]);
                let k = (0..3).find(|&k| up <= mids[k + 1]).unwrap_or(2);
                let f = smooth(mids[k], mids[k + 1], up);
                out.extend([(k, (1.0 - leg) * (1.0 - f)), (k + 1, (1.0 - leg) * f)]);
                // O ombro puxa um pouco do corpo com ele.
                for (s, a) in self.arms.iter().enumerate() {
                    let u = (p[1] - self.middle) * if s == 0 { 1.0 } else { -1.0 };
                    let c = a.at(a.shoulder);
                    let w = smooth(a.shoulder - t * 0.04, a.shoulder + t * 0.05, u) * (1.0 - smooth(t * 0.05, t * 0.11, (p[2] - c[2]).abs()));
                    if w > 0.0 {
                        out.iter_mut().for_each(|o| o.1 *= 1.0 - w);
                        out.push((5 + s * 3, w));
                    }
                }
                out
            }
        }
    }
}

/// O giro, entre os de `turns`, que deixa o modelo de frente para o X, e o modelo assim, com um esqueleto. Nada, se a
/// malha não parece alguém de pé e de braços abertos.
pub(super) fn body(m: &Model, turns: &[rig::Turn3]) -> Option<Model> {
    let points = scatter(m.lods.first()?);
    let try_one = |t: &rig::Turn3| Some((*t, measure(&points.iter().map(|&p| rig::go(t, p)).collect::<Vec<_>>())?));
    let mut found: Vec<(rig::Turn3, Shape)> = turns.iter().filter_map(try_one).collect();
    // Os pés apontam para a frente.
    let best = (0..found.len()).max_by(|&a, &b| found[a].1.toes.total_cmp(&found[b].1.toes))?;
    let (turn, shape) = found.swap_remove(best);
    let m = &rig::turned(m, &turn);
    let lod = m.lods.first()?;
    // Pontos no mesmo lugar são um só, para andar pela malha.
    let mut ids: HashMap<[u32; 3], usize> = HashMap::new();
    let mut at: Vec<Point> = vec![];
    let spots: Vec<Vec<usize>> = lod.parts.iter().map(|p| p.vertices.iter().map(|v| {
        *ids.entry(v.at.map(|x| (x + 0.0).to_bits())).or_insert_with(|| {
            at.push(v.at);
            at.len() - 1
        })
    }).collect()).collect();
    let mut zones: Vec<Option<Zone3>> = at.iter().map(|&p| shape.zone(p)).collect();
    // O que sobra, como a ponta de um chapéu, é da parte em que está preso.
    let mut near: Vec<Vec<usize>> = vec![vec![]; at.len()];
    for (p, s) in lod.parts.iter().zip(&spots) {
        for t in &p.triangles {
            let t = t.map(|i| s[usize::from(i)]);
            (0..3).for_each(|k| near[t[k]].extend([t[(k + 1) % 3], t[(k + 2) % 3]]));
        }
    }
    // As peças soltas da malha. Uma pequena, como o guizo de um chapéu, é toda da mesma parte.
    let mut piece = vec![usize::MAX; at.len()];
    let mut pieces: Vec<Vec<usize>> = vec![];
    for i in 0..at.len() {
        if piece[i] != usize::MAX {
            continue;
        }
        let (mut own, mut k) = (vec![i], 0);
        piece[i] = pieces.len();
        while k < own.len() {
            for &n in &near[own[k]] {
                if piece[n] == usize::MAX {
                    piece[n] = pieces.len();
                    own.push(n);
                }
            }
            k += 1;
        }
        pieces.push(own);
    }
    let mut alone = vec![false; at.len()];
    for (k, own) in pieces.iter().enumerate().filter(|p| p.1.len() * 12 < at.len()) {
        let lost = own.iter().filter(|&&i| zones[i].is_none()).count();
        if lost * 4 < own.len() {
            continue;
        }
        // O ponto de outra peça, já com dono, mais perto dela.
        let few = own.iter().step_by((own.len() / 60).max(1));
        let next = few.flat_map(|&i| {
            let far = |j: usize| (0..3).map(|c| (at[i][c] - at[j][c]).powi(2)).sum::<f32>();
            (0..at.len()).filter(|&j| piece[j] != k && zones[j].is_some()).map(move |j| (far(j), j)).min_by(|a, b| a.0.total_cmp(&b.0))
        }).min_by(|a, b| a.0.total_cmp(&b.0));
        if let Some((_, j)) = next {
            let zone = zones[j];
            own.iter().for_each(|&i| (zones[i], alone[i]) = (zone, zone == Some(Zone3::Head)));
        }
    }
    let mut todo: VecDeque<usize> = (0..at.len()).filter(|&i| zones[i].is_some()).collect();
    while let Some(i) = todo.pop_front() {
        for &n in &near[i] {
            if zones[n].is_none() {
                zones[n] = zones[i];
                todo.push_back(n);
            }
        }
    }
    let holds: Vec<Hold> = at.iter().zip(&zones).zip(&alone).map(|((&p, z), &alone)| rig::whole_hold(if alone { vec![(4, 1.0)] } else { shape.hold(p, z.unwrap_or(Zone3::Torso)) }, false)).collect();
    let skeleton = NAMES.iter().zip(&shape.joints).map(|((name, above), &p)| {
        let from = above.map_or([0.0; 3], |a| shape.joints[a]);
        let mut back = bones::ONE;
        (0..3).for_each(|k| back[3][k] = -p[k]);
        Joint { name: (*name).to_owned(), above: *above, turn: [0.0, 0.0, 0.0, 1.0], at: [0, 1, 2].map(|k| p[k] - from[k]), back, held: false }
    }).collect();
    let parts = lod.parts.iter().zip(&spots).map(|(p, s)| Part { material: p.material, vertices: p.vertices.clone(), triangles: p.triangles.clone(), skin: s.iter().map(|&i| holds[i]).collect() }).collect();
    Some(Model { lods: vec![Lod { distance: lod.distance, parts }], materials: m.materials.clone(), bones: NAMES.len(), skeleton, frame: None })
}
