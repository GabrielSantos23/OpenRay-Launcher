use super::draw::{self, BLUE};
use super::home::today;
use super::Pages;
use crate::calendar::Event;
use crate::extensions::calculator::{history::civil_from_days, history::days_from_civil, time::locale};
use crate::extensions::calendar::{day_start, local_day};
use crate::{icu, theme};
use egui::{pos2, vec2, Align2, Color32, Rect, Sense, Stroke, Ui};
use std::collections::HashSet;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

pub const SIZE: egui::Vec2 = vec2(580.0, 272.0);
const TTL: Duration = Duration::from_secs(60);

type Loaded = Result<Arc<Vec<Event>>, String>;

struct Range {
    days: (i64, i64),
    events: Option<Loaded>,
    at: Option<Instant>,
}

static RANGES: Mutex<Vec<Range>> = Mutex::new(Vec::new());

fn events(ctx: &egui::Context, days: (i64, i64)) -> Option<Loaded> {
    let mut ranges = RANGES.lock().unwrap_or_else(|e| e.into_inner());
    let index = ranges.iter().position(|r| r.days == days).unwrap_or_else(|| {
        if ranges.len() >= 6 {
            ranges.remove(0);
        }
        ranges.push(Range { days, events: None, at: None });
        ranges.len() - 1
    });
    let range = &mut ranges[index];
    if range.at.is_none_or(|at| at.elapsed() >= TTL) {
        range.at = Some(Instant::now());
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let found = crate::calendar::events(day_start(days.0), day_start(days.1)).map(|e| Arc::new(e.into_iter().filter(|e| !e.canceled).collect())).map_err(|e| e.message());
            if let Some(range) = RANGES.lock().unwrap_or_else(|e| e.into_inner()).iter_mut().find(|r| r.days == days) {
                range.events = Some(found);
            }
            ctx.request_repaint();
        });
    }
    range.events.clone()
}

fn on_day(event: &Event, day: i64) -> bool {
    event.start < day_start(day + 1) && event.end.max(event.start + 1) > day_start(day)
}

fn busy_days(events: &[Event]) -> HashSet<i64> {
    events.iter().flat_map(|e| local_day(e.start)..=local_day((e.end - 1).max(e.start))).collect()
}

fn skeleton(day: i64, skeleton: &str) -> String {
    let text = icu::format_skeleton((day_start(day) + 12 * 3_600_000) as f64, locale(), skeleton, None);
    let mut letters = text.chars();
    letters.next().map(|first| first.to_uppercase().chain(letters).collect()).unwrap_or_default()
}

fn times(event: &Event) -> String {
    if event.all_day {
        return crate::i18n::tr("All day").into_owned();
    }
    let at = |ms: i64| icu::format_date(ms as f64, locale(), icu::Style::None, icu::Style::Short, None);
    format!("{} – {}", at(event.start), at(event.end))
}

fn dot_color(event: &Event) -> Color32 {
    const COLORS: [Color32; 5] = [Color32::from_rgb(0xFF, 0x5F, 0x57), Color32::from_rgb(0x8B, 0x5C, 0xF6), Color32::from_rgb(0x34, 0xC7, 0x59), Color32::from_rgb(0xFF, 0x9F, 0x0A), Color32::from_rgb(0x0A, 0x84, 0xFF)];
    COLORS[event.calendar_id.bytes().chain(event.title.bytes()).map(usize::from).sum::<usize>() % COLORS.len()]
}

