//! A malha de um modelo feito em outro programa, presa nos ossos de um modelo do jogo. O esqueleto do jogo não muda,
//! e por isso as animações, os acessórios e os tiros continuam a servir.
use super::*;
use rayon::prelude::*;
use std::collections::{HashMap, HashSet};

type Point = [f32; 3];
/// Um giro ou uma medida, por colunas.
pub(super) type Turn3 = [Point; 3];

/// Como a malha nova achou os ossos dela.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Way {
    /// Os ossos do arquivo têm os nomes dos do jogo.
    Names,
    /// É um corpo, com os ossos de outro programa.
    Body,
    /// É um corpo sem ossos, de braços abertos: o CODRAR fez um esqueleto para ele.
    Made,
    /// Nada nos ossos serve: cada ponto segue o que havia perto dele no modelo do jogo.
    Near,
}

pub struct Rigged {
    pub model: Model,
    pub way: Way,
    /// Quantos ossos do jogo levam a malha.
    pub bones: usize,
    /// De quantos lados dá para virar o modelo à mão.
    pub turns: usize,
}

/// O que a pessoa pode mudar no encaixe.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Fit {
    /// O volume do modelo: a cabeça, as mãos e a grossura do resto.
    pub size: f32,
    /// Outro lado para a frente, quando o arquivo não diz qual é.
    pub turn: usize,
    /// Só as partes do corpo, ou as peças da arma, que o modelo do jogo tem.
    pub cut: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum Role {
    Hips,
    Neck,
    Head,
    /// O lado esquerdo é `true`.
    Limb(bool, Part3),
    /// O dedo, do polegar ao mínimo, e a junta.
    Finger(bool, u8, u8),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum Part3 {
    Clavicle,
    Arm,
    Forearm,
    Hand,
    Thigh,
    Shin,
    Foot,
    Toe,
}
use Part3::*;

/// Os ossos que são partes de um corpo.
#[derive(Default, Debug)]
struct Body {
    of: HashMap<Role, usize>,
    /// Do quadril para cima.
    spine: Vec<usize>,
}

fn sub(a: Point, b: Point) -> Point {
    [0, 1, 2].map(|k| a[k] - b[k])
}
fn add(a: Point, b: Point) -> Point {
    [0, 1, 2].map(|k| a[k] + b[k])
}
fn dot(a: Point, b: Point) -> f32 {
    (0..3).map(|k| a[k] * b[k]).sum()
}
fn cross(a: Point, b: Point) -> Point {
    [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]
}
fn long(a: Point) -> f32 {
    dot(a, a).sqrt()
}
fn unit(a: Point) -> Option<Point> {
    let n = long(a);
    (n > 1e-5 && n.is_finite()).then(|| a.map(|x| x / n))
}
pub(super) fn go(m: &Turn3, v: Point) -> Point {
    std::array::from_fn(|r| (0..3).map(|c| m[c][r] * v[c]).sum())
}
fn join(a: &Turn3, b: &Turn3) -> Turn3 {
    b.map(|c| go(a, c))
}
fn flip(m: &Turn3) -> Turn3 {
    std::array::from_fn(|c| std::array::from_fn(|r| m[r][c]))
}
const STILL: Turn3 = [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]];

/// A cabeça de um personagem é um modelo separado, no espaço do osso em que ela entra: o alto é o X, a frente o Y e a esquerda o Z.
const HEAD: Turn3 = [[0.0, 1.0, 0.0], [0.0, 0.0, 1.0], [1.0, 0.0, 0.0]];
/// A altura de uma pessoa do jogo, em polegadas, e quanto dela fica acima do osso da cabeça.
const TALL: (f32, f32) = (70.5, 8.5);

/// O menor giro que leva uma direção até outra.
fn between(a: Point, b: Point) -> Turn3 {
    let c = dot(a, b);
    if c < -0.9999 {
        // Direções opostas: meia volta em torno de qualquer eixo que cruze as duas.
        let other = if a[0].abs() < 0.8 { [1.0, 0.0, 0.0] } else { [0.0, 1.0, 0.0] };
        let axis = unit(cross(a, other)).unwrap_or([0.0, 0.0, 1.0]);
        return std::array::from_fn(|i| std::array::from_fn(|r| 2.0 * axis[i] * axis[r] - f32::from(u8::from(i == r))));
    }
    let v = cross(a, b);
    let k = 1.0 / (1.0 + c);
    [
        [v[0] * v[0] * k + c, v[0] * v[1] * k + v[2], v[0] * v[2] * k - v[1]],
        [v[0] * v[1] * k - v[2], v[1] * v[1] * k + c, v[1] * v[2] * k + v[0]],
        [v[0] * v[2] * k + v[1], v[1] * v[2] * k - v[0], v[2] * v[2] * k + c],
    ]
}

/// Estica só na direção `d`.
fn stretch(d: Point, k: f32) -> Turn3 {
    std::array::from_fn(|c| std::array::from_fn(|r| f32::from(u8::from(c == r)) + (k - 1.0) * d[c] * d[r]))
}

/// Três eixos a partir de uma direção e de outra que a cruza.
fn axes(along: Point, across: Point) -> Option<Turn3> {
    let x = unit(along)?;
    let z = unit(cross(x, across))?;
    Some([x, cross(z, x), z])
}

/// O nome sem o que os programas juntam a ele: o nome do arquivo antes dos dois pontos e o número que o Sketchfab põe no fim.
fn plain_names(joints: &[Joint]) -> Vec<String> {
    let names: Vec<&str> = joints.iter().map(|j| j.name.rsplit(':').next().unwrap_or_default()).collect();
    let tail = |n: &str| n.rsplit_once('_').filter(|x| !x.1.is_empty() && x.1.bytes().all(|c| c.is_ascii_digit())).map(|x| x.1.trim_start_matches('0').to_owned());
    let tails: Vec<String> = names.iter().filter_map(|n| tail(n)).collect();
    let numbered = tails.len() * 10 >= names.len() * 8 && names.len() > 4 && tails.iter().collect::<HashSet<_>>().len() * 10 >= tails.len() * 9;
    names.iter().map(|n| if numbered && tail(n).is_some() { n.rsplit_once('_').map_or(*n, |x| x.0) } else { n }.to_owned()).collect()
}

/// As palavras de um nome: `LeftUpArm`, `upper_arm.L` e `lShldr` saem separados, em minúsculas.
fn words(name: &str) -> Vec<String> {
    let c: Vec<char> = name.chars().collect();
    let mut out = vec![String::new()];
    for i in 0..c.len() {
        let before = i.checked_sub(1).map(|b| c[b]);
        let cut = before.is_some_and(|b| {
            b.is_alphabetic() != c[i].is_alphabetic() || b.is_lowercase() && c[i].is_uppercase() || b.is_uppercase() && c[i].is_uppercase() && c.get(i + 1).is_some_and(|n| n.is_lowercase())
        });
        if cut {
            out.push(String::new());
        }
        if c[i].is_alphanumeric() {
            out.last_mut().expect("nunca vazio").extend(c[i].to_lowercase());
        }
    }
    out.retain(|w| !w.is_empty());
    out.into_iter()
        .flat_map(|w| {
            // Tudo em minúsculas, o lado vem grudado.
            let side = ["left", "right"].into_iter().find(|s| w.len() > s.len() && (w.starts_with(s) || w.ends_with(s)));
            match side {
                Some(s) => vec![s.to_owned(), w.replacen(s, "", 1)],
                None => vec![w],
            }
        })
        .collect()
}

const NOISE: [&str; 24] = ["mixamorig", "bip", "biped", "valve", "def", "org", "bone", "jnt", "jt", "joint", "j", "c", "b", "sk", "cc", "base", "rig", "skel", "armature", "character", "char", "bind", "skin", "f"];
/// Ossos de apoio, que não são a parte do corpo que o nome diz.
const HELPERS: [&str; 16] = ["twist", "roll", "ik", "fk", "pole", "target", "end", "nub", "tip", "ctrl", "control", "bulge", "raise", "helper", "share", "leaf"];
const FINGERS: [&[&str]; 5] = [&["thumb"], &["index"], &["middle", "mid"], &["ring"], &["pinky", "pinkie", "little"]];

