use crate::root::{paint_literal, paint_text};
use crate::{agents::Agent, icons, theme};
use egui::{pos2, vec2, Align2, Color32, Pos2, Rect, Response, Sense, Shape, Stroke, Ui};

const PALETTE: [(Color32, Color32); 6] = [
    (Color32::from_rgb(0xFF, 0x9F, 0x0A), Color32::from_rgb(0x7A, 0x3E, 0x00)),
    (Color32::from_rgb(0x0A, 0x84, 0xFF), Color32::from_rgb(0x0B, 0x4F, 0xB3)),
    (Color32::from_rgb(0x4A, 0xDE, 0x80), Color32::from_rgb(0x0B, 0x5C, 0x32)),
    (Color32::from_rgb(0xE8, 0xB8, 0x5C), Color32::from_rgb(0x66, 0x4A, 0x00)),
    (Color32::from_rgb(0xE8, 0x85, 0x4F), Color32::from_rgb(0x99, 0x3D, 0x12)),
    (Color32::from_rgb(0x5B, 0x8D, 0xEF), Color32::from_rgb(0x2A, 0x55, 0xB5)),
];

const SKY: [Color32; 2] = [Color32::from_rgb(0x2B, 0x57, 0x97), Color32::from_rgb(0x47, 0x76, 0xB4)];

fn accent(i: usize) -> Color32 {
    if theme::is_light() { PALETTE[i].1 } else { PALETTE[i].0 }
}

#[allow(non_snake_case)]
pub fn ORANGE() -> Color32 {
    accent(0)
}

#[allow(non_snake_case)]
pub fn BLUE() -> Color32 {
    accent(1)
}

#[allow(non_snake_case)]
pub fn GREEN() -> Color32 {
    accent(2)
}

#[allow(non_snake_case)]
pub fn YELLOW() -> Color32 {
    accent(3)
}

#[allow(non_snake_case)]
pub fn CLAUDE() -> Color32 {
    accent(4)
}

#[allow(non_snake_case)]
pub fn CODEX() -> Color32 {
    accent(5)
}

pub fn color_of(agent: Agent) -> Color32 {
    match agent {
        Agent::Claude => CLAUDE(),
        Agent::Codex => CODEX(),
    }
}

pub fn font(size: f32, bold: bool) -> egui::FontId {
    if bold { theme::weighted(size, theme::SEMIBOLD) } else { theme::weighted(size, theme::MEDIUM) }
}

pub fn label(ui: &Ui, at: Pos2, align: Align2, text: &str, size: f32, bold: bool, color: Color32, width: f32) -> Rect {
    paint_text(ui, at, align, text, font(size, bold), color, width)
}

pub fn literal(ui: &Ui, at: Pos2, align: Align2, text: &str, size: f32, bold: bool, color: Color32, width: f32) -> Rect {
    paint_literal(ui, at, align, text, font(size, bold), color, width)
}

pub fn text_width(ui: &Ui, text: &str, size: f32, bold: bool) -> f32 {
    ui.fonts_mut(|f| f.layout_no_wrap(crate::i18n::tr(text).into_owned(), font(size, bold), Color32::WHITE)).size().x
}

pub fn press(ui: &Ui, rect: Rect, id: impl std::hash::Hash + std::fmt::Debug, name: &str, radius: f32) -> Response {
    let response = ui.interact(rect, egui::Id::unique(("notch", id)), Sense::click());
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, crate::i18n::tr(name)));
    if response.has_focus() {
        ui.painter().rect_stroke(rect.expand(2.0), radius + 2.0, Stroke::new(1.0, theme::ACCENT()), egui::StrokeKind::Outside);
    }
    response
}

fn lit(fill: Color32, response: &Response) -> Color32 {
    let boost = if response.is_pointer_button_down_on() { 0.24 } else if response.hovered() { 0.14 } else { 0.0 };
    fill.lerp_to_gamma(theme::FG(), boost)
}

pub fn round(ui: &Ui, center: Pos2, size: f32, glyph: &str, name: &str, colors: (Color32, Color32)) -> bool {
    let rect = Rect::from_center_size(center, vec2(size, size));
    let response = press(ui, rect, (name, center.x as i32, center.y as i32), name, size / 2.0).on_hover_text(crate::i18n::tr(name));
    ui.painter().circle_filled(center, size / 2.0, lit(colors.0, &response));
    icons::paint_glyph(ui, glyph, Rect::from_center_size(center, vec2(size, size) * 0.52), colors.1);
    response.clicked()
}

