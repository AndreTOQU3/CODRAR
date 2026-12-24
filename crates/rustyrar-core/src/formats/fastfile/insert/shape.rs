//! Um modelo novo, feito de um .glb. O material dele é uma cópia de um material comum do jogo, com outra imagem.
use super::*;
use crate::{ChangeOptions, NewModel, change_package};
use codrar_formats::image::Image;
use codrar_formats::mesh::{boxes::Solid, Material, Model};
use serde_json::{Value, json};

/// Pacotes de cada jogo que têm um material simples, dos menores para os maiores.
fn sources(game: ff::Game) -> &'static [&'static str] {
    match game {
        ff::Game::WorldAtWar => &["common.ff"],
        ff::Game::BlackOps => &["code_post_gfx.ff", "common_zombie.ff", "common.ff"],
        ff::Game::BlackOps2 => &["patch_zm.ff", "common_zm.ff", "common_mp.ff"],
    }
}

/// Os modos de um jogo que abrem sozinhos os scripts de uma pasta, e o começo do nome das caixas de colisão de cada um.
fn modes(game: ff::Game) -> [(&'static str, &'static str); 2] {
    match game {
        ff::Game::BlackOps2 => [("zm", "player"), ("mp", "clip")],
        _ => [("sp", "geo"), ("mp", "geo")],
    }
}

/// O que se quer de um material: como ele trata os pixels transparentes ('r' os ignora, 't' os corta e 'b' os mistura), e se
/// tem relevo e brilho.
type Want = (char, bool);

/// Um material simples, que serve para qualquer objeto.
fn serves(v: &Value, (kind, rich): Want) -> bool {
    let set = v["techniqueSet"].as_str().unwrap_or_default();
    let Some(rest) = set.strip_prefix("mc_l_sm_").or_else(|| set.strip_prefix("mc_lit_sm_")).and_then(|s| s.strip_prefix(&start((kind, rich)))) else { return false };
    let textures = v["textures"].as_array().map_or(&[][..], Vec::as_slice);
    let has = |s: &str| textures.iter().filter(|t| t["semantic"] == s).count() == 1;
    // No BO2 o nome termina num código. Outra parte qualquer seria um efeito a mais.
    let simple = rest.is_empty() || rest.len() == 9 && rest.starts_with('_');
    let maps = if rich { textures.len() == 3 && has("specularMap") } else { textures.len() == 2 && textures.iter().any(|t| t["image"] == "$identitynormalmap") };
    simple && maps && has("colorMap") && has("normalMap")
}

/// O começo do nome da técnica desses materiais.
fn start((kind, rich): Want) -> String {
    format!("{kind}0c0{}", if rich { "n0s0" } else { "" })
}

/// O que serve no lugar de um material que nenhum pacote tem.
fn instead((kind, rich): Want) -> Vec<Want> {
    let mut out = vec![(kind, rich), (kind, false), ('r', rich), ('r', false)];
    out.dedup();
    out
}

impl FastFile {
    /// Os materiais simples deste pacote que servem para `wants`.
    fn templates(&self, wants: &[Want], job: &Job) -> Result<HashMap<Want, Value>, RustyRarError> {
        let zone = self.zone()?;
        let has_set = |w: &Want| zone.assets.iter().any(|a| !a.reference && a.kind == "techniqueset" && ["mc_l_sm_", "mc_lit_sm_"].iter().any(|p| a.name.strip_prefix(p).is_some_and(|n| n.starts_with(&start(*w)))));
        if !wants.iter().any(has_set) {
            return Ok(HashMap::new());
        }
        let all: Vec<usize> = (0..self.items.len()).filter(|&i| self.items[i].kind == "material" && !self.items[i].reference && self.items[i].name.starts_with("mc/")).collect();
        let quiet = ProgressTracker::noop("material");
        let mut found: Vec<(String, Value)> = self.read_many(&all, &quiet, job.cancel)?.into_iter().filter_map(|(i, d)| Some((self.items[i].name.clone(), serde_json::from_slice(&d).ok()?))).filter(|(_, v)| wants.iter().any(|w| serves(v, *w))).collect();
        // Um que esconde o lado de trás e faz sombra é o mais comum.
        found.sort_by_key(|(n, v)| (!v["gameFlags"].to_string().contains("CASTS_SHADOW"), n.clone()));
        Ok(wants.iter().filter_map(|w| Some((*w, found.iter().find(|x| serves(&x.1, *w))?.1.clone()))).collect())
    }

    /// Procura nos pacotes do jogo o que falta para `wants`, e diz de quais veio algo.
    fn suppliers(&self, root: &Path, wants: &[Want], found: &mut HashMap<Want, Value>, job: &Job) -> Result<Vec<FastFile>, RustyRarError> {
        let mut out = vec![];
        for file in sources(self.game) {
            let left: Vec<Want> = wants.iter().copied().filter(|w| !found.contains_key(w)).collect();
            if left.is_empty() {
                break;
            }
            let place = walkdir::WalkDir::new(root).max_depth(5).into_iter().flatten().find(|e| e.file_name().eq_ignore_ascii_case(file));
            let Some(place) = place else { continue };
            job.cancel.check()?;
            let Ok(f) = FastFile::open(place.path()) else { continue };
            if f.game != self.game {
                continue;
            }
            let more = f.templates(&left, job)?;
            if !more.is_empty() {
                found.extend(more);
                out.push(f);
            }
        }
        Ok(out)
    }

