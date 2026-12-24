use super::draw::{self, Transport, BLUE};
use super::Pages;
use crate::app_volume::AppAudio;
use crate::lyrics::{self, Line};
use crate::sound_devices::SoundDevice;
use crate::{icons, theme, widgets};
use egui::{pos2, vec2, Align2, Color32, Pos2, Rect, Sense, Stroke, Ui};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const PLAYER: f32 = 372.0;
const HEIGHT: f32 = 176.0;
const LYRICS: f32 = 356.0;
const TALL: f32 = 340.0;
const ROW: f32 = 40.0;
const ROWS: usize = 4;
const PAD: f32 = 18.0;
const SOUND_TTL: Duration = Duration::from_secs(2);

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Output {
    Devices,
    Apps,
}

#[derive(Default)]
struct Sound {
    devices: Option<Result<Vec<SoundDevice>, String>>,
    apps: Option<Result<Vec<AppAudio>, String>>,
    at: Option<Instant>,
}

static SOUND: Mutex<Sound> = Mutex::new(Sound { devices: None, apps: None, at: None });

fn sound() -> std::sync::MutexGuard<'static, Sound> {
    SOUND.lock().unwrap_or_else(|e| e.into_inner())
}

fn refresh_sound(ctx: &egui::Context) {
    {
        let mut s = sound();
        if s.at.is_some_and(|at| at.elapsed() < SOUND_TTL) {
            return;
        }
        s.at = Some(Instant::now());
    }
    let ctx = ctx.clone();
    std::thread::spawn(move || {
        let devices = crate::sound_devices::list("output").map(|d| d.into_iter().filter(|d| d.state == "active").collect());
        let apps = crate::app_volume::list();
        let mut s = sound();
        s.devices = Some(devices);
        s.apps = Some(apps);
        drop(s);
        ctx.request_repaint();
    });
}

fn has_side(pages: &Pages) -> bool {
    pages.lyrics.is_some() && !pages.saved.hide_lyrics
}

pub fn size(pages: &Pages) -> egui::Vec2 {
    let side = has_side(pages);
    let width = PLAYER + if side { LYRICS } else { 0.0 };
    let Some(output) = pages.output else { return vec2(width, if side && pages.tall_lyrics { TALL } else { HEIGHT }) };
    let s = sound();
    let count = match output {
        Output::Devices => s.devices.as_ref().and_then(|d| d.as_ref().ok()).map_or(1, Vec::len),
        Output::Apps => s.apps.as_ref().and_then(|a| a.as_ref().ok()).map_or(1, Vec::len),
    };
    let list = 32.0 + ROW * count.clamp(1, ROWS) as f32;
    vec2(width, if side { HEIGHT.max(list + 2.0 * PAD) } else { HEIGHT + list + PAD })
}

fn button(ui: &Ui, center: Pos2, size: f32, name: &str) -> (egui::Response, Color32) {
    let response = draw::press(ui, Rect::from_center_size(center, vec2(size, size)), (name, center.x as i32), name, size / 2.0).on_hover_text(crate::i18n::tr(name));
    if response.hovered() {
        ui.painter().circle_filled(center, size / 2.0, theme::fg(if response.is_pointer_button_down_on() { 18 } else { 10 }));
    }
    (response, theme::FG())
}

pub fn transports(ui: &Ui, center: Pos2, gap: f32, size: f32, playing: bool, live: bool) {
    let play = if playing { (Transport::Pause, "Pause", "playPause", size * 1.25) } else { (Transport::Play, "Play", "playPause", size * 1.25) };
    for (x, (kind, name, command, size)) in [(-gap, (Transport::Back, "Previous Track", "previous", size)), (0.0, play), (gap, (Transport::Forward, "Next Track", "next", size))] {
        let at = center + vec2(x, 0.0);
        let clicked = live && button(ui, at, size * 1.9, name).0.clicked();
        draw::transport(ui, at, size, kind, theme::FG());
        if clicked {
            widgets::control_music(command);
        }
    }
}

