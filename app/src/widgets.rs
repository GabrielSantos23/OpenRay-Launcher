use crate::extension::{Icon, Tone};
use crate::extensions::calculator::{history::days_from_civil, places, time};
use crate::flowkey_core::media;
use crate::i18n::tr;
use crate::notch::agents::{agent_named, level_color, tightest};
use crate::notch::draw;
use crate::root::paint_literal;
use crate::{icons, icu, theme};
use egui::{pos2, vec2, Align2, Color32, Key, Pos2, Rect, Sense, Stroke, Ui};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::{LazyLock, Mutex, MutexGuard};
use std::time::{Duration, Instant};

pub const HEIGHT: f32 = 84.0;
pub const RADIUS: f32 = 16.0;
const PAD: f32 = 10.0;
pub const GAP: f32 = 8.0;
const NARROW: f32 = 220.0;
const ROOMY: f32 = 300.0;
const ROW: f32 = 34.0;
const FULL_WEATHER: f32 = 110.0;
const TICK: Duration = Duration::from_secs(1);
const ART_SETTLE: Duration = Duration::from_secs(5);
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
pub struct Music {
    pub title: String,
    pub artist: String,
    pub playing: bool,
    pub shuffle: Option<bool>,
    pub can_seek: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Limit {
    pub label: String,
    pub percent: f64,
    pub resets: Option<u64>,
    pub minutes: u64,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Usage {
    pub agent: &'static str,
    pub limits: Vec<Limit>,
    pub updated_ms: u64,
}

#[derive(Clone)]
pub struct Weather {
    pub temperature: String,
    pub icon: &'static str,
    pub condition: &'static str,
    pub range: (String, String),
    pub city: String,
    pub hours: Vec<(u64, &'static str, String)>,
}

#[derive(Default)]
struct State {
    music: Music,
    timeline: Option<(u32, u32, Instant)>,
    art: Option<egui::TextureHandle>,
    art_bytes: Vec<u8>,
    tint: Option<egui::Color32>,
    music_at: Option<Instant>,
    music_busy: bool,
    track_at: Option<Instant>,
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
        let read = Instant::now();
        let text = |key: &str| current[key].as_str().unwrap_or_default().to_owned();
        let music = Music { title: text("title"), artist: text("artist"), playing: current["playing"] == true, shuffle: media::shuffle(), can_seek: media::can_seek() };
        let (settled, known) = {
            let mut s = state();
            if s.music.title != music.title || s.music.artist != music.artist {
                s.track_at = Some(Instant::now());
            }
            (due(s.track_at, ART_SETTLE), s.art_bytes.clone())
        };
        let bytes = if music.title.is_empty() {
            Vec::new()
        } else if settled {
            known.clone()
        } else {
            media::thumbnail().unwrap_or_default()
        };
        let stale = known != bytes;
        let art = stale.then(|| crate::emoji_render::decode_fit(&bytes, 256).ok().map(|image| (tint(&image.pixels), ctx.load_texture("widget-art", image, egui::TextureOptions::LINEAR))));
        let mut s = state();
        let changed = stale || s.music != music;
        if let Some(art) = art {
            s.tint = art.as_ref().and_then(|a| a.0);
            s.art = art.map(|a| a.1);
            s.art_bytes = bytes;
        }
        s.music = music;
        s.timeline = current["positionMs"].as_u64().zip(current["durationMs"].as_u64()).map(|(at, total)| (at as u32, total as u32, read));
        s.music_busy = false;
        s.music_at = Some(Instant::now());
        drop(s);
        if changed {
            ctx.request_repaint();
        }
    });
}

pub fn music(ctx: &egui::Context) -> (Music, Option<egui::TextureHandle>) {
    refresh_music(ctx);
    let s = state();
    (s.music.clone(), s.art.clone())
}

fn tint(pixels: &[egui::Color32]) -> Option<egui::Color32> {
    let mut sum = [0.0f32; 4];
    for pixel in pixels.iter().step_by(7) {
        let rgb = [pixel.r(), pixel.g(), pixel.b()].map(f32::from);
        let weight = rgb.iter().copied().fold(0.0, f32::max) - rgb.iter().copied().fold(255.0, f32::min);
        (0..3).for_each(|i| sum[i] += rgb[i] * weight);
        sum[3] += weight;
    }
    let mean = [0, 1, 2].map(|i| sum[i] / sum[3].max(1.0));
    let top = mean.iter().copied().fold(0.0, f32::max);
    (sum[3] > pixels.len() as f32 && top > 1.0).then(|| {
        let [r, g, b] = mean.map(|c| (c * 220.0 / top) as u8);
        egui::Color32::from_rgb(r, g, b)
    })
}

pub fn cover_tint() -> egui::Color32 {
    state().tint.unwrap_or_else(theme::FG)
}

pub fn seek(ms: u32) {
    if let Some(timeline) = state().timeline.as_mut() {
        *timeline = (ms.min(timeline.1), timeline.1, Instant::now());
    }
    std::thread::spawn(move || {
        if !media::seek(ms) {
            eprintln!("openray: the player refused to seek");
        }
    });
}

pub fn usage(ctx: &egui::Context) -> Option<Vec<Usage>> {
    refresh_usage(ctx);
    state().usage.clone()
}

pub fn reload_usage() {
    state().usage_at = None;
}

pub fn weather(ctx: &egui::Context, city: &str) -> Option<Result<Weather, String>> {
    refresh_weather(ctx, city);
    state().weather.clone()
}

fn reached((position, duration, at): (u32, u32, Instant), playing: bool) -> (u32, u32) {
    let moved = if playing { at.elapsed().as_millis() as u32 } else { 0 };
    (position.saturating_add(moved).min(duration), duration)
}

pub fn timeline() -> Option<(u32, u32)> {
    let s = state();
    s.timeline.map(|t| reached(t, s.music.playing))
}

pub fn control_music(command: &'static str) {
    {
        let mut s = state();
        if let Some((position, duration)) = s.timeline.map(|t| reached(t, s.music.playing)) {
            s.timeline = Some((position, duration, Instant::now()));
        }
        match command {
            "playPause" => s.music.playing = !s.music.playing,
            "shuffle" => s.music.shuffle = s.music.shuffle.map(|on| !on),
            _ => s.music.playing = true,
        }
        s.music_at = Some(Instant::now());
    }
    std::thread::spawn(move || {
        if let Err(e) = media::control(command) {
            eprintln!("openray: {command} failed: {}", e.message);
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
            Some(forecast) => forecast.and_then(|f| read_weather(&f, geo.name).ok_or_else(|| "bad forecast".into())),
        },
    };
    state().weather = Some(result);
}

fn read_weather(forecast: &Value, city: String) -> Option<Weather> {
    let reading = places::reading_at(forecast, 0, 0.0)?;
    let (condition, icon) = (places::condition(reading.code, reading.day).0, weather_glyph(reading.code, reading.day));
    let daily = |key: &str| forecast["daily"][key][0].as_f64().map(|t| format!("{}°", t.round()));
    let now = crate::store::now_ms();
    let hour = |i: i64| {
        let reading = places::reading_at(forecast, i, now as f64 / 1000.0)?;
        Some((now + i as u64 * 3_600_000, weather_glyph(reading.code, reading.day), format!("{}°", reading.temperature.round())))
    };
    Some(Weather { hours: (1..=5).filter_map(hour).collect(), temperature: format!("{}°", reading.temperature.round()), icon, condition, range: (daily("temperature_2m_max")?, daily("temperature_2m_min")?), city })
}

pub(crate) fn iso_ms(text: &str) -> Option<u64> {
    let part = |range: std::ops::Range<usize>| text.get(range)?.parse::<i64>().ok();
    let days = days_from_civil(part(0..4)?, part(5..7)?, part(8..10)?);
    u64::try_from((days * 86_400 + part(11..13)? * 3600 + part(14..16)? * 60 + part(17..19)?) * 1000).ok()
}

fn claude_usage(cache: &Value, now_ms: u64) -> Usage {
    let limit = |key: &str, label: &str, minutes: u64| {
        let window = &cache["utilization"][key];
        let percent = window["utilization"].as_f64()?;
        let resets = window["resets_at"].as_str().and_then(iso_ms);
        (!resets.is_some_and(|at| at <= now_ms)).then(|| Limit { label: label.into(), percent, resets, minutes })
    };
    Usage { agent: "Claude", limits: [limit("five_hour", "5h", 300), limit("seven_day", "7d", 10_080)].into_iter().flatten().collect(), updated_ms: cache["fetchedAtMs"].as_u64().unwrap_or(0) }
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
                Some(Limit { label, percent: w["used_percent"].as_f64()?, resets: w["resets_at"].as_u64().map(|at| at * 1000), minutes })
            })
            .collect();
        Some(Usage { agent: "Codex", limits, updated_ms: entry["timestamp"].as_str().and_then(iso_ms).unwrap_or(0) })
    })
}