    pub(in crate::formats) fn add_model(&self, job: &Job, m: &NewModel) -> Result<Report, RustyRarError> {
        m.check()?;
        let mut report = Report::default();
        job.tracker.set_current_file(tr("Lendo o modelo", "Reading the model"));
        let zone = self.zone()?;
        let old = zone.assets.iter().position(|a| a.kind == "xmodel" && a.name.eq_ignore_ascii_case(&m.name));
        if let Some(i) = old.filter(|_| m.replace) {
            if zone.assets[i].reference {
                return other(t!("Este .ff só cita o modelo {}, que está em outro pacote do jogo. Troque o modelo no pacote que o tem.", "This .ff only mentions the model {}, which is in another package of the game. Replace the model in the package that has it.", m.name));
            }
        } else if old.is_some() {
            return other(t!("Este .ff já tem um modelo chamado {}. Escolha outro nome.", "This .ff already has a model named {}. Choose another name.", m.name));
        }
        let game_model = old.filter(|_| m.replace && m.bones.is_some()).map(|i| Model::from_zone(&zone, i)).transpose()?;
        let has = |n: &str| zone.assets.iter().any(|a| a.kind == "material" && !n.is_empty() && a.name.trim_start_matches("mc/").eq_ignore_ascii_case(n.trim_start_matches("mc/")));
        let Read { model, glass, carried } = read_model(m, &has)?;
        if glass {
            report.note(tr("As partes quase transparentes do modelo ficaram de fora: no jogo elas apareceriam como uma casca opaca.", "The nearly transparent parts of the model were left out: in the game they would look like an opaque shell."));
        }
        if let Some(c) = &carried {
            if !c.lost.is_empty() {
                let some = c.lost.iter().take(3).cloned().collect::<Vec<_>>().join(", ");
                report.note(t!("Estas texturas não foram achadas no outro jogo, e as partes delas ficam cinza: {some}{}.", "These textures were not found in the other game, and their parts are gray: {some}{}.", if c.lost.len() > 3 { "…" } else { "" }));
            }
        }
        let before = model.lods[0].triangles();
        job.tracker.set_current_file(tr("Diminuindo os triângulos", "Reducing the triangles"));
        // O modelo leve pode ter uns triângulos a mais, mas sempre passa pelos limites de cada parte.
        let model = if game_model.is_some() {
            model.leaner(m.faces)
        } else if carried.is_some() {
            // Ele já veio pronto de um jogo, com os níveis para ver de longe.
            model
        } else if before > m.faces {
            crate::scene::from_model(model, Some(&m.glb)).lighter(&[m.faces]).swap_remove(0)
        } else {
            model.reduced(usize::MAX, 0.0)
        };
        job.cancel.check()?;
        let model = match (&game_model, m.bones) {
            (Some(old), Some(fit)) => {
                job.tracker.set_current_file(tr("Prendendo a malha nos ossos do jogo", "Attaching the mesh to the game bones"));
                let r = model.onto(old, fit)?;
                report.note(t!("A malha nova segue {} dos {} ossos do modelo do jogo, e as animações continuam.", "The new mesh follows {} of the {} bones of the game model, and the animations keep working.", r.bones, old.bones));
                r.model.levels(old)
            }
            _ => model,
        };
        let lod = &model.lods[0];
        if lod.triangles() < before {
            report.note(t!("O modelo passou de {before} para {} triângulos.", "The model went from {before} to {} triangles.", lod.triangles()));
        }
        if let Some(l) = model.lods.iter().find(|l| l.parts.len() > 32) {
            return other(t!("O modelo tem {} partes, e o jogo aceita até 32. Junte as malhas que usam o mesmo material.", "The model has {} parts, and the game takes up to 32. Join the meshes that use the same material.", l.parts.len()));
        }

        // Um material que já está neste pacote é usado como está. O de outro jogo com o mesmo nome costuma ser diferente.
        let foreign = carried.as_ref().is_some_and(|c| c.game != self.game);
        let there = |n: &str| {
            let full = if n.starts_with("mc/") { n.to_owned() } else { format!("mc/{n}") };
            zone.assets.iter().filter(|_| !foreign).find(|a| a.kind == "material" && !n.is_empty() && a.name.eq_ignore_ascii_case(&full)).map(|a| a.name.clone())
        };
        // Ao trocar, os nomes do modelo antigo só servem se ninguém mais os usa. Uma imagem de mesmo nome em outro .iwd do mod poderia valer no lugar da nova.
        let stem = file_stem(job.path);
        let ours = format!("{stem}_codrar.iwd");
        let near = fs::read_dir(crate::pending::original(&self.path).with_file_name("")).into_iter().flatten().flatten().map(|e| e.path());
        let others: Vec<(String, HashSet<String>)> = near.filter(|p| extension(&p.to_string_lossy()) == "iwd").map(|p| (p.file_name().unwrap_or_default().to_string_lossy().into_owned(), p)).filter(|p| !p.0.eq_ignore_ascii_case(&ours)).map(|(n, p)| (n, zip_fmt::names(&p).unwrap_or_default().into_iter().map(|n| n.to_lowercase()).collect())).collect();
        let taken = |kind: &str, name: &str| zone.assets.iter().position(|a| a.kind == kind && a.name.eq_ignore_ascii_case(name));
        let shared = |i: usize, by: &str, own: Option<usize>| zone.assets.iter().enumerate().any(|(k, a)| a.kind == by && Some(k) != own && a.uses.contains(&i));
        let free = |part: &str| {
            let mat = taken("material", &format!("mc/mtl_{part}"));
            let images = ["c", "n", "s"].map(|x| format!("{part}_{x}"));
            !mat.is_some_and(|i| shared(i, "xmodel", old)) && images.iter().all(|image| !taken("image", image).is_some_and(|i| shared(i, "material", mat)) && !others.iter().any(|o| o.1.contains(&format!("images/{image}.iwi"))))
        };
        let part_name = |base: String| if free(&base) { base } else { (2..).map(|n| format!("{base}_v{n}")).find(|p| free(p)).unwrap_or(base) };
        let used: std::collections::BTreeSet<usize> = model.lods.iter().flat_map(|l| &l.parts).map(|p| p.material).collect();
        let mut names = vec![String::new(); model.materials.len()];
        let mut fresh: Vec<(usize, String)> = Vec::new();
        for (n, &i) in used.iter().enumerate() {
            names[i] = there(&model.materials[i].name).unwrap_or_else(|| {
                let part = part_name(if n == 0 { m.name.clone() } else { format!("{}_{}", m.name, n + 1) });
                fresh.push((i, part.clone()));
                format!("mc/mtl_{part}")
            });
        }

        let work = TempDir::new()?;
        let raw = work.path().join("raw");
        let write = |rel: &str, data: &[u8]| -> Result<PathBuf, RustyRarError> {
            let to = raw.join(rel);
            fs::create_dir_all(to.parent().unwrap_or(&raw))?;
            fs::write(&to, data)?;
            Ok(to)
        };
        let new = |kind: &str, name: String| Piece { old: zone.assets.iter().position(|a| a.kind == kind && a.name.eq_ignore_ascii_case(&name)), kind: kind.into(), name };
        let (mut pieces, mut pictures) = (Vec::new(), Vec::new());
        let mut suppliers: Vec<FastFile> = vec![];
        if !fresh.is_empty() {
            job.tracker.set_current_file(tr("Procurando um material que sirva", "Looking for a suitable material"));
            let want = |x: &Material| {
                let rich = carried.as_ref().is_some_and(|c| [&x.bump, &x.shine].iter().any(|n| n.as_ref().is_some_and(|n| c.images.contains_key(n))));
                // No BO2, o material que corta sempre tem relevo e brilho.
                let full = rich || x.cutout && self.game == ff::Game::BlackOps2;
                (if x.cutout { 't' } else if x.blend && carried.is_some() { 'b' } else { 'r' }, full)
            };
            let mut wants: Vec<Want> = fresh.iter().map(|f| want(&model.materials[f.0])).collect();
            wants.sort_unstable();
            wants.dedup();
            let mut templates = self.templates(&wants, job)?;
            if let Some(root) = &m.game {
                suppliers = self.suppliers(root, &wants, &mut templates, job)?;
            }
            // O que nenhum pacote tem é trocado pelo mais parecido.
            let next: Vec<Want> = wants.iter().filter(|w| !templates.contains_key(w)).flat_map(|w| instead(*w)).filter(|w| !templates.contains_key(w)).collect();
            if !next.is_empty() {
                templates.extend(self.templates(&next, job)?);
                if let Some(root) = m.game.as_ref().filter(|_| !templates.contains_key(&('r', false))) {
                    suppliers.extend(self.suppliers(root, &[('r', false)], &mut templates, job)?);
                }
            }
            let version = match self.game {
                ff::Game::WorldAtWar => 6,
                ff::Game::BlackOps => 13,
                ff::Game::BlackOps2 => 27,
            };
            let mut opaque = false;
            // Uma imagem que mais de um material usa entra uma vez só.
            let mut placed: HashMap<(&str, String), String> = HashMap::new();
            for (i, part) in &fresh {
                let x = &model.materials[*i];
                let Some((kind, template)) = instead(want(x)).into_iter().find_map(|w| Some((w, templates.get(&w)?))) else {
                    return other(tr("Este .ff não tem um material simples que sirva de modelo. Diga onde está o jogo em Ferramentas, Procurar no jogo inteiro, e tente de novo.", "This .ff has no simple material to use as a base. Say where the game is in Tools, Search the whole game, and try again.").to_owned());
                };
                let solid = kind.0 == 'r';
                let mut add = |letter: &'static str, from: Option<&String>, iwi: &dyn Fn() -> Result<Vec<u8>, RustyRarError>| -> Result<String, RustyRarError> {
                    let source = from.filter(|_| carried.is_some()).map(|n| (letter, format!("{n}{solid}")));
                    if let Some(known) = source.as_ref().and_then(|s| placed.get(s)) {
                        return Ok(known.clone());
                    }
                    let image = format!("{part}_{letter}");
                    pictures.push((write(&format!("images/{image}.iwi"), &iwi()?)?, format!("images/{image}.iwi")));
                    pieces.push(new("image", image.clone()));
                    placed.extend(source.map(|s| (s, image.clone())));
                    Ok(image)
                };
                opaque |= solid && (x.cutout || x.blend) && (x.image.is_some() || x.embedded.is_some());
                let color = add("c", x.image.as_ref(), &|| picture(x, &m.glb, carried.as_ref(), version, if solid { 0xb } else { 0xd }))?;
                let mut v = template.clone();
                let mut put = |kind: &str, image: String| v["textures"].as_array_mut().into_iter().flatten().filter(|t| t["semantic"] == kind).for_each(|t| t["image"] = json!(image));
                put("colorMap", color);
                if kind.1 {
                    let from = carried.as_ref().map_or(self.game, |c| c.game);
                    let image = |n: &Option<String>| n.as_ref().and_then(|n| carried.as_ref()?.images.get(n));
                    let dot = |p: [u8; 4]| Image { width: 4, height: 4, rgba: p.repeat(16), label: String::new() };
                    // Sem uma das duas, uma superfície lisa, ou quase sem brilho.
                    let flat = if self.game == ff::Game::BlackOps2 { [128, 128, 255, 255] } else { [128; 4] };
                    let bump = || image(&x.bump).map_or_else(|| dot(flat), |i| convert::bump(i, self.game));
                    let shine = || image(&x.shine).map_or_else(|| convert::shine(&dot([10, 10, 10, 30]), ff::Game::WorldAtWar, self.game), |i| convert::shine(i, from, self.game));
                    put("normalMap", add("n", x.bump.as_ref(), &|| convert::ready(bump(), version, convert::bump_code(self.game)))?);
                    put("specularMap", add("s", x.shine.as_ref(), &|| convert::ready(shine(), version, 0xd))?);
                }
                if x.both_sides {
                    v["stateBits"].as_array_mut().into_iter().flatten().filter(|s| s["cullFace"] == "back").for_each(|s| s["cullFace"] = json!("none"));
                }
                // A versão para a visão de calor é outro material, que não vem junto.
                v.as_object_mut().map(|o| o.remove("thermalMaterial"));
                write(&format!("materials/mc/mtl_{part}.json"), serde_json::to_string_pretty(&v).unwrap_or_default().as_bytes())?;
                pieces.push(new("material", format!("mc/mtl_{part}")));
            }
            if opaque {
                report.note(tr("A textura tem partes transparentes, mas o modelo novo aparece sem elas: no lugar fica a cor que estiver na imagem.", "The texture has transparent parts, but the new model does not show them: the color in the image appears instead."));
            }
            if carried.is_some() {
                report.note(match fresh.len() {
                    1 => tr("O material foi convertido, com as cores, o relevo e o brilho dele.", "The material was converted, with its colors, relief and shine.").to_owned(),
                    n => t!("{n} materiais foram convertidos, com as cores, o relevo e o brilho deles.", "{n} materials were converted, with their colors, relief and shine."),
                });
            }
        }
        let held = game_model.is_some();
        let mut files = vec![];
        // Um modelo de outro jogo que não usa os ossos daqui vem com os dele.
        let whole = held || carried.is_some();
        for (n, l) in model.lods.iter().enumerate().take(if whole { usize::MAX } else { 1 }) {
            let file = format!("model_export/{}_lod{n}.glb", m.name);
            write(&file, &if whole { model.to_skinned_glb(n, &names) } else { model.to_glb(m.scale, &names) })?;
            files.push(json!({"distance": l.distance, "file": file}));
        }
        let b = model.corners();
        let size = [0, 1, 2].map(|k| (b[1][k] - b[0][k]) * m.scale).into_iter().fold(0.0f32, f32::max);
        let mut v = json!({
            "$schema": "http://openassettools.dev/schema/xmodel.v1.json", "_game": match self.game { ff::Game::WorldAtWar => "t4", ff::Game::BlackOps => "t5", ff::Game::BlackOps2 => "t6" },
            "_type": "xmodel", "_version": 2, "flags": 0,
            // Quanto maior o objeto, de mais longe ele ainda aparece.
            "lods": [{"distance": (size * 60.0).clamp(4000.0, 20000.0).round(), "file": format!("model_export/{}_lod0.glb", m.name)}], "type": "rigid",
        });
        if self.game == ff::Game::BlackOps2 {
            v["flags"] = json!(2_097_152);
            // A luz é medida no meio do objeto, e não dentro do chão.
            v["lightingOriginOffset"] = json!({"x": 0.0, "y": 0.0, "z": (b[0][2] + b[1][2]) / 2.0 * m.scale});
            v["lightingOriginRange"] = json!(0.5);
        }
        if whole {
            // As marcas mais comuns de cada jogo: num personagem, uma parte da malha segue mais de um osso.
            let soft = lod.parts.iter().flat_map(|p| &p.skin).any(|h| h.1[0] < 0.999);
            v["type"] = json!(if soft { "animated" } else { "rigid" });
            v["flags"] = json!(match (self.game, soft) {
                (ff::Game::WorldAtWar, _) => 0,
                (ff::Game::BlackOps, true) => 1_572_864,
                (ff::Game::BlackOps, false) => 524_288,
                (ff::Game::BlackOps2, true) => 524_288,
                (ff::Game::BlackOps2, false) => 2_621_440,
            });
            v["lods"] = Value::Array(files.clone());
        }
        // O que o jogo sabe do modelo antigo, como a luz e o jeito de cair, continua valendo.
        if let Some(i) = old.filter(|_| held) {
            let data = self.read_many(&[i], &ProgressTracker::noop("xmodel"), job.cancel)?.pop().map(|d| d.1).unwrap_or_default();
            v = serde_json::from_slice(&data).map_err(|_| RustyRarError::Other(tr("Os dados do modelo do jogo não puderam ser lidos.", "The data of the game model could not be read.").into()))?;
            v["lods"] = Value::Array(files);
        }
        write(&format!("xmodel/{}.json", m.name), serde_json::to_string_pretty(&v).unwrap_or_default().as_bytes())?;
        pieces.push(new("xmodel", m.name.clone()));
        report.count(old.is_some());

