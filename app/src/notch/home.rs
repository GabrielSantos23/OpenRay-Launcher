use super::draw::{self, GREEN, ORANGE, YELLOW};
use super::{calendar, music, Pages};
use crate::store::{now_ms, Settings};
use crate::{icons, theme, widgets};
use egui::{pos2, vec2, Align2, Key, Rect, Sense, Shape, Stroke, Ui};
use serde::{Deserialize, Serialize};
use std::collections::VecDeque;
use std::time::{Duration, Instant};

pub const SIZE: egui::Vec2 = vec2(744.0, 154.0);
const PAD: f32 = 18.0;
const GAP: f32 = 25.0;
pub const VIEW: usize = 3;
const NARROWEST: f32 = 220.0;
const SAMPLES: usize = 40;
const TASK_MINUTES: u32 = 25;
const MAX_MINUTES: i32 = 120;
const TICK_GAP: f32 = 9.0;

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Task {
    pub text: String,
    #[serde(default)]
    pub done: bool,
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq)]
#[serde(rename_all = "kebab-case")]
pub enum Tile {
    Music,
    Calendar,
    Tasks,
    Timer,
    System,
    Weather,
}

impl Tile {
    pub const ALL: [Tile; 6] = [Tile::Music, Tile::Calendar, Tile::Tasks, Tile::Timer, Tile::System, Tile::Weather];

