//! Animações num .glb, junto com o modelo e o esqueleto, para mudar num programa como o Blender.
use super::*;
use crate::mesh::bones::{inverse, turn_of};
use crate::mesh::{Gltf, Lod, Material, Model, Part, UPRIGHT, index, matrix, multiply, place};
use serde_json::{Value, json};
use std::collections::HashMap;

/// Os dados de um .glb em construção.
#[derive(Default)]
struct Bin {
    data: Vec<u8>,
    views: Vec<Value>,
    accessors: Vec<Value>,
}

impl Bin {
    fn bytes(&mut self, data: &[u8]) -> usize {
        self.views.push(json!({"buffer": 0, "byteOffset": self.data.len(), "byteLength": data.len()}));
        self.data.extend(data);
        self.data.resize(self.data.len().next_multiple_of(4), 0);
        self.views.len() - 1
    }

    fn floats<const N: usize>(&mut self, list: &[[f32; N]], limits: bool) -> usize {
        let view = self.bytes(&list.iter().flatten().flat_map(|x| x.to_le_bytes()).collect::<Vec<_>>());
        let shape = ["", "SCALAR", "VEC2", "VEC3", "VEC4"].get(N).unwrap_or(&"MAT4");
        let mut a = json!({"bufferView": view, "componentType": 5126, "count": list.len(), "type": shape});
        if limits {
            a["min"] = json!((0..N).map(|k| list.iter().map(|v| v[k]).fold(f32::MAX, f32::min)).collect::<Vec<_>>());
            a["max"] = json!((0..N).map(|k| list.iter().map(|v| v[k]).fold(f32::MIN, f32::max)).collect::<Vec<_>>());
        }
        self.accessors.push(a);
        self.accessors.len() - 1
    }
}

impl Model {
    /// Um nível do modelo com o esqueleto, só com os materiais em uso. `names` são os nomes deles no jogo.
    pub fn to_skinned_glb(&self, lod: usize, names: &[String]) -> Vec<u8> {
        let parts = &self.lods[lod].parts;
        let used: std::collections::BTreeSet<usize> = parts.iter().map(|p| p.material).collect();
        let place = |m: usize| used.iter().position(|&u| u == m).unwrap_or(0);
        let parts = parts.iter().map(|p| Part { material: place(p.material), vertices: p.vertices.clone(), triangles: p.triangles.clone(), skin: p.skin.clone() }).collect();
        let materials = used.iter().map(|&m| Material { name: names[m].clone(), ..Default::default() }).collect();
        Model { lods: vec![Lod { distance: 0.0, parts }], materials, bones: self.bones, skeleton: self.skeleton.clone(), frame: None }.write_glb(None, &[], true)
    }

    /// O primeiro nível do modelo com o esqueleto e, se houver, uma animação. `pictures` são as imagens das cores em PNG, na ordem dos materiais.
    pub fn to_animated_glb(&self, anim: Option<(&str, &Anim)>, pictures: &[Option<Vec<u8>>]) -> Vec<u8> {
        self.write_glb(anim, pictures, false)
    }

