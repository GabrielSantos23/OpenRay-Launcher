use super::draw::{self, color_of, short, span, GREEN, ORANGE};
use super::Pages;
use crate::agents::{self, Agent, Session, Snapshot, Tokens, BUCKET, BUCKETS};
use crate::extensions::calendar::{day_start, local_day};
use crate::extensions::calculator::time::locale;
use crate::store::now_ms;
use crate::widgets::{self, Limit, Usage};
use crate::{icons, icu, theme};
use egui::{pos2, vec2, Align2, Color32, Pos2, Rect, Sense, Shape, Stroke, Ui};
use std::time::{Duration, Instant};

pub const SIZE: egui::Vec2 = vec2(744.0, 396.0);
const TABS: [&str; 4] = ["Overview", "Sessions", "Usage", "Limits"];
const RANGES: [&str; 4] = ["1 day", "1 week", "1 month", "1 year"];
const HOUR: u64 = 3_600_000;
const LEFT: f32 = 232.0;
const LEVELS: usize = 10;

pub struct View {
    tab: usize,
    range: usize,
    grid: bool,
    cost: bool,
    session: Option<String>,
    agent: Agent,
    completed: bool,
    reply: String,
    notice: Option<(String, Instant)>,
}

impl Default for View {
    fn default() -> Self {
        Self { tab: 0, range: 2, grid: false, cost: false, session: None, agent: Agent::Claude, completed: false, reply: String::new(), notice: None }
    }
}

fn panel(ui: &Ui, rect: Rect) {
    ui.painter().rect_filled(rect, 14.0, theme::fg(6));
}

pub fn fill_under(ui: &Ui, points: &[Pos2], bottom: f32, color: Color32) {
    let mut mesh = egui::Mesh::default();
    for point in points {
        mesh.colored_vertex(*point, color);
        mesh.colored_vertex(pos2(point.x, bottom), color.gamma_multiply(0.25));
        let n = mesh.vertices.len() as u32;
        if n >= 4 {
            mesh.add_triangle(n - 4, n - 3, n - 2);
            mesh.add_triangle(n - 3, n - 2, n - 1);
        }
    }
    ui.painter().add(Shape::mesh(mesh));
}

fn time_of_day(ms: u64) -> String {
    icu::format_date(ms as f64, locale(), icu::Style::None, icu::Style::Short, None)
}

fn date(ms: u64) -> String {
    icu::format_skeleton(ms as f64, locale(), "MMMd", None)
}

pub fn ui(ui: &mut Ui, rect: Rect, pages: &mut Pages) {
    let snapshot = agents::snapshot(ui.ctx());
    let usage = widgets::usage(ui.ctx());
    ui.ctx().request_repaint_after(Duration::from_secs(1));
    let view = &mut pages.agents;
    let content = rect.shrink(18.0);
    if let (_, Some(i)) = draw::segments(ui, content.min, 28.0, 12.0, &TABS, view.tab) {
        view.tab = i;
    }
    let y = content.top() + 14.0;
    if draw::round(ui, pos2(content.right() - 13.0, y), 26.0, "settings", "Settings", (theme::fg(8), theme::FG_60())) {
        super::open_settings(ui.ctx());
    }
    if draw::round(ui, pos2(content.right() - 45.0, y), 26.0, "refresh-cw", "Refresh", (theme::fg(8), theme::FG_60())) {
        agents::refresh();
        widgets::reload_usage();
    }
    let status = match (&view.notice, snapshot.reading, snapshot.updated) {
        (Some((text, at)), _, _) if at.elapsed() < Duration::from_secs(3) => text.clone(),
        (_, Some((done, total)), _) => format!("{} {done}/{total}", crate::i18n::tr("Reading logs")),
        (_, _, 0) => crate::i18n::tr("Reading logs").into_owned(),
        (_, _, at) => format!("{} {}", crate::i18n::tr("Updated"), time_of_day(at)),
    };
    draw::literal(ui, pos2(content.right() - 66.0, y), Align2::RIGHT_CENTER, &status, 11.0, false, theme::FG_60(), 260.0);
    let body = Rect::from_min_max(content.min + vec2(0.0, 40.0), content.max);
    let left = body.with_max_x(body.left() + LEFT);
    let right = body.with_min_x(left.right() + 14.0);
    match view.tab {
        0 => {
            agent_list(ui, left, usage.as_deref(), view, true);
            overview(ui, right, &snapshot, view);
        }
        1 => sessions(ui, left, right, &snapshot, view),
        2 => usage_page(ui, left, right, &snapshot, view),
        _ => {
            agent_list(ui, left, usage.as_deref(), view, false);
            limits(ui, right, usage.as_deref(), view);
        }
    }
}

pub fn agent_named(name: &str) -> Agent {
    if name == "Codex" { Agent::Codex } else { Agent::Claude }
}

fn limit_name(limit: &Limit) -> String {
    match limit.minutes {
        300 => crate::i18n::tr("Session").into_owned(),
        10_080 => crate::i18n::tr("Weekly").into_owned(),
        _ => limit.label.clone(),
    }
}

pub fn tightest(usage: &Usage) -> Option<&Limit> {
    usage.limits.iter().max_by(|a, b| a.percent.total_cmp(&b.percent))
}

pub fn level_color(percent: f64) -> Color32 {
    match percent {
        p if p >= 90.0 => theme::RED(),
        p if p >= 75.0 => ORANGE(),
        _ => GREEN(),
    }
}