/// Acha as partes do corpo pelos nomes que os programas mais comuns dão aos ossos.
fn by_name(joints: &[Joint]) -> Body {
    let mut out = Body::default();
    let depth: Vec<usize> = joints.iter().map(|j| std::iter::successors(j.above, |&a| joints[a].above).count()).collect();
    // Cada parte com os ossos que podem ser ela, do melhor nome para o pior.
    let mut may: HashMap<(Option<bool>, &str), Vec<usize>> = HashMap::new();
    let mut fingers: HashMap<(bool, u8), Vec<usize>> = HashMap::new();
    for (i, name) in plain_names(joints).iter().enumerate() {
        let all = words(name);
        let is = |w: &String, list: &[&str]| list.contains(&w.as_str());
        let side = if all.iter().any(|w| is(w, &["l", "left", "le", "lft"])) { Some(true) } else if all.iter().any(|w| is(w, &["r", "right", "ri", "rgt", "rt"])) { Some(false) } else { None };
        let number = all.iter().find(|w| w.bytes().all(|c| c.is_ascii_digit())).cloned().unwrap_or_default();
        let rest: Vec<&str> = all.iter().filter(|w| !is(w, &["l", "left", "le", "lft", "r", "right", "ri", "rgt", "rt"]) && !is(w, &NOISE) && !w.bytes().all(|c| c.is_ascii_digit())).map(String::as_str).collect();
        let key = rest.concat();
        let helper = rest.iter().any(|w| HELPERS.contains(w));
        if key.is_empty() || helper && key != "necktwist" {
            continue;
        }
        if let Some(s) = side {
            let digit = key.replace("hand", "").replace("finger", "");
            let finger = FINGERS.iter().position(|f| f.iter().any(|n| digit == *n || ["proximal", "intermediate", "distal"].iter().any(|p| digit == format!("{n}{p}"))));
            // Os da Valve e do 3ds Max só têm número: o primeiro algarismo é o dedo.
            let counted = (key == "finger").then(|| number.bytes().next().map(|b| usize::from(b.wrapping_sub(b'0'))).filter(|n| *n < 5)).flatten();
            if let Some(f) = finger.or(counted) {
                fingers.entry((s, f as u8)).or_default().push(i);
                continue;
            }
        }
        let part = match (side, key.as_str()) {
            (None, "hips" | "hip" | "pelvis" | "lowertorso" | "mainroot") => "hips",
            (None, "spine" | "chest" | "upperchest" | "torso" | "uppertorso" | "abdomen" | "spinelower" | "spineupper" | "spinemid" | "lowerback" | "upperback" | "abdomenlower" | "abdomenupper" | "chestlower" | "chestupper" | "ribcage" | "waist") => "spine",
            (None, "neck" | "necklower" | "neckupper" | "necktwist") => "neck",
            (None, "head") => "head",
            (Some(_), "clavicle" | "collar" | "collarbone") => "clavicle",
            (Some(_), "shoulder") => "shoulder",
            (Some(_), "upperarm" | "uparm" | "shldr" | "shldrbend" | "bicep" | "armupper" | "humerus") => "upperarm",
            (Some(_), "arm") => "arm",
            (Some(_), "forearm" | "lowerarm" | "lowarm" | "elbow" | "forearmbend" | "armlower") => "forearm",
            (Some(_), "hand" | "wrist" | "palm") => "hand",
            (Some(_), "thigh" | "upleg" | "upperleg" | "thighbend" | "legupper" | "femur") => "thigh",
            (Some(_), "hip") => "hip",
            (Some(_), "leg") => "leg",
            (Some(_), "shin" | "calf" | "lowerleg" | "lowleg" | "knee" | "leglower" | "tibia") => "shin",
            (Some(_), "foot" | "ankle") => "foot",
            (Some(_), "toe" | "toes" | "ball") => "toe",
            _ => continue,
        };
        may.entry((side, part)).or_default().push(i);
    }
    for list in may.values_mut().chain(fingers.values_mut()) {
        list.sort_by_key(|&i| (depth[i], i));
    }
    let get = |side: Option<bool>, part: &str, n: usize| may.get(&(side, part)).and_then(|l| l.get(n)).copied();
    let above = |i: usize| std::iter::successors(joints[i].above, |&a| joints[a].above);

    for s in [true, false] {
        let g = |part: &str, n: usize| get(Some(s), part, n);
        // "Shoulder" é a clavícula em uns programas e o braço em outros, e "arm" e "leg" também mudam de lugar.
        let upper = g("upperarm", 0).or(g("arm", 0));
        let (clavicle, arm) = match (g("clavicle", 0), upper) {
            (Some(c), a) => (Some(c), a.or(g("shoulder", 0))),
            (None, Some(a)) => (g("shoulder", 0), Some(a)),
            (None, None) => (None, g("shoulder", 0)),
        };
        let forearm = g("forearm", 0).or(if g("upperarm", 0).is_some() { g("arm", 0) } else { g("arm", 1) });
        let high = g("thigh", 0).or(g("hip", 0));
        let thigh = high.or(g("leg", 0));
        let shin = g("shin", 0).or(if high.is_some() { g("leg", 0) } else { g("leg", 1) });
        for (part, bone) in [(Clavicle, clavicle), (Arm, arm), (Forearm, forearm), (Hand, g("hand", 0)), (Thigh, thigh), (Shin, shin), (Foot, g("foot", 0)), (Toe, g("toe", 0))] {
            if let Some(b) = bone {
                out.of.insert(Role::Limb(s, part), b);
            }
        }
        for f in 0..5u8 {
            for (n, &b) in fingers.get(&(s, f)).into_iter().flatten().take(3).enumerate() {
                out.of.insert(Role::Finger(s, f, n as u8), b);
            }
        }
    }
    let mut spine = may.get(&(None, "spine")).cloned().unwrap_or_default();
    let (mut hips, mut neck, mut head) = (get(None, "hips", 0), get(None, "neck", 0), get(None, "head", 0));
    // O Rigify chama de "spine" tudo o que vai do quadril à cabeça.
    if head.is_none() && spine.len() >= 6 {
        head = spine.pop();
        neck = neck.or_else(|| spine.pop());
    }
    if hips.is_none() && spine.len() > 1 {
        let first = spine[0];
        if out.of.get(&Role::Limb(true, Thigh)).is_none_or(|&t| above(t).any(|a| a == first)) {
            hips = Some(spine.remove(0));
        }
    }
    let tops: Vec<usize> = [neck, head].into_iter().flatten().chain([true, false].into_iter().filter_map(|s| out.of.get(&Role::Limb(s, Arm)).copied())).collect();
    spine.retain(|&b| tops.iter().any(|&t| above(t).any(|a| a == b)) && Some(b) != hips);
    for (role, bone) in [(Role::Hips, hips), (Role::Neck, neck), (Role::Head, head)] {
        out.of.extend(bone.map(|b| (role, b)));
    }
    out.spine = spine;
    out
}

/// Acha as partes do corpo pela forma do esqueleto, quando os nomes não dizem nada: os pés são as pontas mais baixas, as mãos as mais afastadas.
fn by_shape(joints: &[Joint], at: &[Point]) -> Option<Body> {
    let n = joints.len();
    let mut below = vec![vec![]; n];
    (0..n).filter_map(|i| Some((i, joints[i].above?))).for_each(|(i, a)| below[a].push(i));
    let line = |i: usize| {
        let mut l: Vec<usize> = std::iter::successors(Some(i), |&a| joints[a].above).collect();
        l.reverse();
        l
    };
    let shared = |a: &[usize], b: &[usize]| a.iter().zip(b).take_while(|(x, y)| x == y).count();
    let ends: Vec<usize> = (0..n).filter(|&i| below[i].is_empty()).collect();
    let span = |k: usize| at.iter().map(|p| p[k]).fold(f32::MIN, f32::max) - at.iter().map(|p| p[k]).fold(f32::MAX, f32::min);
    // No glTF, o corpo olha para o Y negativo daqui, e a esquerda dele é o X. Num arquivo do jogo, ele olha para o X, e a esquerda é o Y.
    let wide = usize::from(span(1) > span(0));
    let middle = {
        let mut x: Vec<f32> = at.iter().map(|p| p[wide]).collect();
        x.sort_unstable_by(f32::total_cmp);
        *x.get(n / 2)?
    };
    let tall = span(2);
    let sided = |s: bool| ends.iter().copied().filter(move |&e| if s { at[e][wide] > middle + tall * 0.02 } else { at[e][wide] < middle - tall * 0.02 });
    let mut out = Body::default();
    let foot = |s: bool| sided(s).min_by(|&a, &b| at[a][2].total_cmp(&at[b][2]));
    let hand = |s: bool| sided(s).max_by(|&a, &b| (at[a][wide] - middle).abs().total_cmp(&(at[b][wide] - middle).abs()));
    let (legs, arms) = ([true, false].map(foot), [true, false].map(hand));
    let ([Some(ll), Some(lr)], [Some(al), Some(ar)]) = (legs.map(|l| l.map(line)), arms.map(|l| l.map(line))) else { return None };
    let (hips, chest) = (shared(&ll, &lr), shared(&al, &ar));
    if hips == 0 || chest < hips || ll[..hips] != al[..hips] {
        return None;
    }
    for (s, l) in [(true, &ll), (false, &lr)] {
        let l = &l[hips..];
        if l.len() < 3 {
            return None;
        }
        // O pé é o osso da perna mais perto do chão antes da ponta dela.
        for (part, b) in [Thigh, Shin, Foot, Toe].into_iter().zip(l) {
            out.of.insert(Role::Limb(s, part), *b);
        }
    }
    for (s, l) in [(true, &al), (false, &ar)] {
        let l = &l[chest..];
        // A mão é o primeiro osso com dedos ou, sem dedos, a ponta.
        let h = l.iter().position(|&b| below[b].len() >= 3).unwrap_or(l.len() - 1);
        if h < 2 {
            return None;
        }
        for (part, k) in [(Hand, Some(h)), (Forearm, Some(h - 1)), (Arm, Some(h - 2)), (Clavicle, h.checked_sub(3))] {
            out.of.extend(k.map(|k| (Role::Limb(s, part), l[k])));
        }
    }
    out.of.insert(Role::Hips, ll[hips - 1]);
    let top = ends.iter().copied().filter(|&e| line(e).starts_with(&al[..chest])).max_by(|&a, &b| at[a][2].total_cmp(&at[b][2]))?;
    let up = line(top)[chest..].to_vec();
    match up.len() {
        0 => {}
        1 => _ = out.of.insert(Role::Head, up[0]),
        _ => out.of.extend([(Role::Neck, up[0]), (Role::Head, up[1])]),
    }
    out.spine = al[hips..chest].to_vec();
    Some(out)
}