pub fn tile(ui: &mut Ui, rect: Rect) {
    let (music, art) = widgets::music(ui.ctx());
    let side = 92.0;
    let cover = Rect::from_min_size(pos2(rect.left(), rect.center().y - side / 2.0), vec2(side, side));
    super::paint_cover(ui, cover, 18.0, art.as_ref());
    let area = Rect::from_min_max(pos2(cover.right() + 14.0, rect.top()), rect.max);
    let center = area.center();
    if music.title.is_empty() {
        draw::label(ui, center - vec2(0.0, 9.0), Align2::CENTER_CENTER, "Nothing playing", 13.0, true, theme::FG(), area.width());
        draw::label(ui, center + vec2(0.0, 9.0), Align2::CENTER_CENTER, "Play something", 11.0, false, theme::FG_60(), area.width());
        return;
    }
    draw::literal(ui, center - vec2(0.0, 25.0), Align2::CENTER_CENTER, &music.title, 13.0, true, theme::FG(), area.width());
    draw::literal(ui, center - vec2(0.0, 9.0), Align2::CENTER_CENTER, &music.artist, 11.0, false, theme::FG_60(), area.width());
    transports(ui, center + vec2(0.0, 19.0), 38.0, 15.0, music.playing, true);
}

fn seek_bar(ui: &Ui, rect: Rect, can_seek: bool, playing: bool) {
    let Some((position, duration)) = widgets::timeline() else { return };
    let y = rect.center().y;
    let bar = Rect::from_min_max(pos2(rect.left() + 38.0, y - 2.0), pos2(rect.right() - 38.0, y + 2.0));
    let mut share = position as f32 / duration.max(1) as f32;
    if can_seek {
        let response = ui.interact(bar.expand2(vec2(0.0, 7.0)), egui::Id::unique("notch-seek"), Sense::click_and_drag()).on_hover_cursor(egui::CursorIcon::PointingHand);
        response.widget_info(|| egui::WidgetInfo::slider(true, f64::from(position / 1000), crate::i18n::tr("Position")));
        if let Some(pointer) = response.interact_pointer_pos().filter(|_| response.dragged() || response.clicked() || response.drag_stopped()) {
            share = ((pointer.x - bar.left()) / bar.width()).clamp(0.0, 1.0);
        }
        if response.clicked() || response.drag_stopped() {
            widgets::seek((share * duration as f32) as u32);
        }
        if response.has_focus() {
            let step = ui.input(|i| i32::from(i.key_pressed(egui::Key::ArrowRight)) - i32::from(i.key_pressed(egui::Key::ArrowLeft)));
            ui.memory_mut(|m| m.set_focus_lock_filter(response.id, egui::EventFilter { horizontal_arrows: true, ..Default::default() }));
            ui.painter().rect_stroke(bar.expand(3.0), 5.0, Stroke::new(1.0, theme::ACCENT()), egui::StrokeKind::Outside);
            if step != 0 {
                widgets::seek((position as i32 + step * 5000).max(0) as u32);
            }
        }
        if response.hovered() || response.dragged() {
            ui.painter().circle_filled(pos2(bar.left() + bar.width() * share, y), 5.0, theme::FG());
        }
    }
    ui.painter().rect_filled(bar, 2.0, theme::fg(16));
    ui.painter().rect_filled(bar.with_max_x(bar.left() + bar.width() * share), 2.0, theme::FG_60());
    let time = |ms: u32| format!("{}:{:02}", ms / 60_000, ms / 1000 % 60);
    draw::literal(ui, pos2(rect.left(), y), Align2::LEFT_CENTER, &time((share * duration as f32) as u32), 10.0, true, theme::FG_60(), 36.0);
    draw::literal(ui, pos2(rect.right(), y), Align2::RIGHT_CENTER, &time(duration), 10.0, true, theme::FG_60(), 36.0);
    if playing {
        ui.ctx().request_repaint_after(Duration::from_millis(250));
    }
}