fn agent_list(ui: &Ui, rect: Rect, usage: Option<&[Usage]>, view: &mut View, rings: bool) {
    let Some(usage) = usage else { return draw::empty(ui, rect.with_max_y(rect.top() + 80.0), "Loading...", "") };
    if usage.is_empty() {
        return draw::empty(ui, rect.with_max_y(rect.top() + 80.0), "No agents found", "Install Claude Code or Codex");
    }
    for (i, item) in usage.iter().enumerate() {
        let agent = agent_named(item.agent);
        let row = Rect::from_min_size(rect.min + vec2(0.0, i as f32 * 62.0), vec2(rect.width(), 56.0));
        let response = draw::press(ui, row, ("agent", i, rings), item.agent, 12.0);
        let on = !rings && view.agent == agent;
        ui.painter().rect_filled(row, 12.0, theme::fg(if on { 11 } else if response.hovered() { 8 } else { 4 }));
        let limit = tightest(item);
        let left = limit.map(|l| (100.0 - l.percent).max(0.0));
        let color = limit.map_or(theme::FG_40(), |l| level_color(l.percent));
        let center = pos2(row.left() + 28.0, row.center().y);
        draw::arc(ui, center, 17.0, 0.0, 1.0, 3.0, theme::fg(10));
        draw::arc(ui, center, 17.0, 0.0, left.unwrap_or(0.0) as f32 / 100.0, 3.0, color);
        draw::agent_mark(ui, center, 15.0, agent, color_of(agent));
        let text = row.left() + 56.0;
        if rings {
            draw::literal(ui, pos2(text, row.center().y - 9.0), Align2::LEFT_CENTER, item.agent, 13.0, true, theme::FG(), 160.0);
            let line = match (limit, left) {
                (Some(limit), Some(left)) => format!("{}% {} · {}", left.round(), crate::i18n::tr("left"), limit_name(limit)),
                _ => crate::i18n::tr("No recent data").into_owned(),
            };
            draw::literal(ui, pos2(text, row.center().y + 9.0), Align2::LEFT_CENTER, &line, 11.0, false, theme::FG_60(), row.right() - text - 8.0);
        } else {
            draw::literal(ui, pos2(text, row.center().y - 9.0), Align2::LEFT_CENTER, item.agent, 13.0, true, theme::FG(), 90.0);
            draw::literal(ui, pos2(row.right() - 12.0, row.center().y - 9.0), Align2::RIGHT_CENTER, &left.map_or("–".into(), |l| format!("{}%", l.round())), 13.0, true, theme::FG(), 60.0);
            let dots = 24;
            let step = (row.right() - 12.0 - text) / dots as f32;
            for d in 0..dots {
                let full = left.is_some_and(|l| (d as f64) < l / 100.0 * dots as f64);
                ui.painter().circle_filled(pos2(text + (d as f32 + 0.5) * step, row.center().y + 9.0), 1.7, if full { color } else { theme::fg(14) });
            }
        }
        if response.clicked() {
            view.agent = agent;
            view.tab = 3;
        }
    }
}

fn buckets(range: usize, now: u64) -> Vec<(u64, u64)> {
    if range == 0 {
        let end = now / HOUR + 1;
        return (0..24).map(|i| ((end - 24 + i) * HOUR, (end - 23 + i) * HOUR)).collect();
    }
    let (days, count) = [(1, 7), (1, 30), (7, 52)][range - 1];
    let end = local_day(now as i64) + 1;
    let at = |day: i64| day_start(day) as u64;
    (0..count).map(|i| (at(end - days * (count - i)), at(end - days * (count - i - 1)))).collect()
}

