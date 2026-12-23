use crate::extension::{Icon, Tone};
use crate::extensions::calculator::{history::days_from_civil, places, time};
use crate::flowkey_core::media;
use crate::i18n::tr;
use crate::root::paint_text;
use crate::{icons, icu, theme};
use egui::{pos2, vec2, Align2, Key, Rect, Sense, Stroke, Ui};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::{LazyLock, Mutex, MutexGuard};
use std::time::{Duration, Instant};

pub const HEIGHT: f32 = 64.0;
pub const GAP: f32 = 8.0;
const NARROW: f32 = 220.0;
const TICK: Duration = Duration::from_secs(1);
const USAGE_TTL: Duration = Duration::from_secs(30);
const CODEX_FILES: usize = 5;
const CODEX_TAIL: u64 = 512 * 1024;

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[serde(rename_all = "kebab-case")]
pub enum Widget {
    Music,
    Clock,
    Agents,
    Weather,
}

impl Widget {
    pub const ALL: [Widget; 4] = [Widget::Music, Widget::Clock, Widget::Agents, Widget::Weather];

    pub fn title(self) -> &'static str {
        match self {
            Widget::Music => "Now Playing",
            Widget::Clock => "Clock",
            Widget::Agents => "AI Agent Usage",
            Widget::Weather => "Weather",
        }
    }

    pub fn icon(self) -> Icon {
        match self {
            Widget::Music => Icon::Tile("music", Tone::Pink),
            Widget::Clock => Icon::Tile("clock", Tone::Slate),
            Widget::Agents => Icon::Tile("sparkles", Tone::Orange),
            Widget::Weather => Icon::Tile("sun", Tone::Blue),
        }
    }
}

#[derive(Clone, Default, PartialEq)]
struct Music {
    title: String,
    artist: String,
    playing: bool,
}

#[derive(Clone, Debug, PartialEq)]
struct Limit {
    label: String,
    percent: f64,
}

#[derive(Clone, Debug, PartialEq)]
struct Usage {
    agent: &'static str,
    limits: Vec<Limit>,
    updated_ms: u64,
}

#[derive(Clone)]
struct Weather {
    temperature: String,
    icon: &'static str,
    condition: &'static str,
    range: String,
    city: String,
}

#[derive(Default)]
struct State {
    music: Music,
    art: Option<egui::TextureHandle>,
    art_bytes: Vec<u8>,
    music_at: Option<Instant>,
    music_busy: bool,
    usage: Option<Vec<Usage>>,
    usage_at: Option<Instant>,
    usage_busy: bool,
    weather: Option<Result<Weather, String>>,
    weather_city: String,
    weather_at: Option<Instant>,
}

static STATE: LazyLock<Mutex<State>> = LazyLock::new(Default::default);

fn state() -> MutexGuard<'static, State> {
    STATE.lock().unwrap_or_else(|e| e.into_inner())
}

fn due(at: Option<Instant>, ttl: Duration) -> bool {
    at.is_none_or(|at| at.elapsed() >= ttl)
}

fn refresh_music(ctx: &egui::Context) {
    {
        let mut s = state();
        if s.music_busy || !due(s.music_at, TICK) {
            return;
        }
        s.music_busy = true;
    }
    let ctx = ctx.clone();
    std::thread::spawn(move || {
        let current = media::current().unwrap_or(Value::Null);
        let text = |key: &str| current[key].as_str().unwrap_or_default().to_owned();
        let music = Music { title: text("title"), artist: text("artist"), playing: current["playing"] == true };
        let bytes = if music.title.is_empty() { Vec::new() } else { media::thumbnail().unwrap_or_default() };
        let stale = state().art_bytes != bytes;
        let art = stale.then(|| crate::emoji_render::decode_fit(&bytes, 256).ok().map(|image| ctx.load_texture("widget-art", image, egui::TextureOptions::LINEAR)));
        let mut s = state();
        let changed = stale || s.music != music;
        if let Some(art) = art {
            s.art = art;
            s.art_bytes = bytes;
        }
        s.music = music;
        s.music_busy = false;
        s.music_at = Some(Instant::now());
        drop(s);
        if changed {
            ctx.request_repaint();
        }
    });
}