pub(crate) fn session_logs(dir: &Path, found: &mut Vec<(std::time::SystemTime, PathBuf)>) {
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
            ui.painter().rect_stroke(slot, RADIUS, Stroke::new(1.0, theme::ACCENT()), egui::StrokeKind::Inside);
        }
    }
    if let Some((widget, slot)) = held {
        ui.painter().rect_filled(slot, RADIUS, theme::PANEL());
        tile(ui, slot, widget, city, None);
    }
    if let Some((from, to)) = moved.filter(|(from, to)| from != to) {
        shift(order, from, to);
        ui.ctx().request_repaint();
    }
    save
}

pub fn tile(ui: &mut Ui, rect: Rect, widget: Widget, city: &str, controls: Option<egui::Id>) {
    let ctx = ui.ctx().clone();
    ctx.request_repaint_after(TICK);
    if widget != Widget::Weather {
        ui.painter().rect(rect, RADIUS, theme::fg(5), Stroke::new(1.0, theme::fg(9)), egui::StrokeKind::Inside);
    }
    match widget {
        Widget::Music => music_tile(ui, rect, controls.is_some()),
        Widget::Clock => clock_tile(ui, rect),
        Widget::Agents => {
            refresh_usage(&ctx);
            agents_tile(ui, rect, controls);
        }
        Widget::Weather => {
            weather_card(ui, rect, city, RADIUS);
        }
    }
}