fn overview(ui: &mut Ui, rect: Rect, snapshot: &Snapshot, view: &mut View) {
    panel(ui, rect);
    let inner = rect.shrink(16.0);
    if let (_, Some(i)) = draw::segments(ui, inner.min, 24.0, 11.0, &RANGES, view.range) {
        view.range = i;
    }
    for (x, glyph, name, grid) in [(inner.right() - 40.0, "chart-column", "Bar chart", false), (inner.right() - 12.0, "layout-grid", "Activity grid", true)] {
        let on = view.grid == grid;
        if draw::round(ui, pos2(x, inner.top() + 12.0), 24.0, glyph, name, (theme::fg(if on { 20 } else { 0 }), if on { theme::FG() } else { theme::FG_60() })) {
            view.grid = grid;
        }
    }
    let now = now_ms();
    let slots = buckets(view.range, now);
    let (from, to) = (slots[0].0, slots[slots.len() - 1].1);
    let totals = Agent::ALL.map(|a| snapshot.sum(a, from, to).total());
    let total: u64 = totals.iter().sum();
    let y = inner.top() + 52.0;
    let number = draw::literal(ui, pos2(inner.left(), y), Align2::LEFT_CENTER, &short(total), 28.0, true, theme::FG(), 200.0);
    draw::label(ui, pos2(number.right() + 8.0, y + 5.0), Align2::LEFT_CENTER, "tokens", 11.0, true, theme::FG_60(), 80.0);
    let before: u64 = Agent::ALL.iter().map(|a| snapshot.sum(*a, from.saturating_sub(to - from), from).total()).sum();
    if before > 0 && total > 0 {
        let change = (total as f64 / before as f64 - 1.0) * 100.0;
        let note = draw::label(ui, pos2(inner.right(), y + 5.0), Align2::RIGHT_CENTER, "vs. previous period", 11.0, false, theme::FG_60(), 200.0);
        let value = draw::literal(ui, pos2(note.left() - 5.0, y + 5.0), Align2::RIGHT_CENTER, &format!("{}%", short(change.abs().round() as u64)), 12.0, true, theme::FG(), 80.0);
        icons::paint_glyph(ui, if change < 0.0 { "trending-down" } else { "trending-up" }, Rect::from_center_size(pos2(value.left() - 10.0, y + 5.0), vec2(13.0, 13.0)), theme::FG());
    }
    let chart = Rect::from_min_max(pos2(inner.left(), y + 26.0), pos2(inner.right(), inner.bottom() - 78.0));
    if view.grid { activity(ui, chart, snapshot, now) } else { bars(ui, chart, snapshot, &slots) }
    let caption = chart.bottom() + 11.0;
    let start = if view.grid { day_start(grid_first(now)) as u64 } else { from };
    draw::literal(ui, pos2(inner.left(), caption), Align2::LEFT_CENTER, &if view.range == 0 && !view.grid { time_of_day(start) } else { date(start) }, 10.0, false, theme::FG_60(), 100.0);
    draw::label(ui, pos2(inner.right(), caption), Align2::RIGHT_CENTER, if view.range == 0 && !view.grid { "Now" } else { "Today" }, 10.0, false, theme::FG_60(), 100.0);
    let bar = Rect::from_min_size(pos2(inner.left(), inner.bottom() - 50.0), vec2(inner.width(), 24.0));
    ui.painter().rect_filled(bar, 12.0, theme::fg(8));
    let shares = totals.map(|t| t as f32 / total.max(1) as f32);
    let mut x = bar.left();
    for (i, agent) in Agent::ALL.into_iter().enumerate().filter(|(i, _)| shares[*i] > 0.0) {
        let (first, last) = (x == bar.left(), i == 1 || shares[1] == 0.0);
        let part = Rect::from_min_max(pos2(x, bar.top()), pos2(if last { bar.right() } else { (x + bar.width() * shares[i]).clamp(bar.left() + 14.0, bar.right() - 14.0) }, bar.bottom()));
        let (l, r) = (if first { 12 } else { 2 }, if last { 12 } else { 2 });
        ui.painter().rect_filled(part, egui::CornerRadius { nw: l, sw: l, ne: r, se: r }, color_of(agent));
        if part.width() > 84.0 {
            draw::literal(ui, pos2(part.left() + 12.0, part.center().y), Align2::LEFT_CENTER, &format!("{} {:.0}%", agent.name(), shares[i] * 100.0), 11.0, true, theme::BG(), part.width() - 16.0);
        }
        x = part.right() + 2.0;
    }
    for (i, agent) in Agent::ALL.into_iter().enumerate() {
        let x = inner.left() + i as f32 * inner.width() / 2.0;
        ui.painter().rect_filled(Rect::from_center_size(pos2(x + 4.0, inner.bottom() - 8.0), vec2(7.0, 7.0)), 2.0, color_of(agent));
        let name = draw::literal(ui, pos2(x + 14.0, inner.bottom() - 8.0), Align2::LEFT_CENTER, agent.name(), 11.0, true, theme::FG(), 80.0);
        draw::literal(ui, pos2(name.right() + 6.0, inner.bottom() - 8.0), Align2::LEFT_CENTER, &short(totals[i]), 11.0, false, theme::FG_60(), 80.0);
    }
}

fn hint(claude: u64, codex: u64, when: &str) -> String {
    format!("{when}\nClaude {}\nCodex {}", short(claude), short(codex))
}

fn bars(ui: &Ui, rect: Rect, snapshot: &Snapshot, slots: &[(u64, u64)]) {
    let values: Vec<[u64; 2]> = slots.iter().map(|(a, b)| Agent::ALL.map(|agent| snapshot.sum(agent, *a, *b).total())).collect();
    let top = values.iter().map(|v| v[0] + v[1]).max().unwrap_or(0).max(1);
    let step = rect.width() / slots.len() as f32;
    let height = rect.height() / LEVELS as f32;
    for (i, [claude, codex]) in values.iter().enumerate() {
        let level = |v: u64| (v as f64 / top as f64 * LEVELS as f64).ceil() as usize;
        let (blue, all) = (level(*codex), level(claude + codex));
        for l in 0..LEVELS {
            let color = if l < blue { draw::CODEX() } else if l < all { draw::CLAUDE() } else { theme::fg(5) };
            let cell = Rect::from_min_size(pos2(rect.left() + i as f32 * step, rect.bottom() - (l + 1) as f32 * height), vec2(step, height));
            ui.painter().rect_filled(cell.shrink2(vec2((step * 0.1).min(1.5), 0.8)), 1.0, color);
        }
        let slot = Rect::from_min_size(pos2(rect.left() + i as f32 * step, rect.top()), vec2(step, rect.height()));
        let when = if slots[i].1 - slots[i].0 <= HOUR { time_of_day(slots[i].0) } else { date(slots[i].0) };
        ui.interact(slot, egui::Id::unique(("notch-bar", i)), Sense::hover()).on_hover_text(hint(*claude, *codex, &when));
    }
}

const WEEKS: i64 = 30;

fn grid_first(now: u64) -> i64 {
    let today = local_day(now as i64);
    today - (today + 4).rem_euclid(7) - (WEEKS - 1) * 7
}

