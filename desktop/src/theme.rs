//! Temas da janela, fontes e estilo dos controles.
use eframe::egui::{self, Color32, CornerRadius, FontData, FontDefinitions, FontFamily, FontId, Stroke, TextStyle};
use serde::{Deserialize, Serialize};
use std::sync::Arc;
use std::sync::atomic::{AtomicU8, Ordering::Relaxed};

#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Default)]
pub enum Theme {
    #[default]
    Roxo,
    Escuro,
    AzulEscuro,
    Branco,
    LaranjaEscuro,
}

pub struct Palette {
    pub bg: Color32,
    pub panel: Color32,
    pub stripe: Color32,
    pub raised: Color32,
    pub hover: Color32,
    pub line: Color32,
    pub border: Color32,
    pub select: Color32,
    pub accent: Color32,
    pub button: Color32,
    pub text: Color32,
    pub muted: Color32,
    pub danger: Color32,
    pub folder: Color32,
    /// Texto de um botão com o mouse em cima.
    pub strong: Color32,
    /// Cores dos ícones e do código no editor.
    pub amber: Color32,
    pub cyan: Color32,
    pub pink: Color32,
    pub green: Color32,
    pub light: bool,
}

const fn c(rgb: u32) -> Color32 {
    Color32::from_rgb((rgb >> 16) as u8, (rgb >> 8) as u8, rgb as u8)
}

/// O que os temas escuros têm em comum. O resto cada um define.
const DARK: Palette = Palette {
    bg: Color32::BLACK,
    panel: Color32::BLACK,
    stripe: Color32::BLACK,
    raised: Color32::BLACK,
    hover: Color32::BLACK,
    line: Color32::BLACK,
    border: Color32::BLACK,
    select: Color32::BLACK,
    accent: Color32::WHITE,
    button: Color32::BLACK,
    text: Color32::WHITE,
    muted: Color32::WHITE,
    danger: Color32::WHITE,
    folder: Color32::WHITE,
    strong: Color32::WHITE,
    amber: c(0xf0b46a),
    cyan: c(0x7fd4e8),
    pink: c(0xf28fd0),
    green: c(0x9be2a0),
    light: false,
};

static PALETTES: [Palette; 5] = [
    Palette {
        bg: c(0x120c1c),
        panel: c(0x181126),
        stripe: c(0x1b132a),
        raised: c(0x241a38),
        hover: c(0x322450),
        line: c(0x352850),
        border: c(0x4b3a70),
        select: c(0x4a2c85),
        accent: c(0xa87bff),
        button: c(0x6d3fd1),
        text: c(0xece6f8),
        muted: c(0xa396bd),
        danger: c(0xff8fa3),
        folder: c(0xc9a6ff),
        ..DARK
    },
    Palette {
        bg: c(0x121212),
        panel: c(0x1a1a1a),
        stripe: c(0x1c1c1c),
        raised: c(0x272727),
        hover: c(0x363636),
        line: c(0x353535),
        border: c(0x4a4a4a),
        select: c(0x474747),
        accent: c(0xd6d6d6),
        button: c(0x5e5e5e),
        text: c(0xededed),
        muted: c(0xa3a3a3),
        danger: c(0xff8f8f),
        folder: c(0xe8c97a),
        ..DARK
    },
    Palette {
        bg: c(0x0a111e),
        panel: c(0x0f1929),
        stripe: c(0x111c2e),
        raised: c(0x18263c),
        hover: c(0x213553),
        line: c(0x243753),
        border: c(0x35506f),
        select: c(0x1d4a80),
        accent: c(0x5fadff),
        button: c(0x2368bf),
        text: c(0xe6eef9),
        muted: c(0x93a6c1),
        danger: c(0xff8f9c),
        folder: c(0x8cc4ff),
        ..DARK
    },
    Palette {
        bg: c(0xffffff),
        panel: c(0xf6f7f9),
        stripe: c(0xf5f6f8),
        raised: c(0xeceef2),
        hover: c(0xdde3ec),
        line: c(0xd5d9e0),
        border: c(0xb6bdc9),
        select: c(0xc5dbf8),
        accent: c(0x1f5fbf),
        button: c(0x2463c4),
        text: c(0x1c1f24),
        muted: c(0x5a6270),
        danger: c(0xc0262d),
        folder: c(0xb07800),
        strong: c(0x000000),
        amber: c(0xa04a00),
        cyan: c(0x0b6a88),
        pink: c(0xa8216f),
        green: c(0x23702c),
        light: true,
    },
    Palette {
        bg: c(0x150c06),
        panel: c(0x1d1209),
        stripe: c(0x20140a),
        raised: c(0x2d1b0d),
        hover: c(0x422711),
        line: c(0x432b17),
        border: c(0x684322),
        select: c(0x7a3e0d),
        accent: c(0xff9a42),
        button: c(0xb65208),
        text: c(0xf8eee4),
        muted: c(0xc0a58d),
        danger: c(0xff8f8f),
        folder: c(0xffb566),
        ..DARK
    },
];