/// As juntas que contam para saber se dois esqueletos são de corpos.
const MAIN: [Part3; 6] = [Arm, Forearm, Hand, Thigh, Shin, Foot];

impl Body {
    fn limbs(&self) -> HashSet<Role> {
        [true, false].into_iter().flat_map(|s| MAIN.map(|p| Role::Limb(s, p))).filter(|r| self.of.contains_key(r)).collect()
    }
    fn has_legs(&self) -> bool {
        [true, false].iter().all(|&s| [Thigh, Shin, Foot].iter().all(|&p| self.of.contains_key(&Role::Limb(s, p))))
    }
    /// Se dá para vestir o corpo `game` com o deste.
    fn fits(&self, game: &Self) -> bool {
        let (mine, theirs) = (self.limbs(), game.limbs());
        if theirs.is_empty() {
            return self.of.contains_key(&Role::Head) && game.of.contains_key(&Role::Head);
        }
        theirs.len() >= 4 && mine.intersection(&theirs).count() * 4 >= theirs.len() * 3
    }
    fn role(&self, bone: usize) -> Option<Role> {
        self.of.iter().find(|x| *x.1 == bone).map(|x| *x.0)
    }
}

/// Uma região do corpo, para saber o que o modelo do jogo tem.
fn region(r: Role) -> u8 {
    match r {
        Role::Hips | Role::Neck | Role::Limb(_, Clavicle) => 0,
        Role::Head => 1,
        Role::Limb(s, Arm | Forearm) => 2 + u8::from(s),
        Role::Limb(s, Hand) | Role::Finger(s, ..) => 4 + u8::from(s),
        Role::Limb(s, Thigh | Shin) => 6 + u8::from(s),
        Role::Limb(s, Foot | Toe) => 8 + u8::from(s),
    }
}

/// A região de cada osso: a dele ou a do osso de cima que a tem.
fn regions(joints: &[Joint], body: &Body) -> Vec<Option<u8>> {
    let mut out: Vec<Option<u8>> = Vec::with_capacity(joints.len());
    for (i, j) in joints.iter().enumerate() {
        let own = body.role(i).map(region).or(body.spine.contains(&i).then_some(0));
        out.push(own.or_else(|| *out.get(j.above?)?));
    }
    out
}

/// Um osso novo no corpo do jogo: para onde ele leva a malha e que osso do jogo a leva depois.
#[derive(Clone, Copy)]
struct Place3 {
    turn: Turn3,
    from: Point,
    to: Point,
    bone: usize,
}

impl Model {
    fn joints_at(&self) -> Vec<Point> {
        self.places(None, false).iter().map(|m| [m[3][0], m[3][1], m[3][2]]).collect()
    }

    fn points(&self) -> impl Iterator<Item = &Vertex> {
        self.lods.iter().take(1).flat_map(|l| &l.parts).flat_map(|p| &p.vertices)
    }

    fn holds(&self) -> impl Iterator<Item = &Hold> {
        self.lods.iter().take(1).flat_map(|l| &l.parts).flat_map(|p| &p.skin)
    }

    /// Quanto da malha cada osso leva.
    fn loads(&self) -> Vec<f32> {
        let mut out = vec![0.0; self.skeleton.len()];
        for h in self.holds() {
            (0..4).for_each(|k| if let Some(o) = out.get_mut(usize::from(h.0[k])) { *o += h.1[k] });
        }
        out
    }

    /// As regiões do corpo que este modelo do jogo tem na malha.
    fn covered(&self, body: &Body) -> HashSet<u8> {
        let (loads, regions) = (self.loads(), regions(&self.skeleton, body));
        let total: f32 = loads.iter().sum();
        let mut all = [0f32; 10];
        loads.iter().zip(&regions).for_each(|(l, r)| if let Some(r) = r { all[usize::from(*r)] += l });
        (0..10u8).filter(|&r| all[usize::from(r)] > total * 0.015).collect()
    }

    /// Se os ossos deste modelo do jogo são os de um corpo, mesmo que só de um pedaço dele.
    pub fn is_body(&self) -> bool {
        by_name(&self.skeleton).limbs().len() >= 4 || self.is_head()
    }

    /// Se este modelo do jogo é só a cabeça de um personagem.
    pub fn is_head(&self) -> bool {
        let root = self.skeleton.first().map(|j| j.name.to_lowercase());
        let body = by_name(&self.skeleton);
        root.is_some_and(|r| r == "j_spine4" || r == "j_neck") && body.limbs().is_empty() && body.of.contains_key(&Role::Head)
    }

    /// Se é um corpo inteiro sem a cabeça, que o jogo põe depois.
    pub fn lacks_head(&self) -> bool {
        let body = by_name(&self.skeleton);
        body.has_legs() && !self.is_piece() && !self.covered(&body).contains(&1)
    }

    /// Se este modelo do jogo é só um pedaço de um corpo, como as mãos do jogador ou uma cabeça.
    pub fn is_piece(&self) -> bool {
        let body = by_name(&self.skeleton);
        self.is_head() || body.limbs().len() >= 4 && self.covered(&body).len() < 6
    }

    /// Esta malha nos ossos de `old`.
    pub fn onto(&self, old: &Model, fit: Fit) -> Result<Rigged> {
        ensure(!old.skeleton.is_empty() && old.holds().next().is_some(), tr("O modelo do jogo não tem ossos que dê para usar.", "The game model has no bones that can be used."))?;
        let skinned = !self.skeleton.is_empty() && self.lods.first().is_some_and(|l| l.parts.iter().any(|p| !p.skin.is_empty()));
        let game = by_name(&old.skeleton);
        let head = old.is_head();
        let a_body = game.limbs().len() >= 4 || head;
        let (names, theirs) = (plain_names(&self.skeleton), plain_names(&old.skeleton));
        let lower: HashMap<String, usize> = theirs.iter().enumerate().rev().map(|(i, n)| (n.to_lowercase(), i)).collect();
        let same: Vec<Option<usize>> = names.iter().map(|n| lower.get(&n.to_lowercase()).copied()).collect();
        // Quanto da malha está em ossos que o jogo também tem.
        let loads = self.loads();
        let known = loads.iter().zip(&same).filter(|x| x.1.is_some()).map(|x| x.0).sum::<f32>() > loads.iter().sum::<f32>() * 0.6;
        let known = skinned && known;

        let at = self.joints_at();
        if skinned && a_body {
            let mine = Some(by_name(&self.skeleton)).filter(|b| b.fits(&game)).or_else(|| by_shape(&self.skeleton, &at).filter(|b| b.fits(&game)));
            if let Some(mine) = mine {
                let mut places = self.dress(old, &mine, &game, &at, fit.size);
                if head {
                    // O resto do corpo é de outro modelo.
                    let own = |i: usize| std::iter::successors(Some(i), |&a| self.skeleton[a].above).find_map(|b| mine.role(b).or(mine.spine.contains(&b).then_some(Role::Hips)));
                    places.iter_mut().enumerate().filter(|(i, _)| !matches!(own(*i), Some(Role::Head | Role::Neck))).for_each(|(_, p)| *p = None);
                }
                // Os ossos de apoio do jogo, como os que giram o antebraço, também valem quando o arquivo os tem.
                let own: Vec<Option<usize>> = same.iter().zip(&names).map(|(s, n)| s.filter(|_| n.to_lowercase().starts_with("j_"))).collect();
                let places = self.renamed(places, &own);
                let keep = (fit.cut && !head).then(|| (regions(&old.skeleton, &game), old.covered(&game)));
                let stays = |b: usize| keep.as_ref().is_none_or(|(r, c)| r[b].is_some_and(|r| c.contains(&r)));
                return self.held(old, &places, &stays, if known { Way::Names } else { Way::Body });
            }
        }
        if known {
            // As peças de uma arma, com os nomes do jogo: elas já estão no lugar.
            let size = |m: &Model| m.size().into_iter().fold(0.0, f32::max).max(1e-6);
            let ratio = size(old) / size(self);
            let s = if (0.5..2.0).contains(&ratio) { 1.0 } else { ratio } * fit.size;
            let mut places: Vec<Option<Place3>> = vec![];
            for (j, own) in self.skeleton.iter().zip(&same) {
                if fit.cut && own.is_none() {
                    places.push(None);
                    continue;
                }
                let bone = own.or_else(|| Some(places.get(j.above?)?.as_ref()?.bone)).unwrap_or(0);
                places.push(Some(Place3 { turn: STILL.map(|c| c.map(|x| x * s)), from: [0.0; 3], to: [0.0; 3], bone }));
            }
            return self.held(old, &places, &|_| true, Way::Names);
        }
        // Um corpo sem ossos ganha um esqueleto, se estiver de pé e de braços abertos.
        if game.has_legs() || a_body && old.is_piece() {
            // Sem escolha da pessoa, valem as quatro frentes de quem está de pé.
            let turns: Vec<Turn3> = if fit.turn == 0 { (0..4).map(upright).collect() } else { vec![upright(fit.turn - 1)] };
            if let Some(made) = guess::body(self, &turns) {
                let mut r = made.onto(old, fit)?;
                (r.way, r.turns) = (Way::Made, 25);
                return Ok(r);
            }
        }
        Ok(self.near(old, a_body.then_some(&game), fit))
    }