        // No WaW, só o multijogador tem as caixas de colisão: nos zumbis elas precisam vir junto, como o próprio jogo faz num mapa.
        let mut boxes = if m.solid && !held { model.solids(m.scale) } else { vec![] };
        let low = m.solid && !held && boxes.is_empty();
        let mut lines = Vec::new();
        if self.game == ff::Game::WorldAtWar && !boxes.is_empty() {
            let place = m.game.as_ref().and_then(|root| walkdir::WalkDir::new(root).max_depth(5).into_iter().flatten().find(|e| e.file_name().eq_ignore_ascii_case("common_mp.ff")));
            let from = place.and_then(|p| FastFile::open(p.path()).ok()).filter(|f| f.game == self.game);
            let has = |z: &Zone, n: &str| z.assets.iter().any(|a| a.kind == "xmodel" && !a.reference && a.name == n);
            let missing: std::collections::BTreeSet<String> = boxes.iter().map(|b| box_name("geo", b)).filter(|n| !has(&zone, n)).collect();
            let theirs = from.as_ref().map(FastFile::zone).transpose()?;
            if missing.iter().all(|n| theirs.as_ref().is_some_and(|z| has(z, n))) {
                if !missing.is_empty() {
                    lines.extend(missing.iter().map(|n| format!("xmodel,{n}")));
                    suppliers.extend(from);
                }
            } else {
                boxes.clear();
                report.note(tr("O modelo entrou sem colisão: as caixas de colisão do WaW ficam no common_mp.ff. Diga onde está o jogo em Ferramentas, Procurar no jogo inteiro, e troque o modelo de novo.", "The model went in without collision: the WaW collision boxes are in common_mp.ff. Say where the game is in Tools, Search the whole game, and replace the model again."));
            }
        }