pub fn tile(ui: &mut Ui, rect: Rect, pages: &mut Pages) {
    let now = today();
    let day = pages.day.unwrap_or(now);
    let first = day - 2;
    let loaded = events(ui.ctx(), (first, first + 5));
    let list = loaded.as_ref().and_then(|l| l.as_ref().ok()).cloned().unwrap_or_default();
    let busy = busy_days(&list);
    draw::literal(ui, rect.min + vec2(0.0, 14.0), Align2::LEFT_CENTER, &skeleton(day, "MMM").trim_end_matches('.').to_owned(), 18.0, true, theme::FG(), 50.0);
    let left = rect.left() + 54.0;
    let width = (rect.right() - left) / 5.0;
    for i in 0..5 {
        let shown = first + i;
        let slot = Rect::from_min_size(pos2(left + i as f32 * width, rect.top()), vec2(width, 40.0));
        let response = draw::press(ui, slot, ("day", i), &skeleton(shown, "MMMMd"), 6.0);
        let (selected, x) = (shown == day, slot.center().x);
        let color = if shown == now { BLUE() } else if selected || response.hovered() { theme::FG() } else { theme::FG_60() };
        draw::literal(ui, pos2(x, slot.top() + 4.0), Align2::CENTER_CENTER, &skeleton(shown, if selected { "EEE" } else { "EEEEE" }).to_uppercase().trim_end_matches('.').to_owned(), 9.0, true, if selected { color } else { theme::FG_40() }, width);
        draw::literal(ui, pos2(x, slot.top() + 19.0), Align2::CENTER_CENTER, &civil_from_days(shown).2.to_string(), if selected { 17.0 } else { 12.0 }, true, color, width);
        if busy.contains(&shown) {
            ui.painter().circle_filled(pos2(x, slot.top() + 34.0), if selected { 2.0 } else { 1.5 }, BLUE());
        }
        if response.clicked() {
            pages.day = Some(shown).filter(|d| *d != now);
        }
    }
    let area = Rect::from_min_max(rect.min + vec2(0.0, 48.0), rect.max);
    let day_events: Vec<&Event> = list.iter().filter(|e| on_day(e, day)).collect();
    match &loaded {
        None => return,
        Some(Err(_)) => return draw::empty(ui, area, "Calendar unavailable", "Allow calendar access in Windows Settings"),
        Some(Ok(_)) if day_events.is_empty() => {
            draw::label(ui, area.center(), Align2::CENTER_CENTER, "No events", 12.0, false, theme::FG_60(), area.width());
            return;
        }
        _ => {}
    }
    let x = area.left() + area.width() * 0.48;
    let upcoming = day_events.iter().filter(|e| day != now || e.end > crate::store::now_ms() as i64);
    let mut shown: Vec<&&Event> = upcoming.take(2).collect();
    if shown.is_empty() {
        shown = day_events.iter().rev().take(2).rev().collect();
    }
    for (i, event) in shown.iter().enumerate() {
        let y = area.top() + 14.0 + i as f32 * 34.0;
        if i > 0 {
            ui.painter().vline(x, y - 28.0..=y - 6.0, Stroke::new(1.0, theme::fg(14)));
        }
        ui.painter().circle_filled(pos2(x, y), 3.0, dot_color(event));
        draw::literal(ui, pos2(x - 9.0, y), Align2::RIGHT_CENTER, &event.title, 12.0, true, theme::FG(), x - 9.0 - area.left());
        draw::literal(ui, pos2(x + 9.0, y), Align2::LEFT_CENTER, &times(event), 11.0, true, theme::FG_60(), area.right() - x - 9.0);
    }
}

fn month_start(day: i64, step: i64) -> i64 {
    let (year, month, _) = civil_from_days(day);
    let index = year * 12 + month - 1 + step;
    days_from_civil(index.div_euclid(12), index.rem_euclid(12) + 1, 1)
}

fn grid_start(month: i64) -> i64 {
    month - (month + 4).rem_euclid(7)
}