    /// Cada osso vai para o osso do jogo de mesmo nome, sem mudar o lugar da malha.
    fn renamed(&self, mut places: Vec<Option<Place3>>, same: &[Option<usize>]) -> Vec<Option<Place3>> {
        for (p, own) in places.iter_mut().zip(same) {
            if let (Some(p), Some(b)) = (p, own) {
                p.bone = *b;
            }
        }
        places
    }

    /// Leva cada parte de um corpo para a parte igual do corpo do jogo, na pose em que ele está parado.
    fn dress(&self, old: &Model, mine: &Body, game: &Body, at: &[Point], size: f32) -> Vec<Option<Place3>> {
        let head = old.is_head();
        let there: Vec<Point> = old.joints_at().into_iter().map(|p| if head { go(&flip(&HEAD), p) } else { p }).collect();
        let pair = |r: Role| Some((*mine.of.get(&r)?, *game.of.get(&r)?));
        let spot = |r: Role| pair(r).map(|(a, b)| (at[a], there[b]));

        // O lado de cima e o esquerdo do corpo novo, presos ao eixo mais perto quando ele está quase alinhado.
        let snap = |v: Point| {
            let k = (0..3).max_by(|&a, &b| v[a].abs().total_cmp(&v[b].abs())).unwrap_or(2);
            if v[k].abs() > 0.8 { std::array::from_fn(|i| if i == k { v[k].signum() } else { 0.0 }) } else { v }
        };
        let top = [Role::Neck, Role::Head].into_iter().find(|r| mine.of.contains_key(r) && game.of.contains_key(r));
        let middle = |part| Some([0, 1, 2].map(|k| (at[mine.of[&Role::Limb(true, part)]][k] + at[mine.of[&Role::Limb(false, part)]][k]) / 2.0));
        let both = |part| [true, false].iter().all(|&s| mine.of.contains_key(&Role::Limb(s, part)));
        let low = mine.of.get(&Role::Hips).map(|&h| at[h]).or_else(|| both(Thigh).then(|| middle(Thigh)).flatten());
        let high = mine.of.get(&Role::Neck).or(mine.of.get(&Role::Head)).map(|&h| at[h]).or_else(|| both(Arm).then(|| middle(Arm)).flatten());
        let up = low.zip(high).and_then(|(l, h)| unit(sub(h, l))).map_or([0.0, 0.0, 1.0], snap);
        let across = [Thigh, Arm].into_iter().find(|&p| both(p)).map(|p| sub(at[mine.of[&Role::Limb(true, p)]], at[mine.of[&Role::Limb(false, p)]]));
        let left = across.and_then(|a| unit(sub(a, up.map(|u| u * dot(a, up))))).map_or([1.0, 0.0, 0.0], snap);
        let left = unit(sub(left, up.map(|u| u * dot(left, up)))).unwrap_or([1.0, 0.0, 0.0]);
        // No jogo, a frente é o X, a esquerda o Y e o alto o Z.
        let face: Turn3 = flip(&[cross(left, up), left, up]);

        // O volume sai do comprimento dos membros, mas uma cabeça grande não pode deixar o corpo mais alto que o do jogo.
        let bones = |a: Role, b: Role| Some((spot(a)?, spot(b)?)).map(|(a, b)| (long(sub(a.0, b.0)), long(sub(a.1, b.1))));
        let sides = [true, false].into_iter().flat_map(|s| [(Thigh, Shin), (Shin, Foot), (Arm, Forearm), (Forearm, Hand)].map(|(a, b)| (Role::Limb(s, a), Role::Limb(s, b))));
        let (mine_long, theirs_long) = sides.chain(top.map(|t| (Role::Hips, t))).filter_map(|(a, b)| bones(a, b)).fold((0.0, 0.0), |t, x| (t.0 + x.0, t.1 + x.1));
        let mut s = if mine_long > 1e-6 { theirs_long / mine_long } else { 1.0 };
        let heights = || self.points().map(|v| dot(v.at, up));
        let (floor, crown) = (heights().fold(f32::MAX, f32::min), heights().fold(f32::MIN, f32::max));
        let ground = old.points().map(|v| v.at[2]).fold(f32::MAX, f32::min);
        if let (true, Some(&h)) = (game.has_legs(), game.of.get(&Role::Head)) {
            // Do osso da cabeça ao alto dela, uns 22 centímetros.
            s = s.min((there[h][2] + TALL.1 - ground.min(there[h][2])) / (crown - floor).max(1e-6));
        }
        if let (true, Some(&h)) = (head, mine.of.get(&Role::Head)) {
            // O mesmo tamanho que o corpo dele teria no jogo.
            s = if mine.has_legs() { TALL.0 / (crown - floor).max(1e-6) } else { TALL.1 / (crown - dot(at[h], up)).max(1e-6) };
        }
        let s = s * size;

        let mut out: Vec<Option<Place3>> = vec![None; self.skeleton.len()];
        let scaled = |t: &Turn3, k: f32| t.map(|c| c.map(|x| x * k));
        // Um osso que aponta para o próximo: gira até a direção do jogo e estica até o comprimento de lá.
        let aim = |r: Role, next: Role| -> Option<Turn3> {
            let ((a, b), (c, d)) = (spot(r)?, spot(next)?);
            let (mine, theirs) = (go(&face, sub(c, a)), sub(d, b));
            let (dn, to) = (unit(mine)?, unit(theirs)?);
            let k = (long(theirs) / (long(mine) * s)).clamp(0.15, 8.0);
            Some(scaled(&join(&stretch(to, k), &join(&between(dn, to), &face)), s))
        };
        let plain = scaled(&face, s);
        let mut put = |r: Role, turn: Turn3| {
            if let Some((a, b)) = pair(r) {
                out[a] = Some(Place3 { turn, from: at[a], to: there[b], bone: b });
            }
            // Os dedos do pé não dobram a sola: eles vão junto com o pé.
            if let Role::Limb(s, Foot) = r && let Some((a, b)) = pair(Role::Limb(s, Toe)) {
                let foot = pair(r).map_or(([0.0; 3], [0.0; 3]), |(a, b)| (at[a], there[b]));
                out[a] = Some(Place3 { turn, from: foot.0, to: foot.1, bone: b });
            }
        };
        let torso = top.and_then(|t| aim(Role::Hips, t)).unwrap_or(plain);
        put(Role::Hips, torso);
        if let Some(t) = aim(Role::Neck, Role::Head) {
            put(Role::Neck, t);
        } else {
            put(Role::Neck, plain);
        }
        put(Role::Head, plain);
        for side in [true, false] {
            let limb = |p| Role::Limb(side, p);
            for (part, next) in [(Clavicle, Arm), (Arm, Forearm), (Forearm, Hand), (Thigh, Shin), (Shin, Foot)] {
                put(limb(part), aim(limb(part), limb(next)).unwrap_or(plain));
            }
            // A mão tem dois lados para acertar: para onde vão os dedos e como a palma está virada.
            let finger = |f: u8| Role::Finger(side, f, 0);
            let first = [2, 1, 3, 4].map(finger).into_iter().find(|&f| pair(f).is_some());
            let palm = || {
                let (wrist, to) = (spot(limb(Hand))?, spot(first?)?);
                let (a, b) = (spot(finger(1))?, [4, 3, 2].map(finger).into_iter().find_map(spot)?);
                let mine = axes(go(&face, sub(to.0, wrist.0)), go(&face, sub(b.0, a.0)))?;
                let theirs = axes(sub(to.1, wrist.1), sub(b.1, a.1))?;
                let k = (long(sub(to.1, wrist.1)) / (long(sub(to.0, wrist.0)) * s)).clamp(0.3, 3.0);
                Some(scaled(&join(&stretch(theirs[0], k), &join(&join(&theirs, &flip(&mine)), &face)), s))
            };
            let hand = palm().or_else(|| aim(limb(Hand), first?)).or_else(|| aim(limb(Forearm), limb(Hand)).map(|t| unsized_turn(&t, s))).unwrap_or(plain);
            put(limb(Hand), hand);
            for f in 0..5u8 {
                let mut last = hand;
                for n in 0..3u8 {
                    let r = Role::Finger(side, f, n);
                    last = aim(r, Role::Finger(side, f, n + 1)).unwrap_or_else(|| unsized_turn(&last, s));
                    put(r, last);
                }
            }
            // O pé só vira para os lados: a sola continua no chão, na altura do jogo.
            if let Some((a, b)) = spot(limb(Foot)) {
                let flat = |v: Point| unit([v[0], v[1], 0.0]);
                let yaw = spot(limb(Toe)).and_then(|(c, d)| Some(between(flat(go(&face, sub(c, a)))?, flat(sub(d, b))?))).unwrap_or(STILL);
                let k = ((b[2] - ground) / ((dot(a, up) - floor) * s).max(1e-6)).clamp(0.3, 3.0);
                let t = scaled(&join(&stretch([0.0, 0.0, 1.0], if game.has_legs() { k } else { 1.0 }), &join(&yaw, &face)), s);
                put(limb(Foot), t);
            } else {
                put(limb(Foot), plain);
            }
        }

        // A coluna: cada osso fica na mesma altura dela, mesmo com outra quantidade de ossos.
        if let (Some((a, b)), Some((c, d))) = (pair(Role::Hips), top.and_then(pair)) {
            let line = |first: usize, middle: &[usize], last: usize| -> Vec<usize> { std::iter::once(first).chain(middle.iter().copied()).chain([last]).collect() };
            let measure = |l: &[usize], at: &[Point]| l.windows(2).fold(vec![0.0], |mut v, w| {
                v.push(v[v.len() - 1] + long(sub(at[w[1]], at[w[0]])));
                v
            });
            let (ours, theirs) = (line(a, &mine.spine, c), line(b, &game.spine, d));
            let (len, far) = (measure(&ours, at), measure(&theirs, &there));
            let (all, whole) = (len[len.len() - 1].max(1e-6), far[far.len() - 1]);
            for (k, &bone) in ours.iter().enumerate().take(ours.len() - 1).skip(1) {
                let f = len[k] / all * whole;
                let n = far.partition_point(|&x| x <= f).clamp(1, far.len() - 1);
                let part = (f - far[n - 1]) / (far[n] - far[n - 1]).max(1e-6);
                let to = add(there[theirs[n - 1]], sub(there[theirs[n]], there[theirs[n - 1]]).map(|x| x * part.clamp(0.0, 1.0)));
                // O osso do jogo mais perto dessa altura, sem contar o quadril nem o pescoço, se houver outro.
                let near = (1..theirs.len() - 1).min_by(|&x, &y| (far[x] - f).abs().total_cmp(&(far[y] - f).abs())).unwrap_or(0);
                out[bone] = Some(Place3 { turn: torso, from: at[bone], to, bone: theirs[near] });
            }
        }

        // Os outros ossos, como os do cabelo e os da roupa, seguem o de cima.
        let spare = game.has_legs().then(|| pair(Role::Hips).and_then(|h| out[h.0])).flatten();
        for (i, j) in self.skeleton.iter().enumerate() {
            if out[i].is_none() {
                // Um osso que controla outro pode estar fora do corpo, mas perto de quem ele leva.
                out[i] = j.above.and_then(|a| out[a]).or(spare);
            }
        }
        if head {
            out.iter_mut().flatten().for_each(|p| (p.turn, p.to) = (join(&HEAD, &p.turn), go(&HEAD, p.to)));
        }
        out
    }