        let none = HashSet::new();
        let named = suppliers.iter().map(FastFile::named).collect::<Result<Vec<_>, _>>()?;
        // No WaW, a imagem sem relevo fica num pacote que está sempre carregado, e basta citá-la.
        let theirs = suppliers.iter().map(FastFile::zone).collect::<Result<Vec<_>, _>>()?;
        let flat = |z: &Zone, cited: bool| z.assets.iter().any(|a| a.kind == "image" && a.name == "$identitynormalmap" && a.reference == cited);
        if !theirs.iter().any(|z| flat(z, false)) && theirs.iter().any(|z| flat(z, true)) && !flat(&zone, false) && !flat(&zone, true) {
            lines.push("image,,$identitynormalmap".to_owned());
        }
        let built = self.link(job, &zone, &stem, &pieces, &none, &none, work.path(), named.first().map(|ff| Donor { ff, more: &named[1..], first: false, lines: &lines, aside: true }))?;
        job.tracker.set_current_file(tr("Conferindo o pacote novo", "Checking the new package"));
        ff::fix_rebuilt(&self.path, &built)?;
        let done = Zone::open(&built, &|_, _| !job.cancel.is_cancelled())?;
        job.cancel.check()?;
        self.compare(job, &zone, &done, &pieces, &[], &none, "", "")?;
        // O modelo precisa ter chegado inteiro, com os materiais certos.
        let at = done.assets.iter().position(|a| a.kind == "xmodel" && !a.reference && a.name == m.name);
        let came = at.map(|i| Model::from_zone(&done, i)).transpose()?;
        let wanted = game_model.as_ref().or(carried.as_ref().map(|_| &model));
        let bones = |c: &Model| wanted.is_none_or(|old| same_bones(old, c));
        let right = came.as_ref().is_some_and(|c| c.lods.first().is_some_and(|l| l.triangles() == lod.triangles()) && bones(c) && c.materials.iter().all(|x| names.iter().any(|n| n.trim_start_matches("mc/") == x.name.trim_start_matches("mc/"))));
        if !right {
            return other(tr("O modelo não ficou como deveria no .ff novo. O original não foi mudado.", "The model did not come out right in the new .ff. The original was not changed.").to_owned());
        }