pub fn ui(ui: &mut Ui, rect: Rect, pages: &mut Pages) {
    let (music, art) = widgets::music(ui.ctx());
    let player = Rect::from_min_size(rect.min, vec2(PLAYER.min(rect.width()), HEIGHT)).shrink(PAD);
    let cover = Rect::from_min_size(player.min, vec2(64.0, 64.0));
    super::paint_cover(ui, cover, 14.0, art.as_ref());
    let left = cover.right() + 14.0;
    let (nothing, hint) = (crate::i18n::tr("Nothing playing"), crate::i18n::tr("Play something in any app"));
    let (title, artist) = if music.title.is_empty() { (&*nothing, &*hint) } else { (music.title.as_str(), music.artist.as_str()) };
    draw::literal(ui, pos2(left, cover.center().y - 10.0), Align2::LEFT_CENTER, title, 15.0, true, theme::FG(), player.right() - left);
    draw::literal(ui, pos2(left, cover.center().y + 11.0), Align2::LEFT_CENTER, artist, 13.0, false, theme::FG_60(), player.right() - left);
    seek_bar(ui, Rect::from_min_size(pos2(player.left(), cover.bottom() + 8.0), vec2(player.width(), 18.0)), music.can_seek, music.playing);
    let y = player.bottom() - 18.0;
    transports(ui, pos2(player.center().x, y), 58.0, 21.0, music.playing, true);
    let side = |x: f32, glyph: &str, name: &str, on: bool, enabled: bool| {
        let center = pos2(x, y);
        let rect = Rect::from_center_size(center, vec2(32.0, 32.0));
        if on {
            ui.painter().rect_filled(rect, 9.0, theme::fg(16));
        }
        if !enabled {
            icons::paint_glyph(ui, glyph, Rect::from_center_size(center, vec2(17.0, 17.0)), theme::fg(22));
            return false;
        }
        let (response, _) = button(ui, center, 32.0, name);
        icons::paint_glyph(ui, glyph, Rect::from_center_size(center, vec2(17.0, 17.0)), if on || response.hovered() { theme::FG() } else { theme::FG_60() });
        response.clicked()
    };
    if side(player.left() + 14.0, "mic-vocal", if pages.saved.hide_lyrics { "Show Lyrics" } else { "Hide Lyrics" }, pages.lyrics.is_some() && !pages.saved.hide_lyrics, pages.lyrics.is_some()) {
        pages.saved.hide_lyrics = !pages.saved.hide_lyrics;
        pages.save();
    }
    if side(player.left() + 54.0, "shuffle", "Shuffle", music.shuffle == Some(true), music.shuffle.is_some()) {
        widgets::control_music("shuffle");
    }
    if side(player.right() - 14.0, "speaker", "Sound Output", pages.output.is_some(), true) {
        pages.output = if pages.output.is_some() { None } else { Some(Output::Devices) };
    }
    if let Some(output) = pages.output {
        let area = if has_side(pages) {
            draw::divider(ui, rect.left() + PLAYER, rect.shrink(24.0).y_range());
            Rect::from_min_max(pos2(rect.left() + PLAYER + PAD, rect.top() + PAD), rect.max - vec2(PAD, PAD))
        } else {
            ui.painter().hline(player.x_range(), rect.top() + HEIGHT - 6.0, Stroke::new(1.0, theme::fg(10)));
            Rect::from_min_max(pos2(player.left(), rect.top() + HEIGHT), pos2(player.right(), rect.bottom() - PAD))
        };
        let (_, picked) = draw::segments(ui, area.min, 24.0, 11.0, &["Output", "Apps"], usize::from(output == Output::Apps));
        if let Some(i) = picked {
            pages.output = Some([Output::Devices, Output::Apps][i]);
        }
        outputs(ui, Rect::from_min_max(area.min + vec2(0.0, 32.0), area.max), output);
    } else if let Some(lines) = pages.lyrics.clone().filter(|_| has_side(pages)) {
        words(ui, Rect::from_min_max(pos2(rect.left() + PLAYER, rect.top()), rect.max), &lines, pages, music.playing);
    }
}