    /// O Linker só olha os ossos: com `bare`, são os de cima que põem o Z para cima, e não um nó à parte.
    fn write_glb(&self, anim: Option<(&str, &Anim)>, pictures: &[Option<Vec<u8>>], bare: bool) -> Vec<u8> {
        let mut bin = Bin::default();
        let rest = self.places(None, false);
        let still = self.posed(0, &rest, None);
        let turn = |v: [f32; 3]| [v[0], v[2], -v[1]];
        let bones = self.skeleton.len();

        // O nó 0 põe o Z para cima, e os ossos vêm logo depois dele.
        let mut nodes = vec![json!({"name": "modelo", "rotation": [-std::f32::consts::FRAC_1_SQRT_2, 0.0, 0.0, std::f32::consts::FRAC_1_SQRT_2]})];
        let path = anim.and_then(|a| a.1.path.as_ref());
        let first = nodes.len();
        let mut locals = Vec::with_capacity(bones);
        for (i, j) in self.skeleton.iter().enumerate() {
            let m = match j.above {
                Some(a) => multiply(&inverse(&rest[a]), &rest[i]),
                None if bare => multiply(&inverse(&UPRIGHT), &rest[i]),
                None => rest[i],
            };
            let local = (turn_of(&m), [m[3][0], m[3][1], m[3][2]]);
            let below: Vec<usize> = (0..bones).filter(|&k| self.skeleton[k].above == Some(i)).map(|k| k + first).collect();
            let name = if j.name.is_empty() { format!("preso_{i}") } else { j.name.clone() };
            let mut n = json!({"name": name, "rotation": local.0, "translation": local.1});
            if !below.is_empty() {
                n["children"] = json!(below);
            }
            nodes.push(n);
            locals.push(local);
        }
        let mut roots: Vec<usize> = (0..bones).filter(|&k| self.skeleton[k].above.is_none()).map(|k| k + first).collect();
        let mut joints: Vec<usize> = (first..first + bones).collect();
        let mut back: Vec<[f32; 16]> = rest.iter().map(|r| multiply(&inverse(r), &UPRIGHT)).map(|m| std::array::from_fn(|i| m[i / 4][i % 4])).collect();
        if path.is_some() {
            nodes.push(json!({"name": ROOT, "children": roots}));
            roots = vec![nodes.len() - 1];
            joints.push(nodes.len() - 1);
            back.push(std::array::from_fn(|i| UPRIGHT[i / 4][i % 4]));
        }
        let mut scene = vec![0];
        if bare {
            nodes[0] = json!({"name": "modelo"});
            scene.extend(roots);
        } else {
            nodes[0]["children"] = json!(roots);
        }

        let mut meshes = vec![];
        for (part, skin) in still.lods[0].parts.iter().zip(self.lods[0].parts.iter().map(|p| &p.skin)) {
            let at: Vec<[f32; 3]> = part.vertices.iter().map(|v| turn(v.at)).collect();
            let normal: Vec<[f32; 3]> = part.vertices.iter().map(|v| {
                let n = turn(v.normal);
                let long = n.iter().map(|x| x * x).sum::<f32>().sqrt();
                if long > 1e-12 && long.is_finite() { n.map(|x| x / long) } else { [0.0, 1.0, 0.0] }
            }).collect();
            let uv: Vec<[f32; 2]> = part.vertices.iter().map(|v| v.uv).collect();
            let mut list = json!({"POSITION": bin.floats(&at, true), "NORMAL": bin.floats(&normal, false), "TEXCOORD_0": bin.floats(&uv, false)});
            let held = bones > 0 && skin.len() == part.vertices.len();
            if held {
                // Um osso sem peso precisa ser o zero.
                let view = bin.bytes(&skin.iter().flat_map(|h| std::array::from_fn::<u8, 4, _>(|k| if h.1[k] > 0.0 { h.0[k] } else { 0 })).collect::<Vec<_>>());
                bin.accessors.push(json!({"bufferView": view, "componentType": 5121, "count": skin.len(), "type": "VEC4"}));
                list["JOINTS_0"] = json!(bin.accessors.len() - 1);
                list["WEIGHTS_0"] = json!(bin.floats(&skin.iter().map(|h| h.1).collect::<Vec<_>>(), false));
            }
            let view = bin.bytes(&part.triangles.iter().flatten().flat_map(|i| i.to_le_bytes()).collect::<Vec<_>>());
            bin.accessors.push(json!({"bufferView": view, "componentType": 5123, "count": part.triangles.len() * 3, "type": "SCALAR"}));
            meshes.push(json!({"primitives": [{"attributes": list, "indices": bin.accessors.len() - 1, "material": part.material, "mode": 4}]}));
            let mut n = json!({"name": self.materials.get(part.material).map_or("malha", |m| m.name.rsplit('/').next().unwrap_or_default()), "mesh": meshes.len() - 1});
            if held {
                n["skin"] = json!(0);
            }
            nodes.push(n);
            scene.push(nodes.len() - 1);
        }

        let (mut textures, mut images) = (vec![], vec![]);
        let materials: Vec<Value> = self.materials.iter().enumerate().map(|(i, m)| {
            let mut v = json!({"name": m.name, "pbrMetallicRoughness": {"metallicFactor": 0.0, "roughnessFactor": 0.8}});
            if let Some(Some(png)) = pictures.get(i) {
                let view = bin.bytes(png);
                images.push(json!({"name": m.image.as_deref().unwrap_or(&m.name), "bufferView": view, "mimeType": "image/png"}));
                textures.push(json!({"source": images.len() - 1}));
                v["pbrMetallicRoughness"]["baseColorTexture"] = json!({"index": textures.len() - 1});
            }
            if m.cutout || m.blend {
                v["alphaMode"] = json!(if m.blend { "BLEND" } else { "MASK" });
            }
            v
        }).collect();

        let mut doc = json!({"asset": {"version": "2.0", "generator": "CODRAR"}, "scene": 0});
        if let Some((name, a)) = anim.filter(|_| bones > 0) {
            doc["animations"] = self.channels(name, a, &locals, first, &mut bin);
        }
        if bones > 0 {
            doc["skins"] = json!([{"joints": joints, "inverseBindMatrices": bin.floats(&back, false)}]);
        }
        doc["scenes"] = json!([{"nodes": scene}]);
        doc["buffers"] = json!([{"byteLength": bin.data.len()}]);
        for (key, list) in [("nodes", nodes), ("meshes", meshes), ("materials", materials), ("textures", textures), ("images", images), ("accessors", bin.accessors), ("bufferViews", bin.views)] {
            if !list.is_empty() {
                doc[key] = Value::Array(list);
            }
        }
        let mut text = doc.to_string().into_bytes();
        text.resize(text.len().next_multiple_of(4), b' ');
        let mut out = b"glTF".to_vec();
        out.extend([2, 28 + text.len() + bin.data.len(), text.len()].iter().flat_map(|&n| (n as u32).to_le_bytes()));
        out.extend(b"JSON");
        out.extend(text);
        out.extend((bin.data.len() as u32).to_le_bytes());
        out.extend(b"BIN\0");
        out.extend(bin.data);
        out
    }

