//! Leitura e decodificação do item selecionado, fora da linha da interface.
use eframe::egui;
use crate::app::Kind;
use rustyrar_core::cod::{audio, image as cod_image, sound, text};
use rustyrar_core::cod::lang::tr;
use rustyrar_core::scene::{self, Cast, Scene, Show};
use rustyrar_core::{gsc, read_entry};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::mpsc::{Receiver, Sender, channel};

pub struct Request {
    pub serial: u64,
    /// Pacote, ou o próprio arquivo quando `entry` é vazio.
    pub file: PathBuf,
    pub entry: Option<String>,
    pub password: Option<String>,
    /// De um modelo, o texto dele em vez da forma em 3D.
    pub data: bool,
    /// De uma animação, os modelos escolhidos e o pacote deles.
    pub cast: Option<Cast>,
    pub house: Option<PathBuf>,
}

pub enum Content {
    Image(Arc<cod_image::Image>),
    Audio(Sound),
    Text { text: String, truncated: bool },
    Script(Script),
    Model(Arc<Scene>),
    Anim(Arc<Show>),
    Hex(String),
    Error(String),
}

/// Script compilado do BO2.
pub struct Script {
    pub source: Result<String, String>,
    pub dump: String,
    pub dump_cut: bool,
}

pub struct Sound {
    pub pcm: Arc<audio::Pcm>,
    pub peaks: Vec<f32>,
}

pub struct Reply {
    pub serial: u64,
    pub size: u64,
    pub raw: Arc<Vec<u8>>,
    pub content: Content,
}

const TEXT_LIMIT: usize = 512 * 1024;
const SCRIPT_DUMP: usize = 32 * 1024;
const READ_LIMIT: usize = 512 * 1024 * 1024;

pub fn start(ctx: egui::Context) -> (Sender<Request>, Receiver<Reply>) {
    let (tx, requests) = channel::<Request>();
    let (replies, rx) = channel();
    std::thread::spawn(move || {
        while let Ok(mut r) = requests.recv() {
            // Ao passar rápido pela lista, só o último item interessa.
            while let Ok(newer) = requests.try_recv() {
                r = newer;
            }
            if replies.send(load(&r)).is_err() {
                break;
            }
            ctx.request_repaint();
        }
    });
    (tx, rx)
}

fn load(r: &Request) -> Reply {
    if let Some(entry) = r.entry.as_deref().filter(|e| scene::is_anim(e) && crate::solid::game_of(&r.file).is_some()) {
        let content = match scene::animation(&r.file, entry, r.cast.as_ref(), r.house.as_deref()) {
            Ok(s) => Content::Anim(Arc::new(s)),
            Err(e) => Content::Error(crate::app::sentence(&e.to_string())),
        };
        return Reply { serial: r.serial, size: 0, raw: Arc::default(), content };
    }
    if let (Some(entry), false) = (r.entry.as_deref().filter(|e| scene::is_model(e) && !e.ends_with(".glb")), r.data) {
        let content = match scene::from_package(&r.file, entry) {
            Ok(s) => Some(Content::Model(Arc::new(s))),
            // Um material sem imagem de cores aparece em texto.
            Err(_) if entry.starts_with("material/") => None,
            Err(e) => Some(Content::Error(crate::app::sentence(&e.to_string()))),
        };
        if let Some(content) = content {
            return Reply { serial: r.serial, size: 0, raw: Arc::default(), content };
        }
    }
    let read = match &r.entry {
        Some(e) => read_entry(&r.file, e, r.password.as_deref(), READ_LIMIT).map(|x| x.0).map_err(|e| e.to_string()),
        None => match std::fs::metadata(&r.file) {
            Ok(m) if m.len() > READ_LIMIT as u64 => Err(tr("Arquivo grande demais para a prévia.", "This file is too large to preview.").into()),
            _ => std::fs::read(&r.file).map_err(|e| e.to_string()),
        },
    };
    let (raw, content) = match read {
        Ok(b) => {
            let c = if b.starts_with(b"glTF") {
                match scene::from_glb(&b, r.entry.is_none().then_some(&*r.file)) {
                    Ok(s) => Content::Model(Arc::new(s)),
                    Err(e) => Content::Error(crate::app::sentence(&e.to_string())),
                }
            } else {
                decode(&b, r.entry.as_deref().unwrap_or(&r.file.to_string_lossy()))
            };
            (b, c)
        }
        Err(e) => (Vec::new(), Content::Error(crate::app::sentence(&e))),
    };
    Reply { serial: r.serial, size: raw.len() as u64, raw: Arc::new(raw), content }
}