    /// A malha nos lugares novos. As partes sem lugar, ou que o jogo não tem ali, saem.
    fn held(&self, old: &Model, places: &[Option<Place3>], stays: &dyn Fn(usize) -> bool, way: Way) -> Result<Rigged> {
        // O volume muda o tamanho das normais, e só o giro interessa para elas.
        let turns: Vec<Option<Turn3>> = places.iter().map(|p| p.map(|p| p.turn.map(|c| unit(c).unwrap_or([0.0; 3])))).collect();
        let rigid = old.holds().all(|h| h.1[0] > 0.999);
        let mut parts = vec![];
        for p in self.lods.first().map_or(&[][..], |l| &l.parts) {
            let one: Hold = ([0; 4], [1.0, 0.0, 0.0, 0.0]);
            let mut keep = Vec::with_capacity(p.vertices.len());
            let mut done: Vec<Vertex> = Vec::with_capacity(p.vertices.len());
            let mut skin: Vec<Hold> = Vec::with_capacity(p.vertices.len());
            for (i, v) in p.vertices.iter().enumerate() {
                let hold = p.skin.get(i).unwrap_or(&one);
                let (mut at, mut normal, mut sum, mut inside) = ([0f32; 3], [0f32; 3], 0.0, 0.0);
                let mut mine: Vec<(usize, f32)> = vec![];
                for k in (0..4).filter(|&k| hold.1[k] > 0.0) {
                    let b = usize::from(hold.0[k]);
                    let (Some(Some(place)), Some(Some(turn))) = (places.get(b), turns.get(b)) else { continue };
                    let w = hold.1[k];
                    at = add(at, add(place.to, go(&place.turn, sub(v.at, place.from))).map(|x| x * w));
                    normal = add(normal, go(turn, v.normal).map(|x| x * w));
                    sum += w;
                    if stays(place.bone) {
                        inside += w;
                    }
                    match mine.iter_mut().find(|m| m.0 == place.bone) {
                        Some(m) => m.1 += w,
                        None => mine.push((place.bone, w)),
                    }
                }
                // Um ponto é da parte que mais o leva.
                keep.push(inside >= 0.5);
                let sum = sum.max(1e-6);
                done.push(Vertex { at: at.map(|x| x / sum), normal: unit(normal).unwrap_or([0.0, 0.0, 1.0]), uv: v.uv });
                skin.push(whole_hold(mine, rigid));
            }
            let order: Vec<usize> = p.triangles.iter().filter(|t| t.iter().all(|&i| keep[usize::from(i)])).flatten().map(|&i| usize::from(i)).collect();
            split(&mut parts, p.material, &done, &skin, &order);
        }
        if parts.is_empty() {
            return bad(tr("Nenhuma parte do modelo novo corresponde às partes do modelo do jogo.", "No part of the new model matches the parts of the game model."));
        }
        Ok(self.finish(old, parts, way, 1))
    }

    /// Os níveis de detalhe que o modelo do jogo tem, cada um mais leve na mesma proporção.
    pub fn levels(mut self, old: &Model) -> Model {
        let first = old.lods.first().map_or(1, Lod::triangles).max(1);
        let mine = self.lods[0].triangles();
        let more: Vec<Lod> = old.lods.iter().skip(1).map(|l| {
            let goal = (mine * l.triangles() / first).clamp(200.min(mine), mine);
            Lod { distance: l.distance, parts: self.reduced(goal, 0.05).lods.remove(0).parts }
        }).collect();
        self.lods[0].distance = old.lods.first().map_or(0.0, |l| l.distance);
        self.lods.extend(more);
        self
    }

    fn finish(&self, old: &Model, parts: Vec<Part>, way: Way, turns: usize) -> Rigged {
        let distance = old.lods.last().map_or(0.0, |l| l.distance);
        let model = Model { lods: vec![Lod { distance, parts }], materials: self.materials.clone(), bones: old.bones, skeleton: old.skeleton.clone(), frame: None };
        let bones = model.loads().iter().filter(|&&l| l > 0.0).count();
        Rigged { model, way, bones, turns }
    }