    fn channels(&self, name: &str, a: &Anim, locals: &[(Turn, [f32; 3])], first: usize, bin: &mut Bin) -> Value {
        let rate = if a.rate > 0.0 { a.rate } else { 30.0 };
        let (mut channels, mut samplers) = (vec![], vec![]);
        let mut add = |bin: &mut Bin, node: usize, what: &str, frames: Vec<u16>, values: usize| {
            let times: Vec<[f32; 1]> = frames.iter().map(|&f| [f32::from(f) / rate]).collect();
            samplers.push(json!({"input": bin.floats(&times, true), "output": values, "interpolation": "LINEAR"}));
            channels.push(json!({"sampler": samplers.len() - 1, "target": {"node": node, "path": what}}));
        };
        // A animação toda precisa caber no tempo certo, mesmo que o último movimento acabe antes.
        let whole = |mut keys: Vec<(u16, Turn)>| {
            if let Some(&(f, q)) = keys.last() && f < a.last {
                keys.push((a.last, q));
            }
            // Sem saltos de sinal, os programas fazem o caminho curto.
            for i in 1..keys.len() {
                if (0..4).map(|k| keys[i].1[k] * keys[i - 1].1[k]).sum::<f32>() < 0.0 {
                    keys[i].1 = keys[i].1.map(|x| -x);
                }
            }
            keys
        };
        let tracks: HashMap<&str, &Track> = a.tracks.iter().map(|t| (t.bone.as_str(), t)).collect();
        for (i, j) in self.skeleton.iter().enumerate() {
            let track = tracks.get(j.name.as_str()).filter(|_| !j.name.is_empty());
            let (turns, steps) = match track {
                Some(t) => (if t.turns.is_empty() { vec![(0, [0.0, 0.0, 0.0, 1.0])] } else { t.turns.clone() }, if t.steps.is_empty() { vec![(0, j.at)] } else { t.steps.iter().map(|s| (s.0, std::array::from_fn(|k| s.1[k] + j.at[k]))).collect() }),
                None => (vec![(0, j.turn)], vec![(0, j.at)]),
            };
            let same = |q: &Turn| (0..4).map(|k| q[k] * locals[i].0[k]).sum::<f32>().abs() > 0.99999;
            if track.is_some() || !turns.iter().all(|t| same(&t.1)) {
                let keys = whole(turns);
                let values = bin.floats(&keys.iter().map(|k| k.1).collect::<Vec<_>>(), false);
                add(bin, first + i, "rotation", keys.iter().map(|k| k.0).collect(), values);
            }
            if track.is_some() || !(0..3).all(|k| (steps[0].1[k] - locals[i].1[k]).abs() < 1e-3) {
                let values = bin.floats(&steps.iter().map(|k| k.1).collect::<Vec<_>>(), false);
                add(bin, first + i, "translation", steps.iter().map(|k| k.0).collect(), values);
            }
        }
        if let Some(p) = &a.path {
            let node = first + self.skeleton.len();
            if !p.turns.is_empty() {
                let keys = whole(p.turns.clone());
                let values = bin.floats(&keys.iter().map(|k| k.1).collect::<Vec<_>>(), false);
                add(bin, node, "rotation", keys.iter().map(|k| k.0).collect(), values);
            }
            if !p.steps.is_empty() {
                let values = bin.floats(&p.steps.iter().map(|k| k.1).collect::<Vec<_>>(), false);
                add(bin, node, "translation", p.steps.iter().map(|k| k.0).collect(), values);
            }
        }
        json!([{"name": name, "channels": channels, "samplers": samplers}])
    }
}