fn toggle_music() {
    {
        let mut s = state();
        s.music.playing = !s.music.playing;
        s.music_at = Some(Instant::now());
    }
    std::thread::spawn(|| {
        if let Err(e) = media::control("playPause") {
            eprintln!("openray: play/pause failed: {}", e.message);
        }
    });
}

fn refresh_usage(ctx: &egui::Context) {
    {
        let mut s = state();
        if s.usage_busy || !due(s.usage_at, USAGE_TTL) {
            return;
        }
        s.usage_busy = true;
    }
    let ctx = ctx.clone();
    std::thread::spawn(move || {
        let now = crate::store::now_ms();
        let home = std::env::var_os("USERPROFILE").map(PathBuf::from).unwrap_or_default();
        let usage = [read_claude(&home, now), read_codex(&home, now)].into_iter().flatten().collect();
        let mut s = state();
        s.usage = Some(usage);
        s.usage_busy = false;
        s.usage_at = Some(Instant::now());
        drop(s);
        ctx.request_repaint();
    });
}

fn refresh_weather(ctx: &egui::Context, city: &str) {
    {
        let mut s = state();
        if s.weather_city != city {
            s.weather = None;
            s.weather_city = city.to_owned();
        } else if !due(s.weather_at, TICK) {
            return;
        }
        s.weather_at = Some(Instant::now());
    }
    let result = match places::place(ctx, Some(city)) {
        None => return,
        Some(Err(e)) => Err(e),
        Some(Ok(geo)) => match places::forecast(ctx, &geo) {
            None => return,
            Some(forecast) => forecast.and_then(|f| weather(&f, geo.name).ok_or_else(|| "bad forecast".into())),
        },
    };
    state().weather = Some(result);
}

fn weather(forecast: &Value, city: String) -> Option<Weather> {
    let reading = places::reading_at(forecast, 0, 0.0)?;
    let (condition, icon) = places::condition(reading.code, reading.day);
    let daily = |key: &str| forecast["daily"][key][0].as_f64().map(f64::round);
    Some(Weather { temperature: format!("{}°", reading.temperature.round()), icon, condition, range: format!("{}° / {}°", daily("temperature_2m_max")?, daily("temperature_2m_min")?), city })
}

fn iso_ms(text: &str) -> Option<u64> {
    let part = |range: std::ops::Range<usize>| text.get(range)?.parse::<i64>().ok();
    let days = days_from_civil(part(0..4)?, part(5..7)?, part(8..10)?);
    u64::try_from((days * 86_400 + part(11..13)? * 3600 + part(14..16)? * 60 + part(17..19)?) * 1000).ok()
}

fn claude_usage(cache: &Value, now_ms: u64) -> Usage {
    let limit = |key: &str, label: &str| {
        let window = &cache["utilization"][key];
        let percent = window["utilization"].as_f64()?;
        let expired = window["resets_at"].as_str().and_then(iso_ms).is_some_and(|at| at <= now_ms);
        (!expired).then(|| Limit { label: label.into(), percent })
    };
    Usage { agent: "Claude", limits: [limit("five_hour", "5h"), limit("seven_day", "7d")].into_iter().flatten().collect(), updated_ms: cache["fetchedAtMs"].as_u64().unwrap_or(0) }
}

fn read_claude(home: &Path, now_ms: u64) -> Option<Usage> {
    let text = std::fs::read_to_string(home.join(".claude.json")).ok()?;
    let config: Value = serde_json::from_str(&text).unwrap_or(Value::Null);
    Some(claude_usage(&config["cachedUsageUtilization"], now_ms))
}