    pub fn title(self) -> &'static str {
        match self {
            Tile::Music => "Now Playing",
            Tile::Calendar => "Calendar",
            Tile::Tasks => "To-dos",
            Tile::Timer => "Focus Timer",
            Tile::System => "Processor and Memory",
            Tile::Weather => "Weather",
        }
    }

    fn width(self) -> f32 {
        match self {
            Tile::Music => 220.0,
            Tile::Calendar => 216.0,
            Tile::Tasks => 222.0,
            Tile::Timer => 240.0,
            Tile::System => 168.0,
            Tile::Weather => 250.0,
        }
    }
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq)]
pub struct Choice {
    pub tile: Tile,
    pub on: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Kind {
    Focus,
    Break,
    Stopwatch,
}

impl Kind {
    fn title(self) -> &'static str {
        match self {
            Kind::Focus => "Focus",
            Kind::Break => "Break",
            Kind::Stopwatch => "Stopwatch",
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Timer {
    pub kind: Kind,
    total: Duration,
    spent: Duration,
    since: Option<Instant>,
}

impl Timer {
    pub fn start(kind: Kind, minutes: u32) -> Self {
        Self { kind, total: Duration::from_secs(u64::from(minutes) * 60), spent: Duration::ZERO, since: Some(Instant::now()) }
    }

    fn spent(&self) -> Duration {
        self.spent + self.since.map_or(Duration::ZERO, |s| s.elapsed())
    }

    pub fn shown_ms(&self) -> u64 {
        let spent = self.spent();
        if self.kind == Kind::Stopwatch { spent.as_millis() as u64 } else { (self.total.saturating_sub(spent).as_millis() as u64).div_ceil(1000) * 1000 }
    }

    pub fn finished(&self) -> bool {
        self.kind != Kind::Stopwatch && self.spent() >= self.total
    }

    pub fn running(&self) -> bool {
        self.since.is_some()
    }

    fn toggle(&mut self) {
        self.spent = self.spent();
        self.since = if self.since.is_some() { None } else { Some(Instant::now()) };
    }
}

#[derive(Default)]
pub struct System {
    cpu: VecDeque<f32>,
    memory: VecDeque<f32>,
    last: Option<(u64, u64)>,
    at: Option<Instant>,
}

impl System {
    pub fn sample(&mut self) {
        if self.at.is_some_and(|at| at.elapsed() < Duration::from_secs(1)) {
            return;
        }
        if self.at.is_some_and(|at| at.elapsed() > Duration::from_secs(5)) {
            *self = Self::default();
        }
        self.at = Some(Instant::now());
        use windows::Win32::Foundation::FILETIME;
        use windows::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};
        use windows::Win32::System::Threading::GetSystemTimes;
        let (mut idle, mut kernel, mut user) = (FILETIME::default(), FILETIME::default(), FILETIME::default());
        let ticks = |t: FILETIME| u64::from(t.dwHighDateTime) << 32 | u64::from(t.dwLowDateTime);
        if unsafe { GetSystemTimes(Some(&mut idle), Some(&mut kernel), Some(&mut user)) }.is_ok() {
            let now = (ticks(idle), ticks(kernel) + ticks(user));
            if let Some(share) = self.last.and_then(|last| busy(last, now)) {
                push(&mut self.cpu, share);
            }
            self.last = Some(now);
        }
        let mut status = MEMORYSTATUSEX { dwLength: std::mem::size_of::<MEMORYSTATUSEX>() as u32, ..Default::default() };
        if unsafe { GlobalMemoryStatusEx(&mut status) }.is_ok() {
            push(&mut self.memory, status.dwMemoryLoad as f32 / 100.0);
        }
    }
}

fn busy(last: (u64, u64), now: (u64, u64)) -> Option<f32> {
    let total = now.1.checked_sub(last.1).filter(|t| *t > 0)?;
    Some(1.0 - now.0.saturating_sub(last.0).min(total) as f32 / total as f32)
}

fn push(list: &mut VecDeque<f32>, value: f32) {
    list.push_back(value);
    if list.len() > SAMPLES {
        list.pop_front();
    }
}

pub fn default_choices() -> Vec<Choice> {
    Tile::ALL.map(|tile| Choice { tile, on: true }).to_vec()
}

pub fn shown(choices: &[Choice], timing: bool) -> Vec<Tile> {
    choices.iter().filter(|c| c.on || timing && c.tile == Tile::Timer).map(|c| c.tile).collect()
}

fn widths(tiles: &[Tile]) -> Vec<f32> {
    let natural: f32 = tiles.iter().map(|t| t.width()).sum();
    let gaps = GAP * (tiles.len() as f32 - 1.0);
    let wanted = if tiles.len() == VIEW { SIZE.x - 2.0 * PAD - gaps } else { natural.max(NARROWEST) };
    tiles.iter().map(|t| t.width() * wanted / natural).collect()
}

fn view(tiles: &[Tile], second: bool) -> &[Tile] {
    tiles.chunks(VIEW).nth(usize::from(second)).unwrap_or_default()
}

fn wide(tiles: &[Tile]) -> f32 {
    if tiles.is_empty() { NARROWEST + 2.0 * PAD } else { widths(tiles).iter().sum::<f32>() + GAP * (tiles.len() as f32 - 1.0) + 2.0 * PAD }
}

pub fn size(pages: &Pages) -> egui::Vec2 {
    vec2(wide(view(&pages.tiles, pages.home_second)), SIZE.y)
}

pub fn ui(ui: &mut Ui, rect: Rect, pages: &mut Pages, settings: &Settings) {
    let tiles = pages.tiles.clone();
    if tiles.is_empty() {
        draw::empty(ui, rect, "No widgets", "Choose them in Settings");
        if draw::press(ui, rect, "no-widgets", "Choose them in Settings", 28.0).on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
            super::open_settings(ui.ctx());
        }
        return;
    }
    let shift = ui.ctx().animate_value_with_time(egui::Id::unique("notch-home-page"), if pages.home_second { SIZE.x } else { 0.0 }, if super::animations_on() { 0.25 } else { 0.0 });
    for second in [false, true] {
        let tiles = view(&tiles, second);
        let start = if second { SIZE.x } else { 0.0 } - shift;
        if tiles.is_empty() || start.abs() > SIZE.x - 0.5 {
            continue;
        }
        let mut x = rect.center().x - wide(tiles) / 2.0 + PAD + start;
        for (i, (tile, width)) in tiles.iter().zip(widths(tiles)).enumerate() {
            let cell = Rect::from_min_size(pos2(x, rect.top() + 16.0), vec2(width, SIZE.y - 32.0));
            if i > 0 {
                draw::divider(ui, cell.left() - GAP / 2.0, cell.y_range());
            }
            match tile {
                Tile::Music => music::tile(ui, cell),
                Tile::Calendar => calendar::tile(ui, cell, pages),
                Tile::Tasks => tasks(ui, cell, pages, settings),
                Tile::Timer => timer(ui, cell, pages),
                Tile::System => system(ui, cell, pages),
                Tile::Weather => weather(ui, cell, &settings.weather_city),
            }
            x += width + GAP;
        }
    }
    if tiles.len() <= VIEW {
        return;
    }
    let edge = if pages.home_second { rect.left() + 9.0 } else { rect.right() - 9.0 };
    let (glyph, name) = if pages.home_second { ("chevron-left", "Previous widgets") } else { ("chevron-right", "More widgets") };
    let button = Rect::from_center_size(pos2(edge, rect.center().y), vec2(16.0, 44.0));
    let response = draw::press(ui, button, name, name, 8.0);
    icons::paint_glyph(ui, glyph, Rect::from_center_size(button.center(), vec2(12.0, 12.0)), if response.hovered() { theme::FG() } else { theme::FG_40() });
    if response.clicked() {
        pages.home_second = !pages.home_second;
    }
}

fn tasks(ui: &mut Ui, rect: Rect, pages: &mut Pages, settings: &Settings) {
    draw::label(ui, rect.min, Align2::LEFT_TOP, "To-dos", 11.0, true, theme::FG_60(), rect.width());
    let list = Rect::from_min_max(rect.min + vec2(0.0, 18.0), pos2(rect.right(), rect.bottom() - 26.0));
    let mut order: Vec<usize> = (0..pages.saved.tasks.len()).collect();
    order.sort_by_key(|i| pages.saved.tasks[*i].done);
    pages.over_list = ui.rect_contains_pointer(list) && order.len() as f32 * (18.0 + ui.spacing().item_spacing.y) > list.height();
    let (mut toggled, mut removed, mut focus) = (None, None, false);
    if order.is_empty() {
        draw::label(ui, list.left_top() + vec2(0.0, 6.0), Align2::LEFT_TOP, "Nothing to do yet", 12.0, false, theme::FG_60(), rect.width());
    }
    let mut child = ui.new_child(egui::UiBuilder::new().max_rect(list));
    egui::ScrollArea::vertical().id_salt("notch-tasks").auto_shrink(false).scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysHidden).show(&mut child, |ui| {
        for i in order {
            let task = &pages.saved.tasks[i];
            let (row, _) = ui.allocate_exact_size(vec2(list.width(), 18.0), Sense::hover());
            let hovered = ui.rect_contains_pointer(row);
            let check = draw::press(ui, row.with_max_x(row.right() - 40.0), ("task", i), &task.text, 4.0);
            let mark = pos2(row.left() + 7.0, row.center().y);
            if task.done {
                ui.painter().circle_filled(mark, 6.5, ORANGE());
                icons::paint_glyph(ui, "check", Rect::from_center_size(mark, vec2(9.0, 9.0)), theme::BG());
            } else {
                ui.painter().circle_stroke(mark, 5.5, Stroke::new(1.8, ORANGE()));
            }
            let color = if task.done { theme::FG_40() } else { theme::FG() };
            let text = draw::literal(ui, pos2(row.left() + 20.0, row.center().y), Align2::LEFT_CENTER, &task.text, 12.0, true, color, row.width() - 64.0);
            if task.done {
                ui.painter().hline(text.x_range(), text.center().y, Stroke::new(1.0, color));
            }
            let chip = Rect::from_center_size(pos2(row.right() - 16.0, row.center().y), vec2(32.0, 15.0));
            if hovered && task.done {
                if draw::round(ui, chip.center(), 16.0, "x", "Remove task", (theme::fg(14), theme::FG())) {
                    removed = Some(i);
                }
            } else if !task.done {
                let response = draw::press(ui, chip, ("task-focus", i), "Focus for 25 minutes", 7.5).on_hover_text(crate::i18n::tr("Focus for 25 minutes"));
                ui.painter().rect_filled(chip, 7.5, theme::fg(if response.hovered() { 22 } else { 12 }));
                draw::literal(ui, chip.center(), Align2::CENTER_CENTER, &format!("{TASK_MINUTES}m"), 10.0, true, theme::FG_60(), 32.0);
                focus |= response.clicked();
            }
            if check.clicked() {
                toggled = Some(i);
            }
        }
    });
    if focus {
        pages.timer = Some(Timer::start(Kind::Focus, TASK_MINUTES));
        pages.tiles = shown(&settings.notch_widgets, true);
        pages.to_timer();
    }
    if let Some(i) = toggled {
        pages.saved.tasks[i].done = !pages.saved.tasks[i].done;
        pages.save();
    }
    if let Some(i) = removed {
        pages.saved.tasks.remove(i);
        pages.save();
    }
    let field = Rect::from_min_size(pos2(rect.left(), rect.bottom() - 20.0), vec2(rect.width(), 20.0));
    if let Some(text) = pages.new_task.as_mut() {
        ui.painter().rect_filled(field, 10.0, ORANGE().gamma_multiply(0.18));
        let edit = egui::TextEdit::singleline(text).id(egui::Id::unique("notch-new-task")).frame(egui::Frame::NONE).margin(egui::Margin::ZERO).font(theme::font(12.0)).text_color(theme::FG()).hint_text(crate::i18n::tr("What needs doing?")).desired_width(field.width() - 20.0);
        let response = ui.put(field.shrink2(vec2(10.0, 2.0)), edit);
        response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::TextInput, true, crate::i18n::tr("Add a task")));
        let (enter, escape) = ui.input(|i| (i.key_pressed(Key::Enter), i.key_pressed(Key::Escape)));
        if enter && !text.trim().is_empty() {
            let text = std::mem::take(text).trim().to_owned();
            pages.saved.tasks.push(Task { text, done: false });
            pages.save();
            response.request_focus();
        } else if escape || enter || (response.lost_focus() && text.trim().is_empty()) {
            pages.new_task = None;
        }
        return;
    }
    let width = draw::text_width(ui, "Add a task", 11.0, true) + 32.0;
    let button = field.with_max_x(field.left() + width);
    let response = draw::press(ui, button, "add-task", "Add a task", 10.0);
    ui.painter().rect_filled(button, 10.0, ORANGE().gamma_multiply(if response.hovered() { 0.32 } else { 0.2 }));
    icons::paint_glyph(ui, "plus", Rect::from_center_size(pos2(button.left() + 13.0, button.center().y), vec2(11.0, 11.0)), ORANGE());
    draw::label(ui, pos2(button.left() + 22.0, button.center().y), Align2::LEFT_CENTER, "Add a task", 11.0, true, ORANGE(), width);
    if response.clicked() {
        pages.new_task = Some(String::new());
        ui.memory_mut(|m| m.request_focus(egui::Id::unique("notch-new-task")));
    }
}