fn activity(ui: &Ui, rect: Rect, snapshot: &Snapshot, now: u64) {
    let (first, today) = (grid_first(now), local_day(now as i64));
    let size = (rect.width() / WEEKS as f32).min(rect.height() / 7.0);
    let days: Vec<[u64; 2]> = (first..=today).map(|d| Agent::ALL.map(|a| snapshot.sum(a, day_start(d) as u64, day_start(d + 1) as u64).total())).collect();
    let top = days.iter().map(|d| d[0] + d[1]).max().unwrap_or(0).max(1) as f32;
    let step = rect.width() / WEEKS as f32;
    for (i, [claude, codex]) in days.iter().enumerate() {
        let center = pos2(rect.left() + ((i / 7) as f32 + 0.5) * step, rect.top() + ((i % 7) as f32 + 0.5) * rect.height() / 7.0);
        let cell = Rect::from_center_size(center, vec2(step - 3.0, size - 3.0));
        let total = claude + codex;
        let color = if total == 0 { theme::fg(6) } else { color_of(if claude >= codex { Agent::Claude } else { Agent::Codex }).gamma_multiply(0.25 + 0.75 * (total as f32 / top).sqrt()) };
        ui.painter().rect_filled(cell, 3.0, color);
        ui.interact(cell, egui::Id::unique(("notch-day", i)), Sense::hover()).on_hover_text(hint(*claude, *codex, &date(day_start(first + i as i64) as u64)));
    }
}

fn state_text(session: &Session) -> String {
    match (session.working, session.live) {
        (true, _) if session.action.ends_with("...") => crate::i18n::tr(&session.action).into_owned(),
        (true, _) => session.action.clone(),
        (_, true) => crate::i18n::tr("Waiting for you").into_owned(),
        _ => crate::i18n::tr("Completed").into_owned(),
    }
}

fn session_row(ui: &Ui, row: Rect, session: &Session, on: bool) -> bool {
    let response = draw::press(ui, row, ("session", &session.id), &session.title, 12.0);
    ui.painter().rect_filled(row, 12.0, theme::fg(if on { 11 } else if response.hovered() { 8 } else { 4 }));
    let center = pos2(row.left() + 22.0, row.center().y);
    ui.painter().circle_filled(center, 13.0, theme::fg(9));
    draw::agent_mark(ui, center, 13.0, session.agent, color_of(session.agent));
    if session.live {
        ui.painter().circle_filled(center + vec2(10.0, -10.0), 3.5, if session.working { GREEN() } else { ORANGE() });
    }
    let text = row.left() + 44.0;
    let tokens = draw::literal(ui, pos2(row.right() - 10.0, row.center().y - 8.0), Align2::RIGHT_CENTER, &short(session.tokens.total()), 12.0, true, theme::FG(), 60.0);
    draw::literal(ui, pos2(text, row.center().y - 8.0), Align2::LEFT_CENTER, &session.title, 12.0, true, theme::FG(), tokens.left() - text - 8.0);
    let color = if session.working { GREEN() } else { theme::FG_60() };
    let mut end = row.right() - 10.0;
    if session.working && session.speed > 0.0 {
        end = draw::literal(ui, pos2(end, row.center().y + 9.0), Align2::RIGHT_CENTER, &format!("{:.0} t/s", session.speed), 10.0, true, color, 60.0).left() - 8.0;
    }
    draw::literal(ui, pos2(text, row.center().y + 9.0), Align2::LEFT_CENTER, &state_text(session), 11.0, false, color, end - text);
    response.clicked()
}

fn sessions(ui: &mut Ui, left: Rect, right: Rect, snapshot: &Snapshot, view: &mut View) {
    let live: Vec<&Session> = snapshot.live().collect();
    let done: Vec<&Session> = snapshot.sessions.iter().filter(|s| !s.live).collect();
    let current = view.session.as_ref().and_then(|id| snapshot.sessions.iter().find(|s| s.id == *id)).or(live.first().copied()).or(done.first().copied()).cloned();
    let mut child = ui.new_child(egui::UiBuilder::new().max_rect(left));
    egui::ScrollArea::vertical().id_salt("notch-sessions").auto_shrink(false).show(&mut child, |ui| {
        ui.spacing_mut().item_spacing.y = 6.0;
        let mut row = |ui: &mut Ui, session: &Session| {
            let (rect, _) = ui.allocate_exact_size(vec2(left.width(), 46.0), Sense::hover());
            if session_row(ui, rect, session, current.as_ref().is_some_and(|c| c.id == session.id)) {
                view.session = Some(session.id.clone());
                view.reply.clear();
            }
        };
        if live.is_empty() {
            let (rect, _) = ui.allocate_exact_size(vec2(left.width(), 46.0), Sense::hover());
            draw::label(ui, rect.center(), Align2::CENTER_CENTER, "No session is open", 12.0, false, theme::FG_60(), rect.width());
        }
        live.iter().for_each(|s| row(ui, s));
        if done.is_empty() {
            return;
        }
        let (rect, _) = ui.allocate_exact_size(vec2(left.width(), 46.0), Sense::hover());
        let folder = Rect::from_min_max(rect.min + vec2(0.0, 10.0), rect.max);
        ui.painter().rect_filled(Rect::from_min_size(rect.min, vec2(74.0, 20.0)), 8.0, theme::fg(12));
        ui.painter().rect_filled(Rect::from_min_size(rect.min + vec2(0.0, 6.0), vec2(rect.width(), 20.0)), 8.0, theme::fg(12));
        ui.painter().rect_filled(folder, 9.0, theme::PANEL());
        let response = draw::press(ui, folder, "completed", "Completed sessions", 9.0);
        if response.hovered() {
            ui.painter().rect_filled(folder, 9.0, theme::fg(8));
        }
        draw::label(ui, pos2(folder.left() + 12.0, folder.center().y), Align2::LEFT_CENTER, "Completed sessions", 12.0, true, theme::FG(), 150.0);
        let badge = pos2(folder.right() - 40.0, folder.center().y);
        ui.painter().circle_filled(badge, 9.5, theme::fg(18));
        draw::literal(ui, badge, Align2::CENTER_CENTER, &done.len().to_string(), 11.0, true, theme::FG(), 20.0);
        icons::paint_glyph(ui, if view.completed { "chevron-up" } else { "chevron-down" }, Rect::from_center_size(pos2(folder.right() - 16.0, folder.center().y), vec2(12.0, 12.0)), theme::FG());
        if response.clicked() {
            view.completed = !view.completed;
        }
        if view.completed {
            done.iter().for_each(|s| row(ui, s));
        }
    });
    panel(ui, right);
    match current {
        Some(session) => detail(ui, right.shrink(16.0), &session, view),
        None if snapshot.updated == 0 => draw::empty(ui, right, "Reading logs", ""),
        None => draw::empty(ui, right, "No sessions in the last day", "Sessions of Claude Code and Codex appear here"),
    }
}