    /// Sem ossos que sirvam: põe o modelo no lugar do antigo, do mesmo tamanho, e cada ponto segue o que havia ali.
    fn near(&self, old: &Model, body: Option<&Body>, fit: Fit) -> Rigged {
        let mine: Vec<Vertex> = self.points().copied().collect();
        let theirs: Vec<(Vertex, Hold)> = old.lods.first().into_iter().flat_map(|l| &l.parts).flat_map(|p| p.vertices.iter().copied().zip(p.skin.iter().copied())).collect();
        let legs = body.is_some_and(Body::has_legs);
        let bounds = |points: &mut dyn Iterator<Item = Point>| {
            points.fold([[f32::MAX; 3], [f32::MIN; 3]], |b, p| [std::array::from_fn(|k| b[0][k].min(p[k])), std::array::from_fn(|k| b[1][k].max(p[k]))])
        };
        let place = |t: &Turn3| -> (f32, Point) {
            let (a, b) = (bounds(&mut mine.iter().map(|v| go(t, v.at))), bounds(&mut theirs.iter().map(|v| v.0.at)));
            let size = |b: &[Point; 2]| sub(b[1], b[0]);
            // Um corpo fica da altura do outro, e um objeto do comprimento dele.
            let k = if legs { 2 } else { (0..3).max_by(|&x, &y| size(&b)[x].total_cmp(&size(&b)[y])).unwrap_or(0) };
            let mut tall = size(&b)[k];
            if let (true, Some(&h)) = (legs, body.and_then(|b| b.of.get(&Role::Head))) {
                tall = tall.max(old.joints_at()[h][2] + 8.5 - b[0][2]);
            }
            let s = tall / size(&a)[k].max(1e-6) * fit.size;
            let middle = |b: &[Point; 2]| [0, 1, 2].map(|k| (b[0][k] + b[1][k]) / 2.0);
            let mut to = sub(middle(&b), middle(&a).map(|x| x * s));
            if legs {
                to[2] = b[0][2] - a[0][2] * s;
            }
            (s, to)
        };
        let (turn, turns) = if legs {
            (upright(fit.turn), 24)
        } else {
            let all = sides();
            let few = |list: Vec<Point>| -> Vec<Point> {
                let step = (list.len() / 300).max(1);
                list.into_iter().step_by(step).collect()
            };
            let (few_mine, few_theirs) = (few(mine.iter().map(|v| v.at).collect()), few(theirs.iter().map(|v| v.0.at).collect()));
            // A posição em que os dois modelos mais se sobrepõem.
            let score = |t: &Turn3| {
                let (s, to) = place(t);
                let moved: Vec<Point> = few_mine.iter().map(|&p| add(go(t, p).map(|x| x * s), to)).collect();
                let miss = |a: &[Point], b: &[Point]| a.iter().map(|&p| b.iter().map(|&q| dot(sub(p, q), sub(p, q))).fold(f32::MAX, f32::min)).sum::<f32>() / a.len().max(1) as f32;
                miss(&moved, &few_theirs) + miss(&few_theirs, &moved)
            };
            let mut scored: Vec<(f32, Turn3)> = all.into_par_iter().map(|t| (score(&t), t)).collect();
            scored.sort_by(|a, b| a.0.total_cmp(&b.0));
            (scored[fit.turn % scored.len()].1, scored.len())
        };
        let (s, to) = place(&turn);
        let moved = |v: &Vertex| Vertex { at: add(go(&turn, v.at).map(|x| x * s), to), normal: unit(go(&turn, v.normal)).unwrap_or([0.0, 0.0, 1.0]), uv: v.uv };
        let lod = self.lods.first().map_or(&[][..], |l| &l.parts);
        let placed: Vec<Vec<Vertex>> = lod.iter().map(|p| p.vertices.iter().map(moved).collect()).collect();

        let nearest = |v: &Vertex| -> [(f32, usize); 4] {
            let mut best = [(f32::MAX, 0); 4];
            for (i, (o, _)) in theirs.iter().enumerate() {
                let d = sub(v.at, o.at);
                // Um ponto virado para o outro lado é de outra peça.
                let d = dot(d, d) * (1.6 - 0.6 * dot(v.normal, unit(o.normal).unwrap_or([0.0; 3]))) + 1e-4;
                if d < best[3].0 {
                    best[3] = (d, i);
                    best.sort_by(|a, b| a.0.total_cmp(&b.0));
                }
            }
            best
        };
        let found: Vec<Vec<[(f32, usize); 4]>> = placed.iter().map(|p| p.par_iter().map(nearest).collect()).collect();
        let rigid = theirs.iter().all(|t| t.1.1[0] > 0.999);
        let skins: Vec<Vec<Hold>> = if rigid {
            self.pieces(old, &placed, &found, &theirs)
        } else {
            let blend = |near: &[(f32, usize); 4]| {
                let mut mine: Vec<(usize, f32)> = vec![];
                for (d, i) in near.iter().filter(|n| n.0 < f32::MAX) {
                    let h = &theirs[*i].1;
                    for k in (0..4).filter(|&k| h.1[k] > 0.0) {
                        let (b, w) = (usize::from(h.0[k]), h.1[k] / d);
                        match mine.iter_mut().find(|m| m.0 == b) {
                            Some(m) => m.1 += w,
                            None => mine.push((b, w)),
                        }
                    }
                }
                whole_hold(mine, false)
            };
            found.iter().map(|f| f.iter().map(blend).collect()).collect()
        };
        let parts = lod.iter().zip(placed).zip(skins).map(|((p, vertices), skin)| Part { material: p.material, vertices, triangles: p.triangles.clone(), skin }).collect();
        self.finish(old, parts, Way::Near, turns)
    }

    /// Numa arma, cada peça solta da malha segue um osso só, para nada se rasgar. A maior parte fica no osso principal.
    fn pieces(&self, old: &Model, placed: &[Vec<Vertex>], found: &[Vec<[(f32, usize); 4]>], theirs: &[(Vertex, Hold)]) -> Vec<Vec<Hold>> {
        let loads = old.loads();
        let main = (0..loads.len()).max_by(|&a, &b| loads[a].total_cmp(&loads[b])).unwrap_or(0);
        // Pontos no mesmo lugar são da mesma peça, mesmo em malhas diferentes.
        let mut ids: HashMap<[i32; 3], usize> = HashMap::new();
        let spots: Vec<Vec<usize>> = placed.iter().map(|p| p.iter().map(|v| {
            let n = ids.len();
            *ids.entry(v.at.map(|x| (x * 200.0).round() as i32)).or_insert(n)
        }).collect()).collect();
        let mut up: Vec<usize> = (0..ids.len()).collect();
        fn top(up: &mut [usize], mut i: usize) -> usize {
            while up[i] != i {
                up[i] = up[up[i]];
                i = up[i];
            }
            i
        }
        for (p, s) in self.lods.first().into_iter().flat_map(|l| &l.parts).zip(&spots) {
            for t in &p.triangles {
                let [a, b, c] = t.map(|i| top(&mut up, s[usize::from(i)]));
                up[b] = a;
                let c = top(&mut up, c);
                up[c] = a;
            }
        }
        let total: usize = placed.iter().map(Vec::len).sum();
        let mut votes: HashMap<usize, HashMap<usize, usize>> = HashMap::new();
        for (s, f) in spots.iter().zip(found) {
            for (&i, near) in s.iter().zip(f) {
                *votes.entry(top(&mut up, i)).or_default().entry(usize::from(theirs[near[0].1].1.0[0])).or_default() += 1;
            }
        }
        let bone: HashMap<usize, usize> = votes.into_iter().map(|(piece, v)| {
            let all: usize = v.values().sum();
            let best = v.iter().max_by_key(|x| (*x.1, usize::MAX - *x.0)).map_or(main, |x| if *x.1 * 10 >= all * 7 && all * 2 < total { *x.0 } else { main });
            (piece, best)
        }).collect();
        spots.iter().map(|s| s.iter().map(|&i| whole_hold(vec![(bone[&top(&mut up, i)], 1.0)], true)).collect()).collect()
    }
}

/// O primeiro nível de um modelo sem ossos, virado.
pub(super) fn turned(m: &Model, t: &Turn3) -> Model {
    let part = |p: &Part| Part { material: p.material, vertices: p.vertices.iter().map(|v| Vertex { at: go(t, v.at), normal: go(t, v.normal), uv: v.uv }).collect(), triangles: p.triangles.clone(), skin: vec![] };
    Model { lods: m.lods.iter().take(1).map(|l| Lod { distance: l.distance, parts: l.parts.iter().map(part).collect() }).collect(), materials: m.materials.clone(), ..Default::default() }
}

/// O mesmo giro, sem esticar nada.
fn unsized_turn(t: &Turn3, s: f32) -> Turn3 {
    // As colunas esticadas deixam de ser retas entre si: endireita uma a partir da outra.
    let x = unit(t[0]).unwrap_or([1.0, 0.0, 0.0]);
    let y = unit(sub(t[1], x.map(|k| k * dot(t[1], x)))).unwrap_or([0.0, 1.0, 0.0]);
    [x, y, cross(x, y)].map(|c| c.map(|k| k * s))
}