pub fn ui(ui: &mut Ui, rect: Rect, pages: &mut Pages) {
    let now = today();
    let day = pages.day.unwrap_or(now);
    let content = rect.shrink(18.0);
    let month = month_start(day, 0);
    let first = grid_start(month);
    let loaded = events(ui.ctx(), (first, first + 42));
    let list = loaded.as_ref().and_then(|l| l.as_ref().ok()).cloned().unwrap_or_default();
    let busy = busy_days(&list);
    let left = Rect::from_min_size(content.min, vec2(256.0, content.height()));
    draw::literal(ui, left.min + vec2(4.0, 10.0), Align2::LEFT_CENTER, &skeleton(month, "MMMMyyyy"), 15.0, true, theme::FG(), 180.0);
    for (x, glyph, name, step) in [(left.right() - 38.0, "chevron-left", "Previous Month", -1), (left.right() - 12.0, "chevron-right", "Next Month", 1)] {
        if draw::round(ui, pos2(x, left.top() + 10.0), 24.0, glyph, name, (theme::fg(8), theme::FG())) {
            pages.day = Some(month_start(day, step));
        }
    }
    let cell = vec2(left.width() / 7.0, (left.height() - 48.0) / 6.0);
    for i in 0..7 {
        let x = left.left() + (i as f32 + 0.5) * cell.x;
        draw::literal(ui, pos2(x, left.top() + 36.0), Align2::CENTER_CENTER, &skeleton(first + i, "EEEEE"), 10.0, true, theme::FG_40(), cell.x);
    }
    for i in 0..42 {
        let shown = first + i;
        let slot = Rect::from_min_size(pos2(left.left() + (i % 7) as f32 * cell.x, left.top() + 48.0 + (i / 7) as f32 * cell.y), cell);
        let response = draw::press(ui, slot, ("month-day", i), &skeleton(shown, "MMMMd"), 6.0);
        let center = slot.center() - vec2(0.0, 2.0);
        let inside = month_start(shown, 0) == month;
        if shown == day {
            ui.painter().circle_filled(center, 13.0, if shown == now { BLUE() } else { theme::fg(18) });
        } else if response.hovered() {
            ui.painter().circle_filled(center, 13.0, theme::fg(8));
        }
        let color = if shown == day && shown == now { Color32::WHITE } else if shown == day { theme::FG() } else if shown == now { BLUE() } else if inside { theme::FG() } else { theme::FG_40() };
        draw::literal(ui, center, Align2::CENTER_CENTER, &civil_from_days(shown).2.to_string(), 12.0, true, color, cell.x);
        if busy.contains(&shown) {
            ui.painter().circle_filled(pos2(center.x, slot.bottom() - 2.0), 1.5, if inside { BLUE() } else { theme::FG_40() });
        }
        if response.clicked() {
            pages.day = Some(shown).filter(|d| *d != now);
        }
    }
    draw::divider(ui, left.right() + 16.0, content.y_range());
    let right = Rect::from_min_max(pos2(left.right() + 32.0, content.top()), content.max);
    draw::literal(ui, right.min + vec2(0.0, 10.0), Align2::LEFT_CENTER, &skeleton(day, "EEEEdMMMM"), 13.0, true, if day == now { BLUE() } else { theme::FG() }, right.width() - 30.0);
    if draw::round(ui, pos2(right.right() - 12.0, right.top() + 10.0), 24.0, "external-link", "Open Calendar", (theme::fg(8), theme::FG())) {
        std::thread::spawn(|| crate::calendar::open().map_err(|e| eprintln!("openray: {e}")));
    }
    let area = Rect::from_min_max(right.min + vec2(0.0, 30.0), right.max);
    let day_events: Vec<&Event> = list.iter().filter(|e| on_day(e, day)).collect();
    match &loaded {
        None => return draw::empty(ui, area, "Loading events...", ""),
        Some(Err(_)) => return draw::empty(ui, area, "Calendar unavailable", "Allow calendar access in Windows Settings"),
        Some(Ok(_)) if day_events.is_empty() => return draw::empty(ui, area, "No events", "This day is free"),
        _ => {}
    }
    let mut child = ui.new_child(egui::UiBuilder::new().max_rect(area));
    egui::ScrollArea::vertical().id_salt("notch-events").auto_shrink(false).show(&mut child, |ui| {
        for event in day_events {
            let (row, _) = ui.allocate_exact_size(vec2(area.width(), 40.0), Sense::hover());
            ui.painter().rect_filled(Rect::from_min_size(row.min + vec2(0.0, 5.0), vec2(3.0, 30.0)), 1.5, dot_color(event));
            draw::literal(ui, row.min + vec2(12.0, 13.0), Align2::LEFT_CENTER, &event.title, 13.0, true, theme::FG(), row.width() - 16.0);
            let line = if event.location.is_empty() { times(event) } else { format!("{} · {}", times(event), event.location) };
            draw::literal(ui, row.min + vec2(12.0, 29.0), Align2::LEFT_CENTER, &line, 11.0, false, theme::FG_60(), row.width() - 16.0);
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn month_grids_start_on_a_sunday() {
        let day = days_from_civil(2026, 12, 23);
        assert_eq!(month_start(day, 0), days_from_civil(2026, 12, 1));
        assert_eq!(month_start(day, 1), days_from_civil(2027, 1, 1));
        assert_eq!(month_start(day, -12), days_from_civil(2025, 12, 1));
        assert_eq!(grid_start(days_from_civil(2026, 12, 1)), days_from_civil(2026, 11, 29));
        assert_eq!(grid_start(days_from_civil(2026, 11, 1)), days_from_civil(2026, 11, 1));
    }
}