fn timer(ui: &mut Ui, rect: Rect, pages: &mut Pages) {
    let brown = ORANGE().gamma_multiply(0.24);
    if let Some(timer) = pages.timer.as_mut() {
        let y = rect.center().y;
        let (glyph, name) = if timer.running() { (draw::Transport::Pause, "Pause Timer") } else { (draw::Transport::Play, "Resume Timer") };
        let center = pos2(rect.left() + 20.0, y);
        let response = draw::press(ui, Rect::from_center_size(center, vec2(38.0, 38.0)), "timer-toggle", name, 19.0);
        ui.painter().circle_filled(center, 19.0, ORANGE().gamma_multiply(if response.hovered() { 0.36 } else { 0.24 }));
        draw::transport(ui, center, 15.0, glyph, ORANGE());
        if response.clicked() {
            timer.toggle();
        }
        draw::literal(ui, pos2(rect.right(), y - 2.0), Align2::RIGHT_CENTER, &draw::clock(timer.shown_ms()), 34.0, true, ORANGE(), 150.0);
        draw::label(ui, pos2(rect.right(), y + 24.0), Align2::RIGHT_CENTER, timer.kind.title(), 11.0, true, ORANGE(), 100.0);
        if draw::round(ui, pos2(rect.left() + 64.0, y), 38.0, "x", "Cancel Timer", (theme::fg(15), theme::FG())) {
            pages.timer = None;
        }
        return;
    }
    let top = Rect::from_min_size(rect.min, vec2(rect.width(), 26.0));
    let mut x = top.left();
    for (kind, on) in [(Kind::Focus, !pages.resting), (Kind::Break, pages.resting)] {
        let width = draw::text_width(ui, kind.title(), 12.0, true) + 24.0;
        let slot = Rect::from_min_size(pos2(x, top.top()), vec2(width, 26.0));
        if draw::pill(ui, slot, kind.title(), 12.0, if on { (brown, ORANGE()) } else { (theme::fg(12), theme::FG_60()) }) {
            pages.resting = kind == Kind::Break;
        }
        x += width + 6.0;
    }
    let minutes = if pages.resting { &mut pages.saved.rest } else { &mut pages.saved.focus };
    draw::literal(ui, pos2(top.right(), top.center().y), Align2::RIGHT_CENTER, &draw::clock(u64::from(*minutes) * 60_000), 24.0, true, ORANGE(), 100.0);
    let ruler = Rect::from_min_max(pos2(rect.left(), top.bottom() + 6.0), pos2(rect.right(), rect.bottom() - 36.0));
    let changed = dial(ui, ruler, minutes);
    let minutes = *minutes;
    if changed {
        pages.save();
    }
    let y = rect.bottom() - 15.0;
    let width = (draw::text_width(ui, "Start Timer", 13.0, true) + 32.0).min(rect.width() - 80.0);
    if draw::pill(ui, Rect::from_min_size(pos2(rect.left(), y - 15.0), vec2(width, 30.0)), "Start Timer", 13.0, (brown, ORANGE())) {
        pages.timer = Some(Timer::start(if pages.resting { Kind::Break } else { Kind::Focus }, minutes));
    }
    let (glyph, name, colors) = if pages.saved.silent { ("volume-x", "Turn Sound On", (theme::fg(12), theme::FG_60())) } else { ("volume-2", "Turn Sound Off", (brown, ORANGE())) };
    if draw::round(ui, pos2(rect.left() + width + 23.0, y), 30.0, glyph, name, colors) {
        pages.saved.silent = !pages.saved.silent;
        pages.save();
    }
    if draw::round(ui, pos2(rect.left() + width + 60.0, y), 30.0, "timer", "Start Stopwatch", (theme::fg(12), theme::FG())) {
        pages.timer = Some(Timer::start(Kind::Stopwatch, 0));
    }
}