fn detail(ui: &mut Ui, rect: Rect, session: &Session, view: &mut View) {
    let now = now_ms();
    let state = if session.working { ("Working...", GREEN()) } else if session.live { ("Waiting for you", ORANGE()) } else { ("Completed", theme::FG_60()) };
    let width = draw::text_width(ui, state.0, 11.0, true) + 18.0;
    let chip = Rect::from_min_size(pos2(rect.right() - width, rect.top() - 2.0), vec2(width, 20.0));
    ui.painter().rect_filled(chip, 7.0, state.1.gamma_multiply(0.18));
    draw::label(ui, chip.center(), Align2::CENTER_CENTER, state.0, 11.0, true, state.1, width);
    draw::literal(ui, pos2(rect.left(), rect.top() + 8.0), Align2::LEFT_CENTER, &session.title, 14.0, true, theme::FG(), chip.left() - rect.left() - 10.0);
    let line = [session.agent.name().to_owned(), session.project().to_owned(), agents::model_name(&session.model)].into_iter().filter(|p| !p.is_empty()).collect::<Vec<_>>().join(" · ");
    draw::literal(ui, pos2(rect.left(), rect.top() + 27.0), Align2::LEFT_CENTER, &line, 11.0, false, theme::FG_60(), rect.width() - 80.0);
    if let Some((done, all)) = session.tasks {
        let text = draw::literal(ui, pos2(rect.right() - 6.0, rect.top() + 31.0), Align2::RIGHT_CENTER, &format!("{done}/{all}"), 11.0, true, theme::FG(), 60.0);
        icons::paint_glyph(ui, "list-checks", Rect::from_center_size(pos2(text.left() - 10.0, text.center().y), vec2(12.0, 12.0)), theme::FG_60());
    }
    let y = rect.top() + 66.0;
    let number = draw::literal(ui, pos2(rect.left(), y), Align2::LEFT_CENTER, &short(session.tokens.total()), 26.0, true, theme::FG(), 140.0);
    let unit = draw::label(ui, pos2(number.right() + 7.0, y + 5.0), Align2::LEFT_CENTER, "tokens", 11.0, true, theme::FG_60(), 60.0);
    if session.speed > 0.0 && session.live {
        draw::literal(ui, pos2(unit.right() + 10.0, y + 5.0), Align2::LEFT_CENTER, &format!("{:.0} tok/s", session.speed), 11.0, true, GREEN(), 70.0);
    }
    let end = if session.live { now } else { session.seen };
    let turn = if session.working { now } else { session.seen };
    let mut x = rect.right();
    for (name, value) in [("Session", end.saturating_sub(session.started)), ("Turn", turn.saturating_sub(session.turn))] {
        let text = draw::literal(ui, pos2(x, y + 5.0), Align2::RIGHT_CENTER, &span(value), 14.0, true, theme::FG(), 90.0);
        draw::label(ui, pos2(x, y - 13.0), Align2::RIGHT_CENTER, name, 11.0, false, theme::FG_60(), 90.0);
        x = text.left() - 14.0;
    }
    let bar = Rect::from_min_size(pos2(rect.left(), y + 24.0), vec2(rect.width(), 6.0));
    let Tokens { input, output, cache, .. } = session.tokens;
    let all = (input + output + cache).max(1) as f32;
    let parts = [("Input", input, theme::FG()), ("Output", output, theme::fg(55)), ("Cache", cache, theme::fg(26))];
    let mut left = bar.left();
    for (i, (_, value, color)) in parts.iter().enumerate() {
        let right = if i == 2 { bar.right() } else { (left + bar.width() * *value as f32 / all).max(left + 4.0) };
        ui.painter().rect_filled(Rect::from_min_max(pos2(left, bar.top()), pos2(right, bar.bottom())), 3.0, *color);
        left = right + 2.0;
    }
    let mut x = rect.left();
    for (name, value, color) in parts {
        ui.painter().rect_filled(Rect::from_center_size(pos2(x + 3.0, bar.bottom() + 14.0), vec2(6.0, 6.0)), 1.5, color);
        let label = draw::label(ui, pos2(x + 11.0, bar.bottom() + 14.0), Align2::LEFT_CENTER, name, 11.0, false, theme::FG_60(), 60.0);
        x = draw::literal(ui, pos2(label.right() + 5.0, bar.bottom() + 14.0), Align2::LEFT_CENTER, &short(value), 11.0, true, theme::FG(), 60.0).right() + 14.0;
    }
    let context = if session.window > 0 { format!("{:.0}%", session.context as f64 / session.window as f64 * 100.0) } else { short(session.context) };
    let value = draw::literal(ui, pos2(rect.right(), bar.bottom() + 14.0), Align2::RIGHT_CENTER, &context, 11.0, true, theme::FG(), 60.0);
    draw::label(ui, pos2(value.left() - 5.0, bar.bottom() + 14.0), Align2::RIGHT_CENTER, "Context", 11.0, false, theme::FG_60(), 60.0);
    draw::literal(ui, pos2(rect.left(), bar.bottom() + 42.0), Align2::LEFT_CENTER, &state_text(session), 12.0, true, theme::FG(), rect.width());
    pulse(ui, Rect::from_min_max(pos2(rect.left(), bar.bottom() + 58.0), pos2(rect.right(), rect.bottom() - 46.0)), session, now);
    let y = rect.bottom() - 15.0;
    let resumes = !session.live;
    let name = if resumes { "Resume session" } else { "Open session" };
    let width = draw::text_width(ui, name, 12.0, true) + 32.0;
    let open = Rect::from_min_size(pos2(rect.right() - width, y - 15.0), vec2(width, 30.0));
    let result = if draw::pill(ui, open, name, 12.0, (theme::fg(14), theme::FG())) { Some(agents::open_session(session)) } else { None };
    let folder = pos2(open.left() - 23.0, y);
    let result = if draw::round(ui, folder, 30.0, "folder-open", "Open Folder", (theme::fg(10), theme::FG())) { Some(crate::apps::launch(&session.cwd, false)) } else { result };
    if let Some(Err(e)) = result {
        view.notice = Some((crate::i18n::tr(&e).into_owned(), Instant::now()));
    }
    let field = Rect::from_min_max(pos2(rect.left(), y - 15.0), pos2(folder.x - 23.0, y + 15.0));
    ui.painter().rect(field, 15.0, theme::fg(5), Stroke::new(1.0, theme::fg(12)), egui::StrokeKind::Inside);
    let hint = crate::i18n::tr("Write a reply to copy");
    let edit = egui::TextEdit::singleline(&mut view.reply).id(egui::Id::unique("notch-reply")).frame(egui::Frame::NONE).margin(egui::Margin::ZERO).font(theme::font(12.0)).text_color(theme::FG()).hint_text(hint).desired_width(field.width() - 50.0);
    let response = ui.put(Rect::from_min_max(field.min + vec2(14.0, 7.0), field.max - vec2(34.0, 7.0)), edit);
    let enter = response.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
    let copy = draw::round(ui, pos2(field.right() - 16.0, y), 22.0, "copy", "Copy Reply", (theme::fg(12), theme::FG_60()));
    if (copy || enter) && !view.reply.trim().is_empty() {
        ui.ctx().copy_text(std::mem::take(&mut view.reply));
        view.notice = Some((crate::i18n::tr("Reply copied").into_owned(), Instant::now()));
    }
}