/// As posições para um corpo: primeiro as de pé, a começar pela de um .glb comum, que olha para o Y negativo daqui. A frente do jogo é o X.
fn upright(n: usize) -> Turn3 {
    let mut all = sides();
    let place = |t: &Turn3| {
        let (up, front) = (go(t, [0.0, 0.0, 1.0])[2], go(t, [0.0, -1.0, 0.0]));
        // De pé, deitado e de cabeça para baixo, e em cada um as quatro frentes, a certa antes.
        ((1.0 - up) as i32, [front[0] < 0.5, front[1].abs() < 0.5, front[1] > 0.5])
    };
    all.sort_by_key(place);
    all[n % all.len()]
}

/// As 24 posições de um objeto com os lados alinhados.
fn sides() -> Vec<Turn3> {
    let mut out = vec![];
    for x in 0..3 {
        for y in (0..3).filter(|&y| y != x) {
            for (a, b) in [(1.0, 1.0), (1.0, -1.0), (-1.0, 1.0), (-1.0, -1.0)] {
                let axis = |k: usize, s: f32| -> Point { std::array::from_fn(|i| if i == k { s } else { 0.0 }) };
                let (p, q) = (axis(x, a), axis(y, b));
                out.push([p, q, cross(p, q)]);
            }
        }
    }
    out
}