fn dial(ui: &Ui, rect: Rect, minutes: &mut u32) -> bool {
    let id = egui::Id::unique("notch-dial");
    let response = ui.interact(rect, id, Sense::click_and_drag()).on_hover_cursor(egui::CursorIcon::ResizeHorizontal);
    response.widget_info(|| egui::WidgetInfo::slider(true, f64::from(*minutes), crate::i18n::tr("Minutes")));
    let from = ui.data_mut(|d| {
        if response.drag_started() {
            d.insert_temp(id, *minutes);
        }
        d.get_temp::<u32>(id).unwrap_or(*minutes)
    });
    let before = *minutes;
    let mut wanted = *minutes as i32;
    if let (true, Some(delta)) = (response.dragged(), response.total_drag_delta()) {
        wanted = from as i32 - (delta.x / TICK_GAP).round() as i32;
    } else if response.clicked() {
        wanted += response.interact_pointer_pos().map_or(0, |p| ((p.x - rect.center().x) / TICK_GAP).round() as i32);
    }
    if response.has_focus() {
        ui.memory_mut(|m| m.set_focus_lock_filter(id, egui::EventFilter { horizontal_arrows: true, ..Default::default() }));
        wanted += ui.input(|i| i32::from(i.key_pressed(Key::ArrowRight)) - i32::from(i.key_pressed(Key::ArrowLeft)));
        ui.painter().rect_stroke(rect.expand(2.0), 4.0, Stroke::new(1.0, theme::ACCENT()), egui::StrokeKind::Outside);
    }
    *minutes = wanted.clamp(1, MAX_MINUTES) as u32;
    let center = rect.center().x;
    let reach = (rect.width() / 2.0 / TICK_GAP) as i32;
    let (top, bottom) = (rect.top() + 14.0, rect.bottom() - 4.0);
    for offset in -reach..=reach {
        let value = *minutes as i32 + offset;
        if !(1..=MAX_MINUTES).contains(&value) {
            continue;
        }
        let x = center + offset as f32 * TICK_GAP;
        let fade = 1.0 - (offset.abs() as f32 / (reach + 1) as f32).powi(2);
        let color = if offset == 0 { theme::FG() } else { ORANGE().gamma_multiply(fade * if offset < 0 { 0.9 } else { 0.4 }) };
        ui.painter().vline(x, top + if offset == 0 { -2.0 } else { 2.0 }..=bottom - 2.0, Stroke::new(1.5, color));
        if offset == 0 || (value % 5 == 0 && offset.abs() > 1) {
            draw::literal(ui, pos2(x, rect.top() + 5.0), Align2::CENTER_CENTER, &value.to_string(), 10.0, true, color, 30.0);
        }
    }
    ui.painter().add(Shape::convex_polygon(vec![pos2(center, bottom - 1.0), pos2(center + 4.0, bottom + 5.0), pos2(center - 4.0, bottom + 5.0)], ORANGE(), Stroke::NONE));
    *minutes != before && !response.dragged() || response.drag_stopped()
}

