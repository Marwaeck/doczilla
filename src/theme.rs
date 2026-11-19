//! A plain, classic desktop look: light surfaces, a grey source list,
//! a table with columns, small corner radii and a calm green for selection.

use eframe::egui::{
    self, epaint::CornerRadius, Color32, FontData, FontDefinitions, FontFamily, FontId,
    Stroke, TextStyle, Theme, Visuals,
};
use std::sync::Arc;

use crate::model::Kind;

pub const BG: Color32 = Color32::from_rgb(0xFF, 0xFF, 0xFF);
pub const SIDEBAR: Color32 = Color32::from_rgb(0xEC, 0xEE, 0xEC);
pub const TOOLBAR: Color32 = Color32::from_rgb(0xF6, 0xF7, 0xF6);
pub const STATUSBAR: Color32 = Color32::from_rgb(0xEE, 0xF0, 0xEE);
pub const HEADER: Color32 = Color32::from_rgb(0xF4, 0xF5, 0xF4);
pub const ZEBRA: Color32 = Color32::from_rgb(0xF7, 0xF8, 0xF7);
pub const HOVER: Color32 = Color32::from_rgb(0xEE, 0xF2, 0xEF);
pub const SEL: Color32 = Color32::from_rgb(0xCD, 0xE4, 0xD5);
pub const SIDEBAR_SEL: Color32 = Color32::from_rgb(0xD3, 0xD9, 0xD5);
pub const BORDER: Color32 = Color32::from_rgb(0xD5, 0xD8, 0xD6);
pub const BORDER_STRONG: Color32 = Color32::from_rgb(0xB9, 0xBE, 0xBB);
pub const ACCENT: Color32 = Color32::from_rgb(0x2E, 0x7D, 0x4F);
pub const ON_ACCENT: Color32 = Color32::WHITE;
pub const TEXT: Color32 = Color32::from_rgb(0x1E, 0x21, 0x1F);
pub const TEXT_DIM: Color32 = Color32::from_rgb(0x44, 0x49, 0x46);
pub const WEAK: Color32 = Color32::from_rgb(0x7B, 0x81, 0x7D);
pub const HIT_BG: Color32 = Color32::from_rgb(0xFF, 0xE3, 0x7A);
pub const HIT_FG: Color32 = Color32::from_rgb(0x1E, 0x21, 0x1F);
pub const WARN: Color32 = Color32::from_rgb(0x9A, 0x5B, 0x00);

pub fn kind_color(k: Kind) -> Color32 {
    match k {
        Kind::Pdf => Color32::from_rgb(0xB8, 0x3A, 0x2E),
        Kind::Word => Color32::from_rgb(0x2F, 0x62, 0xA8),
        Kind::Sheet => Color32::from_rgb(0x2C, 0x7A, 0x4B),
        Kind::Slides => Color32::from_rgb(0xB8, 0x5C, 0x1C),
        Kind::Text => Color32::from_rgb(0x6A, 0x72, 0x6D),
        Kind::Image => Color32::from_rgb(0x74, 0x55, 0x9A),
        Kind::Other => Color32::from_rgb(0x3A, 0x7E, 0x8C),
    }
}

pub const MAIL_COLOR: Color32 = Color32::from_rgb(0x8A, 0x6A, 0x12);

pub fn bold(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("bold".into()))
}

pub fn reg(size: f32) -> FontId {
    FontId::proportional(size)
}

