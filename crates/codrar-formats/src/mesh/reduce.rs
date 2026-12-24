//! Menos triângulos num modelo pesado, mantendo a forma, as cores e as bordas.
use super::*;
use meshopt::{SimplifyOptions, VertexDataAdapter, simplify_with_attributes_and_locks};

impl Model {
    /// Para um personagem ou uma arma, que o jogo desenha muitas vezes: a quantidade pedida vale mesmo que uns detalhes se percam.
    pub fn leaner(&self, goal: usize) -> Model {
        if self.lods.first().map_or(0, Lod::triangles) <= goal { self.reduced(usize::MAX, 0.0) } else { self.reduced(400_000, 0.0003).reduced(goal, 0.02) }
    }

    /// O mesmo modelo com perto de `goal` triângulos, se ele tiver mais do que isso. As malhas de um mesmo material ficam juntas.
    /// `drift` é quanto a superfície pode sair do lugar, em relação ao tamanho do modelo: acima disso, sobram triângulos.
    pub fn reduced(&self, goal: usize, drift: f32) -> Model {
        let parts = self.lods.first().map_or(&[][..], |l| &l.parts);
        // Todas as malhas numa só: onde dois materiais se encontram, os dois lados mudam juntos e não abre um vão.
        let (mut vertices, mut owner, mut skin, mut order, mut seen) = (Vec::new(), Vec::new(), Vec::new(), Vec::new(), std::collections::HashMap::new());
        // Uma malha que nenhum osso leva fica no primeiro, se as outras têm ossos.
        let held = !self.skeleton.is_empty() && parts.iter().any(|p| !p.skin.is_empty());
        for p in parts {
            let at: Vec<u32> = p
                .vertices
                .iter()
                .enumerate()
                .map(|(i, v)| {
                    let bits = |x: f32| (x + 0.0).to_bits();
                    *seen.entry((p.material, v.at.map(bits), v.normal.map(bits), v.uv.map(bits))).or_insert_with(|| {
                        vertices.push(*v);
                        owner.push(p.material);
                        if held {
                            skin.push(p.skin.get(i).copied().unwrap_or(([0; 4], [1.0, 0.0, 0.0, 0.0])));
                        }
                        (vertices.len() - 1) as u32
                    })
                })
                .collect();
            let whole = |t: &[u32; 3]| t[0] != t[1] && t[1] != t[2] && t[0] != t[2];
            order.extend(p.triangles.iter().map(|t| t.map(|i| at[usize::from(i)])).filter(whole).flatten());
        }
        drop(seen);
        if order.len() / 3 > goal {
            order = simplify(&vertices, &owner, order, goal * 3, drift);
        }
        let mut out = Vec::new();
        for material in 0..self.materials.len() {
            let own: Vec<usize> = order.as_chunks::<3>().0.iter().filter(|t| owner[t[0] as usize] == material).flatten().map(|&i| i as usize).collect();
            split(&mut out, material, &vertices, &skin, &own);
        }
        let distance = self.lods.first().map_or(0.0, |l| l.distance);
        Model { lods: vec![Lod { distance, parts: out }], materials: self.materials.clone(), bones: self.bones, skeleton: if held { self.skeleton.clone() } else { vec![] }, frame: self.frame }
    }
}

