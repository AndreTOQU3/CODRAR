//! As texturas de um modelo. Muitos pacotes só citam um material, que está em outro que o jogo carrega junto.
use super::*;
use crate::scene::{Colors, Why};
use codrar_formats::image::Image;
use codrar_formats::mesh::{self, Material};

/// Os materiais de um pacote, pelo nome em minúsculas.
type Shelf = HashMap<String, Material>;

/// O que já se leu dos outros pacotes, e quando cada um foi mudado.
static SHELVES: Mutex<Option<HashMap<PathBuf, (Option<std::time::SystemTime>, Arc<Shelf>)>>> = Mutex::new(None);

fn shelf(path: &Path) -> Option<Arc<Shelf>> {
    let time = fs::metadata(path).ok()?.modified().ok();
    let mut all = SHELVES.lock().unwrap_or_else(|e| e.into_inner());
    let all = all.get_or_insert_default();
    if let Some((_, s)) = all.get(path).filter(|s| s.0 == time) {
        return Some(s.clone());
    }
    // Um pacote que não abre não é tentado de novo a cada modelo.
    let read = Zone::open(path, &|_, _| true).map(|z| mesh::materials(&z)).unwrap_or_default();
    let s = Arc::new(read.into_iter().map(|m| (m.name.to_lowercase(), m)).collect::<Shelf>());
    all.insert(path.to_path_buf(), (time, s.clone()));
    Some(s)
}

/// Os pacotes do jogo que costumam ter o que os outros citam, do mais provável ao menos.
fn usual(game: ff::Game, name: &str) -> Vec<&'static str> {
    let mp = name.starts_with("mp_") || name.contains("_mp");
    let zombies = name.contains("zombie") || name.contains("zm_") || name == "mod.ff";
    let (first, rest): (&[&str], &[&str]) = match game {
        ff::Game::WorldAtWar if mp => (&["common_mp.ff", "localized_common_mp.ff", "code_post_gfx_mp.ff"], &["common.ff"]),
        ff::Game::WorldAtWar => (&["common.ff"], &["sniper.ff", "pel1b.ff", "common_mp.ff"]),
        ff::Game::BlackOps if mp => (&["common_mp.ff", "code_post_gfx_mp.ff"], &["common.ff"]),
        ff::Game::BlackOps if zombies => (&["common_zombie.ff", "code_post_gfx.ff"], &["zombie_theater.ff", "en_zombie_theater.ff", "en_zombie_pentagon.ff", "en_zombie_cod5_asylum.ff"]),
        ff::Game::BlackOps => (&["common.ff", "code_post_gfx.ff"], &["hue_city.ff", "int_escape.ff", "en_fullahead.ff", "en_pow.ff", "common_zombie.ff"]),
        ff::Game::BlackOps2 if zombies => (&["common_zm.ff", "patch_zm.ff", "zm_transit.ff"], &["so_zsurvival_zm_transit.ff", "so_zencounter_zm_buried.ff", "zm_prison.ff", "zm_highrise.ff", "zm_tomb.ff", "zm_nuked.ff", "patch_mp.ff", "common_mp.ff"]),
        ff::Game::BlackOps2 => (&["common_mp.ff", "patch_mp.ff"], &["mp_mirage.ff", "mp_concert.ff", "zm_transit.ff"]),
    };
    first.iter().chain(rest).copied().collect()
}

/// Uma cor só, que o próprio jogo faz.
fn built_in(name: &str) -> Option<Image> {
    let c: [u8; 4] = match name {
        // Um metal que só brilha: preto puro esconderia a forma.
        "$black" | "$black_3d" => [30, 30, 32, 255],
        "$white" => [255; 4],
        "$gray" | "$grey" => [128, 128, 128, 255],
        "$identitynormalmap" => [128, 128, 255, 255],
        _ => return None,
    };
    Some(Image { width: 1, height: 1, rgba: c.to_vec(), label: String::new() })
}

/// Um modelo tirado de um pacote, com as imagens que ele usa pelo nome.
pub struct Carried {
    pub game: ff::Game,
    pub model: Model,
    pub images: HashMap<String, Image>,
}

