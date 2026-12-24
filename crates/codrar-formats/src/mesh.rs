//! Modelos 3D: a malha de um XModel dentro de uma zona ou de um .glb, e o desenho dela numa imagem.
pub mod bones;
mod draw;
pub mod boxes;
mod guess;
pub mod rig;
mod reduce;

use crate::fastfile::Game;
use crate::lang::tr;
use crate::zone::{Spot, Zone};
use crate::*;

pub use bones::{Hold, Joint};
pub use draw::{Look, Mode, Texture, draw};

/// Um modelo, com o eixo Z para cima, como nos jogos.
#[derive(Default)]
pub struct Model {
    pub lods: Vec<Lod>,
    pub materials: Vec<Material>,
    pub bones: usize,
    /// Os ossos, para um modelo que pode ser animado.
    pub skeleton: Vec<Joint>,
    /// O meio e o tamanho a mostrar, quando não são os da malha.
    pub frame: Option<([f32; 3], f32)>,
}

pub struct Lod {
    /// Até que distância o jogo mostra este nível.
    pub distance: f32,
    pub parts: Vec<Part>,
}

/// A parte de um modelo que usa um material.
#[derive(Default)]
pub struct Part {
    pub material: usize,
    pub vertices: Vec<Vertex>,
    pub triangles: Vec<[u16; 3]>,
    /// Os ossos que levam cada vértice. Vazio quando não se sabe.
    pub skin: Vec<Hold>,
}

#[derive(Clone, Copy, Default, Debug, PartialEq)]
pub struct Vertex {
    pub at: [f32; 3],
    pub normal: [f32; 3],
    pub uv: [f32; 2],
}

#[derive(Clone, Default, Debug)]
pub struct Material {
    pub name: String,
    /// A imagem das cores: o nome dela no jogo ou, num .glb, o caminho a partir dele.
    pub image: Option<String>,
    /// A imagem das cores quando ela vem dentro do .glb.
    pub embedded: Option<Vec<u8>>,
    /// A cor do material num .glb, que vale sozinha quando não há imagem.
    pub tint: Option<[u8; 4]>,
    /// Os pixels transparentes da imagem são buracos.
    pub cutout: bool,
    /// Deixa ver o que está atrás, como vidro.
    pub blend: bool,
    /// O pacote só cita o material, que está em outro.
    pub outside: bool,
    /// Num .glb, a imagem do que brilha no escuro.
    pub glow: Option<Vec<u8>>,
    /// Aparece também visto por trás.
    pub both_sides: bool,
    /// Num modelo do jogo, as imagens do relevo e do brilho.
    pub bump: Option<String>,
    pub shine: Option<String>,
}

impl Lod {
    pub fn triangles(&self) -> usize {
        self.parts.iter().map(|p| p.triangles.len()).sum()
    }
    pub fn vertices(&self) -> usize {
        self.parts.iter().map(|p| p.vertices.len()).sum()
    }
}

impl Model {
    /// O modelo de um recurso `xmodel` da zona.
    pub fn from_zone(zone: &Zone, asset: usize) -> Result<Self> {
        let root = zone.root(asset);
        let number = |from: Spot, path: &str| zone.go(from, path).map_or(0, |s| zone.number(s));
        let mut out = Self { lods: vec![], materials: vec![], bones: number(root, "numBones") as usize, skeleton: bones::from_zone(zone, root), frame: None };
        let mut known: Vec<(usize, usize)> = vec![];
        for l in 0..number(root, "numLods").clamp(0, 4) {
            let distance = zone.go(root, &format!("lodInfo[{l}].dist")).map_or(0.0, |s| zone.float(s));
            let first = number(root, &format!("lodInfo[{l}].surfIndex"));
            let mut lod = Lod { distance, parts: vec![] };
            for i in first..first + number(root, &format!("lodInfo[{l}].numsurfs")) {
                let Some(surface) = zone.go(root, &format!("surfs[{i}]")) else { continue };
                let (vertices, triangles) = (number(surface, "vertCount") as usize, number(surface, "triCount") as usize);
                let list = |path: &str, len: usize| zone.go(surface, path).and_then(|s| zone.raw(s, len));
                // Uma malha que o jogo monta na placa de vídeo não está no arquivo.
                let (Some(v), Some(t)) = (list("verts0[0]", vertices * 32), list("triIndices[0]", triangles * 6)) else { continue };
                let material = zone.go(root, &format!("materialHandles[{i}]")).and_then(|s| zone.target(s));
                let material = match material.and_then(|m| known.iter().find(|k| k.0 == m)) {
                    Some(k) => k.1,
                    None => {
                        out.materials.push(material.map_or_else(Material::default, |m| from_material(zone, m)));
                        known.extend(material.map(|m| (m, out.materials.len() - 1)));
                        out.materials.len() - 1
                    }
                };
                let triangles = t.as_chunks::<6>().0.iter().map(|t| [0, 2, 4].map(|o| u16::from_le_bytes([t[o], t[o + 1]])));
                lod.parts.push(Part {
                    material,
                    vertices: v.as_chunks::<32>().0.iter().map(|b| vertex(zone.game, b)).collect(),
                    triangles: triangles.filter(|t| t.iter().all(|&i| usize::from(i) < vertices)).collect(),
                    skin: bones::holds(zone, surface, vertices),
                });
            }
            if !lod.parts.is_empty() {
                out.lods.push(lod);
            }
        }
        if out.lods.is_empty() { bad(tr("Este modelo não tem malha dentro do pacote.", "This model has no mesh inside the package.")) } else { Ok(out) }
    }