fn codex_usage(log: &str, now_ms: u64) -> Option<Usage> {
    log.lines().rev().filter(|line| line.contains("\"rate_limits\"")).find_map(|line| {
        let entry: Value = serde_json::from_str(line).ok()?;
        let windows = [&entry["payload"]["rate_limits"]["primary"], &entry["payload"]["rate_limits"]["secondary"]];
        if windows.iter().all(|w| w.is_null()) {
            return None;
        }
        let limits = windows
            .into_iter()
            .filter(|w| w["resets_at"].as_u64().is_none_or(|at| at * 1000 > now_ms))
            .filter_map(|w| {
                let minutes = w["window_minutes"].as_u64()?;
                let label = if minutes >= 1440 { format!("{}d", minutes / 1440) } else { format!("{}h", minutes.div_ceil(60)) };
                Some(Limit { label, percent: w["used_percent"].as_f64()? })
            })
            .collect();
        Some(Usage { agent: "Codex", limits, updated_ms: entry["timestamp"].as_str().and_then(iso_ms).unwrap_or(0) })
    })
}

fn session_logs(dir: &Path, found: &mut Vec<(std::time::SystemTime, PathBuf)>) {
    for entry in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let Ok(meta) = entry.metadata() else { continue };
        if meta.is_dir() {
            session_logs(&entry.path(), found);
        } else if entry.path().extension().is_some_and(|e| e == "jsonl") {
            found.push((meta.modified().unwrap_or(std::time::UNIX_EPOCH), entry.path()));
        }
    }
}

fn tail(path: &Path) -> std::io::Result<String> {
    let mut file = std::fs::File::open(path)?;
    let start = file.metadata()?.len().saturating_sub(CODEX_TAIL);
    file.seek(SeekFrom::Start(start))?;
    let mut bytes = Vec::new();
    file.read_to_end(&mut bytes)?;
    Ok(String::from_utf8_lossy(&bytes).into_owned())
}

fn read_codex(home: &Path, now_ms: u64) -> Option<Usage> {
    let root = home.join(".codex");
    if !root.is_dir() {
        return None;
    }
    let mut logs = Vec::new();
    session_logs(&root.join("sessions"), &mut logs);
    logs.sort_by(|a, b| b.cmp(a));
    let latest = logs.iter().take(CODEX_FILES).find_map(|(_, path)| codex_usage(&tail(path).ok()?, now_ms));
    Some(latest.unwrap_or(Usage { agent: "Codex", limits: Vec::new(), updated_ms: 0 }))
}

fn drop_index(offset: f32, width: f32, count: usize) -> usize {
    ((offset / (width + GAP)).round().max(0.0) as usize).min(count.saturating_sub(1))
}

fn shift(order: &mut Vec<Widget>, from: usize, to: usize) {
    let widget = order.remove(from);
    order.insert(to, widget);
}

pub fn bar(ui: &mut Ui, rect: Rect, order: &mut Vec<Widget>, city: &str, editing: bool) -> bool {
    let count = order.len();
    if count == 0 {
        return false;
    }
    let width = (rect.width() - GAP * (count as f32 - 1.0)) / count as f32;
    let (mut held, mut moved, mut save) = (None, None, false);
    for (i, widget) in order.iter().copied().enumerate() {
        let slot = Rect::from_min_size(pos2(rect.left() + i as f32 * (width + GAP), rect.top()), vec2(width, HEIGHT));
        let id = egui::Id::unique(("widget", editing, widget));
        let response = ui.interact(slot, id, if editing { Sense::click_and_drag() } else { Sense::drag() });
        response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, tr(widget.title())));
        let grab = id.with("grab");
        if response.drag_started() {
            let press = ui.input(|input| input.pointer.press_origin()).unwrap_or(slot.min);
            ui.data_mut(|d| d.insert_temp(grab, (press.x - slot.left(), i)));
        }
        let start: Option<(f32, usize)> = ui.data(|d| d.get_temp(grab));
        if let (true, Some((offset, _)), Some(pointer)) = (response.dragged(), start, response.interact_pointer_pos()) {
            let left = (pointer.x - offset).clamp(rect.left(), rect.right() - width);
            held = Some((widget, slot.translate(vec2(left - slot.left(), 0.0))));
            moved = Some((i, drop_index(left - rect.left(), width, count)));
            ui.ctx().set_cursor_icon(egui::CursorIcon::Grabbing);
            continue;
        }
        save |= response.drag_stopped() && start.is_some_and(|(_, from)| from != i);
        if editing && response.has_focus() {
            ui.memory_mut(|m| m.set_focus_lock_filter(id, egui::EventFilter { horizontal_arrows: true, ..Default::default() }));
            let (left, right) = ui.input(|input| (input.key_pressed(Key::ArrowLeft), input.key_pressed(Key::ArrowRight)));
            if left && i > 0 || right && i + 1 < count {
                moved = Some((i, if left { i - 1 } else { i + 1 }));
                save = true;
            }
        }
        tile(ui, slot, widget, city, Some(id));
        if response.has_focus() {
            ui.painter().rect_stroke(slot, 6.0, Stroke::new(1.0, theme::ACCENT()), egui::StrokeKind::Inside);
        }
    }
    if let Some((widget, slot)) = held {
        ui.painter().rect_filled(slot, 6.0, theme::PANEL());
        tile(ui, slot, widget, city, None);
    }
    if let Some((from, to)) = moved.filter(|(from, to)| from != to) {
        shift(order, from, to);
        ui.ctx().request_repaint();
    }
    save
}