fn system(ui: &Ui, rect: Rect, pages: &mut Pages) {
    ui.ctx().request_repaint_after(Duration::from_secs(1));
    let width = (rect.width() - 8.0) / 2.0;
    for (i, (glyph, name, samples, color)) in [("cpu", "Processor", &pages.system.cpu, GREEN()), ("memory-stick", "Memory", &pages.system.memory, YELLOW())].into_iter().enumerate() {
        let tile = Rect::from_min_size(pos2(rect.left() + i as f32 * (width + 8.0), rect.top()), vec2(width, rect.height()));
        ui.painter().rect(tile, 14.0, theme::fg(5), Stroke::new(1.0, theme::fg(9)), egui::StrokeKind::Inside);
        icons::paint_glyph(ui, glyph, Rect::from_center_size(tile.left_top() + vec2(17.0, 17.0), vec2(13.0, 13.0)), theme::FG_60());
        let value = samples.back().map_or("–".to_owned(), |v| format!("{}%", (v * 100.0).round()));
        draw::literal(ui, tile.right_top() + vec2(-10.0, 17.0), Align2::RIGHT_CENTER, &value, 13.0, true, color, 50.0);
        ui.painter().hline(tile.shrink(10.0).x_range(), tile.top() + 32.0, Stroke::new(1.0, theme::fg(7)));
        let chart = Rect::from_min_max(pos2(tile.left() + 9.0, tile.top() + 42.0), pos2(tile.right() - 9.0, tile.bottom() - 10.0));
        let points: Vec<_> = samples.iter().rev().enumerate().map(|(i, v)| pos2(chart.right() - i as f32 * chart.width() / (SAMPLES - 1) as f32, chart.bottom() - v * chart.height())).collect();
        super::agents::fill_under(ui, &points, chart.bottom(), color.gamma_multiply(0.22));
        ui.painter().add(Shape::line(points, Stroke::new(1.5, color)));
        ui.interact(tile, egui::Id::unique(("notch-system", i)), Sense::hover()).on_hover_text(crate::i18n::tr(name));
    }
}