    /// Uma amostra de um material: uma bola coberta com ele ou, se ele é de tela, um quadro.
    pub fn sample(zone: &Zone, asset: usize) -> Result<Self> {
        let material = from_material(zone, asset);
        if material.image.is_none() {
            return bad(tr("Este material não tem uma imagem de cores.", "This material has no color image."));
        }
        // Os materiais dos modelos e dos mapas ficam em pastas de duas letras, como mc/ e wc/.
        // Uma marca, como a de um tiro, também fica lá, mas é uma imagem plana.
        let world = material.name.split_once('/').is_some_and(|x| x.0.len() == 2 && !x.1.starts_with("gfx_"));
        let mut part = Part::default();
        let (across, down) = if world { (48, 24) } else { (1, 1) };
        for y in 0..=down {
            for x in 0..=across {
                let (u, v) = (x as f32 / across as f32, y as f32 / down as f32);
                part.vertices.push(if world {
                    let ((sa, ca), (sb, cb)) = ((u * std::f32::consts::TAU).sin_cos(), (v * std::f32::consts::PI).sin_cos());
                    let at = [ca * sb, sa * sb, cb];
                    Vertex { at, normal: at, uv: [u * 2.0, v] }
                } else {
                    Vertex { at: [0.0, u - 0.5, 0.5 - v], normal: [1.0, 0.0, 0.0], uv: [u, v] }
                });
            }
        }
        for y in 0..down {
            for x in 0..across {
                let i = (y * (across + 1) + x) as u16;
                let below = i + across as u16 + 1;
                part.triangles.extend([[i, i + 1, below], [i + 1, below + 1, below]]);
            }
        }
        Ok(Self { lods: vec![Lod { distance: 0.0, parts: vec![part] }], materials: vec![material], ..Default::default() })
    }

    /// Um modelo em glTF binário, como os que a extração grava.
    pub fn from_glb(b: &[u8]) -> Result<Self> {
        gltf(&Gltf::open(b)?)
    }

    /// O menor e o maior canto do modelo.
    pub fn corners(&self) -> [[f32; 3]; 2] {
        let mut b = [[f32::MAX; 3], [f32::MIN; 3]];
        for v in self.lods.first().into_iter().flat_map(|l| &l.parts).flat_map(|p| &p.vertices) {
            for k in 0..3 {
                b[0][k] = b[0][k].min(v.at[k]);
                b[1][k] = b[1][k].max(v.at[k]);
            }
        }
        if b[0][0] > b[1][0] { [[0.0; 3]; 2] } else { b }
    }

    /// O primeiro nível de detalhe num .glb simples, do jeito que a extração grava. `names` são os nomes dos materiais no jogo.
    pub fn to_glb(&self, scale: f32, names: &[String]) -> Vec<u8> {
        let (mut bin, mut views, mut accessors, mut nodes, mut meshes) = (Vec::<u8>::new(), vec![], vec![], vec![], vec![]);
        // Só os materiais em uso: o Linker procura todos os que estão no arquivo.
        let used: Vec<usize> = self.lods.first().into_iter().flat_map(|l| &l.parts).map(|p| p.material).collect::<std::collections::BTreeSet<_>>().into_iter().collect();
        for (i, p) in self.lods.first().into_iter().flat_map(|l| &l.parts).enumerate() {
            let turn = |v: [f32; 3]| [v[0], v[2], -v[1]];
            let at: Vec<[f32; 3]> = p.vertices.iter().map(|v| turn(v.at.map(|x| x * scale))).collect();
            let normal = |v: &Vertex| {
                let n = turn(v.normal);
                let size = n.iter().map(|x| x * x).sum::<f32>().sqrt();
                if size > 1e-12 && size.is_finite() { n.map(|x| x / size) } else { [0.0, 1.0, 0.0] }
            };
            let first = accessors.len();
            let most = |up: bool| [0, 1, 2].map(|k| at.iter().map(|v| v[k]).fold(if up { f32::MIN } else { f32::MAX }, if up { f32::max } else { f32::min }));
            let mut add = |data: Vec<u8>, count: usize, kind: u32, shape: &str, limits: bool| {
                views.push(serde_json::json!({"buffer": 0, "byteOffset": bin.len(), "byteLength": data.len()}));
                let mut a = serde_json::json!({"bufferView": views.len() - 1, "componentType": kind, "count": count, "type": shape});
                if limits {
                    (a["min"], a["max"]) = (serde_json::json!(most(false)), serde_json::json!(most(true)));
                }
                accessors.push(a);
                bin.extend(data);
                bin.resize(bin.len().next_multiple_of(4), 0);
            };
            let n = p.vertices.len();
            add(at.iter().flatten().flat_map(|x| x.to_le_bytes()).collect(), n, 5126, "VEC3", true);
            add(p.vertices.iter().flat_map(normal).flat_map(f32::to_le_bytes).collect(), n, 5126, "VEC3", false);
            add(p.vertices.iter().flat_map(|v| v.uv).flat_map(f32::to_le_bytes).collect(), n, 5126, "VEC2", false);
            add(p.triangles.iter().flatten().flat_map(|x| x.to_le_bytes()).collect(), p.triangles.len() * 3, 5123, "SCALAR", false);
            nodes.push(serde_json::json!({"name": format!("surf{i}"), "mesh": i}));
            meshes.push(serde_json::json!({"primitives": [{"attributes": {"POSITION": first, "NORMAL": first + 1, "TEXCOORD_0": first + 2}, "indices": first + 3, "material": used.iter().position(|&m| m == p.material), "mode": 4}]}));
        }
        let materials: Vec<serde_json::Value> = used.iter().filter_map(|&m| names.get(m)).map(|n| serde_json::json!({"name": n})).collect();
        let doc = serde_json::json!({
            "asset": {"version": "2.0", "generator": "CODRAR"}, "scene": 0, "scenes": [{"nodes": (0..nodes.len()).collect::<Vec<_>>()}],
            "nodes": nodes, "meshes": meshes, "materials": materials, "accessors": accessors, "bufferViews": views, "buffers": [{"byteLength": bin.len()}],
        });
        let mut json = doc.to_string().into_bytes();
        json.resize(json.len().next_multiple_of(4), b' ');
        let mut out = b"glTF".to_vec();
        out.extend([2, 28 + json.len() + bin.len(), json.len()].iter().flat_map(|&n| (n as u32).to_le_bytes()));
        out.extend(b"JSON");
        out.extend(json);
        out.extend((bin.len() as u32).to_le_bytes());
        out.extend(b"BIN\0");
        out.extend(bin);
        out
    }