/// Até quatro ossos, os que mais levam, com os pesos somando 1.
pub(super) fn whole_hold(mut mine: Vec<(usize, f32)>, rigid: bool) -> Hold {
    mine.sort_by(|a, b| b.1.total_cmp(&a.1).then(a.0.cmp(&b.0)));
    mine.truncate(if rigid { 1 } else { 4 });
    let total: f32 = mine.iter().map(|m| m.1).sum();
    mine.retain(|m| m.1 > total * 0.01);
    let total: f32 = mine.iter().map(|m| m.1).sum::<f32>().max(1e-12);
    let mut out: Hold = ([0; 4], [0.0; 4]);
    for (k, (b, w)) in mine.iter().enumerate() {
        out.0[k] = (*b).min(255) as u8;
        out.1[k] = w / total;
    }
    if mine.is_empty() {
        out.1[0] = 1.0;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    const GAME: [&str; 17] =
        ["j_mainroot", "j_spineupper", "j_neck", "j_head", "j_shoulder_le", "j_elbow_le", "j_wrist_le", "j_shoulder_ri", "j_elbow_ri", "j_wrist_ri", "j_hip_le", "j_knee_le", "j_ankle_le", "j_hip_ri", "j_knee_ri", "j_ankle_ri", "j_ball_le"];
    const MIXAMO: [&str; 17] = [
        "mixamorig:Hips", "mixamorig:Spine", "mixamorig:Neck", "mixamorig:Head", "mixamorig:LeftArm", "mixamorig:LeftForeArm", "mixamorig:LeftHand", "mixamorig:RightArm", "mixamorig:RightForeArm", "mixamorig:RightHand",
        "mixamorig:LeftUpLeg", "mixamorig:LeftLeg", "mixamorig:LeftFoot", "mixamorig:RightUpLeg", "mixamorig:RightLeg", "mixamorig:RightFoot", "mixamorig:LeftToeBase",
    ];
    const ABOVE: [Option<usize>; 17] = [None, Some(0), Some(1), Some(2), Some(1), Some(4), Some(5), Some(1), Some(7), Some(8), Some(0), Some(10), Some(11), Some(0), Some(13), Some(14), Some(12)];
    const PLAIN: Fit = Fit { size: 1.0, turn: 0, cut: false };

    fn tube(from: Point, to: Point, wide: f32, bone: u8) -> Part {
        let along = unit(sub(to, from)).unwrap();
        let [_, a, b] = axes(along, if along[2].abs() > 0.8 { [1.0, 0.0, 0.0] } else { [0.0, 0.0, 1.0] }).unwrap();
        let mut p = Part { material: 0, vertices: vec![], triangles: vec![], skin: vec![] };
        for k in 0..=12u16 {
            for n in 0..8u16 {
                let (s, c) = (f32::from(n) * std::f32::consts::FRAC_PI_4).sin_cos();
                let normal: Point = std::array::from_fn(|i| a[i] * c + b[i] * s);
                p.vertices.push(Vertex { at: std::array::from_fn(|i| from[i] + (to[i] - from[i]) * f32::from(k) / 12.0 + normal[i] * wide), normal, uv: [0.0; 2] });
                p.skin.push(([bone, 0, 0, 0], [1.0, 0.0, 0.0, 0.0]));
                if k < 12 {
                    let (x, y) = (k * 8 + n, k * 8 + (n + 1) % 8);
                    p.triangles.extend([[x, y, x + 8], [y, y + 8, x + 8]]);
                }
            }
        }
        p
    }

    fn model(parts: Vec<Part>, joints: &[(String, Option<usize>, Point)]) -> Model {
        let skeleton: Vec<Joint> = joints
            .iter()
            .map(|(name, above, at)| Joint { name: name.clone(), above: *above, turn: [0.0, 0.0, 0.0, 1.0], at: above.map_or(*at, |a| sub(*at, joints[a].2)), back: place([0.0, 0.0, 0.0, 1.0], at.map(|x| -x)), held: false })
            .collect();
        Model { lods: vec![Lod { distance: 100.0, parts }], bones: skeleton.len(), skeleton, ..Default::default() }
    }

    /// Uma pessoa olhando para o X, com os braços caídos `down` radianos, virada por `turn` e do tamanho `size`.
    fn person(names: [&str; 17], down: f32, turn: &Turn3, size: f32) -> Model {
        let arm = |s: f32, far: f32| [0.0, s * (7.0 + far * down.cos()), 56.0 - far * down.sin()];
        let at: [Point; 17] = [
            [0.0, 0.0, 38.0], [0.0, 0.0, 48.0], [0.0, 0.0, 59.0], [0.0, 0.0, 62.0], arm(1.0, 0.0), arm(1.0, 11.0), arm(1.0, 21.0), arm(-1.0, 0.0), arm(-1.0, 11.0), arm(-1.0, 21.0),
            [0.0, 4.0, 36.0], [0.0, 4.0, 20.0], [0.0, 4.0, 4.0], [0.0, -4.0, 36.0], [0.0, -4.0, 20.0], [0.0, -4.0, 4.0], [5.0, 4.0, 1.5],
        ];
        let put = |p: Point| go(turn, p).map(|x| x * size);
        let mut parts = vec![];
        for (bone, to, wide) in [
            (0u8, at[1], 6.0), (1, [0.0, 0.0, 57.0], 6.0), (2, at[3], 2.0), (3, [0.0, 0.0, 70.0], 3.8), (4, at[5], 1.8), (5, at[6], 1.5), (6, arm(1.0, 28.0), 1.4), (7, at[8], 1.8), (8, at[9], 1.5), (9, arm(-1.0, 28.0), 1.4),
            (10, at[11], 2.8), (11, at[12], 2.0), (12, [7.0, 4.0, 1.5], 1.5), (13, at[14], 2.8), (14, at[15], 2.0), (15, [7.0, -4.0, 1.5], 1.5),
        ] {
            parts.push(tube(put(at[usize::from(bone)]), put(to), wide * size, bone));
        }
        let joints: Vec<_> = (0..17).map(|i| (names[i].to_owned(), ABOVE[i], put(at[i]))).collect();
        model(parts, &joints)
    }

    fn boneless(mut m: Model) -> Model {
        (m.bones, m.skeleton) = (0, vec![]);
        m.lods[0].parts.iter_mut().for_each(|p| p.skin.clear());
        m
    }

    /// O meio dos pontos de uma peça.
    fn middle(m: &Model, part: usize) -> Point {
        let v = &m.lods[0].parts[part].vertices;
        v.iter().fold([0.0; 3], |t, v| add(t, v.at)).map(|x| x / v.len() as f32)
    }

    /// O osso que mais leva os pontos perto de um lugar.
    fn holder(m: &Model, at: Point) -> String {
        let (h, _) = m.lods[0].parts.iter().flat_map(|p| p.skin.iter().zip(&p.vertices)).map(|(h, v)| (h, long(sub(v.at, at)))).min_by(|a, b| a.1.total_cmp(&b.1)).unwrap();
        m.skeleton[usize::from(h.0[0])].name.clone()
    }

    /// Quem olha para o Y negativo, como num .glb.
    const FILE: Turn3 = [[0.0, -1.0, 0.0], [1.0, 0.0, 0.0], [0.0, 0.0, 1.0]];

    #[test]
    fn conhece_os_nomes_de_cada_programa() {
        let blender = ["spine", "spine.001", "neck", "head", "upper_arm.L", "forearm.L", "hand.L", "upper_arm.R", "forearm.R", "hand.R", "thigh.L", "shin.L", "foot.L", "thigh.R", "shin.R", "foot.R", "toe.L"];
        let valve = [
            "ValveBiped.Bip01_Pelvis", "ValveBiped.Bip01_Spine", "ValveBiped.Bip01_Neck1", "ValveBiped.Bip01_Head1", "ValveBiped.Bip01_L_UpperArm", "ValveBiped.Bip01_L_Forearm", "ValveBiped.Bip01_L_Hand", "ValveBiped.Bip01_R_UpperArm",
            "ValveBiped.Bip01_R_Forearm", "ValveBiped.Bip01_R_Hand", "ValveBiped.Bip01_L_Thigh", "ValveBiped.Bip01_L_Calf", "ValveBiped.Bip01_L_Foot", "ValveBiped.Bip01_R_Thigh", "ValveBiped.Bip01_R_Calf", "ValveBiped.Bip01_R_Foot",
            "ValveBiped.Bip01_L_Toe0",
        ];
        let unreal = ["pelvis", "spine_01", "neck_01", "head", "upperarm_l", "lowerarm_l", "hand_l", "upperarm_r", "lowerarm_r", "hand_r", "thigh_l", "calf_l", "foot_l", "thigh_r", "calf_r", "foot_r", "ball_l"];
        let numbered: Vec<String> = MIXAMO.iter().enumerate().map(|(i, n)| format!("{}_{i:02}", n.trim_start_matches("mixamorig:"))).collect();
        let numbered: [&str; 17] = std::array::from_fn(|i| numbered[i].as_str());
        for names in [GAME, MIXAMO, blender, valve, unreal, numbered] {
            let body = by_name(&person(names, 0.0, &STILL, 1.0).skeleton);
            assert_eq!(body.limbs().len(), 12, "{names:?} {body:?}");
            for (role, i) in [(Role::Hips, 0), (Role::Head, 3), (Role::Limb(true, Arm), 4), (Role::Limb(false, Hand), 9), (Role::Limb(true, Shin), 11), (Role::Limb(true, Toe), 16)] {
                assert_eq!(body.of.get(&role), Some(&i), "{role:?} {names:?}");
            }
        }
        // Os ossos de uma arma não são um corpo.
        let gun = model(vec![], &["tag_weapon", "j_bolt", "tag_clip", "j_hammer"].map(|n| (n.to_owned(), None, [0.0; 3])));
        assert!(!gun.is_body());
    }

    #[test]
    fn o_mesmo_modelo_fica_igual() {
        let game = person(GAME, 1.0, &STILL, 1.0);
        let r = game.onto(&game, PLAIN).unwrap();
        assert_eq!(r.way, Way::Names);
        for (a, b) in game.lods[0].parts.iter().zip(&r.model.lods[0].parts) {
            // A ordem dos pontos pode mudar, mas não a dos triângulos.
            assert_eq!(a.triangles.len(), b.triangles.len());
            for (x, y) in a.triangles.iter().flatten().map(|&i| usize::from(i)).zip(b.triangles.iter().flatten().map(|&i| usize::from(i))) {
                assert!(long(sub(a.vertices[x].at, b.vertices[y].at)) < 0.3, "{:?} {:?}", a.vertices[x].at, b.vertices[y].at);
                assert_eq!(a.skin[x].0[0], b.skin[y].0[0]);
            }
        }
    }

    #[test]
    fn veste_o_corpo_na_pose_do_jogo() {
        let game = person(GAME, 1.0, &STILL, 1.0);
        // De braços abertos, em metros e virado para outro lado, com ossos conhecidos, sem nome e sem osso nenhum.
        let nameless: Vec<String> = (0..17).map(|i| format!("no{}", char::from(b'a' + i))).collect();
        let nameless: [&str; 17] = std::array::from_fn(|i| nameless[i].as_str());
        for (file, way) in [(person(MIXAMO, 0.0, &FILE, 0.0254), Way::Body), (person(nameless, 0.0, &FILE, 0.0254), Way::Body), (boneless(person(MIXAMO, 0.1, &FILE, 0.0254)), Way::Made)] {
            let r = file.onto(&game, PLAIN).unwrap();
            assert_eq!(r.way, way);
            assert_eq!(r.model.skeleton.len(), game.skeleton.len());
            // As mãos, os pés e a cabeça foram para o lugar dos do jogo e seguem os mesmos ossos.
            for (part, bone) in [(6, "j_wrist_le"), (9, "j_wrist_ri"), (12, "j_ankle_le"), (15, "j_ankle_ri"), (3, "j_head"), (14, "j_knee_ri"), (4, "j_shoulder_le")] {
                let there = middle(&game, part);
                assert_eq!(holder(&r.model, there), bone, "{way:?}");
                if way == Way::Body {
                    assert!(long(sub(middle(&r.model, part), there)) < 2.5, "{way:?} {bone} {:?} {there:?}", middle(&r.model, part));
                }
            }
            let (a, b) = (game.size(), r.model.size());
            assert!((0..3).all(|k| (a[k] - b[k]).abs() < 8.0), "{way:?} {a:?} {b:?}");
        }
    }

    #[test]
    fn so_as_partes_que_o_jogo_tem() {
        let mut hands = person(GAME, 1.0, &STILL, 1.0);
        hands.lods[0].parts = hands.lods[0].parts.drain(..).enumerate().filter(|p| (4..10).contains(&p.0)).map(|p| p.1).collect();
        assert!(hands.is_piece() && !person(GAME, 1.0, &STILL, 1.0).is_piece());
        let file = person(MIXAMO, 0.0, &FILE, 0.0254);
        let whole = file.onto(&hands, PLAIN).unwrap().model.lods[0].triangles();
        let cut = file.onto(&hands, Fit { cut: true, ..PLAIN }).unwrap().model;
        assert_eq!((whole, cut.lods[0].triangles()), (file.lods[0].triangles(), hands.lods[0].triangles()));
        assert!(cut.lods[0].parts.iter().flat_map(|p| &p.skin).all(|h| (4..10).contains(&h.0[0])));
    }

    #[test]
    fn a_cabeca_entra_no_modelo_da_cabeca() {
        // No jogo, uma cabeça sozinha está deitada: o alto dela é o X.
        let game = model(vec![tube([9.0, 0.0, 0.0], [20.0, 0.0, 0.0], 3.8, 2)], &[("j_spine4".into(), None, [0.0; 3]), ("j_neck".into(), Some(0), [8.8, 0.0, 0.0]), ("j_head".into(), Some(1), [11.8, 0.0, 0.0])]);
        assert!(game.is_head() && game.is_piece() && game.is_body() && !person(GAME, 1.0, &STILL, 1.0).is_head());
        for file in [person(MIXAMO, 0.0, &FILE, 0.0254), boneless(person(MIXAMO, 0.1, &FILE, 0.0254))] {
            let r = file.onto(&game, PLAIN).unwrap();
            let [low, high] = r.model.corners();
            // Sem ossos, o lugar do pescoço é um palpite.
            assert!((18.0..24.0).contains(&high[0]) && low[0] > 5.0, "{:?} {low:?} {high:?}", r.way);
            assert!((1..3).all(|k| high[k] < 6.0 && low[k] > -6.0), "{:?} {low:?} {high:?}", r.way);
            assert_eq!(holder(&r.model, [19.0, 0.0, 0.0]), "j_head");
        }
        let mut bodyless = person(GAME, 1.0, &STILL, 1.0);
        bodyless.lods[0].parts.remove(3);
        assert!(bodyless.lacks_head() && !person(GAME, 1.0, &STILL, 1.0).lacks_head());
    }

    #[test]
    fn uma_arma_sem_ossos_segue_as_pecas_da_antiga() {
        let gun = |turn: &Turn3, size: f32| {
            let put = |p: Point| go(turn, p).map(|x| x * size);
            let parts = vec![tube(put([-2.0, 0.0, 2.0]), put([20.0, 0.0, 2.0]), size, 0), tube(put([0.0, 0.0, 1.0]), put([-2.0, 0.0, -6.0]), size, 0), tube(put([9.0, 0.0, 0.0]), put([10.0, 0.0, -9.0]), size * 0.7, 1)];
            model(parts, &[("tag_weapon".into(), None, [0.0; 3]), ("tag_clip".into(), Some(0), put([9.0, 0.0, 0.0]))])
        };
        let game = gun(&STILL, 1.0);
        // Uma peça que a arma do jogo não tem sai, se a pessoa quiser.
        let mut more = gun(&STILL, 1.0);
        more.skeleton[1].name = "tag_silencer".into();
        let left = |cut| more.onto(&game, Fit { cut, ..PLAIN }).unwrap().model.lods[0].parts.len();
        assert_eq!((left(false), left(true)), (3, 2));
        let r = boneless(gun(&FILE, 0.0254)).onto(&game, PLAIN).unwrap();
        assert_eq!((r.way, r.turns), (Way::Near, 24));
        for (part, bone) in [(0, 0), (1, 0), (2, 1)] {
            assert!(long(sub(middle(&r.model, part), middle(&game, part))) < 1.0, "{part} {:?} {:?}", middle(&r.model, part), middle(&game, part));
            assert!(r.model.lods[0].parts[part].skin.iter().all(|h| h.0[0] == bone), "{part}");
        }
    }
}