fn two_lines(ui: &Ui, left: f32, center_y: f32, width: f32, top: &str, bottom: &str) {
    paint_text(ui, pos2(left, center_y - 8.0), Align2::LEFT_CENTER, top, theme::font(12.0), theme::FG_60(), width);
    paint_text(ui, pos2(left, center_y + 8.0), Align2::LEFT_CENTER, bottom, theme::weighted(12.0, theme::MEDIUM), theme::FG(), width);
}

pub fn tile(ui: &mut Ui, rect: Rect, widget: Widget, city: &str, controls: Option<egui::Id>) {
    let ctx = ui.ctx().clone();
    ctx.request_repaint_after(TICK);
    ui.painter().rect_filled(rect, 6.0, theme::fg(5));
    match widget {
        Widget::Music => {
            refresh_music(&ctx);
            music_tile(ui, rect, controls);
        }
        Widget::Clock => clock_tile(ui, rect),
        Widget::Agents => {
            refresh_usage(&ctx);
            agents_tile(ui, rect, controls);
        }
        Widget::Weather => {
            refresh_weather(&ctx, city);
            weather_tile(ui, rect);
        }
    }
}

fn music_tile(ui: &mut Ui, rect: Rect, controls: Option<egui::Id>) {
    let (music, art) = {
        let s = state();
        (s.music.clone(), s.art.clone())
    };
    let mut right = rect.right() - 10.0;
    if let Some(art) = &art {
        let cover = Rect::from_min_size(pos2(right - 44.0, rect.center().y - 22.0), vec2(44.0, 44.0));
        egui::Image::new(art).uv(icons::cover_uv(art.size_vec2())).corner_radius(4.0).paint_at(ui, cover);
        right = cover.left() - 8.0;
    }
    let stacked = art.is_some() && rect.width() < NARROW;
    let (center, radius) = if stacked { (pos2(rect.left() + 18.0, rect.top() + 17.0), 8.0) } else { (pos2(rect.left() + 22.0, rect.center().y), 11.0) };
    let label = if music.playing { "Pause" } else { "Play" };
    let hovered = controls.is_some_and(|id| {
        let response = ui.interact(Rect::from_center_size(center, vec2(24.0, 24.0)), id.with("play"), Sense::click());
        response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, tr(label)));
        if response.clicked() {
            toggle_music();
        }
        if response.has_focus() {
            ui.painter().circle_stroke(center, radius + 2.0, Stroke::new(1.0, theme::ACCENT()));
        }
        response.hovered()
    });
    ui.painter().circle_filled(center, radius, theme::FG().gamma_multiply(if hovered { 0.8 } else { 1.0 }));
    icons::paint_glyph(ui, if music.playing { "pause" } else { "play" }, Rect::from_center_size(center, vec2(radius, radius)), theme::BG());
    let (artist, title) = match (music.title.is_empty(), music.artist.is_empty()) {
        (true, _) => ("Nothing playing", "Play something in any app"),
        (_, true) => ("Now Playing", music.title.as_str()),
        _ => (music.artist.as_str(), music.title.as_str()),
    };
    if stacked {
        let left = rect.left() + 10.0;
        paint_text(ui, pos2(left, rect.top() + 35.0), Align2::LEFT_CENTER, artist, theme::font(11.0), theme::FG_60(), right - left);
        paint_text(ui, pos2(left, rect.top() + 49.0), Align2::LEFT_CENTER, title, theme::weighted(12.0, theme::MEDIUM), theme::FG(), right - left);
    } else {
        let left = rect.left() + 43.0;
        two_lines(ui, left, rect.center().y, right - left, artist, title);
    }
}

