pub mod agents;
mod calendar;
pub mod draw;
pub mod home;
pub mod music;
mod tray;

use crate::lyrics;
use crate::store::{NotchMode, Settings};
use crate::{agent_hook, focus_ui, icons, launcher, theme, widgets};
use egui::{pos2, vec2, Align2, Color32, CornerRadius, Pos2, Rect, Sense, Shape, Stroke, Ui};
use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Dwm::{DWMWA_BORDER_COLOR, DWMWA_COLOR_NONE, DWMWA_TRANSITIONS_FORCEDISABLED, DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_DONOTROUND};
use windows::Win32::Graphics::Gdi::{GetMonitorInfoW, MonitorFromPoint, MONITORINFO, MONITOR_DEFAULTTOPRIMARY};
use windows::Win32::UI::HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI};
use windows::Win32::UI::Input::KeyboardAndMouse::{GetAsyncKeyState, VK_LBUTTON, VK_RBUTTON};
use windows::Win32::UI::Shell::{SHQueryUserNotificationState, QUNS_RUNNING_D3D_FULL_SCREEN};
use windows::Win32::UI::WindowsAndMessaging::{
    GetClassNameW, GetCursorPos, GetForegroundWindow, GetWindowLongPtrW, GetWindowRect, PostMessageW, SetForegroundWindow, SetLayeredWindowAttributes, SetWindowLongPtrW, SetWindowPos, SystemParametersInfoW, GWL_EXSTYLE, HWND_TOPMOST, LWA_ALPHA, WM_LBUTTONUP,
    SPI_GETCLIENTAREAANIMATION, SWP_ASYNCWINDOWPOS, SWP_FRAMECHANGED, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SWP_NOZORDER, WS_EX_APPWINDOW, WS_EX_LAYERED, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TRANSPARENT,
};

const TITLE: &str = "Openray Notch";
const CANVAS_WIDTH: f32 = 800.0;
const SHADOW: f32 = 24.0;
const PILL: egui::Vec2 = vec2(220.0, 40.0);
const ATTACHED: egui::Vec2 = vec2(230.0, 34.0);
const PILL_TOP: f32 = 8.0;
const HOVER_GROWTH: f32 = 12.0;
const TRACK_LEFT: f32 = 44.0;
const TRACK_MAX: f32 = 700.0;
const DONE: egui::Vec2 = vec2(300.0, 64.0);
const PROMPT_WIDTH: f32 = 480.0;
const PROMPT_TEXT: f32 = 108.0;
const EARS: f32 = 12.0;
const TAB: f32 = 36.0;
const TAB_GAP: f32 = 8.0;
const TAB_HEIGHT: f32 = 32.0;
const ANNOUNCE: Duration = Duration::from_secs(3);
const DONE_TIME: Duration = Duration::from_secs(8);
const ALLOW_AFTER: Duration = Duration::from_millis(500);
const ENTER: Duration = Duration::from_millis(150);
const LEAVE: Duration = Duration::from_millis(400);
const OPEN: Duration = Duration::from_millis(400);
const CLOSE: Duration = Duration::from_millis(280);
const LAUNCHER_FADE_START: f32 = 0.35;
const LAUNCHER_FADE_END: f32 = 0.75;
const GAME_CHECK: Duration = Duration::from_secs(2);
const POLL: Duration = Duration::from_millis(40);
const TICK: Duration = Duration::from_secs(1);
const SWIPE: f32 = 40.0;
const SWIPE_LOCK: f32 = 1.6;
const PULL_MAX: f32 = 20.0;
const SNAP_BACK: f32 = 0.35;
const NOTICE: Duration = Duration::from_millis(1200);

static WATCHED: Mutex<Option<Watched>> = Mutex::new(None);
static WATCHING: AtomicBool = AtomicBool::new(false);
static INSIDE: AtomicBool = AtomicBool::new(false);
static FULLSCREEN: AtomicBool = AtomicBool::new(false);
static CLICKED_OUTSIDE: AtomicBool = AtomicBool::new(false);