fn music_tile(ui: &Ui, rect: Rect, live: bool) {
    let (music, art) = music(ui.ctx());
    let wide = rect.width() >= NARROW;
    let side = if wide { rect.height() - 2.0 * PAD } else { 36.0 };
    let cover = Rect::from_min_size(rect.min + vec2(PAD, PAD), vec2(side, side));
    crate::notch::paint_cover(ui, cover, if wide { 14.0 } else { 9.0 }, art.as_ref());
    let left = cover.right() + if wide { 14.0 } else { 10.0 };
    let width = rect.right() - PAD - left;
    let (x, align) = if wide { (left + width / 2.0, Align2::CENTER_CENTER) } else { (left, Align2::LEFT_CENTER) };
    let y = if music.title.is_empty() { cover.center().y } else { cover.top() + if wide { 14.0 } else { 18.0 } };
    let (nothing, hint) = (tr("Nothing playing"), tr("Play something"));
    let (title, artist) = if music.title.is_empty() { (&*nothing, &*hint) } else { (music.title.as_str(), music.artist.as_str()) };
    let shift = if artist.is_empty() { 0.0 } else { 8.0 };
    draw::literal(ui, pos2(x, y - shift), align, title, 13.0, true, theme::FG(), width);
    draw::literal(ui, pos2(x, y + shift), align, artist, 12.0, false, theme::FG_60(), width);
    if !music.title.is_empty() {
        let x = if wide { x } else { rect.center().x };
        crate::notch::music::transports(ui, pos2(x, rect.bottom() - PAD - 10.0), 36.0, 13.0, music.playing, live);
    }
}

pub fn time_text() -> String {
    icu::format_date(crate::store::now_ms() as f64, time::locale(), icu::Style::None, icu::Style::Short, None)
}

pub fn date_text() -> String {
    let locale = if crate::i18n::is_portuguese() { "pt-BR" } else { "en-US" };
    icu::format_skeleton(crate::store::now_ms() as f64, locale, "EEEdMMM", None)
}