impl FastFile {
    /// Os pacotes em que um material citado por este pode estar.
    fn neighbours(&self) -> Vec<PathBuf> {
        let place = crate::pending::original(&self.path);
        let here = place.parent().unwrap_or(Path::new("."));
        let name = place.file_name().unwrap_or_default().to_string_lossy().to_lowercase();
        let mut out: Vec<PathBuf> = vec![];
        let game = crate::games::of(&place).or_else(|| crate::games::root(self.game)).map(|r| r.join("zone"));
        let own = game.as_ref().is_some_and(|z| here.starts_with(z));
        let folders: Vec<PathBuf> = game.iter().flat_map(|z| fs::read_dir(z).into_iter().flatten().flatten().map(|e| e.path()).filter(|p| p.is_dir())).collect();
        let mut add = |p: PathBuf| {
            if p != place && !out.contains(&p) && p.is_file() {
                out.push(p);
            }
        };
        if !own {
            // Os outros pacotes do mesmo mod. O jogo todo não caberia aqui.
            let mut near: Vec<PathBuf> = fs::read_dir(here).into_iter().flatten().flatten().map(|e| e.path()).filter(|p| p.extension().is_some_and(|e| e.eq_ignore_ascii_case("ff"))).collect();
            near.sort_by_key(|p| p.file_name().is_none_or(|n| !n.eq_ignore_ascii_case("mod.ff")));
            near.into_iter().take(8).for_each(&mut add);
        }
        // Um modo ou um pedaço de um mapa, como so_zclassic_zm_transit e zm_transit_gump_town, usa o que é do mapa.
        let stem = name.trim_end_matches(".ff");
        let maps = [stem.split_once("_gump_").map(|x| x.0), stem.starts_with("so_").then(|| stem.find("_zm_").map(|i| &stem[i + 1..])).flatten(), stem.strip_suffix("_patch"), stem.strip_prefix("localized_"), stem.split_once('_').filter(|x| x.0.len() == 2 && !matches!(x.0, "mp" | "zm" | "so")).map(|x| x.1)];
        let files = maps.into_iter().flatten().map(|m| format!("{m}.ff")).chain([format!("en_{name}"), format!("localized_{name}")]).chain(usual(self.game, &name).into_iter().map(str::to_owned));
        for f in files {
            folders.iter().for_each(|d| add(d.join(&f)));
        }
        out
    }

    /// Completa os materiais que este pacote só cita, e diz de que pacote veio cada um.
    fn borrow(&self, wanted: Vec<&mut Material>) -> HashMap<String, PathBuf> {
        let mut left: Vec<&mut Material> = wanted.into_iter().filter(|m| m.outside).collect();
        let mut from = HashMap::new();
        if left.is_empty() {
            return from;
        }
        // Na pasta que a pessoa carregou, o índice já diz onde cada material está.
        let folder = crate::library::loaded();
        let place = crate::pending::original(&self.path);
        let mut more: Vec<PathBuf> = folder.iter().flat_map(|f| left.iter().filter_map(|m| f.materials(&m.name).into_iter().find(|p| *p != place && ff::detect(p).is_ok_and(|g| g == self.game)))).collect();
        more.sort();
        more.dedup();
        for p in self.neighbours().into_iter().chain(more) {
            let Some(shelf) = shelf(&p) else { continue };
            left.retain_mut(|m| {
                let Some(found) = shelf.get(&m.name.to_lowercase()) else { return true };
                **m = found.clone();
                if let Some(i) = &m.image {
                    from.insert(i.clone(), p.clone());
                }
                false
            });
            if left.is_empty() {
                break;
            }
        }
        from
    }

    /// Uma imagem deste pacote, dos arquivos do jogo ou do pacote que emprestou o material.
    fn texture(&self, zone: &Zone, own: &HashMap<&str, usize>, from: &HashMap<String, PathBuf>, name: &str) -> Result<Image, Why> {
        if let Some(i) = built_in(name) {
            return Ok(i);
        }
        let mut why = Why::Lost;
        let at = own.get(name).copied();
        // Um nome com * vem dentro do pacote ou, solto, com _ no lugar.
        for n in [Some(name.to_owned()), name.contains('*').then(|| name.replace('*', "_"))].into_iter().flatten() {
            match self.external_image(&n) {
                Ok(Some(data)) => match picture(&n, &data) {
                    Some(i) => return Ok(i),
                    None => why = Why::Unread,
                },
                _ => continue,
            }
        }
        if let Some(i) = at.and_then(|i| picture(name, &zone.dds(i)?)) {
            return Ok(i);
        }
        if let Some(i) = self.version(zone, at, name) {
            return Ok(i);
        }
        let lender = from.get(name).and_then(|p| crate::formats::cod_fmt::house(p).ok()).and_then(|h| {
            let z = h.zone().ok()?;
            let i = z.assets.iter().position(|a| a.kind == "image" && !a.reference && a.name == name)?;
            z.dds(i).and_then(|d| picture(name, &d)).or_else(|| h.version(&z, Some(i), name))
        });
        lender.or_else(|| self.from_folder(name)).ok_or(why)
    }