fn pulse(ui: &Ui, rect: Rect, session: &Session, now: u64) {
    let last = now / BUCKET;
    let step = rect.width() / BUCKETS as f32;
    let gap = step;
    let rows = ((rect.height() / gap) as u32).clamp(4, 8);
    let top = session.ticks.range(last + 1 - BUCKETS..).map(|t| *t.1).max().unwrap_or(0).max(rows);
    for i in 0..BUCKETS {
        let count = session.ticks.get(&(last + i + 1 - BUCKETS)).copied().unwrap_or(0);
        let level = (count * rows).div_ceil(top);
        for r in 0..rows {
            let center = pos2(rect.left() + (i as f32 + 0.5) * step, rect.bottom() - (r as f32 + 0.5) * gap);
            ui.painter().rect_filled(Rect::from_center_size(center, vec2(3.0, 3.0)), 1.0, if r < level { GREEN().gamma_multiply(0.45 + 0.55 * (r + 1) as f32 / rows as f32) } else { theme::fg(8) });
        }
    }
    ui.interact(rect, egui::Id::unique("notch-pulse"), Sense::hover()).on_hover_text(crate::i18n::tr("Activity in the last 10 minutes"));
}

fn smooth(points: &[Pos2]) -> Vec<Pos2> {
    let n = points.len();
    if n < 3 {
        return points.to_vec();
    }
    let slope = |i: usize| (points[i + 1].y - points[i].y) / (points[i + 1].x - points[i].x);
    let tangent = |i: usize| {
        if i == 0 || i == n - 1 {
            return 0.0;
        }
        let (a, b) = (slope(i - 1), slope(i));
        if a * b <= 0.0 { 0.0 } else { 2.0 * a * b / (a + b) }
    };
    let mut out = vec![points[0]];
    for i in 0..n - 1 {
        let (p, q, width) = (points[i], points[i + 1], points[i + 1].x - points[i].x);
        for s in 1..=8 {
            let t = s as f32 / 8.0;
            let (t2, t3) = (t * t, t * t * t);
            let y = (2.0 * t3 - 3.0 * t2 + 1.0) * p.y + (t3 - 2.0 * t2 + t) * width * tangent(i) + (3.0 * t2 - 2.0 * t3) * q.y + (t3 - t2) * width * tangent(i + 1);
            out.push(pos2(p.x + width * t, y));
        }
    }
    out
}