fn decode(b: &[u8], name: &str) -> Content {
    if gsc::is_compiled(b) {
        return Content::Script(Script {
            source: gsc::decompile(name, b).map(|t| text::decode(&t).replace("\r\n", "\n")).map_err(|e| crate::app::sentence(&e.to_string())),
            dump: hex(&b[..b.len().min(SCRIPT_DUMP)]),
            dump_cut: b.len() > SCRIPT_DUMP,
        });
    }
    if cod_image::is_image(b) {
        return match cod_image::decode(b) {
            Ok(i) => Content::Image(Arc::new(i)),
            Err(e) => Content::Error(crate::app::sentence(&e.to_string())),
        };
    }
    if audio::is_audio(b) {
        return match audio::decode(b).and_then(audio::Audio::into_pcm) {
            Ok(p) => Content::Audio(Sound { peaks: peaks(&p), pcm: Arc::new(p) }),
            Err(e) => Content::Error(crate::app::sentence(&e.to_string())),
        };
    }
    let ext = name.rsplit_once('.').map_or(String::new(), |x| x.1.to_ascii_lowercase());
    if Kind::of(name) == Kind::Audio {
        if let Ok(p) = sound::read(b, &ext) {
            return Content::Audio(Sound { peaks: peaks(&p), pcm: Arc::new(p) });
        }
    }
    // O TGA não tem marca no começo: vale a extensão.
    if let Ok(format) = image::guess_format(b).or_else(|e| if ext == "tga" { Ok(image::ImageFormat::Tga) } else { Err(e) }) {
        let mut reader = image::ImageReader::with_format(std::io::Cursor::new(b), format);
        let mut limits = image::Limits::default();
        limits.max_image_width = Some(16384);
        limits.max_image_height = Some(16384);
        reader.limits(limits);
        if let Ok(i) = reader.decode() {
            let rgba = i.to_rgba8();
            return Content::Image(Arc::new(cod_image::Image {
                width: rgba.width() as usize,
                height: rgba.height() as usize,
                rgba: rgba.into_raw(),
                label: format!("{format:?}").to_uppercase(),
            }));
        }
    }
    let head = &b[..b.len().min(TEXT_LIMIT)];
    // Alguns textos dos jogos terminam com um byte zero.
    let body = &head[..head.iter().rposition(|&c| c != 0).map_or(0, |p| p + 1)];
    let odd = body.iter().filter(|&&c| c < 9 || (c > 13 && c < 32 && c != 27)).count();
    if !body.contains(&0) && odd * 50 <= body.len() {
        return Content::Text { text: text::decode(gsc::without_header(body)).replace("\r\n", "\n").replace('\t', "    "), truncated: b.len() > TEXT_LIMIT };
    }
    Content::Hex(hex(&b[..b.len().min(4096)]))
}

fn hex(b: &[u8]) -> String {
    use std::fmt::Write;
    let mut out = String::new();
    for (i, row) in b.chunks(16).enumerate() {
        let _ = write!(out, "{:05X}  ", i * 16);
        for k in 0..16 {
            let _ = match row.get(k) {
                Some(v) => write!(out, "{v:02X} "),
                None => write!(out, "   "),
            };
        }
        out.push(' ');
        out.extend(row.iter().map(|&c| if (32..127).contains(&c) { char::from(c) } else { '.' }));
        out.push('\n');
    }
    out
}

fn peaks(p: &audio::Pcm) -> Vec<f32> {
    const N: usize = 600;
    let step = p.samples.len().div_ceil(N).max(1);
    p.samples.chunks(step).map(|c| c.iter().map(|s| f32::from(s.unsigned_abs())).fold(0.0, f32::max) / 32768.0).collect()
}