    /// O centro do modelo e a distância dele até o ponto mais longe.
    pub fn bounds(&self) -> ([f32; 3], f32) {
        if let Some(f) = self.frame {
            return f;
        }
        let points = || self.lods.iter().take(1).flat_map(|l| &l.parts).flat_map(|p| &p.vertices).map(|v| v.at);
        let (mut lo, mut hi) = ([f32::MAX; 3], [f32::MIN; 3]);
        for p in points() {
            for k in 0..3 {
                lo[k] = lo[k].min(p[k]);
                hi[k] = hi[k].max(p[k]);
            }
        }
        if lo[0] > hi[0] {
            return ([0.0; 3], 1.0);
        }
        let c = [0, 1, 2].map(|k| (lo[k] + hi[k]) / 2.0);
        let far = points().map(|p| (0..3).map(|k| (p[k] - c[k]).powi(2)).sum::<f32>()).fold(0.0, f32::max).sqrt();
        (c, far.max(0.01))
    }

    /// Largura, comprimento e altura, em polegadas do jogo.
    pub fn size(&self) -> [f32; 3] {
        let points = || self.lods.iter().take(1).flat_map(|l| &l.parts).flat_map(|p| &p.vertices);
        [0, 1, 2].map(|k| points().map(|v| v.at[k]).fold(f32::MIN, f32::max) - points().map(|v| v.at[k]).fold(f32::MAX, f32::min)).map(|n| n.max(0.0))
    }
}

/// Um vértice de 32 bytes: posição, sinal, cor, textura, normal e tangente.
fn vertex(game: Game, b: &[u8; 32]) -> Vertex {
    let word = |at: usize| u32::from_le_bytes([b[at], b[at + 1], b[at + 2], b[at + 3]]);
    let (low, high) = (half(word(20) as u16), half((word(20) >> 16) as u16));
    let n = word(24);
    let normal = if game == Game::BlackOps2 {
        [0, 10, 20].map(|shift| {
            let v = (n >> shift) & 0x3FF;
            (f32::from_bits((v.wrapping_sub(2 * (v & 0x200))).wrapping_add(0x4040_0000)) - 3.0) * 8208.031
        })
    } else {
        let scale = ((n >> 24) as f32 + 192.0) / 32385.0;
        [0, 8, 16].map(|shift| (((n >> shift) & 0xFF) as f32 - 127.0) * scale)
    };
    Vertex {
        at: [0, 4, 8].map(|o| f32::from_bits(word(o))),
        normal,
        uv: if game == Game::BlackOps2 { [low, high] } else { [high, low] },
    }
}

/// Número de 16 bits com vírgula.
fn half(h: u16) -> f32 {
    let (sign, exp, frac) = (u32::from(h >> 15) << 31, u32::from(h >> 10 & 0x1F), u32::from(h & 0x3FF));
    match exp {
        0 => f32::from_bits(sign | 0x3F80_0000) * frac as f32 / 16_777_216.0,
        31 => 0.0,
        _ => f32::from_bits(sign | (exp + 112) << 23 | frac << 13),
    }
}

/// Todos os materiais que estão inteiros num pacote.
pub fn materials(zone: &Zone) -> Vec<Material> {
    zone.assets.iter().enumerate().filter(|a| a.1.kind == "material" && !a.1.reference).map(|(i, _)| from_material(zone, i)).collect()
}

/// Significado de uma imagem no material: as cores são o 2, e no BO2 também do 11 em diante.
const COLOR: i64 = 2;
const BUMP: i64 = 5;
const SHINE: i64 = 8;

fn from_material(zone: &Zone, asset: usize) -> Material {
    let root = zone.root(asset);
    let number = |path: &str| zone.go(root, path).map_or(0, |s| zone.number(s));
    let a = &zone.assets[asset];
    let mut out = Material { name: a.name.trim_start_matches(',').to_owned(), outside: a.reference, ..Default::default() };
    if out.outside {
        return out;
    }
    let field = if zone.game == Game::BlackOps2 { "image" } else { "u.image" };
    let mut colors: Vec<([u8; 2], String)> = vec![];
    for i in 0..number("textureCount") {
        let kind = number(&format!("textureTable[{i}].semantic"));
        if kind == BUMP || kind == SHINE {
            let image = zone.go(root, &format!("textureTable[{i}].{field}")).and_then(|s| zone.target(s)).map(|k| zone.assets[k].name.trim_start_matches(',').to_owned());
            // Uma imagem com $ é lisa: não diz nada. As outras do mesmo tipo são detalhes e máscaras: vale a normalMap ou a specularMap.
            let letter = |n: &str| (number(&format!("textureTable[{i}].{n}")) as u8).to_ascii_lowercase();
            let main = letter("nameEnd") == b'p' && [b'n', b's'].contains(&letter("nameStart"));
            let place = if kind == BUMP { &mut out.bump } else { &mut out.shine };
            if let Some(n) = image.filter(|n| (main || place.is_none()) && !n.starts_with('$')) {
                *place = Some(n);
            }
        } else if kind == COLOR {
            let letters = ["nameStart", "nameEnd"].map(|n| (number(&format!("textureTable[{i}].{n}")) as u8).to_ascii_lowercase());
            let image = zone.go(root, &format!("textureTable[{i}].{field}")).and_then(|s| zone.target(s));
            colors.extend(image.map(|k| (letters, zone.assets[k].name.trim_start_matches(',').to_owned())));
        }
    }
    // Com várias imagens de cor, a principal se chama colorMap ou Diffuse_Map. As outras são máscaras e detalhes.
    let rank = |c: &([u8; 2], String)| match &c.0 {
        b"cp" => 0,
        b"dp" => 1,
        _ if c.1.ends_with("_c") => 2,
        b"rk" => 4,
        _ => 3,
    };
    // Uma imagem com $ é uma cor só, feita pelo jogo: vale se não houver outra.
    if colors.iter().any(|c| !c.1.starts_with('$')) {
        colors.retain(|c| !c.1.starts_with('$'));
    }
    out.image = colors.iter().min_by_key(|c| rank(c)).map(|c| c.1.clone());
    let states = number("stateBitsCount");
    let bits = |i: i64, name: &str| number(&format!("stateBitsTable[{i}].loadBits.structured.{name}"));
    let shown: Vec<i64> = (0..states).filter(|&i| bits(i, "colorWriteRgb") == 1).collect();
    out.cutout = shown.iter().any(|&i| bits(i, "alphaTestDisabled") == 0);
    // Alguns materiais transparentes também têm um passo opaco, para outros usos: neles, o nome da técnica é que diz.
    let set = zone.go(root, "techniqueSet").and_then(|s| zone.target(s)).is_some_and(|k| zone.assets[k].name.contains("_b0c0"));
    out.blend = set || !shown.is_empty() && !shown.iter().any(|&i| bits(i, "dstBlendRgb") <= 1);
    // Numa fumaça, o corte só tira o que já não se vê: quem manda é a transparência.
    out.cutout &= !out.blend;
    out
}