fn clock_tile(ui: &Ui, rect: Rect) {
    let inner = rect.shrink(PAD);
    draw::literal(ui, inner.min + vec2(0.0, 8.0), Align2::LEFT_CENTER, &date_text(), 12.0, true, draw::ORANGE(), inner.width());
    let size = if rect.width() >= NARROW { 36.0 } else { 28.0 };
    paint_literal(ui, inner.left_bottom() - vec2(0.0, size * 0.5), Align2::LEFT_CENTER, &time_text(), theme::font(size), theme::FG(), inner.width());
}

fn agents_tile(ui: &Ui, rect: Rect, controls: Option<egui::Id>) {
    let usage = state().usage.clone();
    let inner = rect.shrink(PAD);
    let Some(usage) = usage else {
        for y in [-ROW / 2.0, ROW / 2.0] {
            ui.painter().circle_filled(pos2(inner.left() + 16.0, inner.center().y + y), 13.0, theme::fg(10));
            ui.painter().rect_filled(Rect::from_min_size(pos2(inner.left() + 42.0, inner.center().y + y - 4.0), vec2(inner.width() * 0.5, 8.0)), 4.0, theme::fg(10));
        }
        return;
    };
    if usage.is_empty() {
        return draw::empty(ui, inner, "No agents found", "Install Claude Code or Codex");
    }
    let top = inner.center().y - ROW / 2.0 * (usage.len() as f32 - 1.0);
    for (i, item) in usage.iter().enumerate() {
        let center = pos2(inner.left() + 16.0, top + ROW * i as f32);
        let agent = agent_named(item.agent);
        let limit = tightest(item);
        draw::arc(ui, center, 13.0, 0.0, 1.0, 2.5, theme::fg(10));
        if let Some(limit) = limit {
            draw::arc(ui, center, 13.0, 0.0, (100.0 - limit.percent).clamp(0.0, 100.0) as f32 / 100.0, 2.5, level_color(limit.percent));
        }
        draw::agent_mark(ui, center, 11.0, agent, draw::color_of(agent));
        let left = center.x + 26.0;
        let name = draw::literal(ui, pos2(left, center.y - 8.0), Align2::LEFT_CENTER, item.agent, 13.0, true, theme::FG(), inner.right() - left);
        if limit.is_none() {
            draw::label(ui, pos2(left, center.y + 8.0), Align2::LEFT_CENTER, "No recent data", 12.0, false, theme::FG_60(), inner.right() - left);
            continue;
        }
        draw::label(ui, pos2(name.right() + 6.0, center.y - 8.0), Align2::LEFT_CENTER, "left", 11.0, false, theme::FG_60(), inner.right() - name.right() - 6.0);
        let mut x = left;
        for limit in &item.limits {
            x = draw::literal(ui, pos2(x, center.y + 8.0), Align2::LEFT_CENTER, &limit.label, 12.0, false, theme::FG_60(), 40.0).right() + 4.0;
            x = draw::literal(ui, pos2(x, center.y + 8.0), Align2::LEFT_CENTER, &format!("{}%", (100.0 - limit.percent).max(0.0).round()), 12.0, true, theme::FG(), 50.0).right() + 8.0;
        }
    }
    if let Some(id) = controls {
        let now = crate::store::now_ms();
        let notes: Vec<String> = usage.iter().filter(|u| u.updated_ms > 0).map(|u| format!("{}: {}", u.agent, tr(&time::updated_ago(u.updated_ms, now)))).collect();
        if !notes.is_empty() {
            ui.interact(rect, id.with("updated"), Sense::hover()).on_hover_text(notes.join("\n"));
        }
    }
}