fn simplify(vertices: &[Vertex], owner: &[usize], order: Vec<u32>, goal: usize, drift: f32) -> Vec<u32> {
    let places: Vec<u8> = vertices.iter().flat_map(|v| v.at).flat_map(f32::to_le_bytes).collect();
    let Ok(places) = VertexDataAdapter::new(&places, 12, 0) else { return order };
    // A direção da luz e a posição na imagem contam no erro, para o sombreado e o desenho não escorregarem.
    let extra: Vec<f32> = vertices
        .iter()
        .zip(owner)
        .flat_map(|(v, &o)| {
            let size = v.normal.iter().map(|x| x * x).sum::<f32>().sqrt().max(1e-12);
            [v.normal[0] / size, v.normal[1] / size, v.normal[2] / size, v.uv[0], v.uv[1], o as f32]
        })
        .collect();
    let free = vec![false; vertices.len()];
    let run = |order: &[u32], options| simplify_with_attributes_and_locks(order, &places, &extra, &[0.5, 0.5, 0.5, 1.0, 1.0, 0.0], 24, &free, goal, drift, options, None);
    let mut best = run(&order, SimplifyOptions::None);
    // Uma malha toda recortada, com uma borda em cada triângulo, só diminui se as bordas puderem se juntar.
    if best.len() > goal + goal / 4 {
        let looser = run(&best, SimplifyOptions::Permissive);
        let same = |t: &[u32; 3]| t.iter().all(|&i| owner[i as usize] == owner[t[0] as usize]);
        if looser.as_chunks::<3>().0.iter().all(same) {
            best = looser;
        }
    }
    if best.is_empty() { order } else { best }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Uma esfera com muitos triângulos, metade de cada material.
    fn ball(across: usize, down: usize) -> Model {
        let mut vertices = Vec::new();
        for y in 0..=down {
            for x in 0..=across {
                let (u, v) = (x as f32 / across as f32, y as f32 / down as f32);
                let ((sa, ca), (sb, cb)) = (((x % across) as f32 / across as f32 * std::f32::consts::TAU).sin_cos(), (v * std::f32::consts::PI).sin_cos());
                let at = [ca * sb, sa * sb, cb];
                vertices.push(Vertex { at, normal: at, uv: [u, v] });
            }
        }
        let mut order = [Vec::new(), Vec::new()];
        for y in 0..down {
            for x in 0..across {
                let (i, below) = (y * (across + 1) + x, (y + 1) * (across + 1) + x);
                order[usize::from(y >= down / 2)].extend([i, below, i + 1, i + 1, below, below + 1]);
            }
        }
        let mut parts = Vec::new();
        (0..2).for_each(|m| split(&mut parts, m, &vertices, &[], &order[m]));
        Model { lods: vec![Lod { distance: 0.0, parts }], materials: vec![Material::default(); 2], ..Default::default() }
    }

    #[test]
    fn diminui_sem_mudar_a_forma() {
        let big = ball(600, 300);
        assert_eq!(big.lods[0].triangles(), 360_000);
        // Cada parte cabe nos limites do jogo, mesmo sem diminuir.
        let whole = big.reduced(usize::MAX, 0.0);
        assert!(whole.lods[0].triangles() > 358_000 && whole.lods[0].parts.iter().all(|p| p.triangles.len() <= 65535 && p.vertices.len() <= 65535));

        let small = big.reduced(5000, 0.01);
        let lod = &small.lods[0];
        assert!((3000..=5000).contains(&lod.triangles()), "{}", lod.triangles());
        assert_eq!(lod.parts.iter().map(|p| p.material).collect::<Vec<_>>(), [0, 1]);
        // Continua uma esfera, fechada até a linha em que os materiais se encontram.
        for p in &lod.parts {
            for t in &p.triangles {
                let middle = [0, 1, 2].map(|k| t.iter().map(|&i| p.vertices[usize::from(i)].at[k]).sum::<f32>() / 3.0);
                assert!((middle.iter().map(|x| x * x).sum::<f32>().sqrt() - 1.0).abs() < 0.02);
            }
        }
        let edge = |m: usize| -> std::collections::BTreeSet<[i32; 2]> { lod.parts[m].vertices.iter().filter(|v| v.at[2].abs() < 1e-4).map(|v| [v.at[0], v.at[1]].map(|x| (x * 10000.0).round() as i32)).collect() };
        assert!(edge(0).len() > 8 && edge(0) == edge(1), "{:?} {:?}", edge(0), edge(1));
    }
}
