//! Um modelo com as texturas dele, para mostrar em 3D.
pub use crate::formats::fastfile::Carried;
use crate::RustyRarError;
use crate::formats::cod_fmt;
use crate::pending;
use codrar_formats::anim::Anim;
use codrar_formats::fastfile::Game;
use codrar_formats::image::{self, Image};
use codrar_formats::lang::tr;
use codrar_formats::mesh::{Look, Model, Texture, draw};
use rayon::prelude::*;
use std::fs;
use std::path::{Component, Path, PathBuf};

pub struct Scene {
    pub model: Model,
    /// Na ordem dos materiais do modelo.
    pub textures: Vec<Option<Texture>>,
    /// Imagens e materiais que o modelo usa e que não aparecem, e o motivo.
    pub missing: Vec<(String, Why)>,
}

/// Por que uma textura não aparece.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Why {
    /// O pacote só cita o material, que está em outro.
    Cited,
    /// O material não tem uma imagem de cores.
    Plain,
    /// A imagem não está em nenhum lugar conhecido.
    Lost,
    /// A imagem foi achada, mas o formato dela não é lido.
    Unread,
}

impl Why {
    pub fn text(self) -> &'static str {
        match self {
            Self::Cited => tr("o material está em outro pacote, que não foi achado", "the material is in another package, which was not found"),
            Self::Plain => tr("o material não tem imagem de cores", "the material has no color image"),
            Self::Lost => tr("a imagem não está no pacote nem nos arquivos do jogo ou do mod", "the image is not in the package nor in the game or mod files"),
            Self::Unread => tr("o CODRAR ainda não lê o formato da imagem", "CODRAR cannot read the format of the image yet"),
        }
    }
}

pub struct Colors {
    /// Cada modelo de um .ff com os materiais dele, a imagem de cada um e o motivo se ela não aparece.
    pub models: Vec<(String, Vec<(String, Option<String>, Option<Why>)>)>,
    /// Os modelos que não puderam ser lidos.
    pub broken: Vec<(String, String)>,
}

/// Confere as texturas de todos os modelos de um .ff.
pub fn colors(archive: &Path) -> Result<Colors, RustyRarError> {
    cod_fmt::colors(&pending::live(archive))
}

impl Scene {
    pub(crate) fn new(model: Model, find: &(dyn Fn(&str) -> Result<Image, Why> + Sync)) -> Self {
        let found: Vec<Result<Texture, Option<Why>>> = model
            .materials
            .par_iter()
            .map(|m| {
                let inside = m.embedded.as_deref().and_then(|b| picture("", b));
                let plain = || m.tint.filter(|_| m.image.is_none() && m.embedded.is_none()).map(|c| Image { width: 1, height: 1, rgba: c.to_vec(), label: String::new() });
                let image = match (inside.or_else(plain), &m.image) {
                    (Some(i), _) => Ok(i),
                    (None, Some(name)) => find(name).map_err(Some),
                    // Num .glb, um material sem imagem é comum.
                    (None, None) => Err(if m.outside { Some(Why::Cited) } else { m.name.contains('/').then_some(Why::Plain) }),
                };
                image.map(|i| Texture::new(&i))
            })
            .collect();
        let mut missing: Vec<(String, Why)> = model.materials.iter().zip(&found).filter_map(|(m, f)| Some((m.image.clone().unwrap_or_else(|| m.name.clone()), (*f.as_ref().err()?)?))).collect();
        let textures = found.into_iter().map(Result::ok).collect();
        missing.sort();
        missing.dedup();
        Self { model, textures, missing }
    }

    /// Põe outro modelo na mão deste, com as texturas dele.
    pub(crate) fn hold(&mut self, other: Self) {
        let before = self.model.materials.len();
        self.model.attach(other.model);
        // Com ossos demais, o outro fica de fora.
        if self.model.materials.len() > before {
            self.textures.extend(other.textures);
            self.missing.extend(other.missing);
            self.missing.sort();
            self.missing.dedup();
        }
    }
}

/// Os modelos que mostram uma animação.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Cast {
    pub body: String,
    /// Numa animação de arma, a arma na mão.
    pub held: Option<String>,
}

/// Uma animação e os modelos que podem mostrá-la.
pub struct Show {
    pub name: String,
    pub game: Game,
    pub anim: Anim,
    /// Nada se nenhum modelo do pacote tem os ossos dela.
    pub scene: Option<Scene>,
    pub cast: Cast,
    /// Os outros modelos que servem, os melhores primeiro.
    pub bodies: Vec<String>,
    pub held: Vec<String>,
    /// É uma animação das mãos do jogador.
    pub first_person: bool,
    /// O modelo tem a maior parte dos ossos da animação.
    pub fits: bool,
    /// O outro pacote de onde vieram os modelos.
    pub house: Option<PathBuf>,
    /// O meio e o tamanho do espaço que o movimento ocupa, no lugar e andando.
    pub(crate) frames: [([f32; 3], f32); 2],
}