pub type Matrix = [[f32; 4]; 4];

pub fn multiply(a: &Matrix, b: &Matrix) -> Matrix {
    std::array::from_fn(|c| std::array::from_fn(|r| (0..4).map(|k| a[k][r] * b[c][k]).sum()))
}

/// O lugar de um nó do glTF, por colunas.
pub(crate) fn matrix(node: &serde_json::Value) -> Matrix {
    let list = |key: &str| node[key].as_array().map(|a| a.iter().map(|v| v.as_f64().unwrap_or(0.0) as f32).collect::<Vec<_>>());
    if let Some(m) = list("matrix").filter(|m| m.len() == 16) {
        return std::array::from_fn(|c| std::array::from_fn(|r| m[c * 4 + r]));
    }
    let t = list("translation").filter(|t| t.len() == 3).unwrap_or(vec![0.0; 3]);
    let q = list("rotation").filter(|t| t.len() == 4).unwrap_or(vec![0.0, 0.0, 0.0, 1.0]);
    let s = list("scale").filter(|t| t.len() == 3).unwrap_or(vec![1.0; 3]);
    let m = place([q[0], q[1], q[2], q[3]], [t[0], t[1], t[2]]);
    std::array::from_fn(|c| if c == 3 { m[3] } else { m[c].map(|x| x * s[c]) })
}

/// O lugar de um osso, a partir do giro e da posição dele.
pub fn place(q: [f32; 4], t: [f32; 3]) -> Matrix {
    let [x, y, z, w] = q;
    [
        [1.0 - 2.0 * (y * y + z * z), 2.0 * (x * y + z * w), 2.0 * (x * z - y * w), 0.0],
        [2.0 * (x * y - z * w), 1.0 - 2.0 * (x * x + z * z), 2.0 * (y * z + x * w), 0.0],
        [2.0 * (x * z + y * w), 2.0 * (y * z - x * w), 1.0 - 2.0 * (x * x + y * y), 0.0],
        [t[0], t[1], t[2], 1.0],
    ]
}

/// Um .glb aberto: a descrição e os dados.
pub(crate) struct Gltf<'a> {
    pub doc: serde_json::Value,
    bin: &'a [u8],
}

pub(crate) fn index(v: &serde_json::Value) -> Option<usize> {
    v.as_u64().map(|n| n as usize)
}

impl<'a> Gltf<'a> {
    pub fn open(b: &'a [u8]) -> Result<Self> {
        ensure(b.starts_with(b"glTF"), tr("Não é um arquivo .glb", "Not a .glb file"))?;
        let (mut at, mut json, mut bin) = (12, None, &[][..]);
        while at + 8 <= b.len() {
            let (len, kind) = (u32le(b, at)? as usize, u32le(b, at + 4)?);
            let data = slice(b, at + 8, len)?;
            match kind {
                0x4E4F_534A => json = Some(data),
                0x004E_4942 => bin = data,
                _ => {}
            }
            at += 8 + len.next_multiple_of(4);
        }
        let doc = json.and_then(|j| serde_json::from_slice(j).ok()).ok_or_else(|| Error::Invalid(tr("Arquivo .glb inválido", "Invalid .glb file").into()))?;
        Ok(Self { doc, bin })
    }

    pub fn list(&self, key: &str) -> &[serde_json::Value] {
        self.doc[key].as_array().map_or(&[], Vec::as_slice)
    }

    fn view(&self, i: usize) -> Option<(&'a [u8], usize)> {
        let v = &self.doc["bufferViews"][i];
        let at = index(&v["byteOffset"]).unwrap_or(0);
        Some((self.bin.get(at..at.checked_add(index(&v["byteLength"])?)?)?, index(&v["byteStride"]).unwrap_or(0)))
    }

    /// Os números de um acessor, em grupos de `n`.
    pub fn read(&self, i: usize, n: usize) -> Option<Vec<f32>> {
        let a = &self.doc["accessors"][i];
        let (data, stride) = self.view(index(&a["bufferView"])?)?;
        let kind = index(&a["componentType"])?;
        let size = match kind {
            5120 | 5121 => 1,
            5122 | 5123 => 2,
            _ => 4,
        };
        let stride = if stride == 0 { size * n } else { stride };
        let from = index(&a["byteOffset"]).unwrap_or(0);
        let count = index(&a["count"])?;
        let mut out = Vec::with_capacity((count * n).min(self.bin.len()));
        for k in 0..count {
            for c in 0..n {
                let b = data.get(from + k * stride + c * size..)?.get(..size)?;
                out.push(match kind {
                    5120 => f32::from(b[0] as i8) / 127.0,
                    5121 => f32::from(b[0]) / if n == 1 { 1.0 } else { 255.0 },
                    5122 => f32::from(i16::from_le_bytes([b[0], b[1]])) / 32767.0,
                    5123 => f32::from(u16::from_le_bytes([b[0], b[1]])) / if n == 1 { 1.0 } else { 65535.0 },
                    5125 => u32::from_le_bytes([b[0], b[1], b[2], b[3]]) as f32,
                    _ => f32::from_le_bytes([b[0], b[1], b[2], b[3]]),
                });
            }
        }
        Some(out)
    }