pub fn apply(ctx: &egui::Context) {
    install_fonts(ctx);
    ctx.set_theme(Theme::Light);
    let mut v = Visuals::light();
    v.panel_fill = BG;
    v.window_fill = BG;
    v.extreme_bg_color = Color32::WHITE;
    v.faint_bg_color = ZEBRA;
    v.code_bg_color = ZEBRA;
    v.hyperlink_color = ACCENT;
    v.selection.bg_fill = Color32::from_rgb(0xB7, 0xDB, 0xC4);
    v.selection.stroke = Stroke::new(1.0, ACCENT);
    v.window_stroke = Stroke::new(1.0, BORDER_STRONG);
    v.window_shadow = egui::epaint::Shadow::NONE;
    v.popup_shadow = egui::epaint::Shadow::NONE;
    let r = CornerRadius::same(4);
    v.window_corner_radius = r;
    v.menu_corner_radius = r;
    v.widgets.noninteractive.bg_fill = BG;
    v.widgets.noninteractive.weak_bg_fill = BG;
    v.widgets.noninteractive.bg_stroke = Stroke::new(1.0, BORDER);
    v.widgets.noninteractive.fg_stroke = Stroke::new(1.0, TEXT_DIM);
    v.widgets.noninteractive.corner_radius = r;
    v.widgets.inactive.bg_fill = Color32::WHITE;
    v.widgets.inactive.weak_bg_fill = Color32::from_rgb(0xF8, 0xF9, 0xF8);
    v.widgets.inactive.bg_stroke = Stroke::new(1.0, BORDER_STRONG);
    v.widgets.inactive.fg_stroke = Stroke::new(1.0, TEXT);
    v.widgets.inactive.corner_radius = r;
    v.widgets.hovered.bg_fill = Color32::from_rgb(0xF0, 0xF2, 0xF0);
    v.widgets.hovered.weak_bg_fill = Color32::from_rgb(0xEE, 0xF0, 0xEE);
    v.widgets.hovered.bg_stroke = Stroke::new(1.0, Color32::from_rgb(0x9A, 0xA0, 0x9C));
    v.widgets.hovered.fg_stroke = Stroke::new(1.0, TEXT);
    v.widgets.hovered.corner_radius = r;
    v.widgets.hovered.expansion = 0.0;
    v.widgets.active.bg_fill = Color32::from_rgb(0xE2, 0xE6, 0xE3);
    v.widgets.active.weak_bg_fill = Color32::from_rgb(0xE2, 0xE6, 0xE3);
    v.widgets.active.bg_stroke = Stroke::new(1.0, ACCENT);
    v.widgets.active.fg_stroke = Stroke::new(1.0, TEXT);
    v.widgets.active.corner_radius = r;
    v.widgets.active.expansion = 0.0;
    v.widgets.open = v.widgets.active;
    ctx.set_visuals_of(Theme::Light, v);
    ctx.style_mut_of(Theme::Light, |s| {
        s.spacing.item_spacing = egui::vec2(8.0, 5.0);
        s.spacing.button_padding = egui::vec2(10.0, 3.0);
        s.spacing.interact_size.y = 24.0;
        s.text_styles.insert(TextStyle::Body, reg(13.0));
        s.text_styles.insert(TextStyle::Button, reg(13.0));
        s.text_styles.insert(TextStyle::Small, reg(11.0));
        s.text_styles.insert(TextStyle::Heading, bold(17.0));
    });
}

fn install_fonts(ctx: &egui::Context) {
    let mut fonts = FontDefinitions::default();
    let candidates: &[(&str, &str)] = &[
        (
            "/System/Library/Fonts/Supplemental/Arial.ttf",
            "/System/Library/Fonts/Supplemental/Arial Bold.ttf",
        ),
        ("C:\\Windows\\Fonts\\segoeui.ttf", "C:\\Windows\\Fonts\\segoeuib.ttf"),
        (
            "/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf",
            "/usr/share/fonts/truetype/dejavu/DejaVuSans-Bold.ttf",
        ),
    ];
    let mut bold_family: Vec<String> = Vec::new();
    for (regular, boldp) in candidates {
        if let (Ok(r), Ok(b)) = (std::fs::read(regular), std::fs::read(boldp)) {
            fonts
                .font_data
                .insert("ui-regular".into(), Arc::new(FontData::from_owned(r)));
            fonts
                .font_data
                .insert("ui-bold".into(), Arc::new(FontData::from_owned(b)));
            fonts
                .families
                .entry(FontFamily::Proportional)
                .or_default()
                .insert(0, "ui-regular".into());
            bold_family.push("ui-bold".into());
            break;
        }
    }
    let rest = fonts
        .families
        .get(&FontFamily::Proportional)
        .cloned()
        .unwrap_or_default();
    bold_family.extend(rest);
    fonts
        .families
        .insert(FontFamily::Name("bold".into()), bold_family);
    ctx.set_fonts(fonts);
}