static CURRENT: AtomicU8 = AtomicU8::new(0);

/// Cores do tema em uso.
pub fn now() -> &'static Palette {
    &PALETTES[usize::from(CURRENT.load(Relaxed)) % PALETTES.len()]
}

pub fn fonts(ctx: &egui::Context) {
    let mut fonts = FontDefinitions::default();
    // Fontes do Windows primeiro; as embutidas cobrem a falta delas.
    let dir = std::env::var_os("WINDIR").map(std::path::PathBuf::from).unwrap_or_else(|| "C:/Windows".into()).join("Fonts");
    for (file, family) in [("segoeui.ttf", FontFamily::Proportional), ("consola.ttf", FontFamily::Monospace)] {
        if let Ok(data) = std::fs::read(dir.join(file)) {
            fonts.font_data.insert(file.into(), Arc::new(FontData::from_owned(data)));
            fonts.families.entry(family).or_default().insert(0, file.into());
        }
    }
    // Os ícones da interface vêm da fonte de símbolos do Windows.
    if let Ok(data) = std::fs::read(dir.join("seguisym.ttf")) {
        fonts.font_data.insert("simbolos".into(), Arc::new(FontData::from_owned(data)));
        for family in [FontFamily::Proportional, FontFamily::Monospace] {
            fonts.families.entry(family).or_default().insert(1, "simbolos".into());
        }
    }
    ctx.set_fonts(fonts);
}

pub fn apply(ctx: &egui::Context, theme: Theme) {
    CURRENT.store(theme as u8, Relaxed);
    let p = now();
    // A barra de título da janela acompanha.
    ctx.set_theme(if p.light { egui::Theme::Light } else { egui::Theme::Dark });
    ctx.all_styles_mut(|s| {
        s.text_styles = [
            (TextStyle::Small, FontId::proportional(12.0)),
            (TextStyle::Body, FontId::proportional(14.0)),
            (TextStyle::Button, FontId::proportional(14.0)),
            (TextStyle::Heading, FontId::proportional(18.0)),
            (TextStyle::Monospace, FontId::monospace(13.0)),
        ]
        .into();
        s.spacing.item_spacing = egui::vec2(8.0, 6.0);
        s.spacing.button_padding = egui::vec2(10.0, 5.0);
        s.spacing.window_margin = egui::Margin::same(16);
        s.interaction.selectable_labels = false;
        let v = &mut s.visuals;
        *v = if p.light { egui::Visuals::light() } else { egui::Visuals::dark() };
        v.panel_fill = p.panel;
        v.window_fill = p.panel;
        v.window_stroke = Stroke::new(1.0, p.line);
        v.window_corner_radius = CornerRadius::same(10);
        v.extreme_bg_color = p.bg;
        v.faint_bg_color = p.stripe;
        v.hyperlink_color = p.accent;
        v.selection.bg_fill = p.select;
        v.selection.stroke = Stroke::new(1.0, p.text);
        v.slider_trailing_fill = true;
        let w = &mut v.widgets;
        for (state, fill, line, text) in [
            (&mut w.noninteractive, p.panel, p.line, p.text),
            (&mut w.inactive, p.raised, p.border, p.text),
            (&mut w.hovered, p.hover, p.accent, p.strong),
            (&mut w.active, p.select, p.accent, p.strong),
            (&mut w.open, p.hover, p.line, p.text),
        ] {
            state.bg_fill = fill;
            state.weak_bg_fill = fill;
            state.bg_stroke = Stroke::new(1.0, line);
            state.fg_stroke = Stroke::new(1.0, text);
            state.corner_radius = CornerRadius::same(6);
            state.expansion = 0.0;
        }
    });
}

pub fn primary(text: &str) -> egui::Button<'_> {
    egui::Button::new(egui::RichText::new(text).color(Color32::WHITE)).fill(now().button)
}