    /// Os nós que cada nó tem embaixo.
    pub fn children(&self) -> Vec<Vec<usize>> {
        self.list("nodes").iter().map(|n| n["children"].as_array().map_or(vec![], |c| c.iter().filter_map(index).collect())).collect()
    }

    /// Os nós que são ossos, os de cima antes, cada um com o caminho de nós até o osso de cima.
    pub fn joints(&self) -> Vec<Chain> {
        let all: std::collections::HashSet<usize> = self.list("skins").iter().flat_map(|s| s["joints"].as_array().into_iter().flatten().filter_map(index)).collect();
        let children = self.children();
        let inner: std::collections::HashSet<usize> = children.iter().flatten().copied().collect();
        let mut out: Vec<Chain> = vec![];
        let mut todo: Vec<(usize, Option<usize>, Vec<usize>, usize)> = (0..children.len()).rev().filter(|i| !inner.contains(i)).map(|i| (i, None, vec![], 0)).collect();
        while let Some((i, mut above, mut path, depth)) = todo.pop() {
            if i >= children.len() || depth > 200 || out.len() >= 1024 {
                continue;
            }
            path.push(i);
            if all.contains(&i) {
                out.push(Chain { node: i, above, path: std::mem::take(&mut path) });
                above = Some(out.len() - 1);
            }
            todo.extend(children[i].iter().rev().map(|&c| (c, above, path.clone(), depth + 1)));
        }
        out
    }
}

pub(crate) struct Chain {
    pub node: usize,
    pub above: Option<usize>,
    /// Do primeiro nó abaixo do osso de cima até este.
    pub path: Vec<usize>,
}

/// O glTF tem o Y para cima, e os jogos o Z.
pub(crate) const UPRIGHT: Matrix = [[1.0, 0.0, 0.0, 0.0], [0.0, 0.0, 1.0, 0.0], [0.0, -1.0, 0.0, 0.0], [0.0, 0.0, 0.0, 1.0]];