impl Show {
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn new(name: String, game: Game, anim: Anim, scene: Option<Scene>, cast: Cast, bodies: Vec<String>, held: Vec<String>, first_person: bool) -> Self {
        let frames = [false, true].map(|walk| {
            let Some(s) = &scene else { return ([0.0; 3], 1.0) };
            // Alguns momentos bastam para saber onde o corpo passa.
            let spots: Vec<[f32; 3]> = (0..=6u16)
                .into_par_iter()
                .flat_map_iter(|k| {
                    let m = s.model.posed(usize::MAX, &s.model.places(Some((&anim, f32::from(anim.last) * f32::from(k) / 6.0)), walk), None);
                    m.lods.into_iter().flat_map(|l| l.parts).flat_map(|p| p.vertices).map(|v| v.at).collect::<Vec<_>>()
                })
                .collect();
            if spots.is_empty() {
                return ([0.0; 3], 1.0);
            }
            // O jogo esconde uma peça jogando-a para longe: ela não conta.
            let sides: [[f32; 2]; 3] = std::array::from_fn(|k| {
                let mut line: Vec<f32> = spots.iter().map(|p| p[k]).collect();
                line.sort_unstable_by(f32::total_cmp);
                let (low, high) = (line[line.len() / 50], line[line.len() - 1 - line.len() / 50]);
                let room = (high - low).max(1.0) * 1.5;
                [line[0].max(low - room), line[line.len() - 1].min(high + room)]
            });
            let center = sides.map(|s| (s[0] + s[1]) / 2.0);
            let within = |p: &[f32; 3]| (0..3).all(|k| (sides[k][0]..=sides[k][1]).contains(&p[k]));
            let far = spots.iter().filter(|p| within(p)).map(|p| (0..3).map(|k| (p[k] - center[k]).powi(2)).sum::<f32>()).fold(0.0, f32::max).sqrt();
            (center, far.max(0.01))
        });
        Self { name, game, anim, scene, cast, bodies, held, first_person, fits: false, house: None, frames }
    }

    /// O modelo num quadro da animação. `walk` leva junto o caminho que o personagem anda.
    pub fn at(&self, frame: f32, walk: bool, lod: usize) -> Option<Model> {
        let m = &self.scene.as_ref()?.model;
        Some(m.posed(lod, &m.places(Some((&self.anim, frame)), walk), Some(self.frames[usize::from(walk)])))
    }

    /// O modelo, as texturas e a animação num .glb, para abrir no Blender.
    pub fn to_glb(&self) -> Option<Vec<u8>> {
        let s = self.scene.as_ref()?;
        let png = |t: &Option<Texture>| {
            let i = t.as_ref()?.image();
            let mut out = std::io::Cursor::new(vec![]);
            ::image::RgbaImage::from_raw(i.width as u32, i.height as u32, i.rgba)?.write_to(&mut out, ::image::ImageFormat::Png).ok()?;
            Some(out.into_inner())
        };
        let pictures: Vec<_> = s.textures.par_iter().map(png).collect();
        Some(s.model.to_animated_glb(Some((&self.name, &self.anim)), &pictures))
    }
}

/// Se um item é uma animação de um .ff.
pub fn is_anim(path: &str) -> bool {
    path.to_ascii_lowercase().starts_with("xanim/")
}

/// Uma animação de um .ff. `cast` escolhe os modelos, e `other` é outro .ff onde procurá-los.
pub fn animation(archive: &Path, entry: &str, cast: Option<&Cast>, other: Option<&Path>) -> Result<Show, RustyRarError> {
    cod_fmt::show(&pending::live(archive), entry, cast, other.map(pending::live).as_deref())
}

/// Os lados de onde um modelo mais leve é comparado com o original: em volta, de cima e de baixo.
const SIDES: [(f32, f32); 6] = [(-1.57, 0.1), (0.0, 0.1), (1.57, 0.1), (3.14, 0.1), (-0.8, 1.0), (0.8, -1.0)];
const VIEW: (usize, usize) = (320, 320);

impl Scene {
    /// Este modelo com perto de cada quantidade de triângulos. Se algo aparece diferente, como a pele atravessando a roupa,
    /// ele fica com mais triângulos do que o pedido.
    pub fn lighter(&self, goals: &[usize]) -> Vec<Model> {
        let shots = |m: &Model| -> Vec<Vec<u8>> { SIDES.par_iter().map(|&(yaw, pitch)| draw(m, &self.textures, &Look { yaw, pitch, ..Default::default() }, VIEW.0, VIEW.1)).collect() };
        let base = self.model.reduced(400_000, 0.0003);
        let want = shots(&base);
        let make = |&goal: &usize| {
            // Cada tentativa tem uns 40% a mais. A última mal sai do lugar.
            let more = std::iter::successors(Some(goal), |g| Some(g * 7 / 5)).take_while(|&g| g <= goal.max(100_000));
            more.map(|g| base.reduced(g, 0.01)).find(|m| shots(m).iter().zip(&want).all(|(a, b)| same_look(a, b))).unwrap_or_else(|| base.reduced(goal, 0.0005))
        };
        goals.par_iter().map(make).collect()
    }
}