fn weather(ui: &Ui, rect: Rect, city: &str) {
    if widgets::weather_card(ui, rect, city, 18.0) && draw::press(ui, rect, "weather", "Set a city in Settings", 18.0).on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
        super::open_settings(ui.ctx());
    }
}

pub fn today() -> i64 {
    crate::extensions::calendar::local_day(now_ms() as i64)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn home_shows_the_chosen_widgets_in_order() {
        let mut choices = default_choices();
        let all = shown(&choices, false);
        assert_eq!([wide(view(&all, false)), wide(view(&all, true))], [SIZE.x; 2]);
        choices.swap(0, 5);
        choices[3].on = false;
        let some = shown(&choices, false);
        assert_eq!(some, [Tile::Weather, Tile::Calendar, Tile::Tasks, Tile::System, Tile::Music]);
        assert_eq!(view(&some, true), [Tile::System, Tile::Music]);
        assert_eq!(shown(&choices, true)[3], Tile::Timer);
        assert!(wide(&[Tile::System]) == 256.0 && wide(&[]) == 256.0 && wide(&[Tile::Weather, Tile::Timer]) < SIZE.x);
    }

    #[test]
    fn a_timer_counts_down_only_while_it_runs() {
        let past = |s: u64| Instant::now().checked_sub(Duration::from_secs(s));
        let mut timer = Timer { since: past(30), ..Timer::start(Kind::Focus, 1) };
        assert_eq!((timer.shown_ms(), timer.finished()), (30_000, false));
        timer.toggle();
        assert!(!timer.running() && timer.shown_ms() == 30_000);
        assert!(Timer { since: past(61), ..Timer::start(Kind::Focus, 1) }.finished());
        assert!(!Timer { since: past(61), ..Timer::start(Kind::Stopwatch, 0) }.finished());
    }

    #[test]
    fn processor_share_comes_from_two_readings() {
        assert_eq!(busy((100, 200), (150, 400)), Some(0.75));
        assert_eq!(busy((100, 200), (100, 200)), None);
        assert_eq!(busy((0, 0), (500, 400)), Some(0.0));
    }
}