fn clock_tile(ui: &Ui, rect: Rect) {
    let now = crate::store::now_ms() as f64;
    let locale = if crate::i18n::is_portuguese() { "pt-BR" } else { "en-US" };
    big_line(ui, rect, &icu::format_date(now, time::locale(), icu::Style::None, icu::Style::Short, None));
    paint_text(ui, pos2(rect.left() + 10.0, rect.top() + 48.0), Align2::LEFT_CENTER, &icu::format_skeleton(now, locale, "EEEdMMM", None), theme::font(12.0), theme::FG_60(), rect.width() - 20.0);
}

fn big_line(ui: &Ui, rect: Rect, text: &str) {
    paint_text(ui, pos2(rect.left() + 10.0, rect.top() + 23.0), Align2::LEFT_CENTER, text, theme::weighted(22.0, theme::MEDIUM), theme::FG(), rect.width() - 40.0);
}

fn agents_tile(ui: &mut Ui, rect: Rect, controls: Option<egui::Id>) {
    let usage = state().usage.clone();
    let Some(usage) = usage else {
        for y in [-10.0, 10.0] {
            ui.painter().rect_filled(Rect::from_min_size(pos2(rect.left() + 10.0, rect.center().y + y - 4.0), vec2(rect.width() * 0.6, 8.0)), 2.0, theme::fg(10));
        }
        return;
    };
    if usage.is_empty() {
        return two_lines(ui, rect.left() + 10.0, rect.center().y, rect.width() - 20.0, "No agents found", "Install Claude Code or Codex");
    }
    let top = rect.center().y - 10.0 * (usage.len() as f32 - 1.0);
    for (i, agent) in usage.iter().enumerate() {
        let y = top + 20.0 * i as f32;
        let mut x = rect.right() - 10.0;
        if agent.limits.is_empty() {
            x = paint_text(ui, pos2(x, y), Align2::RIGHT_CENTER, "No recent data", theme::font(12.0), theme::FG_60(), rect.width() - 70.0).left() - 8.0;
        }
        for limit in agent.limits.iter().rev() {
            let color = if limit.percent >= 90.0 { theme::RED() } else { theme::FG() };
            x = paint_text(ui, pos2(x, y), Align2::RIGHT_CENTER, &format!("{}%", limit.percent.round()), theme::weighted(12.0, theme::MEDIUM), color, 60.0).left() - 4.0;
            x = paint_text(ui, pos2(x, y), Align2::RIGHT_CENTER, &limit.label, theme::font(12.0), theme::FG_60(), 40.0).left() - 8.0;
        }
        paint_text(ui, pos2(rect.left() + 10.0, y), Align2::LEFT_CENTER, agent.agent, theme::weighted(12.0, theme::MEDIUM), theme::FG(), x - rect.left() - 10.0);
    }
    if let Some(id) = controls {
        let now = crate::store::now_ms();
        let notes: Vec<String> = usage.iter().filter(|u| u.updated_ms > 0).map(|u| format!("{}: {}", u.agent, tr(&time::updated_ago(u.updated_ms, now)))).collect();
        if !notes.is_empty() {
            ui.interact(rect, id.with("updated"), Sense::hover()).on_hover_text(notes.join("\n"));
        }
    }
}