fn usage_page(ui: &mut Ui, left: Rect, right: Rect, snapshot: &Snapshot, view: &mut View) {
    let now = now_ms();
    let slots = buckets(2, now);
    let (from, today, to) = (slots[0].0, slots[29].0, slots[29].1);
    let cost = view.cost;
    let value = move |t: &Tokens| if cost { t.cost } else { t.total() as f64 };
    let show = move |v: f64| if cost { format!("US$ {v:.2}") } else { short(v as u64) };
    for (i, agent) in Agent::ALL.into_iter().enumerate() {
        let row = Rect::from_min_size(left.min + vec2(0.0, i as f32 * 76.0), vec2(left.width(), 70.0));
        ui.painter().rect_filled(row, 12.0, theme::fg(5));
        draw::agent_mark(ui, pos2(row.left() + 20.0, row.top() + 20.0), 13.0, agent, color_of(agent));
        draw::literal(ui, pos2(row.left() + 36.0, row.top() + 20.0), Align2::LEFT_CENTER, agent.name(), 13.0, true, theme::FG(), 120.0);
        let unknown = cost && agent == Agent::Codex;
        for (x, name, tokens) in [(12.0, "Today", snapshot.sum(agent, today, to)), (118.0, "Last 30 days", snapshot.sum(agent, from, to))] {
            let name = draw::label(ui, pos2(row.left() + x, row.top() + 40.0), Align2::LEFT_CENTER, name, 10.0, false, theme::FG_60(), 100.0);
            draw::literal(ui, pos2(name.left(), row.top() + 56.0), Align2::LEFT_CENTER, &if unknown { "–".to_owned() } else { show(value(&tokens)) }, 13.0, true, theme::FG(), 100.0);
        }
    }
    let note = if cost { "Cost as reported by Claude Code. Codex does not report it." } else { "Input and output tokens. Cached input is not counted." };
    let galley = crate::root::wrapped(ui, note, theme::font(11.0), theme::FG_60(), left.width() - 8.0);
    ui.painter().galley(left.min + vec2(4.0, 162.0), galley, theme::FG_60());
    panel(ui, right);
    let inner = right.shrink(16.0);
    let both = |a: u64, b: u64| Agent::ALL.iter().map(|agent| value(&snapshot.sum(*agent, a, b))).sum::<f64>();
    draw::label(ui, inner.min + vec2(0.0, 6.0), Align2::LEFT_CENTER, "Today", 11.0, false, theme::FG_60(), 100.0);
    let big = draw::literal(ui, inner.min + vec2(0.0, 30.0), Align2::LEFT_CENTER, &show(both(today, to)), 26.0, true, theme::FG(), 180.0);
    let x = big.right().max(inner.left() + 80.0) + 24.0;
    draw::label(ui, pos2(x, inner.top() + 6.0), Align2::LEFT_CENTER, "Last 30 days", 11.0, false, theme::FG_60(), 120.0);
    draw::literal(ui, pos2(x, inner.top() + 32.0), Align2::LEFT_CENTER, &show(both(from, to)), 18.0, true, theme::FG(), 160.0);
    let width = draw::text_width(ui, "Tokens", 11.0, true) + draw::text_width(ui, "Cost", 11.0, true) + 44.0;
    if let (_, Some(i)) = draw::segments(ui, pos2(inner.right() - width, inner.top()), 24.0, 11.0, &["Tokens", "Cost"], usize::from(cost)) {
        view.cost = i == 1;
    }
    let chart = Rect::from_min_max(pos2(inner.left(), inner.top() + 66.0), pos2(inner.right(), inner.bottom() - 18.0));
    let series = Agent::ALL.map(|agent| slots.iter().map(|(a, b)| value(&snapshot.sum(agent, *a, *b))).collect::<Vec<f64>>());
    let top = series.iter().flatten().copied().fold(0.0, f64::max);
    for i in 0..4 {
        ui.painter().hline(chart.x_range(), chart.top() + chart.height() * i as f32 / 3.0, Stroke::new(1.0, theme::fg(6)));
    }
    if top <= 0.0 {
        draw::empty(ui, chart, if snapshot.updated == 0 { "Reading logs" } else { "No usage in the last 30 days" }, "");
    } else {
        let x = |i: usize| chart.left() + chart.width() * i as f32 / 29.0;
        for (agent, values) in Agent::ALL.into_iter().zip(&series) {
            if values.iter().all(|v| *v <= 0.0) {
                continue;
            }
            let points: Vec<Pos2> = values.iter().enumerate().map(|(i, v)| pos2(x(i), chart.bottom() - (v / top) as f32 * chart.height())).collect();
            let line = smooth(&points);
            fill_under(ui, &line, chart.bottom(), color_of(agent).gamma_multiply(0.45));
            ui.painter().add(Shape::line(line, Stroke::new(2.0, color_of(agent))));
            ui.painter().circle_filled(points[29], 3.5, color_of(agent));
        }
        let mean = both(from, to) / 30.0;
        let y = chart.bottom() - (mean / top).min(1.0) as f32 * chart.height();
        ui.painter().extend(Shape::dashed_line(&[pos2(chart.left(), y), pos2(chart.right(), y)], Stroke::new(1.0, theme::fg(45)), 4.0, 4.0));
        let response = ui.interact(chart, egui::Id::unique("notch-usage-chart"), Sense::hover());
        if let Some(pointer) = response.hover_pos() {
            let i = (((pointer.x - chart.left()) / chart.width() * 29.0).round() as usize).min(29);
            ui.painter().vline(x(i), chart.y_range(), Stroke::new(1.0, theme::fg(30)));
            let codex = if cost { "–".into() } else { show(series[1][i]) };
            response.on_hover_text_at_pointer(format!("{}\nClaude {}\nCodex {codex}", date(slots[i].0), show(series[0][i])));
        }
    }
    draw::literal(ui, pos2(chart.left(), inner.bottom() - 4.0), Align2::LEFT_CENTER, &date(from), 10.0, false, theme::FG_60(), 80.0);
    draw::label(ui, pos2(chart.right(), inner.bottom() - 4.0), Align2::RIGHT_CENTER, "Today", 10.0, false, theme::FG_60(), 80.0);
}