/// Se quase todo ponto de `new` tem uma cor parecida com a que havia ali ou bem ao lado em `old`.
fn same_look(new: &[u8], old: &[u8]) -> bool {
    let (w, h) = VIEW;
    let px = |b: &[u8], x: usize, y: usize| -> [i32; 4] { std::array::from_fn(|k| i32::from(b[(y * w + x) * 4 + k])) };
    let (mut odd, mut seen) = (0, 0);
    for y in 2..h - 2 {
        for x in 2..w - 2 {
            let p = px(new, x, y);
            let around = || (y - 2..=y + 2).flat_map(|b| (x - 2..=x + 2).map(move |a| (a, b)));
            seen += usize::from(p[3] > 0);
            let near = |q: [i32; 4]| (0..4).map(|k| (p[k] - q[k]).abs()).sum::<i32>() < 90;
            odd += usize::from(!near(px(old, x, y)) && !around().any(|(a, b)| near(px(old, a, b))));
        }
    }
    odd * 2000 <= seen
}

/// Se um item pode ser visto em 3D: um modelo ou um material de um .ff, ou um .glb.
pub fn is_model(path: &str) -> bool {
    let p = path.to_ascii_lowercase();
    p.ends_with(".glb") || (p.starts_with("xmodel/") || p.starts_with("material/")) && p.ends_with(".json")
}

/// O modelo de um item de um .ff.
pub fn from_package(archive: &Path, entry: &str) -> Result<Scene, RustyRarError> {
    cod_fmt::scene(&pending::live(archive), entry)
}

/// Os modelos que estão inteiros num .ff.
pub fn models(archive: &Path) -> Result<Vec<String>, RustyRarError> {
    let all = cod_fmt::paths(&pending::live(archive), &crate::CancelToken::new())?;
    Ok(all.into_iter().filter(|(p, cited)| !cited && p.starts_with("xmodel/")).map(|x| x.0).collect())
}

/// Um modelo de um pacote com as imagens dele inteiras, para levar a outro jogo.
pub fn carried(archive: &Path, entry: &str) -> Result<Carried, RustyRarError> {
    cod_fmt::carried(&pending::live(archive), entry)
}

/// Um .glb. As texturas são procuradas a partir da pasta em que ele está, se ele vier do disco.
pub fn from_glb(data: &[u8], file: Option<&Path>) -> Result<Scene, RustyRarError> {
    Ok(from_model(Model::from_glb(data)?, file))
}

/// Um modelo já lido. As texturas são procuradas a partir da pasta de `file`.
pub fn from_model(model: Model, file: Option<&Path>) -> Scene {
    let folder = file.and_then(Path::parent);
    let find = |uri: &str| {
        let plain = uri.replace("%20", " ");
        // Só um caminho a partir da pasta: um endereço de rede faria o Windows entrar em outro computador.
        let relative = |c: Component| matches!(c, Component::Normal(_) | Component::CurDir | Component::ParentDir);
        let at = Path::new(&plain).components().all(relative).then(|| folder.map(|f| f.join(&plain))).flatten().ok_or(Why::Lost)?;
        // A extração pode ter convertido as imagens que o modelo cita.
        ["", "iwi", "png", "dds", "jpg", "tga"].iter().find_map(|ext| {
            let p = if ext.is_empty() { at.clone() } else { at.with_extension(ext) };
            picture(&p.to_string_lossy(), &fs::read(&p).ok()?)
        }).ok_or(Why::Lost)
    };
    Scene::new(model, &find)
}

/// Uma imagem dos jogos ou comum.
pub(crate) fn picture(name: &str, data: &[u8]) -> Option<Image> {
    if image::is_image(data) {
        return image::decode(data).ok();
    }
    let i = match ::image::guess_format(data) {
        Ok(f) => ::image::load_from_memory_with_format(data, f).ok()?,
        Err(_) if name.to_ascii_lowercase().ends_with(".tga") => ::image::load_from_memory_with_format(data, ::image::ImageFormat::Tga).ok()?,
        Err(_) => return None,
    }
    .to_rgba8();
    Some(Image { width: i.width() as usize, height: i.height() as usize, rgba: i.into_raw(), label: String::new() })
}

pub(crate) fn not_a_model<T>() -> Result<T, RustyRarError> {
    Err(RustyRarError::Other(tr("Este item não é um modelo.", "This item is not a model.").into()))
}