fn words(ui: &mut Ui, rect: Rect, lines: &Arc<Vec<Line>>, pages: &mut Pages, playing: bool) {
    draw::divider(ui, rect.left(), rect.shrink(24.0).y_range());
    let area = Rect::from_min_max(rect.min + vec2(20.0, 14.0), rect.max - vec2(20.0, 14.0));
    let at = widgets::timeline().map_or(0, |t| t.0);
    lyrics::show(ui, area, lines, at, egui::Align::Center, !super::animations_on());
    if playing {
        ui.ctx().request_repaint();
    }
    let (glyph, name) = if pages.tall_lyrics { ("minimize-2", "Smaller Lyrics") } else { ("maximize-2", "Larger Lyrics") };
    if ui.rect_contains_pointer(rect) && draw::round(ui, rect.right_top() + vec2(-24.0, 24.0), 28.0, glyph, name, (theme::PANEL(), theme::FG())) {
        pages.tall_lyrics = !pages.tall_lyrics;
    }
}

fn outputs(ui: &mut Ui, rect: Rect, output: Output) {
    refresh_sound(ui.ctx());
    ui.ctx().request_repaint_after(SOUND_TTL);
    let mut s = sound();
    let mut child = ui.new_child(egui::UiBuilder::new().max_rect(rect));
    let mut chosen = None;
    let failed = match output {
        Output::Devices => matches!(s.devices, Some(Err(_))),
        Output::Apps => matches!(s.apps, Some(Err(_))),
    };
    if failed {
        return draw::empty(ui, rect, "Sound devices unavailable", "");
    }
    egui::ScrollArea::vertical().id_salt(("notch-output", output == Output::Apps)).auto_shrink(false).show(&mut child, |ui| match output {
        Output::Devices => {
            for device in s.devices.iter().flatten().flatten() {
                let (row, _) = ui.allocate_exact_size(vec2(rect.width(), ROW), Sense::hover());
                let response = draw::press(ui, row, ("device", &device.id), &device.name, 8.0);
                if response.hovered() {
                    ui.painter().rect_filled(row, 8.0, theme::fg(6));
                }
                let icon = Rect::from_center_size(pos2(row.left() + 18.0, row.center().y), vec2(28.0, 28.0));
                ui.painter().rect_filled(icon, 8.0, if device.is_default { BLUE() } else { theme::fg(10) });
                icons::paint_glyph(ui, if matches!(device.form_factor, 3 | 5) { "headphones" } else { "speaker" }, icon.shrink(7.0), if device.is_default { Color32::WHITE } else { theme::FG() });
                draw::literal(ui, pos2(icon.right() + 12.0, row.center().y), Align2::LEFT_CENTER, &device.name, 12.0, true, theme::FG(), row.width() - 80.0);
                if device.is_default {
                    icons::paint_glyph(ui, "check", Rect::from_center_size(pos2(row.right() - 16.0, row.center().y), vec2(14.0, 14.0)), theme::FG());
                } else if response.clicked() {
                    chosen = Some(device.id.clone());
                }
            }
        }
        Output::Apps => {
            if s.apps.as_ref().is_some_and(|a| a.as_ref().is_ok_and(Vec::is_empty)) {
                draw::label(ui, rect.center(), Align2::CENTER_CENTER, "No app is playing sound", 12.0, false, theme::FG_60(), rect.width());
            }
            for app in s.apps.iter_mut().flatten().flatten() {
                let (row, _) = ui.allocate_exact_size(vec2(rect.width(), ROW), Sense::hover());
                let icon = Rect::from_center_size(pos2(row.left() + 18.0, row.center().y), vec2(24.0, 24.0));
                match &app.path {
                    Some(path) => egui::Image::new(format!("appicon://64/{path}")).paint_at(ui, icon),
                    None => icons::paint_glyph(ui, "volume-2", icon.shrink(4.0), theme::FG_60()),
                }
                draw::literal(ui, pos2(icon.right() + 12.0, row.center().y), Align2::LEFT_CENTER, &app.name, 12.0, true, theme::FG(), 128.0);
                let mute = pos2(row.right() - 16.0, row.center().y);
                if draw::round(ui, mute, 26.0, if app.is_muted { "volume-x" } else { "volume-2" }, if app.is_muted { "Unmute App" } else { "Mute App" }, (theme::fg(8), theme::FG())) {
                    app.is_muted = !app.is_muted;
                    change(app.id.clone(), None, Some(app.is_muted));
                }
                let bar = Rect::from_min_max(pos2(row.left() + 178.0, row.center().y - 2.0), pos2(mute.x - 24.0, row.center().y + 2.0));
                let response = ui.interact(bar.expand2(vec2(2.0, 9.0)), egui::Id::unique(("notch-app", &app.id)), Sense::click_and_drag());
                response.widget_info(|| egui::WidgetInfo::slider(true, f64::from(app.volume), &app.name));
                if let Some(pointer) = response.interact_pointer_pos() {
                    let volume = (((pointer.x - bar.left()) / bar.width()).clamp(0.0, 1.0) * 100.0).round();
                    if volume != app.volume {
                        app.volume = volume;
                        app.is_muted = volume == 0.0 && app.is_muted;
                        change(app.id.clone(), Some(volume), None);
                    }
                }
                let share = if app.is_muted { 0.0 } else { app.volume / 100.0 };
                ui.painter().rect_filled(bar, 2.0, theme::fg(16));
                ui.painter().rect_filled(bar.with_max_x(bar.left() + bar.width() * share), 2.0, theme::FG());
                ui.painter().circle_filled(pos2(bar.left() + bar.width() * share, bar.center().y), if response.hovered() || response.dragged() { 6.0 } else { 4.0 }, theme::FG());
            }
        }
    });
    if let Some(id) = chosen {
        s.at = None;
        drop(s);
        let ctx = ui.ctx().clone();
        std::thread::spawn(move || {
            if let Err(e) = crate::sound_devices::set_default(&id) {
                eprintln!("openray: changing the output failed: {e}");
            }
            sound().at = None;
            ctx.request_repaint();
        });
    }
}