        if low {
            report.note(tr("O modelo é baixo demais ou grande demais para ter colisão automática.", "The model is too low or too big for automatic collision."));
        }
        let script = Some(boxes.len()).filter(|n| *n > 0);
        // Cada modo do jogo só abre os scripts da pasta dele.
        for (mode, kind) in modes(self.game).into_iter().filter(|_| script.is_some()) {
            let file = format!("scripts/{mode}/codrar_{}.gsc", m.name);
            pictures.push((write(&file, solid_script(self.game, &m.name, (mode, kind), &boxes).as_bytes())?, file));
        }
        // Sem colisão nova, a do modelo trocado não pode ficar.
        let scripts = modes(self.game).map(|(mode, _)| format!("scripts/{mode}/codrar_{}.gsc", m.name));
        let mut gone = vec![];
        if script.is_none() && old.is_some() {
            if let Some(p) = self.beside(&ours)? {
                let has = zip_fmt::names(&p)?;
                gone.extend(scripts.iter().filter(|s| has.contains(s)).cloned());
            }
            if let Some(o) = others.iter().find(|o| scripts.iter().any(|s| o.1.contains(s))) {
                report.note(t!("A colisão do modelo antigo continua valendo: ela está em {}.", "The collision of the old model still applies: it is in {}.", o.0));
            }
        }
        if !pictures.is_empty() || !gone.is_empty() {
            let side = crate::pending::companions(job.out);
            fs::create_dir_all(&side)?;
            let name = ours;
            let iwd = side.join(&name);
            match self.beside(&name)? {
                Some(p) => fs::copy(p, &iwd).map(|_| ())?,
                // Só o fim de um ZIP, que é um ZIP sem arquivos.
                None => fs::write(&iwd, [&b"PK\x05\x06"[..], &[0; 18]].concat())?,
            }
            change_package(&ChangeOptions { archive: iwd, placed: pictures, remove: gone, exact: true, existing: crate::Existing::Replace, game: Some(self.game), ..Default::default() }, &ProgressTracker::noop("iwd"), job.cancel)?;
            report.note(match script {
                Some(_) => t!("A textura e a colisão ficam em {name}, ao lado do .ff. Leve junto quando copiar o mod.", "The texture and the collision are in {name}, next to the .ff. Take it along when you copy the mod."),
                None if carried.is_some() => t!("As texturas ficam em {name}, ao lado do .ff. Leve junto quando copiar o mod.", "The textures are in {name}, next to the .ff. Take it along when you copy the mod."),
                None => t!("A textura fica em {name}, ao lado do .ff. Leve junto quando copiar o mod.", "The texture is in {name}, next to the .ff. Take it along when you copy the mod."),
            });
        }
        if carried.is_some() && !held && model.bones > 1 {
            report.note(tr("O modelo veio com os ossos dele, mas as animações do outro jogo não vêm junto.", "The model came with its own bones, but the animations of the other game do not come along."));
        }
        report.note(match script {
            _ if held => tr("Encaixar um modelo nos ossos do jogo é experimental: olhe as animações dele no CODRAR antes de usar no mod.", "Fitting a model to the game bones is experimental: look at its animations in CODRAR before using it in the mod.").to_owned(),
            Some(1) => tr("A colisão é uma caixa invisível, que aparece sozinha onde um script puser o modelo.", "The collision is one invisible box, which appears by itself wherever a script puts the model.").to_owned(),
            Some(n) => t!("A colisão são {n} caixas invisíveis, que aparecem sozinhas onde um script puser o modelo.", "The collision is {n} invisible boxes, which appear by themselves wherever a script puts the model."),
            None => tr("O modelo não tem colisão: o jogador passa por dentro dele, a não ser que o script ponha uma.", "The model has no collision: players walk through it unless the script adds one.").to_owned(),
        });
        job.tracker.set_current_file(tr("Gravando o pacote novo", "Writing the new package"));
        fs::copy(&built, job.out)?;
        if ff::zone_name(&self.path).is_some() {
            report.unsigned();
        }
        Ok(report)
    }
}