/// Um movimento de um nó: o que muda, os momentos e os valores.
struct Channel {
    what: usize,
    times: Vec<f32>,
    values: Vec<f32>,
    held: bool,
}

impl Channel {
    fn at(&self, time: f32) -> [f32; 4] {
        let n = if self.what == 1 { 4 } else { 3 };
        let after = self.times.partition_point(|&t| t <= time);
        let (a, b) = (after.saturating_sub(1), after.min(self.times.len() - 1));
        let long = self.times[b] - self.times[a];
        let f = if long > 0.0 && !self.held { ((time - self.times[a]) / long).clamp(0.0, 1.0) } else { 0.0 };
        let get = |i: usize| -> [f32; 4] { std::array::from_fn(|k| if k < n { self.values[i * n + k] } else { 0.0 }) };
        let (a, b) = (get(a), get(b));
        let sign = if n == 4 && (0..4).map(|k| a[k] * b[k]).sum::<f32>() < 0.0 { -1.0 } else { 1.0 };
        let v = std::array::from_fn(|k| a[k] + (b[k] * sign - a[k]) * f);
        if n == 4 { unit(v) } else { v }
    }
}

impl Anim {
    /// Os nomes das animações de um .glb.
    pub fn names(b: &[u8]) -> Result<Vec<String>> {
        Ok(Gltf::open(b)?.list("animations").iter().map(|a| a["name"].as_str().unwrap_or_default().to_owned()).collect())
    }

    /// Uma animação de um .glb. `rest` dá a posição de cada osso no modelo do jogo, que o jogo soma sozinho.
    /// Sem ela, vale a do próprio arquivo. O osso `codrar_path`, se existir, é o caminho do personagem.
    pub fn from_glb(b: &[u8], which: usize, rate: f32, rest: Option<&HashMap<String, [f32; 3]>>) -> Result<Self> {
        let file = Gltf::open(b)?;
        let Some(source) = file.list("animations").get(which) else {
            return bad(tr("Este .glb não tem uma animação. No Blender, marque Animation ao exportar.", "This .glb has no animation. In Blender, tick Animation when exporting."));
        };
        let nodes = file.list("nodes");
        let mut moves: HashMap<usize, Vec<Channel>> = HashMap::new();
        for c in source["channels"].as_array().into_iter().flatten() {
            let what = match c["target"]["path"].as_str() {
                Some("translation") => 0,
                Some("rotation") => 1,
                Some("scale") => 2,
                _ => continue,
            };
            let (Some(node), Some(s)) = (index(&c["target"]["node"]).filter(|&n| n < nodes.len()), index(&c["sampler"])) else { continue };
            let s = &source["samplers"][s];
            let n = if what == 1 { 4 } else { 3 };
            let (Some(times), Some(mut values)) = (index(&s["input"]).and_then(|a| file.read(a, 1)), index(&s["output"]).and_then(|a| file.read(a, n))) else { continue };
            if s["interpolation"] == "CUBICSPLINE" {
                // De cada três valores, o do meio é o lugar. Os outros são curvas.
                values = values.chunks_exact(n * 3).flat_map(|v| v[n..n * 2].to_vec()).collect();
            }
            if times.is_empty() || values.len() < times.len() * n || !times.iter().chain(&values).all(|x| x.is_finite()) {
                continue;
            }
            moves.entry(node).or_default().push(Channel { what, times, values, held: s["interpolation"] == "STEP" });
        }
        let long = moves.values().flatten().filter_map(|c| c.times.last()).fold(0f32, |a, &b| a.max(b));
        let last = (long * rate).round();
        ensure(last <= 32000.0, tr("A animação é longa demais para o jogo.", "The animation is too long for the game."))?;
        let last = last as u16;

        let chains = file.joints();
        if chains.is_empty() || moves.is_empty() {
            return bad(tr("A animação deste .glb não mexe nos ossos de um esqueleto.", "The animation in this .glb does not move the bones of a skeleton."));
        }
        ensure(chains.len() <= 255, tr("O esqueleto tem ossos demais: o jogo aceita até 255.", "The skeleton has too many bones: the game takes up to 255."))?;
        let mut out = Self { last, rate, kind: 1, ..Default::default() };
        for c in &chains {
            let bone = nodes[c.node]["name"].as_str().unwrap_or_default();
            // O lugar de um nó num momento, com a parte que não muda vinda do arquivo.
            let local = |node: usize, time: f32| -> Matrix {
                let still = matrix(&nodes[node]);
                let Some(list) = moves.get(&node) else { return still };
                let mut t = [still[3][0], still[3][1], still[3][2]];
                let mut q = turn_of(&still);
                let mut s: [f32; 3] = std::array::from_fn(|c| (0..3).map(|r| still[c][r] * still[c][r]).sum::<f32>().sqrt());
                for m in list {
                    let v = m.at(time);
                    match m.what {
                        0 => t = [v[0], v[1], v[2]],
                        1 => q = v,
                        _ => s = [v[0], v[1], v[2]],
                    }
                }
                let m = place(q, t);
                std::array::from_fn(|c| if c < 3 { m[c].map(|x| x * s[c]) } else { m[3] })
            };
            let path = bone == ROOT;
            let start = if c.above.is_none() { UPRIGHT } else { crate::mesh::bones::ONE };
            let at = |time: f32| c.path.iter().fold(start, |m, &n| multiply(&m, &local(n, time)));
            let base = match rest {
                _ if path => [0.0; 3],
                Some(r) => r.get(bone).copied().unwrap_or_default(),
                None => {
                    let m = c.path.iter().fold(start, |m, &n| multiply(&m, &matrix(&nodes[n])));
                    [m[3][0], m[3][1], m[3][2]]
                }
            };
            let mut track = Track { bone: bone.to_owned(), ..Default::default() };
            for f in 0..=last {
                let m = at(f32::from(f) / rate);
                track.turns.push((f, turn_of(&m)));
                track.steps.push((f, std::array::from_fn(|k| m[3][k] - base[k])));
            }
            track.thin();
            if path { out.path = Some(track) } else { out.tracks.push(track) }
        }
        out.tracks.retain(|t| !t.bone.is_empty() && !t.bone.starts_with("preso_"));
        Ok(out)
    }
}