    /// Uma imagem que está em outro arquivo da pasta que a pessoa carregou. As dos .iwd e dos .ipak já foram procuradas.
    fn from_folder(&self, name: &str) -> Option<Image> {
        let folder = crate::library::loaded()?;
        folder.images(name).into_iter().find_map(|(path, item)| match item {
            None => picture(&path.to_string_lossy(), &fs::read(&path).ok()?),
            Some(_) if path.extension().is_some_and(|e| e.eq_ignore_ascii_case("ff")) && ff::detect(&path).is_ok_and(|g| g == self.game) => {
                let h = crate::formats::cod_fmt::house(&path).ok()?;
                let z = h.zone().ok()?;
                let i = z.assets.iter().position(|a| a.kind == "image" && !a.reference && a.name.eq_ignore_ascii_case(name))?;
                z.dds(i).and_then(|d| picture(name, &d)).or_else(|| h.version(&z, Some(i), name))
            }
            Some(_) => None,
        })
    }

    /// Quando os .ipak têm versões diferentes de uma imagem, a que o pacote pede. Sem saber, a primeira.
    fn version(&self, zone: &Zone, at: Option<usize>, name: &str) -> Option<Image> {
        let hits = self.companions.get_or_init(|| self.scan_companions()).ipak.get(&ipak::name_hash(name))?;
        let asked = at.and_then(|i| zone.go(zone.root(i), "streamedParts[0].hash")).map(|s| zone.number(s) as u32);
        let (p, e) = hits.iter().find(|h| asked.is_some_and(|a| h.1.data_hash & 0x1FFF_FFFF == a & 0x1FFF_FFFF)).or(hits.first())?;
        picture(name, &ipak::read(p, e).ok()?)
    }

    fn own_images(zone: &Zone) -> HashMap<&str, usize> {
        zone.assets.iter().enumerate().filter(|a| a.1.kind == "image" && !a.1.reference).map(|(i, a)| (a.name.as_str(), i)).collect()
    }

    /// Um modelo com as texturas dele.
    pub(super) fn dressed(&self, zone: &Zone, mut model: Model) -> Scene {
        let from = self.borrow(model.materials.iter_mut().collect());
        let own = Self::own_images(zone);
        Scene::new(model, &|name| self.texture(zone, &own, &from, name))
    }

    /// Um modelo com as imagens dele inteiras, para ir a outro jogo: as das cores, do relevo e do brilho.
    pub fn carried(&self, i: usize) -> Result<Carried, RustyRarError> {
        self.unavailable(&self.items[i])?;
        let zone = self.zone()?;
        if zone.assets[i].kind != "xmodel" {
            return crate::scene::not_a_model();
        }
        let mut model = Model::from_zone(&zone, i)?;
        let from = self.borrow(model.materials.iter_mut().collect());
        let own = Self::own_images(&zone);
        let names: std::collections::BTreeSet<String> = model.materials.iter().flat_map(|m| [&m.image, &m.bump, &m.shine]).flatten().cloned().collect();
        let images: HashMap<String, Image> = names.into_par_iter().filter_map(|n| self.texture(&zone, &own, &from, &n).ok().map(|i| (n, i))).collect();
        Ok(Carried { game: self.game, model, images })
    }

    /// As texturas de todos os modelos, e o motivo de cada uma que não aparece.
    pub fn colors(&self) -> Result<Colors, RustyRarError> {
        let zone = self.zone()?;
        let read = |(i, a): (usize, &codrar_formats::zone::Asset)| Model::from_zone(&zone, i).map(|m| (a.name.clone(), m.materials)).map_err(|e| (a.name.clone(), e.to_string()));
        let all: Vec<Result<_, _>> = zone.assets.par_iter().enumerate().filter(|a| a.1.kind == "xmodel" && !a.1.reference).map(read).collect();
        let (mut models, mut broken): (Vec<(String, Vec<Material>)>, Vec<(String, String)>) = (vec![], vec![]);
        all.into_iter().for_each(|r| match r { Ok(m) => models.push(m), Err(e) => broken.push(e) });
        let from = self.borrow(models.iter_mut().flat_map(|m| &mut m.1).collect());
        let own = Self::own_images(&zone);
        let names: HashSet<&str> = models.iter().flat_map(|m| &m.1).filter_map(|m| m.image.as_deref()).collect();
        let why: HashMap<&str, Option<Why>> = names.into_par_iter().map(|n| (n, self.texture(&zone, &own, &from, n).err())).collect();
        let of = |m: &Material| {
            let w = match &m.image {
                Some(i) => why[i.as_str()],
                None => Some(if m.outside { Why::Cited } else { Why::Plain }),
            };
            (m.name.clone(), m.image.clone(), w)
        };
        Ok(Colors { models: models.iter().map(|(name, all)| (name.clone(), all.iter().map(of).collect())).collect(), broken })
    }
}