fn pace(limit: &Limit, now: u64) -> Option<(f64, f64)> {
    let window = limit.minutes as f64 * 60_000.0;
    let elapsed = 1.0 - (limit.resets?.saturating_sub(now) as f64 / window).clamp(0.0, 1.0);
    (elapsed >= 0.03).then(|| (elapsed, limit.percent / elapsed))
}

fn limits(ui: &Ui, rect: Rect, usage: Option<&[Usage]>, view: &View) {
    panel(ui, rect);
    let inner = rect.shrink(18.0);
    let Some(item) = usage.and_then(|u| u.iter().find(|u| agent_named(u.agent) == view.agent).or(u.first())) else {
        return draw::empty(ui, rect, "No agents found", "Install Claude Code or Codex");
    };
    let agent = agent_named(item.agent);
    let center = inner.min + vec2(17.0, 17.0);
    ui.painter().circle_filled(center, 17.0, theme::fg(9));
    draw::agent_mark(ui, center, 16.0, agent, color_of(agent));
    draw::literal(ui, inner.min + vec2(46.0, 8.0), Align2::LEFT_CENTER, item.agent, 15.0, true, theme::FG(), 200.0);
    if item.updated_ms > 0 {
        let ago = crate::extensions::calculator::time::updated_ago(item.updated_ms, now_ms());
        draw::label(ui, inner.min + vec2(46.0, 27.0), Align2::LEFT_CENTER, &ago, 11.0, false, theme::FG_60(), 260.0);
    }
    if item.limits.is_empty() {
        return draw::empty(ui, rect, "No recent data", "Limits appear after the agent is used");
    }
    let now = now_ms();
    for (i, limit) in item.limits.iter().take(2).enumerate() {
        let top = inner.top() + 56.0 + i as f32 * 122.0;
        let name = draw::literal(ui, pos2(inner.left(), top + 8.0), Align2::LEFT_CENTER, &limit_name(limit), 13.0, true, theme::FG(), 160.0);
        draw::literal(ui, pos2(name.right() + 7.0, top + 8.0), Align2::LEFT_CENTER, &limit.label, 12.0, false, theme::FG_60(), 60.0);
        draw::literal(ui, pos2(inner.left(), top + 32.0), Align2::LEFT_CENTER, &format!("{}% {}", (100.0 - limit.percent).max(0.0).round(), crate::i18n::tr("left")), 20.0, true, theme::FG(), 200.0);
        if let Some(resets) = limit.resets.filter(|at| *at > now) {
            draw::literal(ui, pos2(inner.right(), top + 14.0), Align2::RIGHT_CENTER, &format!("{} {}", crate::i18n::tr("Resets in"), span(resets - now)), 11.0, false, theme::FG_60(), 200.0);
        }
        draw::literal(ui, pos2(inner.right(), top + 34.0), Align2::RIGHT_CENTER, &format!("{}% {}", limit.percent.round(), crate::i18n::tr("used")), 11.0, false, theme::FG_60(), 100.0);
        let bar = Rect::from_min_size(pos2(inner.left(), top + 50.0), vec2(inner.width(), 12.0));
        let pace = pace(limit, now);
        let color = if limit.percent >= 90.0 { theme::RED() } else if pace.is_some_and(|p| p.1 > 100.0) { ORANGE() } else { GREEN() };
        let count = 72;
        let step = bar.width() / count as f32;
        for s in 0..count {
            let on = (s as f64 + 0.5) / count as f64 <= limit.percent / 100.0;
            ui.painter().rect_filled(Rect::from_min_size(pos2(bar.left() + s as f32 * step, bar.top()), vec2(step - 2.0, bar.height())), 1.0, if on { color } else { theme::fg(11) });
        }
        if let Some((elapsed, total)) = pace {
            let x = bar.left() + bar.width() * elapsed as f32;
            ui.painter().rect_filled(Rect::from_center_size(pos2(x, bar.center().y), vec2(2.5, 20.0)), 1.0, theme::FG());
            let text = if total > 100.0 { crate::i18n::tr("Fast pace: runs out before the reset").into_owned() } else { format!("{} {:.0}% {}", crate::i18n::tr("On pace: about"), total, crate::i18n::tr("used by the reset")) };
            draw::literal(ui, pos2(bar.left(), bar.bottom() + 16.0), Align2::LEFT_CENTER, &text, 12.0, true, color, bar.width());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pace_projects_the_use_at_the_reset() {
        let limit = Limit { label: "5h".into(), percent: 38.0, resets: Some(9_600_000), minutes: 300 };
        let (elapsed, total) = pace(&limit, 0).unwrap();
        assert!((elapsed - 0.4667).abs() < 0.001 && (total - 81.4).abs() < 0.1);
        assert!(pace(&Limit { resets: Some(300 * 60_000), ..limit.clone() }, 0).is_none());
        assert!(pace(&Limit { resets: None, ..limit }, 0).is_none());
    }

    #[test]
    fn ranges_end_now_and_have_no_holes() {
        let now = 1_798_057_322_162;
        for (range, count) in [(0, 24), (1, 7), (2, 30), (3, 52)] {
            let slots = buckets(range, now);
            assert_eq!(slots.len(), count);
            assert!(slots.windows(2).all(|w| w[0].1 == w[1].0) && (slots[count - 1].0..slots[count - 1].1).contains(&now));
        }
    }

    #[test]
    fn a_smooth_line_never_leaves_its_points() {
        let points = [pos2(0.0, 5.0), pos2(1.0, 0.0), pos2(2.0, 0.0), pos2(3.0, 9.0)];
        assert!(smooth(&points).iter().all(|p| (0.0..=9.0).contains(&p.y)));
    }
}