pub fn pill(ui: &Ui, rect: Rect, text: &str, size: f32, colors: (Color32, Color32)) -> bool {
    let response = press(ui, rect, (text, rect.left() as i32, rect.top() as i32), text, rect.height() / 2.0);
    ui.painter().rect_filled(rect, rect.height() / 2.0, lit(colors.0, &response));
    label(ui, rect.center(), Align2::CENTER_CENTER, text, size, true, colors.1, rect.width() - 8.0);
    response.clicked()
}

pub fn segments(ui: &Ui, left_top: Pos2, height: f32, size: f32, options: &[&str], current: usize) -> (Rect, Option<usize>) {
    let widths: Vec<f32> = options.iter().map(|o| text_width(ui, o, size, true) + 20.0).collect();
    let rect = Rect::from_min_size(left_top, vec2(widths.iter().sum::<f32>() + 4.0, height));
    ui.painter().rect_filled(rect, height / 2.0, theme::fg(7));
    let (mut x, mut picked) = (rect.left() + 2.0, None);
    for (i, (option, width)) in options.iter().zip(widths).enumerate() {
        let slot = Rect::from_min_size(pos2(x, rect.top() + 2.0), vec2(width, height - 4.0));
        let response = press(ui, slot, ("segment", option, rect.left() as i32), option, slot.height() / 2.0);
        if i == current {
            ui.painter().rect_filled(slot, slot.height() / 2.0, theme::fg(20));
        }
        let color = if i == current || response.hovered() { theme::FG() } else { theme::FG_60() };
        label(ui, slot.center(), Align2::CENTER_CENTER, option, size, true, color, width);
        if response.clicked() {
            picked = Some(i);
        }
        x += width;
    }
    (rect, picked)
}

pub fn sky(ui: &Ui, rect: Rect, radius: f32) {
    let id = egui::Id::unique("sky-gradient");
    let texture = ui.data(|d| d.get_temp::<egui::TextureHandle>(id)).unwrap_or_else(|| {
        let pixels = (0..64).map(|i| SKY[0].lerp_to_gamma(SKY[1], i as f32 / 63.0)).collect();
        let texture = ui.ctx().load_texture("sky", egui::ColorImage::new([1, 64], pixels), egui::TextureOptions::LINEAR);
        ui.data_mut(|d| d.insert_temp(id, texture.clone()));
        texture
    });
    egui::Image::new(&texture).corner_radius(radius).paint_at(ui, rect);
    ui.painter().rect_stroke(rect, radius, Stroke::new(1.0, Color32::from_white_alpha(20)), egui::StrokeKind::Inside);
}

pub fn divider(ui: &Ui, x: f32, range: egui::Rangef) {
    ui.painter().vline(x, range, Stroke::new(1.0, theme::fg(10)));
}

fn solid(points: Vec<Pos2>, color: Color32) -> Shape {
    Shape::convex_polygon(points, color, Stroke::new(1.5, color))
}

pub enum Transport {
    Back,
    Play,
    Pause,
    Forward,
}

pub fn transport(ui: &Ui, center: Pos2, size: f32, kind: Transport, color: Color32) {
    let h = size / 2.0;
    let triangle = |left: f32, right: f32| solid(vec![center + vec2(left, -h * 0.72), center + vec2(right, 0.0), center + vec2(left, h * 0.72)], color);
    match kind {
        Transport::Play => {
            ui.painter().add(solid(vec![center + vec2(-h * 0.6, -h * 0.85), center + vec2(h * 0.85, 0.0), center + vec2(-h * 0.6, h * 0.85)], color));
        }
        Transport::Pause => {
            for side in [-1.0, 1.0] {
                ui.painter().rect_filled(Rect::from_center_size(center + vec2(side * h * 0.42, 0.0), vec2(h * 0.48, h * 1.7)), h * 0.14, color);
            }
        }
        Transport::Forward => {
            ui.painter().add(triangle(-h, 0.0));
            ui.painter().add(triangle(0.0, h));
        }
        Transport::Back => {
            ui.painter().add(triangle(h, 0.0));
            ui.painter().add(triangle(0.0, -h));
        }
    }
}