pub fn weather_card(ui: &Ui, rect: Rect, city: &str, radius: f32) -> bool {
    draw::sky(ui, rect, radius);
    let flat = rect.height() < FULL_WEATHER;
    let inner = rect.shrink2(if flat { vec2(12.0, 8.0) } else { vec2(14.0, 11.0) });
    let (white, soft) = (Color32::WHITE, Color32::from_rgb(0xE3, 0xEE, 0xFB));
    let w = match weather(ui.ctx(), city) {
        Some(Ok(w)) => w,
        Some(Err(_)) => {
            draw::label(ui, rect.center() - vec2(0.0, 9.0), Align2::CENTER_CENTER, "Weather unavailable", 13.0, true, white, inner.width());
            draw::label(ui, rect.center() + vec2(0.0, 9.0), Align2::CENTER_CENTER, "Set a city in Settings", 12.0, false, soft, inner.width());
            return true;
        }
        None => {
            draw::label(ui, rect.center(), Align2::CENTER_CENTER, "Loading weather...", 12.0, false, soft, inner.width());
            return false;
        }
    };
    let glyph = |name: &str, center: Pos2, size: f32| icons::paint_glyph(ui, name, Rect::from_center_size(center, vec2(size, size)), white);
    let place = draw::literal(ui, inner.min + vec2(0.0, 7.0), Align2::LEFT_CENTER, &w.city, 12.0, true, white, inner.width() * if flat { 0.42 } else { 0.6 });
    glyph("navigation", pos2(place.right() + 9.0, place.center().y), 8.0);
    let (high, low) = &w.range;
    if flat {
        let now = paint_literal(ui, pos2(inner.right(), place.center().y + 1.0), Align2::RIGHT_CENTER, &w.temperature, theme::font(22.0), white, 60.0);
        glyph(w.icon, pos2(now.left() - 13.0, place.center().y), 16.0);
        let right = now.left() - 28.0;
        if rect.width() >= NARROW {
            let condition = tr(w.condition);
            let text = if rect.width() >= ROOMY { format!("{condition} · {high} / {low}") } else { condition.into_owned() };
            draw::literal(ui, pos2(right, place.center().y), Align2::RIGHT_CENTER, &text, 11.0, true, soft, right - place.right() - 24.0);
        }
    } else {
        paint_literal(ui, inner.min + vec2(0.0, 13.0), Align2::LEFT_TOP, &w.temperature, theme::font(32.0), white, 100.0);
        glyph(w.icon, pos2(inner.right() - 9.0, inner.top() + 8.0), 18.0);
        draw::label(ui, pos2(inner.right(), inner.top() + 27.0), Align2::RIGHT_CENTER, w.condition, 12.0, true, white, inner.width() * 0.6);
        draw::label(ui, pos2(inner.right(), inner.top() + 42.0), Align2::RIGHT_CENTER, &format!("H: {high} L: {low}"), 11.0, true, soft, 130.0);
    }
    let width = inner.width() / w.hours.len().max(1) as f32;
    for (i, (at, icon, temperature)) in w.hours.iter().enumerate() {
        let x = inner.left() + (i as f32 + 0.5) * width;
        let hour = icu::format_skeleton((*at / 3_600_000 * 3_600_000) as f64, time::locale(), "j", None);
        draw::literal(ui, pos2(x, inner.bottom() - if flat { 35.0 } else { 38.0 }), Align2::CENTER_CENTER, &hour, 10.0, true, soft, width);
        glyph(icon, pos2(x, inner.bottom() - if flat { 20.0 } else { 21.0 }), if flat { 14.0 } else { 15.0 });
        draw::literal(ui, pos2(x, inner.bottom() - 4.0), Align2::CENTER_CENTER, temperature, 11.0, true, white, width);
    }
    false
}

fn weather_glyph(code: i64, day: bool) -> &'static str {
    match (code, day) {
        (0, true) => "weather-sun",
        (0, false) => "weather-moon",
        (1 | 2, true) => "weather-cloud-sun",
        (1 | 2, false) => "weather-cloud-moon",
        (45 | 48, _) => "weather-fog",
        (51..=67 | 80..=82, _) => "weather-rain",
        (71..=77 | 85 | 86, _) => "weather-snow",
        (95..=99, _) => "weather-storm",
        _ => "weather-cloud",
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn every_weather_has_an_icon() {
        for code in 0..100 {
            assert!([true, false].iter().all(|day| icons::has_glyph(weather_glyph(code, *day))), "{code}");
        }
        assert_eq!([weather_glyph(0, false), weather_glyph(2, true), weather_glyph(81, true)], ["weather-moon", "weather-cloud-sun", "weather-rain"]);
    }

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
        assert_eq!(usage.limits, [Limit { label: "5h".into(), percent: 21.0, resets: Some(2_000_000), minutes: 300 }, Limit { label: "7d".into(), percent: 40.0, resets: Some(9_000_000), minutes: 10_080 }]);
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