impl Track {
    /// Tira os quadros que a passagem entre os vizinhos já dá, e o que não se mexe.
    fn thin(&mut self) {
        let turns = std::mem::take(&mut self.turns);
        self.turns = thin(turns, |k, from, to| {
            let t = Self { turns: vec![from, to], ..Default::default() };
            t.turn(f32::from(k.0)).is_some_and(|q| near(q, k.1))
        });
        let steps = std::mem::take(&mut self.steps);
        self.steps = thin(steps, |k, from, to| {
            let t = Self { steps: vec![from, to], ..Default::default() };
            t.step(f32::from(k.0)).is_some_and(|s| (0..3).all(|i| (s[i] - k.1[i]).abs() < 0.002))
        });
        if let [(_, q)] = self.turns[..] && near(q, [0.0, 0.0, 0.0, 1.0]) {
            self.turns.clear();
        }
        if let [(_, s)] = self.steps[..] && s.iter().all(|x| x.abs() < 0.002) {
            self.steps.clear();
        }
    }
}

/// Se dois giros são o mesmo, a menos de uns centésimos de grau.
fn near(a: Turn, b: Turn) -> bool {
    let sign = if (0..4).map(|k| a[k] * b[k]).sum::<f32>() < 0.0 { -1.0 } else { 1.0 };
    (0..4).all(|k| (a[k] - b[k] * sign).abs() < 0.000_25)
}

/// `fits` diz se um quadro sai igual quando só os dois dados ficam.
fn thin<T: Copy>(keys: Vec<(u16, T)>, fits: impl Fn(&(u16, T), (u16, T), (u16, T)) -> bool) -> Vec<(u16, T)> {
    let Some(&first) = keys.first() else { return keys };
    if keys.iter().all(|k| fits(k, first, (u16::MAX, first.1))) {
        return vec![first];
    }
    let mut out = vec![first];
    let mut from = 0;
    while from + 1 < keys.len() {
        // O mais longe a que dá para ir sem perder nada.
        let (mut to, mut jump) = (from + 1, 1);
        while jump > 0 {
            let next = to + jump;
            if next < keys.len() && (from + 1..next).all(|i| fits(&keys[i], keys[from], keys[next])) {
                to = next;
                jump *= 2;
            } else {
                jump /= 2;
            }
        }
        out.push(keys[to]);
        from = to;
    }
    out
}