/// Se o modelo novo ficou com os mesmos ossos do antigo, no mesmo lugar e na mesma parte do corpo. A ordem deles pode mudar.
fn same_bones(old: &Model, new: &Model) -> bool {
    let above = |m: &Model, i: usize| m.skeleton[i].above.map(|a| m.skeleton[a].name.clone());
    let (a, b) = (old.places(None, false), new.places(None, false));
    old.skeleton.len() == new.skeleton.len()
        && old.skeleton.iter().enumerate().all(|(i, j)| {
            new.skeleton.iter().position(|n| n.name == j.name).is_some_and(|k| {
                let near = (0..4).all(|c| (0..3).all(|r| (a[i][c][r] - b[k][c][r]).abs() < 0.05));
                near && above(old, i) == above(new, k)
            })
        })
}

/// Um script que o Plutonium abre sozinho: ele procura o modelo no mapa e prende nele as caixas de colisão que o jogo já tem.
/// Fica num arquivo à parte porque um script grande pode não aceitar nem mais um nome.
fn solid_script(game: ff::Game, model: &str, (mode, kind): (&str, &str), boxes: &[Solid]) -> String {
    let names: std::collections::BTreeSet<String> = boxes.iter().map(|b| box_name(kind, b)).collect();
    let mut cached: String = names.iter().map(|n| format!("\tprecachemodel( \"{n}\" );\n")).collect();
    let held = if game == ff::Game::WorldAtWar { "" } else { ", obj" };
    let made: String = boxes.iter().enumerate().map(|(i, b)| format!("\tboxes[{i}] = codrar_box( \"{}\", ( {:.1}, {:.1}, {:.1} ){held} );\n", box_name(kind, b), b.at[0], b.at[1], b.at[2])).collect();
    if game == ff::Game::BlackOps && mode == "sp" {
        // Essa pasta também vale no menu e na campanha, que não têm as caixas.
        cached.insert_str(0, "\tif ( getdvar( \"zombiemode\" ) != \"1\" )\n\t\treturn;\n\n");
    }
    let base = match game {
        ff::Game::WorldAtWar => include_str!("solid_t4.gsc").replace("\r\n", "\n"),
        ff::Game::BlackOps => include_str!("solid.gsc").replace("\r\n", "\n").replace("init()", "main()"),
        ff::Game::BlackOps2 => include_str!("solid.gsc").replace("\r\n", "\n"),
    };
    base.replace("MODEL", model).replace("//PRECACHE\n", &cached).replace("//BOXES\n", &made)
}