fn gltf(file: &Gltf) -> Result<Model> {
    let doc = &file.doc;
    let view = |i: usize| file.view(i);
    let read = |i: usize, n: usize| file.read(i, n);
    let list = |key: &str| doc[key].as_array().map_or(&[][..], Vec::as_slice);
    let mut materials: Vec<Material> = list("materials")
        .iter()
        .map(|m| {
            let texture = index(&m["pbrMetallicRoughness"]["baseColorTexture"]["index"]);
            let image = texture.and_then(|t| index(&doc["textures"][t]["source"])).map(|i| &doc["images"][i]);
            let name = m["name"].as_str().unwrap_or_default();
            Material {
                name: name.to_owned(),
                image: image.and_then(|i| i["uri"].as_str()).map(str::to_owned),
                embedded: image.and_then(|i| index(&i["bufferView"])).and_then(view).map(|v| v.0.to_vec()),
                tint: m["pbrMetallicRoughness"]["baseColorFactor"].as_array().map(|c| {
                    let part = |i: usize| c.get(i).and_then(|v| v.as_f64()).unwrap_or(1.0).clamp(0.0, 1.0);
                    // O glTF guarda a cor em luz, e uma imagem guarda como a tela mostra.
                    std::array::from_fn(|i| (if i == 3 { part(i) } else { part(i).powf(1.0 / 2.2) } * 255.0).round() as u8)
                }),
                cutout: m["alphaMode"] == "MASK",
                blend: m["alphaMode"] == "BLEND",
                outside: false,
                glow: index(&m["emissiveTexture"]["index"]).and_then(|t| index(&doc["textures"][t]["source"])).and_then(|i| index(&doc["images"][i]["bufferView"])).and_then(view).map(|v| v.0.to_vec()),
                both_sides: m["doubleSided"] == true,
                bump: None,
                shine: None,
            }
        })
        .collect();
    // Um material pode usar só um pedaço da imagem, ou uma imagem deslocada.
    let places: Vec<Option<[f32; 5]>> = list("materials")
        .iter()
        .map(|m| {
            let t = &m["pbrMetallicRoughness"]["baseColorTexture"]["extensions"]["KHR_texture_transform"];
            let n = |v: &serde_json::Value, or: f64| v.as_f64().unwrap_or(or) as f32;
            t.is_object().then(|| [n(&t["offset"][0], 0.0), n(&t["offset"][1], 0.0), n(&t["scale"][0], 1.0), n(&t["scale"][1], 1.0), n(&t["rotation"], 0.0)])
        })
        .collect();
    let plain = materials.len();
    let mut lod = Lod { distance: 0.0, parts: vec![] };
    let nodes = list("nodes");
    let children: Vec<Vec<usize>> = nodes.iter().map(|n| n["children"].as_array().map_or(vec![], |c| c.iter().filter_map(index).collect())).collect();
    let inner: std::collections::HashSet<usize> = children.iter().flatten().copied().collect();
    let one: Matrix = std::array::from_fn(|c| std::array::from_fn(|r| f32::from(u8::from(c == r))));
    let mut walk: Vec<(usize, Matrix, usize)> = (0..nodes.len()).filter(|i| !inner.contains(i)).map(|i| (i, one, 0)).collect();
    // Junto vai o osso que leva o nó, para uma malha presa inteira num osso.
    let mut todo: Vec<(usize, Matrix, usize, Option<usize>)> = walk.iter().map(|w| (w.0, w.1, w.2, None)).collect();
    // O lugar de cada nó, para os ossos.
    let mut places_of = vec![one; nodes.len()];
    while let Some((i, above, depth)) = walk.pop() {
        let Some(node) = nodes.get(i).filter(|_| depth < 200) else { continue };
        places_of[i] = multiply(&above, &matrix(node));
        walk.extend(children[i].iter().map(|&c| (c, places_of[i], depth + 1)));
    }
    // Quanto cada osso saiu do lugar em que a malha foi presa a ele.
    let skins: Vec<Vec<Matrix>> = list("skins")
        .iter()
        .map(|s| {
            let Some(bind) = index(&s["inverseBindMatrices"]).and_then(|a| read(a, 16)) else { return vec![] };
            let joints = s["joints"].as_array().map_or(&[][..], Vec::as_slice);
            joints.iter().zip(bind.as_chunks::<16>().0).map(|(j, b)| multiply(index(j).and_then(|j| places_of.get(j)).unwrap_or(&one), &std::array::from_fn(|c| std::array::from_fn(|r| b[c * 4 + r])))).collect()
        })
        .collect();
    let chains = file.joints();
    let mut skeleton: Vec<Joint> = vec![];
    // Os jogos guardam o número do osso num byte.
    if chains.len() <= 256 {
        for c in &chains {
            let start = if c.above.is_none() { UPRIGHT } else { one };
            let local = c.path.iter().fold(start, |m, &n| multiply(&m, &matrix(&nodes[n])));
            let name = nodes[c.node]["name"].as_str().unwrap_or_default().to_owned();
            skeleton.push(Joint { name, above: c.above, turn: bones::turn_of(&local), at: [local[3][0], local[3][1], local[3][2]], back: one, held: false });
        }
        for (j, c) in skeleton.iter_mut().zip(&chains) {
            j.back = bones::inverse(&multiply(&UPRIGHT, &places_of[c.node]));
        }
    }
    let bone_of: std::collections::HashMap<usize, usize> = chains.iter().enumerate().map(|(k, c)| (c.node, k)).collect();
    while let Some((i, above, depth, bone)) = todo.pop() {
        let Some(node) = nodes.get(i).filter(|_| depth < 200) else { continue };
        let here = multiply(&above, &matrix(node));
        let bone = bone_of.get(&i).copied().or(bone);
        todo.extend(children[i].iter().map(|&c| (c, here, depth + 1, bone)));
        let Some(mesh) = index(&node["mesh"]) else { continue };
        // Numa malha com esqueleto, só os ossos dizem o lugar.
        let skin = index(&node["skin"]).and_then(|s| skins.get(s)).filter(|s| !s.is_empty());
        let m = if node["skin"].is_null() { here } else { one };
        for p in doc["meshes"][mesh]["primitives"].as_array().into_iter().flatten().filter(|p| index(&p["mode"]).unwrap_or(4) == 4) {
            let of = |name: &str, n: usize| index(&p["attributes"][name]).and_then(|a| read(a, n));
            let Some(at) = of("POSITION", 3) else { continue };
            let (normal, uv) = (of("NORMAL", 3).unwrap_or_default(), of("TEXCOORD_0", 2).unwrap_or_default());
            // Os ossos vêm em números inteiros, que `read` divide pelo maior valor.
            let whole = |name: &str| index(&p["attributes"][name]).is_some_and(|a| doc["accessors"][a]["componentType"] == 5121);
            let (joints, weights) = match skin {
                Some(_) => (of("JOINTS_0", 4).unwrap_or_default(), of("WEIGHTS_0", 4).unwrap_or_default()),
                None => Default::default(),
            };
            let most = if whole("JOINTS_0") { 255.0 } else { 65535.0 };
            let pose = |k: usize| -> Matrix {
                let (Some(skin), Some(j), Some(w)) = (skin, joints.get(k * 4..k * 4 + 4), weights.get(k * 4..k * 4 + 4)) else { return m };
                let total: f32 = w.iter().sum();
                if total <= 0.0 {
                    return m;
                }
                let bones: [&Matrix; 4] = std::array::from_fn(|n| skin.get((j[n] * most).round() as usize).unwrap_or(&one));
                std::array::from_fn(|c| std::array::from_fn(|r| (0..4).map(|n| bones[n][c][r] * w[n]).sum::<f32>() / total))
            };
            let turn = |m: &Matrix, v: &[f32], w: f32| {
                let r: [f32; 3] = std::array::from_fn(|r| m[0][r] * v[0] + m[1][r] * v[1] + m[2][r] * v[2] + m[3][r] * w);
                // O glTF tem o Y para cima.
                [r[0], -r[2], r[1]]
            };
            let mut vertices: Vec<Vertex> = at
                .chunks_exact(3)
                .enumerate()
                .map(|(k, v)| {
                    let m = pose(k);
                    Vertex {
                        at: turn(&m, v, 1.0),
                        normal: normal.get(k * 3..k * 3 + 3).map_or([0.0; 3], |n| turn(&m, n, 0.0)),
                        uv: uv.get(k * 2..k * 2 + 2).map_or([0.0; 2], |t| [t[0], t[1]]),
                    }
                })
                .collect();
            let order: Vec<usize> = match index(&p["indices"]) {
                Some(a) => read(a, 1).unwrap_or_default().into_iter().map(|v| v as usize).collect(),
                None => (0..vertices.len()).collect(),
            };
            if normal.is_empty() {
                smooth(&mut vertices, &order);
            }
            let material = index(&p["material"]).filter(|&m| m < plain).unwrap_or_else(|| {
                materials.push(Material::default());
                materials.len() - 1
            });
            if let Some(Some([x, y, w, h, turn])) = places.get(material) {
                let (s, c) = turn.sin_cos();
                for v in &mut vertices {
                    let [a, b] = [v.uv[0] * w, v.uv[1] * h];
                    v.uv = [c * a + s * b + x, c * b - s * a + y];
                }
            }
            let own: Vec<usize> = doc["skins"][index(&node["skin"]).unwrap_or(usize::MAX)]["joints"].as_array().map_or(vec![], |j| j.iter().map(|n| chains.iter().position(|c| Some(c.node) == index(n)).unwrap_or(0)).collect());
            let hold = |k: usize| -> Hold {
                let (Some(j), Some(w)) = (joints.get(k * 4..k * 4 + 4), weights.get(k * 4..k * 4 + 4)) else { return Default::default() };
                let total = w.iter().sum::<f32>().max(1e-6);
                (std::array::from_fn(|n| own.get((j[n] * most).round() as usize).map_or(0, |&b| b.min(255) as u8)), std::array::from_fn(|n| w[n] / total))
            };
            let skin: Vec<Hold> = match bone {
                _ if skeleton.is_empty() => vec![],
                _ if !joints.is_empty() => (0..vertices.len()).map(hold).collect(),
                Some(b) => vec![([b.min(255) as u8, 0, 0, 0], [1.0, 0.0, 0.0, 0.0]); vertices.len()],
                None => vec![],
            };
            split(&mut lod.parts, material, &vertices, &skin, &order);
        }
    }
    if lod.parts.is_empty() {
        return bad(tr("O arquivo não tem uma malha que dê para mostrar.", "The file has no mesh that can be shown."));
    }
    Ok(Model { lods: vec![lod], materials, bones: doc["skins"][0]["joints"].as_array().map_or(0, Vec::len), skeleton, ..Default::default() })
}