#[derive(Clone, Copy, PartialEq)]
struct Watched {
    zone: RECT,
    monitor: RECT,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Place {
    Hidden,
    Compact,
    Card,
    Launcher,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Page {
    #[default]
    Home,
    Music,
    Calendar,
    Tray,
    Agents,
}

const TABS: [(Page, &str, &str); 5] =
    [(Page::Home, "lamp-desk", "Home"), (Page::Music, "music", "Music"), (Page::Calendar, "calendar-days", "Calendar"), (Page::Tray, "inbox", "File Tray"), (Page::Agents, "sparkles", "AI Agents")];

#[derive(Serialize, Deserialize)]
#[serde(default)]
pub struct Saved {
    tasks: Vec<home::Task>,
    files: Vec<PathBuf>,
    focus: u32,
    rest: u32,
    silent: bool,
    hide_lyrics: bool,
}

impl Default for Saved {
    fn default() -> Self {
        Self { tasks: Vec::new(), files: Vec::new(), focus: 25, rest: 5, silent: false, hide_lyrics: false }
    }
}

#[derive(Default)]
pub struct Pages {
    page: Page,
    saved: Saved,
    tiles: Vec<home::Tile>,
    home_second: bool,
    over_list: bool,
    timer: Option<home::Timer>,
    resting: bool,
    new_task: Option<String>,
    day: Option<i64>,
    system: home::System,
    output: Option<music::Output>,
    lyrics: Option<Arc<Vec<lyrics::Line>>>,
    tall_lyrics: bool,
    agents: agents::View,
    drag_out: Option<PathBuf>,
}

impl Pages {
    fn load() -> Self {
        let mut saved: Saved = crate::store::read_json(&crate::data_dir().join("notch.json"));
        saved.focus = saved.focus.clamp(1, 120);
        saved.rest = saved.rest.clamp(1, 120);
        Self { saved, ..Self::default() }
    }

    fn save(&self) {
        if let Err(e) = crate::store::write_json(&crate::data_dir().join("notch.json"), &self.saved) {
            eprintln!("openray: saving the notch failed: {e}");
        }
    }

    fn to_timer(&mut self) {
        self.home_second = self.tiles.iter().position(|t| *t == home::Tile::Timer).is_some_and(|i| i >= home::VIEW);
    }

    fn size(&self) -> egui::Vec2 {
        match self.page {
            Page::Home => home::size(self),
            Page::Music => music::size(self),
            Page::Calendar => calendar::SIZE,
            Page::Tray => tray::SIZE,
            Page::Agents => agents::SIZE,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Scene {
    Blank,
    Compact,
    Track,
    Done,
    Prompt,
    Card(Page),
}

#[derive(Clone, Copy, PartialEq)]
struct Look {
    rect: Rect,
    top_radius: f32,
    bottom_radius: f32,
    ears: f32,
    fill: Color32,
    scene: Scene,
    alpha: f32,
}

impl Look {
    fn lerp(self, to: Look, t: f32) -> Look {
        let mix = |a: f32, b: f32| a + (b - a) * t;
        let (scene, alpha) = match (self.scene == to.scene, t < 0.5) {
            (true, _) => (to.scene, mix(self.alpha, to.alpha)),
            (_, true) => (self.scene, self.alpha * (1.0 - 2.0 * t)),
            _ => (to.scene, to.alpha * (2.0 * t - 1.0)),
        };
        Look {
            rect: Rect::from_min_max(self.rect.min.lerp(to.rect.min, t), self.rect.max.lerp(to.rect.max, t)),
            top_radius: mix(self.top_radius, to.top_radius),
            bottom_radius: mix(self.bottom_radius, to.bottom_radius),
            ears: mix(self.ears, to.ears),
            fill: self.fill.lerp_to_gamma(to.fill, t),
            scene,
            alpha,
        }
    }
}

#[derive(Clone, Copy, PartialEq)]
struct Screen {
    monitor: RECT,
    scale: f32,
}

impl Screen {
    fn primary() -> Self {
        let mut info = MONITORINFO { cbSize: std::mem::size_of::<MONITORINFO>() as u32, ..Default::default() };
        let (mut dpi_x, mut dpi_y) = (96, 96);
        unsafe {
            let monitor = MonitorFromPoint(POINT::default(), MONITOR_DEFAULTTOPRIMARY);
            let _ = GetMonitorInfoW(monitor, &mut info);
            let _ = GetDpiForMonitor(monitor, MDT_EFFECTIVE_DPI, &mut dpi_x, &mut dpi_y);
        }
        Self { monitor: info.rcMonitor, scale: dpi_x as f32 / 96.0 }
    }

    fn canvas(&self) -> RECT {
        let (width, height) = (self.monitor.right - self.monitor.left, self.monitor.bottom - self.monitor.top);
        let w = ((CANVAS_WIDTH * self.scale).round() as i32).min(width);
        let h = (height * 2 / 5 + ((launcher::HEIGHT + SHADOW) * self.scale).round() as i32).min(height);
        let left = self.monitor.left + (width - w) / 2;
        RECT { left, top: self.monitor.top, right: left + w, bottom: self.monitor.top + h }
    }

    fn local(&self, rect: RECT) -> Option<Rect> {
        let canvas = self.canvas();
        let inside = rect.left >= canvas.left && rect.top >= canvas.top && rect.right <= canvas.right && rect.bottom <= canvas.bottom;
        let at = |x: i32, y: i32| pos2((x - canvas.left) as f32 / self.scale, (y - canvas.top) as f32 / self.scale);
        inside.then(|| Rect::from_min_max(at(rect.left, rect.top), at(rect.right, rect.bottom)))
    }

    fn physical(&self, rect: Rect) -> RECT {
        let canvas = self.canvas();
        let px = |v: f32| (v * self.scale).round() as i32;
        RECT { left: canvas.left + px(rect.left()), top: canvas.top + px(rect.top()), right: canvas.left + px(rect.right()), bottom: canvas.top + px(rect.bottom()) }
    }
}

fn next(place: Place, mode: NotchMode, fullscreen: bool, inside: Option<Duration>, outside: Option<Duration>) -> Place {
    let left = outside.is_some_and(|d| d >= LEAVE);
    match place {
        _ if fullscreen => Place::Hidden,
        Place::Hidden if mode != NotchMode::Hover || inside.is_some_and(|d| d >= ENTER) => Place::Compact,
        Place::Compact if mode == NotchMode::Hover && left => Place::Hidden,
        Place::Card if left && mode == NotchMode::Hover => Place::Hidden,
        Place::Card if left => Place::Compact,
        same => same,
    }
}

fn stays_open(held: bool, place: Place, pages: &Pages) -> bool {
    place == Place::Card && pages.page == Page::Music && !pages.saved.hide_lyrics && (held || pages.lyrics.is_some())
}

fn resting_mode(mode: NotchMode, launcher_shown: bool) -> NotchMode {
    if mode == NotchMode::Hover && launcher_shown { NotchMode::Pill } else { mode }
}

fn look(scene: Scene, hidden: bool, mode: NotchMode, center: f32, hovered: bool, wanted: egui::Vec2) -> Look {
    let attached = mode == NotchMode::Attached;
    let base = if attached { ATTACHED } else { PILL };
    let size = match scene {
        Scene::Blank | Scene::Compact => base + vec2(if hovered && !hidden { HOVER_GROWTH } else { 0.0 }, 0.0),
        Scene::Track => vec2(wanted.x.max(base.x), base.y),
        Scene::Done => DONE,
        Scene::Prompt | Scene::Card(_) => wanted,
    };
    let radius = match scene {
        Scene::Prompt | Scene::Card(_) => 28.0,
        Scene::Done => 20.0,
        _ if attached => 12.0,
        _ => PILL.y / 2.0,
    };
    let top = if hidden { -size.y - SHADOW } else if attached { 0.0 } else { PILL_TOP };
    Look {
        rect: Rect::from_min_size(pos2(center - size.x / 2.0, top), size),
        top_radius: if attached { 0.0 } else { radius },
        bottom_radius: radius,
        ears: match scene {
            _ if !attached => 0.0,
            Scene::Prompt | Scene::Card(_) => EARS,
            _ => EARS / 2.0,
        },
        fill: Color32::BLACK,
        scene,
        alpha: 1.0,
    }
}

fn open_settings(ctx: &egui::Context) {
    if let Some(signals) = focus_ui::SIGNALS.lock().unwrap_or_else(|e| e.into_inner()).as_ref() {
        let _ = signals.send(crate::root::Signal::Settings);
    }
    ctx.request_repaint_of(egui::ViewportId::ROOT);
}

fn tabs_rect(card: Rect) -> Rect {
    Rect::from_center_size(pos2(card.center().x, card.bottom() + TAB_GAP + TAB_HEIGHT / 2.0), vec2(TAB * TABS.len() as f32 + 8.0, TAB_HEIGHT))
}

fn launcher_alpha(progress: f32) -> u8 {
    (((progress - LAUNCHER_FADE_START) / (LAUNCHER_FADE_END - LAUNCHER_FADE_START)).clamp(0.0, 1.0) * 255.0).round() as u8
}

fn covers_monitor(hwnd: HWND, monitor: RECT) -> bool {
    let mut rect = RECT::default();
    !hwnd.is_invalid() && unsafe { GetWindowRect(hwnd, &mut rect) }.is_ok() && rect == monitor
}

fn is_desktop(hwnd: HWND) -> bool {
    let mut class = [0u16; 32];
    let len = unsafe { GetClassNameW(hwnd, &mut class) } as usize;
    matches!(String::from_utf16_lossy(&class[..len]).as_str(), "Progman" | "WorkerW")
}

fn plays_game(path: Option<&str>, exclusive: bool, before: bool, is_game: impl Fn(&str) -> bool) -> bool {
    match path {
        Some(path) if path.to_ascii_lowercase().ends_with(r"\explorer.exe") => before,
        Some(path) => exclusive || is_game(path),
        None => true,
    }
}

#[derive(Default)]
struct Front {
    hwnd: isize,
    checked: Option<Instant>,
    game: bool,
}

impl Front {
    fn game(&mut self, monitor: RECT) -> bool {
        let hwnd = unsafe { GetForegroundWindow() };
        if !covers_monitor(hwnd, monitor) || is_desktop(hwnd) {
            *self = Self::default();
            return false;
        }
        let changed = self.hwnd != hwnd.0 as isize;
        if changed || !self.game && self.checked.is_none_or(|at| at.elapsed() >= GAME_CHECK) {
            let exclusive = unsafe { SHQueryUserNotificationState() }.is_ok_and(|s| s == QUNS_RUNNING_D3D_FULL_SCREEN);
            let game = plays_game(launcher::process_path(hwnd).as_deref(), exclusive, self.game, crate::games::is_game);
            *self = Self { hwnd: hwnd.0 as isize, checked: Some(Instant::now()), game };
            if let (true, false, Some(notch)) = (changed, game, focus_ui::own_window(TITLE)) {
                let _ = unsafe { SetWindowPos(notch, Some(HWND_TOPMOST), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_ASYNCWINDOWPOS) };
            }
        }
        self.game
    }
}

fn cursor() -> POINT {
    let mut at = POINT { x: i32::MIN, y: i32::MIN };
    let _ = unsafe { GetCursorPos(&mut at) };
    at
}

fn holds(zone: RECT, at: POINT) -> bool {
    at.x >= zone.left && at.x < zone.right && at.y >= zone.top && at.y < zone.bottom
}

fn keep_under(at: POINT, old: Option<RECT>, new: RECT) -> RECT {
    match old {
        Some(old) if holds(old, at) && !holds(new, at) => RECT { left: old.left.min(new.left), top: old.top.min(new.top), right: old.right.max(new.right), bottom: old.bottom.max(new.bottom) },
        _ => new,
    }
}

fn mouse_buttons() -> (bool, bool) {
    let states = [VK_LBUTTON, VK_RBUTTON].map(|key| unsafe { GetAsyncKeyState(i32::from(key.0)) });
    (states.iter().any(|s| *s < 0), states.iter().any(|s| s & 1 != 0))
}

fn watch(ctx: &egui::Context, watched: Watched) {
    *WATCHED.lock().unwrap_or_else(|e| e.into_inner()) = Some(watched);
    if WATCHING.swap(true, Ordering::SeqCst) {
        return;
    }
    let ctx = ctx.clone();
    let mut was_down = true;
    let mut front = Front::default();
    std::thread::spawn(move || loop {
        let watched = {
            let guard = WATCHED.lock().unwrap_or_else(|e| e.into_inner());
            if guard.is_none() {
                WATCHING.store(false, Ordering::SeqCst);
            }
            *guard
        };
        let Some(Watched { zone, monitor }) = watched else { return };
        let inside = holds(zone, cursor());
        let fullscreen = if launcher::owns_foreground() { FULLSCREEN.load(Ordering::SeqCst) } else { front.game(monitor) };
        if (INSIDE.swap(inside, Ordering::SeqCst) != inside) | (FULLSCREEN.swap(fullscreen, Ordering::SeqCst) != fullscreen) {
            ctx.request_repaint();
        }
        let (down, pressed) = mouse_buttons();
        if (pressed || down && !was_down) && !inside {
            CLICKED_OUTSIDE.store(true, Ordering::SeqCst);
            ctx.request_repaint();
        }
        was_down = down;
        std::thread::sleep(POLL);
    });
}

pub fn settle_time() -> Duration {
    if WATCHING.load(Ordering::SeqCst) { CLOSE + POLL } else { Duration::ZERO }
}

fn swipe(delta: egui::Vec2) -> Option<(&'static str, &'static str)> {
    let across = delta.x.abs();
    (across >= SWIPE && across > delta.y.abs() * SWIPE_LOCK).then_some(if delta.x < 0.0 { ("next", "skip-forward") } else { ("previous", "skip-back") })
}

fn take_steps(wheel: &mut f32, lines: f32) -> i32 {
    if *wheel * lines < 0.0 {
        *wheel = 0.0;
    }
    *wheel += lines;
    let steps = wheel.trunc();
    *wheel -= steps;
    steps as i32
}

fn animations_on() -> bool {
    let mut on = windows::core::BOOL(1);
    let _ = unsafe { SystemParametersInfoW(SPI_GETCLIENTAREAANIMATION, 0, Some(&mut on as *mut _ as _), Default::default()) };
    on.as_bool()
}

fn set_styles(hwnd: HWND, passthrough: bool) {
    unsafe {
        let ex = (GetWindowLongPtrW(hwnd, GWL_EXSTYLE) as u32 & !(WS_EX_APPWINDOW.0 | WS_EX_TRANSPARENT.0)) | WS_EX_TOOLWINDOW.0 | WS_EX_NOACTIVATE.0 | WS_EX_LAYERED.0;
        SetWindowLongPtrW(hwnd, GWL_EXSTYLE, (ex | if passthrough { WS_EX_TRANSPARENT.0 } else { 0 }) as isize);
        let _ = SetLayeredWindowAttributes(hwnd, COLORREF(0), 255, LWA_ALPHA);
        let _ = SetWindowPos(hwnd, None, 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE | SWP_FRAMECHANGED);
    }
}

#[derive(Clone, Copy)]
enum Notice {
    Volume(f32),
    Media(&'static str),
}

pub struct Notch {
    place: Place,
    motion: Option<(Look, Look)>,
    started: Instant,
    span: Duration,
    inside_since: Option<Instant>,
    outside_since: Option<Instant>,
    launcher_was_shown: bool,
    fading_launcher: bool,
    placed: Option<(RECT, bool)>,
    dragging: bool,
    swiped: bool,
    pull: (f32, Instant),
    wheel: f32,
    notice: Option<(Notice, Instant)>,
    pages: Pages,
    track: Option<(String, String)>,
    announced: Option<Instant>,
    done: Option<(home::Kind, Instant)>,
    prompt: Option<(u64, Instant)>,
    bars: music::Bars,
    files_over: bool,
    zone: Option<RECT>,
    typing: Option<(isize, Instant)>,
    held: bool,
}

impl Default for Notch {
    fn default() -> Self {
        Self {
            place: Place::Hidden,
            motion: None,
            started: Instant::now(),
            span: Duration::ZERO,
            inside_since: None,
            outside_since: None,
            launcher_was_shown: false,
            fading_launcher: false,
            placed: None,
            dragging: false,
            swiped: false,
            pull: (0.0, Instant::now()),
            wheel: 0.0,
            notice: None,
            pages: Pages::load(),
            track: None,
            announced: None,
            done: None,
            prompt: None,
            bars: Default::default(),
            files_over: false,
            zone: None,
            typing: None,
            held: false,
        }
    }
}

impl Notch {
    fn progress(&self) -> f32 {
        if self.span.is_zero() { 1.0 } else { (self.started.elapsed().as_secs_f32() / self.span.as_secs_f32()).min(1.0) }
    }

    fn current(&self) -> Option<Look> {
        let (from, to) = self.motion?;
        Some(from.lerp(to, egui::emath::easing::exponential_out(self.progress())))
    }

    fn go(&mut self, to: Look, span: Duration) {
        if self.motion.is_some_and(|(_, target)| target == to) {
            return;
        }
        self.motion = Some((self.current().unwrap_or(to), to));
        self.started = Instant::now();
        self.span = if animations_on() { span } else { Duration::ZERO };
    }

    pub fn begin_launcher(&mut self, target: RECT, mode: NotchMode) -> bool {
        self.fading_launcher = mode != NotchMode::Hover && matches!(self.place, Place::Compact | Place::Card) && self.placed.is_some() && Screen::primary().local(target).is_some() && animations_on();
        self.fading_launcher
    }

    fn follow_launcher(&mut self, screen: &Screen) {
        let shown = launcher::is_shown();
        if shown != self.launcher_was_shown {
            self.launcher_was_shown = shown;
            let rect = launcher::window_rect().and_then(|r| screen.local(r));
            let look = rect.map(|rect| Look { rect, top_radius: 8.0, bottom_radius: 8.0, ears: 0.0, fill: theme::BG(), scene: Scene::Blank, alpha: 1.0 });
            if shown && self.fading_launcher {
                if let Some(look) = look {
                    self.place = Place::Launcher;
                    self.go(look, OPEN);
                }
            } else if !shown && self.place == Place::Launcher {
                self.place = Place::Hidden;
                if let (Some(look), true) = (look, self.progress() >= 1.0) {
                    self.motion = Some((look, look));
                }
            }
        }
        if self.fading_launcher {
            let progress = if self.place == Place::Launcher { self.progress() } else { 1.0 };
            let alpha = launcher_alpha(progress);
            if shown {
                launcher::set_alpha(alpha);
            }
            self.fading_launcher = shown && alpha < 255;
        }
    }

    fn close(&mut self) {
        *WATCHED.lock().unwrap_or_else(|e| e.into_inner()) = None;
        if self.fading_launcher && launcher::is_shown() {
            launcher::set_alpha(255);
        }
        *self = Self { launcher_was_shown: launcher::is_shown(), ..Self::default() };
    }

    pub fn show(&mut self, ctx: &egui::Context, settings: &Settings) {
        let mode = settings.notch;
        if mode == NotchMode::Off {
            if self.motion.is_some() {
                self.close();
            }
            self.launcher_was_shown = launcher::is_shown();
            return;
        }
        agent_hook::listen(ctx);
        let screen = Screen::primary();
        let canvas = screen.canvas();
        let center = (canvas.right - canvas.left) as f32 / screen.scale / 2.0;
        self.follow_launcher(&screen);

        let fullscreen = FULLSCREEN.load(Ordering::SeqCst);
        let pointer = INSIDE.load(Ordering::SeqCst) && self.place != Place::Launcher;
        let now = Instant::now();
        self.follow_events(ctx, settings, fullscreen);
        self.pages.tiles = home::shown(&settings.notch_widgets, self.pages.timer.is_some());
        self.pages.home_second &= self.pages.tiles.len() > home::VIEW;
        let clicked = CLICKED_OUTSIDE.swap(false, Ordering::SeqCst);
        let held = stays_open(self.held, self.place, &self.pages);
        self.held = held && !clicked;
        let forced = self.prompt.is_some() || self.done.is_some() || self.files_over;
        let inside = self.place != Place::Launcher && (pointer || self.dragging || self.typing.is_some() || self.held || forced);
        self.inside_since = inside.then(|| self.inside_since.unwrap_or(now));
        self.outside_since = (!inside).then(|| self.outside_since.unwrap_or(now));
        let wanted = match self.prompt {
            Some(_) => prompt_size(ctx),
            None if self.announced.is_some() && self.place != Place::Card => vec2(track_width(ctx, self.track_right()), 0.0),
            None => self.pages.size(),
        };
        if self.place != Place::Launcher {
            let from_launcher = !launcher::is_shown() && self.motion.is_some_and(|(_, to)| to.scene == Scene::Blank);
            let since = |at: Option<Instant>| at.map(|t| now - t);
            let waited = since(self.inside_since).map(|d| if forced { d.max(ENTER) } else { d });
            let left = since(self.outside_since).map(|d| if held { d.max(LEAVE) } else { d });
            self.place = next(self.place, resting_mode(mode, launcher::is_shown()), fullscreen, waited, left);
            let span = if from_launcher || matches!(self.place, Place::Hidden | Place::Compact) { CLOSE } else { OPEN };
            let fill = if settings.notch_follows_theme { theme::BG() } else { Color32::BLACK };
            let to = Look { fill, ..look(self.scene(), self.place == Place::Hidden, mode, center, inside, wanted) };
            if self.motion.is_none() {
                let hidden = Look { fill, ..look(Scene::Compact, true, mode, center, false, wanted) };
                self.motion = Some((hidden, hidden));
            }
            self.go(to, span);
        }
        for (since, delay) in [(self.inside_since, ENTER), (self.outside_since, LEAVE)] {
            if let Some(left) = since.and_then(|t| delay.checked_sub(now - t)) {
                ctx.request_repaint_after(left + Duration::from_millis(1));
            }
        }
        let scene = if self.place == Place::Launcher { Scene::Compact } else { self.scene() };
        let rest = look(scene, false, mode, center, false, wanted).rect;
        let bottom = if matches!(scene, Scene::Card(_)) { tabs_rect(rest).bottom() + TAB_GAP } else { rest.bottom() };
        let zone = Rect::from_min_max(pos2(rest.left(), 0.0), pos2(rest.right(), bottom));
        let zone = keep_under(cursor(), self.zone.filter(|_| self.place == Place::Card), screen.physical(zone));
        self.zone = Some(zone);
        watch(ctx, Watched { zone, monitor: screen.monitor });

        let moving = self.progress() < 1.0;
        if moving {
            ctx.request_repaint();
        } else if matches!(self.place, Place::Compact | Place::Card) {
            ctx.request_repaint_after(TICK);
        }
        if fullscreen && !moving {
            self.placed = None;
            return;
        }
        let Some(shown) = self.current() else { return };
        let size = vec2((canvas.right - canvas.left) as f32, (canvas.bottom - canvas.top) as f32) / screen.scale;
        let position: Pos2 = pos2(canvas.left as f32, canvas.top as f32) / screen.scale;
        let builder = focus_ui::popup(TITLE, size, position, false).with_transparent(true);
        ctx.show_viewport_immediate(egui::ViewportId::from_hash_of("notch"), builder, |ui, _| {
            let passthrough = !(pointer || self.dragging) || !matches!(self.place, Place::Compact | Place::Card);
            let window = focus_ui::own_window(TITLE);
            if let Some(hwnd) = window {
                if self.placed != Some((canvas, passthrough)) {
                    self.place_window(hwnd, canvas, passthrough);
                    ctx.request_repaint();
                }
                launcher::prepare_transparent(hwnd);
            }
            if self.place == Place::Launcher && !moving {
                return;
            }
            self.take_files(ui);
            if settings.notch_follows_theme {
                self.paint(ui, shown, wanted, settings);
            } else {
                theme::dark(|| self.paint(ui, shown, wanted, settings));
            }
            if let Some(hwnd) = window {
                self.follow_typing(ui, hwnd);
                if let Some(path) = self.pages.drag_out.take() {
                    set_styles(hwnd, true);
                    self.placed = Some((canvas, true));
                    if let Err(e) = tray::drag_out(&path) {
                        eprintln!("openray: drag failed: {}", e.message());
                    }
                    let _ = unsafe { PostMessageW(Some(hwnd), WM_LBUTTONUP, WPARAM(0), LPARAM(0)) };
                    ctx.request_repaint();
                }
            }
        });
    }

    fn follow_events(&mut self, ctx: &egui::Context, settings: &Settings, fullscreen: bool) {
        if let Some(timer) = self.pages.timer.filter(home::Timer::running) {
            if timer.finished() {
                self.pages.timer = None;
                self.pages.resting = timer.kind == home::Kind::Focus;
                self.done = (!fullscreen).then(|| (timer.kind, Instant::now()));
                if !self.pages.saved.silent {
                    crate::system_actions::chime();
                }
            } else {
                ctx.request_repaint_after(Duration::from_millis(500));
            }
        }
        for (at, time) in [(self.done.map(|d| d.1), DONE_TIME), (self.announced, ANNOUNCE)] {
            if let Some(left) = at.and_then(|at| time.checked_sub(at.elapsed())) {
                ctx.request_repaint_after(left + Duration::from_millis(1));
            }
        }
        self.done = self.done.filter(|(_, at)| at.elapsed() < DONE_TIME);
        self.announced = self.announced.filter(|at| at.elapsed() < ANNOUNCE);
        let request = if fullscreen { None } else { agent_hook::first(|r, _| r.id) };
        if self.prompt.map(|p| p.0) != request {
            self.prompt = request.map(|id| (id, Instant::now()));
        }
        if fullscreen || !matches!(self.place, Place::Compact | Place::Card) {
            return;
        }
        self.pages.system.sample();
        let (music, _) = widgets::music(ctx);
        if !music.title.is_empty() {
            let track = (music.title, music.artist);
            if self.track.as_ref().is_some_and(|t| *t != track) && music.playing && self.place == Place::Compact {
                self.announced = Some(Instant::now());
            }
            if self.place == Place::Card && self.pages.page == Page::Music {
                self.pages.lyrics = widgets::timeline().and_then(|(_, duration)| {
                    let track = lyrics::Track { title: track.0.clone(), artist: track.1.clone(), duration: Some(duration) };
                    lyrics::lines(ctx, &track, &settings.lyrics)
                });
            }
            self.track = Some(track);
        } else {
            self.pages.lyrics = None;
        }
    }

    fn track_right(&self) -> f32 {
        if self.pages.timer.is_some() { 76.0 } else { 44.0 }
    }

    fn scene(&self) -> Scene {
        match self.place {
            Place::Launcher => Scene::Blank,
            Place::Hidden => Scene::Compact,
            _ if self.prompt.is_some() => Scene::Prompt,
            Place::Card => Scene::Card(self.pages.page),
            Place::Compact if self.done.is_some() => Scene::Done,
            Place::Compact if self.announced.is_some() => Scene::Track,
            Place::Compact => Scene::Compact,
        }
    }

    fn opened(&mut self) {
        if self.files_over {
            self.pages.page = Page::Tray;
        } else if self.done.is_some() {
            self.pages.page = Page::Home;
            self.pages.to_timer();
        } else if self.announced.is_some() {
            self.pages.page = Page::Music;
        }
        (self.done, self.announced) = (None, None);
    }

    fn take_files(&mut self, ui: &Ui) {
        let (over, dropped) = ui.input(|i| (!i.raw.hovered_files.is_empty(), i.raw.dropped_files.iter().map(|f| f.path().to_owned()).collect::<Vec<_>>()));
        self.files_over = over;
        if (over || !dropped.is_empty()) && matches!(self.place, Place::Compact | Place::Card) {
            self.place = Place::Card;
            self.pages.page = Page::Tray;
        }
        if tray::add(&mut self.pages.saved.files, dropped) {
            self.pages.save();
        }
    }

    fn follow_typing(&mut self, ui: &Ui, hwnd: HWND) {
        let field = ui.memory(|m| m.focused()).filter(|id| [egui::Id::unique("notch-new-task"), egui::Id::unique("notch-reply")].contains(id));
        let front = unsafe { GetForegroundWindow() };
        match (field, self.typing) {
            (Some(_), None) => {
                self.typing = Some((front.0 as isize, Instant::now()));
                let _ = unsafe { SetForegroundWindow(hwnd) };
            }
            (Some(id), Some((_, at))) if front != hwnd && at.elapsed() > LEAVE => {
                ui.memory_mut(|m| m.surrender_focus(id));
                self.typing = None;
            }
            (None, Some((before, _))) => {
                if front == hwnd {
                    let _ = unsafe { SetForegroundWindow(HWND(before as *mut _)) };
                }
                self.typing = None;
            }
            _ => {}
        }
    }

    fn place_window(&mut self, hwnd: HWND, canvas: RECT, passthrough: bool) {
        set_styles(hwnd, passthrough);
        if self.placed.is_none_or(|(at, _)| at != canvas) {
            launcher::set_dwm(hwnd, DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_DONOTROUND);
            launcher::set_dwm(hwnd, DWMWA_BORDER_COLOR, DWMWA_COLOR_NONE);
            launcher::set_dwm(hwnd, DWMWA_TRANSITIONS_FORCEDISABLED, 1i32);
            unsafe {
                let _ = SetWindowPos(hwnd, Some(HWND_TOPMOST), canvas.left, canvas.top, canvas.right - canvas.left, canvas.bottom - canvas.top, SWP_NOACTIVATE);
            }
        }
        self.placed = Some((canvas, passthrough));
    }

    fn offset(&self) -> f32 {
        let (from, since) = self.pull;
        if self.dragging {
            return from;
        }
        let t = if animations_on() { (since.elapsed().as_secs_f32() / SNAP_BACK).min(1.0) } else { 1.0 };
        from * (1.0 - egui::emath::easing::exponential_out(t))
    }

    fn notify(&mut self, ctx: &egui::Context, notice: Notice) {
        self.notice = Some((notice, Instant::now()));
        ctx.request_repaint();
    }

    fn control(&mut self, ctx: &egui::Context, command: &'static str, glyph: &'static str) {
        widgets::control_music(command);
        self.notify(ctx, Notice::Media(glyph));
    }

    fn gestures(&mut self, ctx: &egui::Context, response: &egui::Response) {
        let music = widgets::music(ctx).0;
        let has_music = !music.title.is_empty();
        let card = self.place == Place::Card;
        let flips = card && self.pages.page == Page::Home;
        if response.clicked_by(egui::PointerButton::Middle) && has_music {
            self.control(ctx, "playPause", if music.playing { "pause" } else { "play" });
        }
        if response.drag_started() {
            self.swiped = false;
        }
        self.dragging = response.dragged_by(egui::PointerButton::Primary) && (has_music || flips);
        if self.dragging {
            let delta = response.total_drag_delta().unwrap_or_default();
            self.pull = ((delta.x * 0.3).clamp(-PULL_MAX, PULL_MAX), Instant::now());
            if let (false, Some((command, glyph))) = (self.swiped, swipe(delta)) {
                self.swiped = true;
                if flips {
                    self.pages.home_second = command == "next";
                } else {
                    self.control(ctx, command, glyph);
                }
            }
        }
        let scrolls = card
            && match self.pages.page {
                Page::Home => self.pages.over_list,
                Page::Music => self.pages.output.is_some(),
                _ => true,
            };
        if scrolls || !ctx.pointer_latest_pos().is_some_and(|p| response.rect.contains(p)) {
            self.wheel = 0.0;
            return;
        }
        let lines: f32 = ctx.input(|i| {
            i.events
                .iter()
                .filter_map(|event| match event {
                    egui::Event::MouseWheel { unit: egui::MouseWheelUnit::Point, delta, .. } => Some(delta.y / 40.0),
                    egui::Event::MouseWheel { delta, .. } => Some(delta.y),
                    _ => None,
                })
                .sum()
        });
        let steps = take_steps(&mut self.wheel, lines);
        if steps != 0 {
            match crate::system_actions::step_volume(steps) {
                Ok(level) => self.notify(ctx, Notice::Volume(level)),
                Err(e) => eprintln!("openray: volume failed: {e}"),
            }
        }
    }

    fn paint(&mut self, ui: &mut Ui, mut shown: Look, wanted: egui::Vec2, settings: &Settings) {
        let offset = self.offset();
        shown.rect = shown.rect.translate(vec2(offset, 0.0));
        if offset != 0.0 {
            ui.ctx().request_repaint();
        }
        let notice = self.notice.and_then(|(notice, at)| {
            let left = NOTICE.checked_sub(at.elapsed())?;
            ui.ctx().request_repaint_after(left);
            Some(notice)
        });
        let radius = |r: f32| r.min(shown.rect.height() / 2.0).round() as u8;
        let (top, bottom) = (radius(shown.top_radius), radius(shown.bottom_radius));
        let corners = CornerRadius { nw: top, ne: top, sw: bottom, se: bottom };
        ui.painter().add(egui::Shadow { offset: [0, 4], blur: 20, spread: 0, color: Color32::from_black_alpha(110) }.as_shape(shown.rect, corners));
        ui.painter().rect_filled(shown.rect, corners, shown.fill);
        ears(ui, shown.rect, shown.ears, shown.fill);
        if let (Scene::Card(_), Place::Card) = (shown.scene, self.place) {
            let mut below = ui.new_child(egui::UiBuilder::new().max_rect(ui.max_rect()));
            below.set_opacity(shown.alpha);
            self.tabs(&below, tabs_rect(shown.rect), shown.fill, notice);
        }
        let mut ui = ui.new_child(egui::UiBuilder::new().max_rect(shown.rect));
        ui.set_clip_rect(shown.rect);
        ui.visuals_mut().text_cursor.stroke.color = theme::FG();
        let active = matches!(self.place, Place::Compact | Place::Card);
        if active && shown.scene != Scene::Prompt {
            let card = self.place == Place::Card;
            let response = ui.interact(shown.rect, egui::Id::unique("notch-surface"), Sense::click_and_drag());
            if !card {
                response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, crate::i18n::tr("Open Notch")));
                if response.clicked() {
                    self.place = Place::Card;
                    self.opened();
                    ui.ctx().request_repaint();
                }
            }
            self.gestures(&ui.ctx().clone(), &response);
        } else {
            self.dragging = false;
        }
        if shown.alpha <= 0.0 {
            return;
        }
        ui.set_opacity(shown.alpha);
        let page = Rect::from_min_size(pos2(shown.rect.center().x - wanted.x / 2.0, shown.rect.top()), wanted);
        match shown.scene {
            Scene::Blank => {}
            Scene::Compact => self.compact(&ui, shown.rect, shown.fill, notice),
            Scene::Track => {
                self.compact(&ui, shown.rect, shown.fill, notice);
                if !matches!(notice, Some(Notice::Volume(_))) {
                    let width = wanted.x.max(shown.rect.width()) - TRACK_LEFT - self.track_right();
                    draw::literal(&ui, shown.rect.left_center() + vec2(TRACK_LEFT, 0.0), Align2::LEFT_CENTER, &track_line(ui.ctx()), 12.0, true, theme::FG(), width);
                }
            }
            Scene::Done => {
                let (title, hint) = if self.done.is_some_and(|d| d.0 == home::Kind::Break) { ("Break is over", "Ready to focus again?") } else { ("Focus complete", "Time for a break") };
                let center = pos2(shown.rect.left() + 34.0, shown.rect.center().y);
                ui.painter().circle_filled(center, 18.0, draw::ORANGE().gamma_multiply(0.24));
                icons::paint_glyph(&ui, "timer", Rect::from_center_size(center, vec2(18.0, 18.0)), draw::ORANGE());
                draw::label(&ui, center + vec2(30.0, -9.0), Align2::LEFT_CENTER, title, 14.0, true, theme::FG(), 220.0);
                draw::label(&ui, center + vec2(30.0, 9.0), Align2::LEFT_CENTER, hint, 12.0, false, theme::FG_60(), 220.0);
            }
            Scene::Prompt => prompt_ui(&mut ui, page, self.prompt),
            Scene::Card(which) => match which {
                Page::Home => home::ui(&mut ui, shown.rect, &mut self.pages, settings),
                Page::Music => music::ui(&mut ui, page, &mut self.pages),
                Page::Calendar => calendar::ui(&mut ui, page, &mut self.pages),
                Page::Tray => tray::ui(&mut ui, page, &mut self.pages, self.files_over),
                Page::Agents => agents::ui(&mut ui, page, &mut self.pages),
            },
        }
    }

    fn tabs(&mut self, ui: &Ui, rect: Rect, fill: Color32, notice: Option<Notice>) {
        let shape = |rect: Rect| ui.painter().rect_filled(rect, rect.height() / 2.0, fill);
        shape(rect);
        for (i, (page, glyph, name)) in TABS.into_iter().enumerate() {
            let slot = Rect::from_min_size(rect.min + vec2(4.0 + i as f32 * TAB, 4.0), vec2(TAB, rect.height() - 8.0));
            let response = draw::press(ui, slot.expand2(vec2(0.0, 4.0)), ("tab", i), name, rect.height() / 2.0).on_hover_text(crate::i18n::tr(name));
            let on = self.pages.page == page;
            if on || response.hovered() {
                ui.painter().rect_filled(slot, slot.height() / 2.0, theme::fg(if on { 20 } else { 8 }));
            }
            icons::paint_glyph(ui, glyph, Rect::from_center_size(slot.center(), vec2(15.0, 15.0)), if on { theme::FG() } else { theme::FG_60() });
            let files = self.pages.saved.files.len();
            if page == Page::Tray && files > 0 {
                let badge = slot.center() + vec2(9.0, -7.0);
                ui.painter().circle_filled(badge, 6.5, draw::BLUE());
                draw::literal(ui, badge, Align2::CENTER_CENTER, &files.min(99).to_string(), 8.5, true, Color32::WHITE, 14.0);
            }
            if response.clicked() {
                self.pages.page = page;
                ui.ctx().request_repaint();
            }
        }
        if let Some(Notice::Volume(level)) = notice {
            let bar = rect.translate(vec2(0.0, TAB_HEIGHT + TAB_GAP));
            shape(bar);
            paint_volume(ui, bar.shrink2(vec2(14.0, 0.0)), level);
        }
    }

    fn compact(&mut self, ui: &Ui, rect: Rect, fill: Color32, notice: Option<Notice>) {
        if let Some(Notice::Volume(level)) = notice {
            return paint_volume(ui, rect.shrink2(vec2(14.0, 0.0)), level);
        }
        let (music, art) = widgets::music(ui.ctx());
        let (left, right) = (rect.left_center() + vec2(23.0, 0.0), rect.right_center() - vec2(14.0, 0.0));
        let has_music = !music.title.is_empty();
        let cover = || {
            let cover = Rect::from_center_size(left, vec2(22.0, 22.0));
            paint_cover(ui, cover, 6.0, art.as_ref());
            if let Some(Notice::Media(glyph)) = notice {
                ui.painter().rect_filled(cover, 6.0, Color32::from_black_alpha(170));
                icons::paint_glyph(ui, glyph, cover.shrink(4.0), Color32::WHITE);
            }
        };
        if let Some(timer) = &self.pages.timer {
            if has_music { cover() } else { icons::paint_glyph(ui, "timer", Rect::from_center_size(left, vec2(16.0, 16.0)), draw::ORANGE()) }
            draw::literal(ui, right, Align2::RIGHT_CENTER, &draw::clock(timer.shown_ms()), 13.0, true, if timer.running() { draw::ORANGE() } else { theme::FG_60() }, 70.0);
            return;
        }
        if has_music && (music.playing || self.announced.is_some()) {
            cover();
            self.bars.paint(ui, right - vec2(9.0, 0.0), music.playing);
            return;
        }
        let snapshot = crate::agents::snapshot(ui.ctx());
        let working: Vec<_> = snapshot.live().filter(|s| s.working).map(|s| s.agent).collect();
        if !working.is_empty() {
            let shown = crate::agents::Agent::ALL.into_iter().filter(|a| working.contains(a));
            for (i, agent) in shown.enumerate() {
                let center = left + vec2(i as f32 * 15.0, 0.0);
                ui.painter().circle_filled(center, 11.5, fill);
                draw::arc(ui, center, 10.0, 0.0, 1.0, 1.8, draw::color_of(agent));
                draw::agent_mark(ui, center, 9.0, agent, draw::color_of(agent));
            }
            let center = right - vec2(10.0, 0.0);
            let turn = if animations_on() { ui.input(|i| i.time * 0.8).fract() as f32 } else { 0.0 };
            draw::arc(ui, center, 9.0, 0.0, 1.0, 2.0, theme::fg(14));
            draw::arc(ui, center, 9.0, turn, 0.3, 2.0, draw::GREEN());
            draw::literal(ui, center, Align2::CENTER_CENTER, &working.len().to_string(), 10.0, true, theme::FG(), 16.0);
            if animations_on() {
                ui.ctx().request_repaint_after(Duration::from_millis(50));
            }
            return;
        }
        let time = widgets::time_text();
        if has_music {
            cover();
            draw::literal(ui, right, Align2::RIGHT_CENTER, &time, 12.0, false, theme::FG(), 90.0);
        } else {
            draw::literal(ui, rect.center(), Align2::CENTER_CENTER, &time, 13.0, false, theme::FG(), rect.width() - 32.0);
        }
    }
}

fn ears(ui: &Ui, rect: Rect, size: f32, fill: Color32) {
    if size < 0.5 {
        return;
    }
    for side in [-1.0, 1.0] {
        let x = if side < 0.0 { rect.left() } else { rect.right() };
        let arc: Vec<Pos2> = (0..=10)
            .map(|i| {
                let angle = std::f32::consts::FRAC_PI_2 * i as f32 / 10.0;
                pos2(x + side * size * (1.0 - angle.sin()), rect.top() + size * (1.0 - angle.cos()))
            })
            .collect();
        let mut mesh = egui::Mesh::default();
        mesh.colored_vertex(pos2(x, rect.top()), fill);
        arc.iter().for_each(|p| mesh.colored_vertex(*p, fill));
        (1..arc.len() as u32).for_each(|i| mesh.add_triangle(0, i, i + 1));
        ui.painter().add(Shape::mesh(mesh));
        ui.painter().add(Shape::line(arc, Stroke::new(0.75, fill)));
    }
}

fn tool_title(tool: &str) -> &str {
    match tool {
        "Bash" | "PowerShell" => "Run command",
        "Edit" | "MultiEdit" | "Write" | "NotebookEdit" => "Edit file",
        "Read" => "Read file",
        "WebFetch" => "Open web page",
        other => other,
    }
}

fn track_line(ctx: &egui::Context) -> String {
    let (music, _) = widgets::music(ctx);
    [music.title, music.artist].into_iter().filter(|t| !t.is_empty()).collect::<Vec<_>>().join(" · ")
}

fn track_width(ctx: &egui::Context, right: f32) -> f32 {
    let text = ctx.fonts_mut(|f| f.layout_no_wrap(track_line(ctx), draw::font(12.0, true), Color32::WHITE)).size().x;
    (TRACK_LEFT + text.ceil() + 1.0 + right).min(TRACK_MAX)
}

fn prompt_text(text: &str) -> egui::text::LayoutJob {
    egui::text::LayoutJob::simple(text.to_owned(), theme::mono(12.0), theme::FG(), PROMPT_WIDTH - 72.0)
}

fn prompt_size(ctx: &egui::Context) -> egui::Vec2 {
    let text = agent_hook::first(|r, _| r.detail.clone()).unwrap_or_default();
    let height = ctx.fonts_mut(|f| f.layout_job(prompt_text(&text))).size().y;
    vec2(PROMPT_WIDTH, 146.0 + height.clamp(16.0, PROMPT_TEXT))
}

fn prompt_ui(ui: &mut Ui, rect: Rect, prompt: Option<(u64, Instant)>) {
    let Some((id, since)) = prompt else { return };
    let Some((tool, detail, project, count)) = agent_hook::first(|r, count| (r.tool.clone(), r.detail.clone(), r.project.clone(), count)) else { return };
    let inner = rect.shrink(18.0);
    let mark = inner.min + vec2(17.0, 17.0);
    ui.painter().circle_filled(mark, 17.0, draw::CLAUDE().gamma_multiply(0.2));
    draw::agent_mark(ui, mark, 17.0, crate::agents::Agent::Claude, draw::CLAUDE());
    draw::label(ui, mark + vec2(29.0, -9.0), Align2::LEFT_CENTER, "Claude needs permission", 14.0, true, theme::FG(), 330.0);
    let line = [crate::i18n::tr(tool_title(&tool)).into_owned(), project].into_iter().filter(|t| !t.is_empty()).collect::<Vec<_>>().join(" · ");
    draw::literal(ui, mark + vec2(29.0, 9.0), Align2::LEFT_CENTER, &line, 12.0, false, theme::FG_60(), 380.0);
    if count > 1 {
        draw::literal(ui, pos2(inner.right(), mark.y - 9.0), Align2::RIGHT_CENTER, &format!("1/{count}"), 12.0, true, theme::FG_60(), 50.0);
    }
    let code = Rect::from_min_max(inner.min + vec2(0.0, 46.0), pos2(inner.right(), inner.bottom() - 44.0));
    ui.painter().rect_filled(code, 10.0, theme::fg(8));
    let mut child = ui.new_child(egui::UiBuilder::new().max_rect(code.shrink2(vec2(12.0, 8.0))));
    egui::ScrollArea::vertical().id_salt(("notch-prompt", id)).auto_shrink(false).show(&mut child, |ui| {
        let galley = ui.fonts_mut(|f| f.layout_job(prompt_text(&detail)));
        ui.add(egui::Label::new(galley).selectable(false));
    });
    let width = (inner.width() - 10.0) / 2.0;
    let button = Rect::from_min_size(pos2(inner.left(), inner.bottom() - 34.0), vec2(width, 34.0));
    let ready = since.elapsed() >= ALLOW_AFTER;
    if !ready {
        ui.ctx().request_repaint_after(ALLOW_AFTER);
    }
    let allow = if ready { (theme::FG(), theme::BG()) } else { (theme::FG_60(), theme::BG()) };
    if draw::pill(ui, button, "Deny", 13.0, (theme::fg(14), theme::FG())) && ready {
        agent_hook::answer(id, false);
    }
    if draw::pill(ui, button.translate(vec2(width + 10.0, 0.0)), "Allow", 13.0, allow) && ready {
        agent_hook::answer(id, true);
    }
}

pub fn paint_cover(ui: &Ui, rect: Rect, radius: f32, art: Option<&egui::TextureHandle>) {
    match art {
        Some(art) => egui::Image::new(art).uv(icons::cover_uv(art.size_vec2())).corner_radius(radius).paint_at(ui, rect),
        None => {
            ui.painter().rect_filled(rect, radius, theme::CONTROL());
            icons::paint_glyph(ui, "music", Rect::from_center_size(rect.center(), rect.size() * 0.5), theme::FG_60());
        }
    }
}

fn paint_volume(ui: &Ui, rect: Rect, level: f32) {
    let y = rect.center().y;
    let glyph = if level > 0.0 { "volume-2" } else { "volume-x" };
    icons::paint_glyph(ui, glyph, Rect::from_center_size(pos2(rect.left() + 8.0, y), vec2(16.0, 16.0)), theme::FG());
    let text = format!("{}%", (level * 100.0).round());
    draw::literal(ui, pos2(rect.right(), y), Align2::RIGHT_CENTER, &text, 12.0, false, theme::FG(), 40.0);
    let bar = Rect::from_min_max(pos2(rect.left() + 26.0, y - 2.0), pos2(rect.right() - 42.0, y + 2.0));
    ui.painter().rect_filled(bar, 2.0, theme::CONTROL_HOVER());
    ui.painter().rect_filled(bar.with_max_x(bar.left() + bar.width() * level), 2.0, theme::FG());
}

pub const MODES: [(NotchMode, &str, &str, &str); 4] = [
    (NotchMode::Off, "off", "Off", "x"),
    (NotchMode::Pill, "pill", "Floating pill", "minus"),
    (NotchMode::Attached, "attached", "Attached to the top", "panel-top"),
    (NotchMode::Hover, "hover", "Show on hover", "square-dashed"),
];

#[cfg(test)]
mod tests {
    use super::*;

    const MS: fn(u64) -> Option<Duration> = |ms| Some(Duration::from_millis(ms));

    #[test]
    fn hover_mode_waits_before_showing_and_hiding() {
        let step = |place, inside, outside| next(place, NotchMode::Hover, false, inside, outside);
        assert_eq!(step(Place::Hidden, None, MS(9000)), Place::Hidden);
        assert_eq!(step(Place::Hidden, MS(149), None), Place::Hidden);
        assert_eq!(step(Place::Hidden, MS(150), None), Place::Compact);
        assert_eq!(step(Place::Compact, None, MS(399)), Place::Compact);
        assert_eq!(step(Place::Compact, None, MS(400)), Place::Hidden);
        assert_eq!(step(Place::Card, None, MS(400)), Place::Hidden);
    }

    #[test]
    fn hover_mode_stays_while_the_launcher_is_open() {
        let step = |place, shown| next(place, resting_mode(NotchMode::Hover, shown), false, None, MS(9000));
        assert_eq!([step(Place::Hidden, true), step(Place::Compact, true), step(Place::Card, true)], [Place::Compact; 3]);
        assert_eq!(step(Place::Compact, false), Place::Hidden);
        assert_eq!(resting_mode(NotchMode::Attached, true), NotchMode::Attached);
    }

    #[test]
    fn open_lyrics_hold_the_card_even_between_tracks() {
        let mut pages = Pages { page: Page::Music, lyrics: Some(Arc::new(Vec::new())), ..Pages::default() };
        assert!(stays_open(false, Place::Card, &pages) && !stays_open(true, Place::Compact, &pages));
        pages.lyrics = None;
        assert!(stays_open(true, Place::Card, &pages) && !stays_open(false, Place::Card, &pages));
        pages.saved.hide_lyrics = true;
        assert!(!stays_open(true, Place::Card, &pages));
        pages = Pages { lyrics: Some(Arc::new(Vec::new())), ..Pages::default() };
        assert!(!stays_open(true, Place::Card, &pages));
    }

    #[test]
    fn only_games_hide_the_notch() {
        let game = |path, exclusive, before| plays_game(path, exclusive, before, |p| p.ends_with("game.exe"));
        assert!(game(Some(r"D:\game.exe"), false, false) && game(Some(r"D:\other.exe"), true, false) && game(None, false, false));
        assert!(!game(Some(r"C:\chrome.exe"), false, true));
        assert_eq!([true, false].map(|before| game(Some(r"C:\Windows\explorer.exe"), false, before)), [true, false]);
    }

    #[test]
    fn fixed_modes_stay_visible_except_in_fullscreen() {
        for mode in [NotchMode::Pill, NotchMode::Attached] {
            assert_eq!(next(Place::Hidden, mode, false, None, MS(0)), Place::Compact);
            assert_eq!(next(Place::Compact, mode, false, None, MS(9000)), Place::Compact);
            assert_eq!(next(Place::Card, mode, false, None, MS(400)), Place::Compact);
            assert_eq!(next(Place::Compact, mode, false, MS(9000), None), Place::Compact);
            assert_eq!(next(Place::Card, mode, true, MS(500), None), Place::Hidden);
        }
    }

    #[test]
    fn only_the_attached_notch_touches_the_edge() {
        let compact = |mode| look(Scene::Compact, false, mode, 400.0, false, home::SIZE);
        assert_eq!((compact(NotchMode::Attached).rect.top(), compact(NotchMode::Attached).top_radius), (0.0, 0.0));
        assert_eq!((compact(NotchMode::Pill).rect.top(), compact(NotchMode::Pill).top_radius, compact(NotchMode::Pill).ears), (8.0, 20.0, 0.0));
        assert!(look(Scene::Compact, true, NotchMode::Hover, 400.0, true, home::SIZE).rect.bottom() <= -SHADOW);
    }

    #[test]
    fn a_long_track_name_widens_the_notch_on_one_line() {
        let track = |width| look(Scene::Track, false, NotchMode::Attached, 400.0, false, vec2(width, 0.0)).rect.size();
        assert_eq!((track(120.0), track(480.0)), (ATTACHED, vec2(480.0, ATTACHED.y)));
    }

    #[test]
    fn contents_fade_out_before_the_next_ones_fade_in() {
        let at = |scene| look(scene, false, NotchMode::Pill, 400.0, false, home::SIZE);
        let (compact, card) = (at(Scene::Compact), at(Scene::Card(Page::Home)));
        let seen = |t| (compact.lerp(card, t).scene, compact.lerp(card, t).alpha);
        assert_eq!([seen(0.25), seen(0.5), seen(1.0)], [(Scene::Compact, 0.5), (Scene::Card(Page::Home), 0.0), (Scene::Card(Page::Home), 1.0)]);
        assert_eq!(card.lerp(card, 0.5).alpha, 1.0);
    }

    #[test]
    fn the_canvas_holds_the_launcher_at_any_scale() {
        for (width, height, scale) in [(1920, 1080, 1.0), (2560, 1440, 1.5), (3840, 2160, 2.0)] {
            let screen = Screen { monitor: RECT { left: 0, top: 0, right: width, bottom: height }, scale };
            let (w, h) = ((launcher::WIDTH * scale) as i32, (launcher::HEIGHT * scale) as i32);
            let (left, top) = ((width - w) / 2, (height as f32 * 0.353) as i32);
            let target = RECT { left, top, right: left + w, bottom: top + h };
            let local = screen.local(target).unwrap();
            assert_eq!(screen.physical(local), target);
            assert!(screen.local(RECT { left: 0, ..target }).is_none());
        }
    }

    #[test]
    fn a_smaller_page_waits_for_the_pointer_to_reach_it() {
        let rect = |bottom| RECT { left: 0, top: 0, right: 100, bottom };
        let keep = |y| keep_under(POINT { x: 50, y }, Some(rect(300)), rect(200)).bottom;
        assert_eq!([250, 150, 350].map(keep), [300, 200, 200]);
    }

    #[test]
    fn a_sideways_drag_changes_the_track() {
        let command = |x, y| swipe(vec2(x, y)).map(|s| s.0);
        assert_eq!((command(-40.0, 0.0), command(40.0, 5.0)), (Some("next"), Some("previous")));
        assert_eq!((command(39.0, 0.0), command(50.0, 40.0), command(0.0, 90.0)), (None, None, None));
    }

    #[test]
    fn small_wheel_moves_add_up_and_turn_at_once() {
        let mut wheel = 0.0;
        assert_eq!([0.5, 0.25, 0.25, 2.0].map(|lines| take_steps(&mut wheel, lines)), [0, 0, 1, 2]);
        assert_eq!([0.75, -0.5, -0.5].map(|lines| take_steps(&mut wheel, lines)), [0, 0, -1]);
    }

    #[test]
    fn the_launcher_is_opaque_before_the_notch_stops() {
        assert_eq!((launcher_alpha(0.0), launcher_alpha(LAUNCHER_FADE_END), launcher_alpha(1.0)), (0, 255, 255));
    }
}