/// O modelo invisível do jogo que tem o tamanho de uma caixa.
fn box_name(kind: &str, b: &Solid) -> String {
    format!("collision_{kind}_{0}x{0}x{1}", b.side, b.tall)
}

/// Um modelo lido de um arquivo, pronto para entrar.
pub(crate) struct Read {
    pub model: Model,
    /// Algo quase transparente ficou de fora.
    pub glass: bool,
    /// Se ele é de outro jogo, as imagens dele.
    pub carried: Option<Bag>,
}

/// O que veio de outro jogo junto com um modelo.
pub(crate) struct Bag {
    pub game: ff::Game,
    pub images: HashMap<String, Image>,
    /// As imagens de cor que não foram achadas.
    pub lost: Vec<String>,
}

impl Read {
    /// O modelo com as texturas, para mostrar na tela.
    pub fn scene(self, file: &Path) -> crate::scene::Scene {
        match self.carried {
            Some(c) => crate::scene::Scene::new(self.model, &|n| c.images.get(n).map(|i| Image { width: i.width, height: i.height, rgba: i.rgba.clone(), label: String::new() }).ok_or(crate::scene::Why::Lost)),
            None => crate::scene::from_model(self.model, Some(file)),
        }
    }
}

/// Lê o arquivo e junta os materiais que dão na mesma: os iguais, e os que só têm uma cor, que passam a dividir uma imagem.
/// `keep` diz que materiais já existem no pacote e ficam como estão.
pub(crate) fn read_model(new: &NewModel, keep: &dyn Fn(&str) -> bool) -> Result<Read, RustyRarError> {
    if let Some(item) = &new.item {
        let c = crate::scene::carried(&new.glb, item)?;
        let (mut model, mut lost) = (c.model, vec![]);
        for x in &mut model.materials {
            if x.image.as_ref().is_none_or(|n| !c.images.contains_key(n)) {
                lost.push(x.image.take().unwrap_or_else(|| x.name.clone()));
                x.tint = Some([128, 128, 128, 255]);
            }
        }
        // O osso único de muitos objetos não tem nome. Este é o que os jogos dão à origem de um modelo.
        if let [only] = &mut model.skeleton[..] && only.name.is_empty() {
            only.name = "tag_origin".into();
        }
        // Os materiais que só mudavam nos ajustes ficam iguais aqui.
        let alike = |a: &Material, b: &Material| (&a.image, &a.bump, &a.shine, a.cutout, a.blend) == (&b.image, &b.bump, &b.shine, b.cutout, b.blend);
        let first: Vec<usize> = model.materials.iter().enumerate().map(|(i, m)| model.materials[..i].iter().position(|o| alike(o, m)).unwrap_or(i)).collect();
        model.lods.iter_mut().flat_map(|l| &mut l.parts).for_each(|p| p.material = first[p.material]);
        return Ok(Read { model, glass: false, carried: Some(Bag { game: c.game, images: c.images, lost }) });
    }
    let mut model = Model::from_glb(&fs::read(&new.glb)?)?;
    let bare = |m: &Material| m.image.is_none() && m.embedded.is_none() && !keep(&m.name);
    // Uma casca de vidro ficaria opaca e taparia o que está dentro, como a córnea de um olho.
    let glass = |m: &Material| m.blend && bare(m) && m.tint.is_some_and(|t| t[3] < 128);
    let parts = &mut model.lods[0].parts;
    let clear = parts.iter().filter(|p| glass(&model.materials[p.material])).count();
    let dropped = clear > 0 && clear < parts.len();
    if dropped {
        parts.retain(|p| !glass(&model.materials[p.material]));
    }

    // Com os ossos do jogo, são eles que dizem o lugar e a frente.
    if new.upright && new.bones.is_none() {
        let [low, high] = model.corners();
        let middle = [0, 1].map(|k| (low[k] + high[k]) / 2.0);
        // A frente de um .glb é o Y negativo daqui, e a do jogo é o X.
        for v in model.lods[0].parts.iter_mut().flat_map(|p| &mut p.vertices) {
            v.at = [middle[1] - v.at[1], v.at[0] - middle[0], v.at[2] - low[2]];
            v.normal = [-v.normal[1], v.normal[0], v.normal[2]];
        }
    }

    let parts = &mut model.lods[0].parts;
    let used: std::collections::BTreeSet<usize> = parts.iter().map(|p| p.material).collect();
    let same = |a: &Material, b: &Material| (&a.image, &a.embedded, a.tint, a.cutout, a.blend, &a.glow, a.both_sides) == (&b.image, &b.embedded, b.tint, b.cutout, b.blend, &b.glow, b.both_sides);
    let mut first: HashMap<usize, usize> = HashMap::new();
    for &i in &used {
        let m = &model.materials[i];
        let twin = used.range(..i).copied().find(|&j| !keep(&m.name) && !keep(&model.materials[j].name) && same(m, &model.materials[j]));
        first.insert(i, twin.unwrap_or(i));
    }
    parts.iter_mut().for_each(|p| p.material = first[&p.material]);

    let mut colors: Vec<usize> = parts.iter().map(|p| p.material).filter(|&i| bare(&model.materials[i])).collect();
    colors.sort_unstable();
    colors.dedup();
    if colors.len() > 1 && colors.len() <= 64 {
        // Oito cores por linha, em quadrados de 16 pixels.
        let sheet = image::RgbaImage::from_fn(128, 128, |x, y| {
            let c = colors.get((y / 16 * 8 + x / 16) as usize).and_then(|&i| model.materials[i].tint);
            image::Rgba(c.map_or([255; 4], |c| [c[0], c[1], c[2], 255]))
        });
        let mut png = std::io::Cursor::new(Vec::new());
        sheet.write_to(&mut png, image::ImageFormat::Png).map_err(|e| RustyRarError::Other(e.to_string()))?;
        for p in parts.iter_mut() {
            let Some(k) = colors.iter().position(|&i| i == p.material) else { continue };
            let uv = [(k % 8) as f32 / 8.0 + 1.0 / 16.0, (k / 8) as f32 / 8.0 + 1.0 / 16.0];
            p.vertices.iter_mut().for_each(|v| v.uv = uv);
            p.material = model.materials.len();
        }
        model.materials.push(Material { name: "cores".into(), embedded: Some(png.into_inner()), ..Default::default() });
    }
    Ok(Read { model, glass: dropped, carried: None })
}