pub fn arc(ui: &Ui, center: Pos2, radius: f32, from: f32, share: f32, width: f32, color: Color32) {
    let steps = (48.0 * share).ceil().max(1.0) as usize;
    let at = |i: usize| {
        let angle = -std::f32::consts::FRAC_PI_2 + std::f32::consts::TAU * (from + share * i as f32 / steps as f32);
        center + vec2(angle.cos(), angle.sin()) * radius
    };
    if share > 0.0 {
        ui.painter().add(Shape::line((0..=steps).map(at).collect(), Stroke::new(width, color)));
    }
}

pub fn agent_mark(ui: &Ui, center: Pos2, size: f32, agent: Agent, color: Color32) {
    let r = size / 2.0;
    match agent {
        Agent::Claude => {
            for i in 0..8 {
                let angle = std::f32::consts::TAU * i as f32 / 8.0;
                let way = vec2(angle.cos(), angle.sin());
                ui.painter().line_segment([center + way * r * 0.22, center + way * r * if i % 2 == 0 { 1.0 } else { 0.82 }], Stroke::new(size * 0.12, color));
            }
        }
        Agent::Codex => {
            let stroke = Stroke::new(size * 0.13, color);
            ui.painter().add(Shape::line(vec![center + vec2(-r * 0.8, -r * 0.6), center + vec2(-r * 0.15, 0.0), center + vec2(-r * 0.8, r * 0.6)], stroke));
            ui.painter().line_segment([center + vec2(r * 0.1, r * 0.6), center + vec2(r * 0.85, r * 0.6)], stroke);
        }
    }
}

pub fn short(n: u64) -> String {
    let n = n as f64;
    let scaled = |v: f64, unit: &str| if v >= 99.95 { format!("{v:.0}{unit}") } else { format!("{v:.1}{unit}").replace(".0", "") };
    match n {
        n if n >= 999.5e6 => scaled(n / 1e9, "B"),
        n if n >= 999.5e3 => scaled(n / 1e6, "M"),
        n if n >= 1e3 => scaled(n / 1e3, "K"),
        n => format!("{n:.0}"),
    }
}

pub fn span(ms: u64) -> String {
    let s = ms / 1000;
    match s {
        0..60 => format!("{s}s"),
        60..3600 => format!("{}m {}s", s / 60, s % 60),
        3600..86_400 => format!("{}h {}m", s / 3600, s % 3600 / 60),
        _ => format!("{}d {}h", s / 86_400, s % 86_400 / 3600),
    }
}

pub fn clock(ms: u64) -> String {
    let s = ms / 1000;
    if s >= 3600 { format!("{}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60) } else { format!("{:02}:{:02}", s / 60, s % 60) }
}

pub fn empty(ui: &Ui, rect: Rect, title: &str, hint: &str) {
    label(ui, rect.center() - vec2(0.0, 9.0), Align2::CENTER_CENTER, title, 13.0, true, theme::FG(), rect.width());
    label(ui, rect.center() + vec2(0.0, 9.0), Align2::CENTER_CENTER, hint, 12.0, false, theme::FG_60(), rect.width());
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn colors_are_readable_on_both_themes() {
        let light = |c: Color32| {
            let [r, g, b, _] = egui::Rgba::from(c).to_array();
            0.2126 * r + 0.7152 * g + 0.0722 * b
        };
        let contrast = |paper: u8, color: Color32| {
            let (a, b) = (light(Color32::from_gray(paper)), light(color));
            (a.max(b) + 0.05) / (a.min(b) + 0.05)
        };
        for (dark, bright) in PALETTE {
            assert!(contrast(0x1F, dark) >= 4.4 && contrast(0xE0, bright) >= 4.5, "{dark:?} {bright:?}");
        }
    }

    #[test]
    fn numbers_and_times_are_short() {
        assert_eq!([0, 950, 1000, 186_400, 999_600, 3_640_000, 81_200_000, 1_500_000_000].map(short), ["0", "950", "1K", "186K", "1M", "3.6M", "81.2M", "1.5B"]);
        assert_eq!([42_000, 102_000, 9_600_000, 277_200_000].map(span), ["42s", "1m 42s", "2h 40m", "3d 5h"]);
        assert_eq!([600_000, 3_661_000].map(clock), ["10:00", "1:01:01"]);
    }
}