fn weather_tile(ui: &Ui, rect: Rect) {
    let weather = state().weather.clone();
    let (left, right) = (rect.left() + 10.0, rect.right() - 10.0);
    let w = match weather {
        Some(Ok(w)) => w,
        Some(Err(_)) => return two_lines(ui, left, rect.center().y, rect.width() - 20.0, "Weather unavailable", "Set a city in Settings"),
        None => {
            for (y, width, height) in [(14.0, 36.0, 18.0), (44.0, 84.0, 8.0)] {
                ui.painter().rect_filled(Rect::from_min_size(pos2(left, rect.top() + y), vec2(width, height)), 2.0, theme::fg(10));
            }
            return;
        }
    };
    big_line(ui, rect, &w.temperature);
    let wide = rect.width() >= NARROW;
    let px = (18.0 * ui.ctx().pixels_per_point()).round() as u32;
    let icon = Rect::from_center_size(pos2(right - 9.0, rect.top() + if wide { 15.0 } else { 22.0 }), vec2(18.0, 18.0));
    egui::Image::new(format!("emoji://{px}/{}", w.icon)).paint_at(ui, icon);
    if wide {
        paint_text(ui, pos2(right, rect.top() + 33.0), Align2::RIGHT_CENTER, w.condition, theme::weighted(12.0, theme::MEDIUM), theme::FG(), rect.width() - 70.0);
    }
    let range = paint_text(ui, pos2(right, rect.top() + 48.0), Align2::RIGHT_CENTER, &w.range, theme::font(12.0), theme::FG_60(), 90.0);
    paint_text(ui, pos2(left, rect.top() + 48.0), Align2::LEFT_CENTER, &w.city, theme::weighted(12.0, theme::MEDIUM), theme::FG(), range.left() - left - 8.0);
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn claude_limits_drop_windows_that_already_reset() {
        let cache = json!({ "fetchedAtMs": 5, "utilization": {
            "five_hour": { "utilization": 6, "resets_at": "2026-12-23T20:10:00+00:00" },
            "seven_day": { "utilization": 78, "resets_at": "2026-12-24T23:00:00+00:00" } } });
        let reset = iso_ms("2026-12-23T20:10:00+00:00").unwrap();
        let labels = |now| claude_usage(&cache, now).limits.iter().map(|l| (l.label.clone(), l.percent)).collect::<Vec<_>>();
        assert_eq!(labels(reset - 1), [("5h".to_owned(), 6.0), ("7d".to_owned(), 78.0)]);
        assert_eq!(labels(reset), [("7d".to_owned(), 78.0)]);
        assert!(claude_usage(&Value::Null, 0).limits.is_empty());
    }

    #[test]
    fn codex_uses_the_last_entry_that_has_limits() {
        let line = |used: f64| {
            json!({ "timestamp": "2026-03-19T16:20:24.829Z", "payload": { "rate_limits": {
                "primary": { "used_percent": used, "window_minutes": 300, "resets_at": 2000 },
                "secondary": { "used_percent": 40.0, "window_minutes": 10080, "resets_at": 9000 } } } })
            .to_string()
        };
        let empty = json!({ "payload": { "rate_limits": { "primary": null, "secondary": null } } }).to_string();
        let log = [line(10.0), line(21.0), empty.clone(), "{\"rate_limits\" cut".into()].join("\n");
        let usage = codex_usage(&log, 1_000_000).unwrap();
        assert_eq!(usage.limits, [Limit { label: "5h".into(), percent: 21.0 }, Limit { label: "7d".into(), percent: 40.0 }]);
        assert_eq!(codex_usage(&log, 2_000_000).unwrap().limits.len(), 1);
        assert_eq!(codex_usage(&empty, 0), None);
    }

    #[test]
    fn dragging_moves_a_widget_to_the_nearest_slot() {
        assert_eq!([-20.0, 90.0, 100.0, 900.0].map(|x| drop_index(x, 177.0, 4)), [0, 0, 1, 3]);
        let mut order = Widget::ALL.to_vec();
        shift(&mut order, 0, 2);
        assert_eq!(order, [Widget::Clock, Widget::Agents, Widget::Music, Widget::Weather]);
    }

    #[test]
    #[ignore = "reads this machine's Claude, Codex and media session"]
    fn prints_live_data() {
        let home = PathBuf::from(std::env::var_os("USERPROFILE").unwrap());
        let now = crate::store::now_ms();
        println!("{:?}\n{:?}", read_claude(&home, now), read_codex(&home, now));
        println!("{:?} art {:?}", media::current().ok(), media::thumbnail().map(|b| b.len()));
    }
}