/// A imagem das cores de um material no formato do jogo.
fn picture(m: &Material, glb: &Path, bag: Option<&Bag>, version: u8, code: u8) -> Result<Vec<u8>, RustyRarError> {
    // Num material opaco, a transparência guarda outra coisa ou nada, e em DXT1 viraria manchas pretas.
    let ready = |width: usize, height: usize, mut rgba: Vec<u8>| {
        if code == 0xb {
            rgba.iter_mut().skip(3).step_by(4).for_each(|a| *a = 255);
        }
        convert::ready(Image { width, height, rgba, label: String::new() }, version, code)
    };
    if let Some(i) = bag.and_then(|b| b.images.get(m.image.as_ref()?)) {
        // Comprimida em blocos, como as do jogo, ela ocupa oito vezes menos.
        return ready(i.width, i.height, i.rgba.clone());
    }
    let beside = m.image.as_deref().filter(|u| !u.starts_with("data:")).map(|u| glb.with_file_name("").join(u.replace("%20", " "))).filter(|p| p.is_file());
    let data = match (&m.embedded, beside) {
        (Some(d), _) => d.clone(),
        (None, Some(p)) => fs::read(p)?,
        (None, None) if m.image.is_some() => return other(t!("A textura {} não foi achada. No programa em que você fez o modelo, exporte com as imagens dentro do .glb.", "The texture {} was not found. In the program you made the model with, export with the images inside the .glb.", m.image.as_deref().unwrap_or_default())),
        // Sem imagem, uma de uma cor só.
        (None, None) => {
            let c = m.tint.unwrap_or([200, 200, 200, 255]);
            return ready(16, 16, c.repeat(256));
        }
    };
    let mut i = image::load_from_memory(&data).map_err(|e| RustyRarError::Other(t!("A textura do modelo não pôde ser lida: {e}", "The model texture could not be read: {e}")))?.into_rgba8();
    // A cor do material tinge a imagem.
    if let Some(c) = m.tint.filter(|c| c[..3] != [255; 3]) {
        i.pixels_mut().for_each(|p| (0..3).for_each(|k| p.0[k] = (u16::from(p.0[k]) * u16::from(c[k]) / 255) as u8));
    }
    // O material simples não brilha, e então o que brilha entra claro na imagem.
    if let Some(g) = m.glow.as_deref().and_then(|g| image::load_from_memory(g).ok()) {
        let g = image::imageops::resize(&g.into_rgba8(), i.width(), i.height(), image::imageops::FilterType::Triangle);
        i.pixels_mut().zip(g.pixels()).for_each(|(p, g)| (0..3).for_each(|k| p.0[k] = p.0[k].saturating_add(g.0[k])));
    }
    let (width, height) = (i.width() as usize, i.height() as usize);
    ready(width, height, i.into_raw())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cada_jogo_tem_o_script_de_colisao_dele() {
        let boxes = [Solid { side: 32, tall: 128, at: [0.0, -4.0, 64.0] }, Solid { side: 32, tall: 128, at: [32.0, -4.0, 64.0] }];
        let make = |game, k: usize| solid_script(game, "peca", modes(game)[k], &boxes);
        let two = make(ff::Game::BlackOps2, 0);
        assert!(two.contains("\ninit()\n{\n\tprecachemodel( \"collision_player_32x32x128\" );\n\tlevel thread") && two.contains("boxes[1] = codrar_box( \"collision_player_32x32x128\", ( 32.0, -4.0, 64.0 ), obj );"), "{two}");
        assert!(make(ff::Game::BlackOps2, 1).contains("collision_clip_32x32x128"));
        // No menu e na campanha do BO1, o jogo não tem as caixas.
        let one = make(ff::Game::BlackOps, 0);
        assert!(one.contains("\nmain()\n{\n\tif ( getdvar( \"zombiemode\" ) != \"1\" )") && one.contains("collision_geo_32x32x128"), "{one}");
        assert!(!make(ff::Game::BlackOps, 1).contains("zombiemode"));
        let first = make(ff::Game::WorldAtWar, 0);
        assert!(first.contains("spawncollision(") && first.contains("boxes[0] = codrar_box( \"collision_geo_32x32x128\", ( 0.0, -4.0, 64.0 ) );"), "{first}");
        for t in [two, one, first] {
            assert!(!["MODEL", "//PRECACHE", "//BOXES", "\r"].iter().any(|w| t.contains(w)), "{t}");
        }
    }
}