/// Dá a cada vértice a direção média dos triângulos dele, para um arquivo que não a traz.
fn smooth(vertices: &mut [Vertex], order: &[usize]) {
    let n = vertices.len();
    for t in order.as_chunks::<3>().0.iter().filter(|t| t.iter().all(|&i| i < n)) {
        let [a, b, c] = t.map(|i| vertices[i].at);
        let (u, v) = ([0, 1, 2].map(|k| b[k] - a[k]), [0, 1, 2].map(|k| c[k] - a[k]));
        for &i in t {
            for k in 0..3 {
                vertices[i].normal[k] += u[(k + 1) % 3] * v[(k + 2) % 3] - u[(k + 2) % 3] * v[(k + 1) % 3];
            }
        }
    }
}

/// Reparte uma malha em partes de até 65535 vértices e 65535 triângulos, que é o limite dos jogos.
fn split(parts: &mut Vec<Part>, material: usize, vertices: &[Vertex], skin: &[Hold], order: &[usize]) {
    let empty = || Part { material, ..Default::default() };
    let (mut part, mut at) = (empty(), std::collections::HashMap::new());
    for t in order.as_chunks::<3>().0.iter().filter(|t| t.iter().all(|&i| i < vertices.len())) {
        if part.vertices.len() + 3 > usize::from(u16::MAX) || part.triangles.len() == usize::from(u16::MAX) {
            parts.push(std::mem::replace(&mut part, empty()));
            at.clear();
        }
        let t = t.map(|i| {
            *at.entry(i).or_insert_with(|| {
                part.vertices.push(vertices[i]);
                part.skin.extend(skin.get(i));
                (part.vertices.len() - 1) as u16
            })
        });
        part.triangles.push(t);
    }
    if !part.triangles.is_empty() {
        parts.push(part);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::image::Image;

    /// Um quadrado de lado 2, de pé no glTF, com uma imagem citada pelo nome.
    fn square() -> Vec<u8> {
        let mut bin: Vec<u8> = [[-1f32, -1.0, 0.0], [1.0, -1.0, 0.0], [1.0, 1.0, 0.0], [-1.0, 1.0, 0.0]].iter().flatten().flat_map(|v| v.to_le_bytes()).collect();
        bin.extend([[0f32, 1.0], [1.0, 1.0], [1.0, 0.0], [0.0, 0.0]].iter().flatten().flat_map(|v| v.to_le_bytes()));
        bin.extend([0u16, 1, 2, 0, 2, 3].iter().flat_map(|v| v.to_le_bytes()));
        let doc = serde_json::json!({
            "asset": {"version": "2.0"},
            "nodes": [{"children": [1], "translation": [0, 5, 0]}, {"mesh": 0, "scale": [2, 1, 1]}],
            "meshes": [{"primitives": [{"attributes": {"POSITION": 0, "TEXCOORD_0": 1}, "indices": 2, "material": 0}]}],
            "materials": [{"name": "pano", "alphaMode": "MASK", "pbrMetallicRoughness": {"baseColorTexture": {"index": 0}}}],
            "textures": [{"source": 0}],
            "images": [{"uri": "../images/pano.dds"}],
            "bufferViews": [{"buffer": 0, "byteLength": 48}, {"buffer": 0, "byteOffset": 48, "byteLength": 32}, {"buffer": 0, "byteOffset": 80, "byteLength": 12}],
            "accessors": [
                {"bufferView": 0, "componentType": 5126, "count": 4, "type": "VEC3"},
                {"bufferView": 1, "componentType": 5126, "count": 4, "type": "VEC2"},
                {"bufferView": 2, "componentType": 5123, "count": 6, "type": "SCALAR"},
            ],
        });
        let mut json = doc.to_string().into_bytes();
        json.resize(json.len().next_multiple_of(4), b' ');
        let mut out = b"glTF".to_vec();
        out.extend([2, (28 + json.len() + bin.len()) as u32, json.len() as u32].iter().flat_map(|n: &u32| n.to_le_bytes()));
        out.extend(b"JSON");
        out.extend(json);
        out.extend((bin.len() as u32).to_le_bytes());
        out.extend(b"BIN\0");
        out.extend(bin);
        out
    }

    /// O osso levanta a malha 3, e o lugar do nó dela não conta.
    #[test]
    fn segue_a_pose_do_esqueleto() {
        let glb = square();
        let long = u32::from_le_bytes(glb[12..16].try_into().unwrap()) as usize;
        let mut doc: serde_json::Value = serde_json::from_slice(&glb[20..20 + long]).unwrap();
        let mut bin = glb[28 + long..].to_vec();
        bin.extend([1u8, 0, 0, 0].repeat(4));
        bin.extend([1f32, 0.0, 0.0, 0.0].repeat(4).iter().flat_map(|v| v.to_le_bytes()));
        let one: [f32; 16] = std::array::from_fn(|i| f32::from(u8::from(i % 5 == 0)));
        bin.extend([one, one].iter().flatten().flat_map(|v| v.to_le_bytes()));
        for (at, size) in [(92, 16), (108, 64), (172, 128)] {
            doc["bufferViews"].as_array_mut().unwrap().push(serde_json::json!({"buffer": 0, "byteOffset": at, "byteLength": size}));
        }
        for (view, kind, count, of) in [(3, 5121, 4, "VEC4"), (4, 5126, 4, "VEC4"), (5, 5126, 2, "MAT4")] {
            doc["accessors"].as_array_mut().unwrap().push(serde_json::json!({"bufferView": view, "componentType": kind, "count": count, "type": of}));
        }
        doc["nodes"][1]["skin"] = 0.into();
        doc["nodes"].as_array_mut().unwrap().extend([serde_json::json!({}), serde_json::json!({"translation": [0, 3, 0]})]);
        doc["skins"] = serde_json::json!([{"joints": [2, 3], "inverseBindMatrices": 5}]);
        doc["meshes"][0]["primitives"][0]["attributes"]["JOINTS_0"] = 3.into();
        doc["meshes"][0]["primitives"][0]["attributes"]["WEIGHTS_0"] = 4.into();
        let m = gltf(&Gltf { doc, bin: &bin }).unwrap();
        assert_eq!((m.corners(), m.bones), ([[-1.0, 0.0, 2.0], [1.0, 0.0, 4.0]], 2));
        // Os ossos parados não mudam nada, e um osso que sobe leva a malha.
        let mut places = m.places(None, false);
        let up = |m: &Model| m.corners().map(|c| c.map(|x| (x * 1000.0).round() / 1000.0));
        assert_eq!(up(&m.posed(0, &places, None)), m.corners());
        places[1][3][2] += 5.0;
        assert_eq!(up(&m.posed(0, &places, None)), [[-1.0, 0.0, 7.0], [1.0, 0.0, 9.0]]);
    }

    #[test]
    fn le_um_glb_e_desenha() {
        let glb = square();
        let m = Model::from_glb(&glb).unwrap();
        assert_eq!((m.lods[0].triangles(), m.lods[0].vertices(), m.bones), (2, 4, 0));
        assert_eq!((m.materials[0].image.as_deref(), m.materials[0].cutout), (Some("../images/pano.dds"), true));
        // O nó de cima levanta o quadrado, o de baixo o alarga, e o Y do glTF vira o Z do jogo.
        assert_eq!((m.size(), m.bounds().0), ([4.0, 0.0, 2.0], [0.0, 0.0, 5.0]));

        // Gravado de novo, com outro tamanho e outro nome de material, é o mesmo desenho.
        let again = Model::from_glb(&m.to_glb(2.0, &["mc/mtl_pano".into()])).unwrap();
        // As normais saem com comprimento 1, como o formato pede.
        let unit = |n: [f32; 3]| n.map(|x| x / n.iter().map(|x| x * x).sum::<f32>().sqrt());
        let shape = |m: &Model, k: f32| m.lods[0].parts.iter().map(|p| (p.vertices.iter().map(|v| (v.at.map(|x| x * k), unit(v.normal), v.uv)).collect::<Vec<_>>(), p.triangles.clone())).collect::<Vec<_>>();
        assert_eq!(shape(&again, 1.0), shape(&m, 2.0));
        assert_eq!((again.materials[0].name.as_str(), again.corners()), ("mc/mtl_pano", [[-4.0, 0.0, 8.0], [4.0, 0.0, 12.0]]));

        // Metade da imagem é vermelha e metade é transparente.
        let image = Image { width: 2, height: 1, rgba: vec![255, 0, 0, 255, 0, 0, 0, 0], label: String::new() };
        let front = Look { yaw: -std::f32::consts::FRAC_PI_2, pitch: 0.0, ..Default::default() };
        let px = |textures: &[Option<Texture>], look: Look, x: usize, y: usize| draw(&m, textures, &look, 100, 100)[(y * 100 + x) * 4..][..4].to_vec();
        let all = [Some(Texture::new(&image))];
        let red = px(&all, front, 28, 50);
        assert!(red[0] > 150 && red[1] == 0 && red[3] == 255, "{red:?}");
        assert_eq!((px(&all, front, 72, 50), px(&all, front, 50, 2)), (vec![0; 4], vec![0; 4]));
        // Sem as cores, a parte transparente aparece.
        assert_eq!(px(&all, Look { mode: Mode::Solid, ..front }, 72, 50)[3], 255);
        assert_eq!(px(&[None], front, 72, 50)[3], 255);

        // Um arquivo cortado ou com números impossíveis não derruba o programa.
        for n in 0..glb.len() {
            let _ = Model::from_glb(&glb[..n]);
        }
        let text = String::from_utf8_lossy(&glb).into_owned();
        for (from, to) in [("\"count\":4", "\"count\":9"), ("\"children\":[1]", "\"children\":[0]"), ("\"byteOffset\":80", "\"byteOffset\":99")] {
            assert!(text.contains(from), "{from}");
            let at = glb.windows(from.len()).position(|w| w == from.as_bytes()).unwrap();
            let mut bad = glb.clone();
            bad[at..at + to.len()].copy_from_slice(to.as_bytes());
            let _ = Model::from_glb(&bad);
        }
    }
}