fn change(id: String, volume: Option<f32>, muted: Option<bool>) {
    sound().at = Some(Instant::now());
    std::thread::spawn(move || {
        if let Err(e) = crate::app_volume::set(&id, volume, muted) {
            eprintln!("openray: app volume failed: {e}");
        }
    });
}

#[derive(Default)]
pub struct Bars {
    level: [f32; 3],
    loudest: f32,
    at: Option<Instant>,
}

fn bar_target(peak: f32, loudest: f32, bar: usize, time: f32) -> f32 {
    let energy = if loudest > 0.001 { (peak / loudest).clamp(0.35, 1.0) } else { 0.6 };
    let bar = bar as f32;
    energy * (0.55 + 0.45 * (time * (9.0 + bar * 2.7) + bar * 1.7).sin())
}

impl Bars {
    pub fn paint(&mut self, ui: &Ui, center: Pos2, playing: bool) {
        let fresh = self.at.is_none_or(|at| at.elapsed() >= Duration::from_millis(45));
        if fresh {
            self.at = Some(Instant::now());
            let peak = if playing { crate::system_actions::peak() } else { 0.0 };
            let time = (ui.input(|i| i.time) % 3600.0) as f32;
            self.loudest = peak.max(self.loudest * 0.99);
            for (i, level) in self.level.iter_mut().enumerate() {
                let target = if playing { bar_target(peak, self.loudest, i, time) } else { 0.0 };
                *level += (target - *level) * if target > *level { 0.7 } else { 0.5 };
            }
        }
        if playing {
            ui.ctx().request_repaint_after(Duration::from_millis(50));
        }
        for (i, level) in self.level.iter().enumerate() {
            let tint = widgets::cover_tint();
            let tint = if theme::is_light() { tint.lerp_to_gamma(Color32::BLACK, 0.5) } else { tint };
            let height = 4.0 + 14.0 * level;
            ui.painter().rect_filled(Rect::from_center_size(center + vec2((i as f32 - 1.0) * 5.5, 0.0), vec2(3.5, height)), 1.75, tint);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quiet_and_silent_music_still_moves_the_bars() {
        let reach = |peak: f32, loudest: f32| {
            let seen: Vec<f32> = (0..40).map(|i| bar_target(peak, loudest, 0, i as f32 * 0.05)).collect();
            seen.iter().copied().fold(0.0, f32::max) - seen.iter().copied().fold(1.0, f32::min)
        };
        assert_eq!(reach(0.02, 0.02), reach(0.9, 0.9));
        assert!(reach(0.02, 0.02) > 0.8 && reach(0.0, 0.0) > 0.4);
    }
}