/// The app icon, drawn in code: the green monster peeking over a document,
/// with a magnifying glass. `n` is the edge length in pixels.
pub fn icon_rgba(n: usize) -> Vec<u8> {
    fn rrect(x: f32, y: f32, x0: f32, y0: f32, x1: f32, y1: f32, r: f32) -> bool {
        let cx = x.clamp(x0 + r, x1 - r);
        let cy = y.clamp(y0 + r, y1 - r);
        x >= x0 && x <= x1 && y >= y0 && y <= y1 && (x - cx).powi(2) + (y - cy).powi(2) <= r * r
    }
    fn circle(x: f32, y: f32, cx: f32, cy: f32, r: f32) -> bool {
        (x - cx).powi(2) + (y - cy).powi(2) <= r * r
    }
    fn tri(x: f32, y: f32, a: (f32, f32), b: (f32, f32), c: (f32, f32)) -> bool {
        let s = |p: (f32, f32), q: (f32, f32)| (q.0 - p.0) * (y - p.1) - (q.1 - p.1) * (x - p.0);
        let (d1, d2, d3) = (s(a, b), s(b, c), s(c, a));
        !((d1 < 0.0 || d2 < 0.0 || d3 < 0.0) && (d1 > 0.0 || d2 > 0.0 || d3 > 0.0))
    }
    fn capsule(x: f32, y: f32, a: (f32, f32), b: (f32, f32), r: f32) -> bool {
        let (dx, dy) = (b.0 - a.0, b.1 - a.1);
        let t = (((x - a.0) * dx + (y - a.1) * dy) / (dx * dx + dy * dy)).clamp(0.0, 1.0);
        circle(x, y, a.0 + t * dx, a.1 + t * dy, r)
    }
    // Colour of one point in a 256×256 design space (rgba, straight alpha).
    fn shade(x: f32, y: f32) -> [f32; 4] {
        let mut c = [0.0f32; 4];
        let mut put = |col: [f32; 3], a: f32| {
            for i in 0..3 {
                c[i] = c[i] * (1.0 - a) + col[i] * a;
            }
            c[3] = c[3] * (1.0 - a) + a;
        };
        let rgb = |h: u32| [((h >> 16) & 255) as f32, ((h >> 8) & 255) as f32, (h & 255) as f32];
        if !rrect(x, y, 8.0, 8.0, 248.0, 248.0, 56.0) {
            return c;
        }
        // background: deep green, lighter at the top
        let t = (y - 8.0) / 240.0;
        let top = rgb(0x1C3326);
        let bot = rgb(0x09110C);
        put([0, 1, 2].map(|i| top[i] * (1.0 - t) + bot[i] * t), 1.0);
        if !rrect(x, y, 11.0, 11.0, 245.0, 245.0, 53.0) {
            put(rgb(0x3A7A52), 0.9);
        }
        let green = rgb(0x4ADE80);
        let green_dark = rgb(0x2FB05E);
        let ink = rgb(0x06200F);
        // spikes
        for (sx, top_y) in [(92.0, 26.0), (128.0, 14.0), (164.0, 26.0)] {
            if tri(x, y, (sx - 20.0, 62.0), (sx, top_y), (sx + 20.0, 62.0)) {
                put(green_dark, 1.0);
            }
        }
        // head
        if rrect(x, y, 56.0, 46.0, 200.0, 150.0, 40.0) {
            put(green, 1.0);
        }
        // eyes
        for ex in [102.0, 154.0] {
            if circle(x, y, ex, 86.0, 17.0) {
                put([255.0; 3], 1.0);
            }
            if circle(x, y, ex + 3.0, 89.0, 8.0) {
                put(ink, 1.0);
            }
            if circle(x, y, ex + 6.0, 85.0, 2.6) {
                put([255.0; 3], 1.0);
            }
        }
        // document page (in front of the head)
        let page = rgb(0xF2F6F3);
        if rrect(x, y, 66.0, 116.0, 190.0, 236.0, 12.0) && !tri(x, y, (164.0, 116.0), (191.0, 116.0), (191.0, 143.0)) {
            put(page, 1.0);
        }
        if tri(x, y, (164.0, 116.0), (164.0, 143.0), (191.0, 143.0)) {
            put(rgb(0xC9D6CE), 1.0);
        }
        // text lines
        for (ly, lx1) in [(150.0, 150.0), (170.0, 170.0), (190.0, 132.0), (210.0, 120.0)] {
            if capsule(x, y, (86.0, ly), (lx1, ly), 4.5) {
                put(rgb(0xAFC2B6), 1.0);
            }
        }
        // claws holding the page
        for hx in [92.0, 164.0] {
            if circle(x, y, hx, 118.0, 15.0) {
                put(green, 1.0);
            }
            for k in [-7.0, 0.0, 7.0] {
                if capsule(x, y, (hx + k, 112.0), (hx + k, 122.0), 1.6) {
                    put(green_dark, 1.0);
                }
            }
        }
        // magnifying glass
        if capsule(x, y, (197.0, 213.0), (226.0, 242.0), 9.5) {
            put(rgb(0x1E6B3C), 1.0);
        }
        if circle(x, y, 170.0, 186.0, 27.0) {
            put(rgb(0xBDF5D0), 0.45);
        }
        let d = ((x - 170.0).powi(2) + (y - 186.0).powi(2)).sqrt();
        if (25.0..=34.0).contains(&d) {
            put(green, 1.0);
        }
        c
    }
    let ss = 4usize;
    let mut out = vec![0u8; n * n * 4];
    for py in 0..n {
        for px in 0..n {
            let mut acc = [0.0f32; 4];
            for sy in 0..ss {
                for sx in 0..ss {
                    let x = (px as f32 + (sx as f32 + 0.5) / ss as f32) * 256.0 / n as f32;
                    let y = (py as f32 + (sy as f32 + 0.5) / ss as f32) * 256.0 / n as f32;
                    let c = shade(x, y);
                    for i in 0..3 {
                        acc[i] += c[i] * c[3];
                    }
                    acc[3] += c[3];
                }
            }
            let k = (ss * ss) as f32;
            let a = acc[3] / k;
            let o = (py * n + px) * 4;
            for i in 0..3 {
                out[o + i] = if a > 0.0 { (acc[i] / acc[3]).round().clamp(0.0, 255.0) as u8 } else { 0 };
            }
            out[o + 3] = (a * 255.0).round() as u8;
        }
    }
    out
}

pub fn icon_data() -> egui::IconData {
    let n = 256;
    egui::IconData {
        rgba: icon_rgba(n),
        width: n as u32,
        height: n as u32,
    }
}
