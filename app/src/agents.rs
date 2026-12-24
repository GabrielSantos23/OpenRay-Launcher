use crate::store::now_ms;
use crate::widgets::{iso_ms, session_logs};
use regex::bytes::Regex;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{BTreeMap, HashMap};
use std::io::{BufRead, BufReader, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::{LazyLock, Mutex, MutexGuard};
use std::time::{Duration, Instant};

const HOUR: u64 = 3_600_000;
const POLL: Duration = Duration::from_secs(3);
const SAVE_EVERY: Duration = Duration::from_secs(60);
const RECENT: u64 = 24 * HOUR;
const CODEX_LIVE: u64 = 2 * 60_000;
const COMPLETED: usize = 20;
pub const BUCKET: u64 = 10_000;
pub const BUCKETS: u64 = 60;

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Agent {
    Claude,
    Codex,
}

impl Agent {
    pub const ALL: [Agent; 2] = [Agent::Claude, Agent::Codex];

    pub fn name(self) -> &'static str {
        match self {
            Agent::Claude => "Claude",
            Agent::Codex => "Codex",
        }
    }
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, Default, PartialEq)]
pub struct Tokens {
    pub input: u64,
    pub output: u64,
    pub cache: u64,
    #[serde(default)]
    pub cost: f64,
}

impl Tokens {
    pub fn total(&self) -> u64 {
        self.input + self.output
    }

    fn add(&mut self, other: &Tokens) {
        self.input += other.input;
        self.output += other.output;
        self.cache += other.cache;
        self.cost += other.cost;
    }

    fn since(&self, before: &Tokens) -> Tokens {
        if self.input < before.input || self.output < before.output || self.cache < before.cache {
            return *self;
        }
        Tokens { input: self.input - before.input, output: self.output - before.output, cache: self.cache - before.cache, cost: 0.0 }
    }
}

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
#[serde(default)]
struct Log {
    offset: u64,
    hours: BTreeMap<u64, Tokens>,
    message: String,
    counted: Tokens,
    cost: f64,
    id: String,
    title: String,
    model: String,
    cwd: String,
    action: String,
    context: u64,
    window: u64,
    speed: f64,
    started: u64,
    turn: u64,
    seen: u64,
    asked: u64,
    working: bool,
    ticks: BTreeMap<u64, u32>,
}

impl Log {
    fn hour(&mut self) -> &mut Tokens {
        self.hours.entry(self.seen / HOUR).or_default()
    }

    fn tick(&mut self, at: u64) {
        let tick = at / BUCKET;
        *self.ticks.entry(tick).or_default() += 1;
        self.ticks = self.ticks.split_off(&tick.saturating_sub(BUCKETS));
    }

    fn see(&mut self, row: &Value) -> u64 {
        let at = row["timestamp"].as_str().and_then(iso_ms).unwrap_or(self.seen);
        if self.started == 0 {
            self.started = at;
        }
        self.seen = self.seen.max(at);
        at
    }

    fn measure(&mut self, output: u64, at: u64) {
        let took = at.saturating_sub(self.asked);
        if self.asked > 0 && took >= 500 && output > 0 {
            self.speed = output as f64 * 1000.0 / took as f64;
        }
    }

    fn claude(&mut self, row: &Value) {
        match row["type"].as_str().unwrap_or_default() {
            "assistant" => {
                let at = self.see(row);
                self.tick(at);
                let message = &row["message"];
                let count = |key: &str| message["usage"][key].as_u64().unwrap_or(0);
                let used = Tokens { input: count("input_tokens") + count("cache_creation_input_tokens"), output: count("output_tokens"), cache: count("cache_read_input_tokens"), cost: 0.0 };
                let id = message["id"].as_str().unwrap_or_default();
                let new = if id == self.message { used.since(&self.counted) } else { used };
                if id != self.message || used.total() > self.counted.total() {
                    self.hour().add(&new);
                    self.message = id.to_owned();
                    self.counted = used;
                }
                if let Some(model) = message["model"].as_str().filter(|m| !m.starts_with('<')) {
                    self.model = model.to_owned();
                }
                self.context = used.input + used.cache;
                self.measure(used.output, at);
                if let Some(cwd) = row["cwd"].as_str() {
                    self.cwd = cwd.to_owned();
                }
                if let Some(block) = message["content"].as_array().and_then(|c| c.last()) {
                    self.action = claude_action(block);
                }
                self.working = message["stop_reason"] != "end_turn";
            }
            "user" => {
                let at = self.see(row);
                self.tick(at);
                self.asked = at;
                let content = &row["message"]["content"];
                let result = content.as_array().is_some_and(|c| c.iter().any(|b| b["type"] == "tool_result"));
                if !result && row["isMeta"] != true && row["isCompactSummary"] != true {
                    self.turn = at;
                    self.working = true;
                    self.action = "Thinking...".into();
                }
            }
            "custom-title" => self.title = row["customTitle"].as_str().unwrap_or_default().to_owned(),
            "ai-title" if self.title.is_empty() => self.title = row["aiTitle"].as_str().unwrap_or_default().to_owned(),
            "cost-state" => {
                let total = row["totalCostUSD"].as_f64().unwrap_or(0.0);
                let spent = if total >= self.cost { total - self.cost } else { total };
                self.cost = total;
                self.hour().cost += spent;
            }
            _ => {}
        }
    }

    fn codex(&mut self, row: &Value) {
        let payload = &row["payload"];
        let at = self.see(row);
        match (row["type"].as_str().unwrap_or_default(), payload["type"].as_str().unwrap_or_default()) {
            ("session_meta", _) => {
                self.id = payload["id"].as_str().unwrap_or_default().to_owned();
                self.cwd = payload["cwd"].as_str().unwrap_or_default().to_owned();
            }
            ("turn_context", _) => {
                self.model = payload["model"].as_str().unwrap_or_default().to_owned();
            }
            ("event_msg", "task_started") => {
                self.turn = at;
                self.asked = at;
                self.working = true;
                self.action = "Thinking...".into();
            }
            ("event_msg", "task_complete" | "turn_aborted") => self.working = false,
            ("event_msg", "token_count") => {
                let info = &payload["info"];
                let read = |usage: &Value| {
                    let count = |key: &str| usage[key].as_u64().unwrap_or(0);
                    let cache = count("cached_input_tokens");
                    Tokens { input: count("input_tokens").saturating_sub(cache), output: count("output_tokens"), cache, cost: 0.0 }
                };
                if info["total_token_usage"].is_object() {
                    let total = read(&info["total_token_usage"]);
                    let new = total.since(&self.counted);
                    self.counted = total;
                    self.hour().add(&new);
                    let last = read(&info["last_token_usage"]);
                    self.context = last.input + last.cache;
                    self.window = info["model_context_window"].as_u64().unwrap_or(0);
                    if new.total() > 0 {
                        self.measure(last.output, at);
                    }
                    self.asked = at;
                }
            }
            ("response_item", kind) => {
                self.tick(at);
                match kind {
                    "function_call" | "custom_tool_call" | "local_shell_call" => self.action = codex_action(payload),
                    "function_call_output" | "custom_tool_call_output" => self.asked = at,
                    "reasoning" => self.action = "Thinking...".into(),
                    "message" if payload["role"] == "assistant" => self.action = "Writing...".into(),
                    _ => {}
                }
            }
            _ => {}
        }
    }

    fn total(&self) -> Tokens {
        let mut sum = Tokens::default();
        self.hours.values().for_each(|t| sum.add(t));
        sum
    }
}

fn one_line(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(120).collect()
}

fn claude_action(block: &Value) -> String {
    match block["type"].as_str().unwrap_or_default() {
        "thinking" => "Thinking...".into(),
        "tool_use" => {
            let input = &block["input"];
            let detail = ["description", "command", "file_path", "pattern", "query", "url"].iter().find_map(|k| input[*k].as_str()).unwrap_or_default();
            let name = block["name"].as_str().unwrap_or_default();
            one_line(&match (detail.is_empty(), input["file_path"].is_string()) {
                (true, _) => name.to_owned(),
                (_, true) => format!("{name} {}", detail.rsplit(['/', '\\']).next().unwrap_or_default()),
                _ => detail.to_owned(),
            })
        }
        _ => "Writing...".into(),
    }
}

fn codex_action(payload: &Value) -> String {
    let arguments: Value = payload["arguments"].as_str().and_then(|a| serde_json::from_str(a).ok()).unwrap_or(Value::Null);
    let command = match &arguments["command"] {
        Value::Array(parts) => parts.last().and_then(Value::as_str).unwrap_or_default().to_owned(),
        other => other.as_str().or(arguments["cmd"].as_str()).unwrap_or_default().to_owned(),
    };
    one_line(if command.is_empty() { payload["name"].as_str().unwrap_or("exec") } else { &command })
}

static CLAUDE_ROW: LazyLock<Regex> = LazyLock::new(|| Regex::new(r#""type":"(?:assistant|user|custom-title|ai-title|cost-state)""#).unwrap());
static CODEX_ROW: LazyLock<Regex> = LazyLock::new(|| Regex::new(r#""type":\s?"(?:session_meta|turn_context|task_started|task_complete|turn_aborted|token_count|response_item)""#).unwrap());

fn read_log(agent: Agent, path: &Path, log: &mut Log) -> std::io::Result<bool> {
    let file = std::fs::File::open(path)?;
    let len = file.metadata()?.len();
    if len < log.offset {
        *log = Log { hours: std::mem::take(&mut log.hours), offset: len, ..Log::default() };
        return Ok(true);
    }
    if len == log.offset {
        return Ok(false);
    }
    let mut reader = BufReader::with_capacity(1 << 20, file);
    reader.seek(SeekFrom::Start(log.offset))?;
    let filter = if agent == Agent::Claude { &CLAUDE_ROW } else { &CODEX_ROW };
    let mut line = Vec::new();
    loop {
        line.clear();
        let read = reader.read_until(b'\n', &mut line)?;
        if read == 0 || line.last() != Some(&b'\n') {
            return Ok(true);
        }
        log.offset += read as u64;
        if !filter.is_match(&line) {
            continue;
        }
        let Ok(row) = serde_json::from_slice::<Value>(&line) else { continue };
        match agent {
            Agent::Claude => log.claude(&row),
            Agent::Codex => log.codex(&row),
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Session {
    pub agent: Agent,
    pub id: String,
    pub pid: Option<u32>,
    pub title: String,
    pub cwd: String,
    pub model: String,
    pub action: String,
    pub working: bool,
    pub live: bool,
    pub tokens: Tokens,
    pub context: u64,
    pub window: u64,
    pub speed: f64,
    pub started: u64,
    pub turn: u64,
    pub seen: u64,
    pub ticks: BTreeMap<u64, u32>,
    pub tasks: Option<(usize, usize)>,
}

impl Session {
    pub fn project(&self) -> &str {
        self.cwd.trim_end_matches(['/', '\\']).rsplit(['/', '\\']).next().unwrap_or_default()
    }
}

#[derive(Clone, Default)]
pub struct Snapshot {
    pub sessions: Vec<Session>,
    pub hours: BTreeMap<(Agent, u64), Tokens>,
    pub updated: u64,
    pub reading: Option<(usize, usize)>,
}

impl Snapshot {
    pub fn live(&self) -> impl Iterator<Item = &Session> {
        self.sessions.iter().filter(|s| s.live)
    }

    pub fn sum(&self, agent: Agent, from: u64, to: u64) -> Tokens {
        let mut sum = Tokens::default();
        self.hours.range((agent, from / HOUR)..(agent, to.div_ceil(HOUR))).for_each(|(_, t)| sum.add(t));
        sum
    }
}

#[derive(Default)]
struct State {
    snapshot: Snapshot,
    at: Option<Instant>,
    busy: bool,
    logs: Option<HashMap<String, Log>>,
    saved: Option<Instant>,
}

static STATE: LazyLock<Mutex<State>> = LazyLock::new(Default::default);

fn state() -> MutexGuard<'static, State> {
    STATE.lock().unwrap_or_else(|e| e.into_inner())
}

pub fn home() -> PathBuf {
    std::env::var_os("USERPROFILE").map(PathBuf::from).unwrap_or_default()
}

fn cache_path() -> PathBuf {
    crate::data_dir().join("agent-usage.json")
}

pub fn snapshot(ctx: &egui::Context) -> Snapshot {
    let mut s = state();
    if !s.busy && s.at.is_none_or(|at| at.elapsed() >= POLL) {
        s.busy = true;
        let ctx = ctx.clone();
        let logs = s.logs.take();
        std::thread::spawn(move || {
            let mut logs = logs.unwrap_or_else(|| crate::store::read_json(&cache_path()));
            let changed = scan(&home(), &mut logs, |done, total| {
                state().snapshot.reading = Some((done, total));
                ctx.request_repaint();
            });
            let snapshot = summarize(&home(), &logs, now_ms());
            let mut s = state();
            let different = s.snapshot.sessions != snapshot.sessions || changed || s.snapshot.reading.is_some() || s.snapshot.updated == 0;
            s.snapshot = snapshot;
            let save = changed && s.saved.is_none_or(|at| at.elapsed() >= SAVE_EVERY);
            if save {
                s.saved = Some(Instant::now());
            }
            drop(s);
            if save {
                if let Err(e) = crate::store::write_json(&cache_path(), &logs) {
                    eprintln!("openray: saving agent usage failed: {e}");
                }
            }
            let mut s = state();
            s.logs = Some(logs);
            s.busy = false;
            s.at = Some(Instant::now());
            drop(s);
            if different {
                ctx.request_repaint();
            }
        });
    }
    s.snapshot.clone()
}

pub fn refresh() {
    state().at = None;
}

fn scan(home: &Path, logs: &mut HashMap<String, Log>, progress: impl Fn(usize, usize)) -> bool {
    let mut files: Vec<(Agent, PathBuf, u64)> = Vec::new();
    for (agent, dir) in [(Agent::Claude, home.join(".claude/projects")), (Agent::Codex, home.join(".codex/sessions"))] {
        let mut found = Vec::new();
        session_logs(&dir, &mut found);
        files.extend(found.into_iter().map(|(_, path)| {
            let len = std::fs::metadata(&path).map_or(0, |m| m.len());
            (agent, path, len)
        }));
    }
    files.retain(|(_, path, len)| logs.get(&*path.to_string_lossy()).is_none_or(|log| log.offset != *len));
    let slow = files.iter().map(|(_, path, len)| len.saturating_sub(logs.get(&*path.to_string_lossy()).map_or(0, |l| l.offset))).sum::<u64>() > 64 << 20;
    let mut changed = false;
    for (i, (agent, path, _)) in files.iter().enumerate() {
        if slow {
            progress(i, files.len());
        }
        let log = logs.entry(path.to_string_lossy().into_owned()).or_default();
        match read_log(*agent, path, log) {
            Ok(new) => changed |= new,
            Err(e) => eprintln!("openray: reading {} failed: {e}", path.display()),
        }
    }
    changed
}

fn agent_of(path: &str) -> Agent {
    if path.contains(".codex") { Agent::Codex } else { Agent::Claude }
}

fn alive(pid: u32) -> bool {
    use windows::Win32::Foundation::{CloseHandle, STILL_ACTIVE};
    use windows::Win32::System::Threading::{GetExitCodeProcess, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION};
    unsafe {
        let Ok(process) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) else { return false };
        let mut code = 0;
        let running = GetExitCodeProcess(process, &mut code).is_ok() && code == STILL_ACTIVE.0 as u32;
        let _ = CloseHandle(process);
        running
    }
}

fn tasks(home: &Path, id: &str) -> Option<(usize, usize)> {
    let entries = std::fs::read_dir(home.join(".claude/tasks").join(id)).ok()?;
    let states: Vec<bool> = entries
        .flatten()
        .filter(|e| e.path().extension().is_some_and(|x| x == "json"))
        .filter_map(|e| serde_json::from_slice::<Value>(&std::fs::read(e.path()).ok()?).ok())
        .filter(|t| t["status"] != "deleted")
        .map(|t| t["status"] == "completed")
        .collect();
    (!states.is_empty()).then(|| (states.iter().filter(|d| **d).count(), states.len()))
}

fn summarize(home: &Path, logs: &HashMap<String, Log>, now: u64) -> Snapshot {
    let mut hours: BTreeMap<(Agent, u64), Tokens> = BTreeMap::new();
    let mut sessions = Vec::new();
    let mut registered: HashMap<String, Value> = HashMap::new();
    for entry in std::fs::read_dir(home.join(".claude/sessions")).into_iter().flatten().flatten() {
        let Some(info) = std::fs::read(entry.path()).ok().filter(|_| entry.path().extension().is_some_and(|x| x == "json")).and_then(|b| serde_json::from_slice::<Value>(&b).ok()) else { continue };
        if let (Some(id), Some(pid)) = (info["sessionId"].as_str(), info["pid"].as_u64()) {
            if alive(pid as u32) {
                registered.insert(id.to_owned(), info.clone());
            }
        }
    }
    let names = codex_names(home);
    for (path, log) in logs {
        let agent = agent_of(path);
        for (hour, tokens) in &log.hours {
            hours.entry((agent, *hour)).or_default().add(tokens);
        }
        let id = if agent == Agent::Codex { log.id.clone() } else { Path::new(path).file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default() };
        let info = registered.remove(&id);
        let live = info.is_some() || (agent == Agent::Codex && log.working && now.saturating_sub(log.seen) < CODEX_LIVE);
        let side = path.contains("subagents") || (agent == Agent::Claude && id.starts_with("agent-"));
        if side || log.turn == 0 || (!live && now.saturating_sub(log.seen) > RECENT) {
            continue;
        }
        let text = |key: &str| info.as_ref().and_then(|i| i[key].as_str()).unwrap_or_default().to_owned();
        let title = [text("name"), log.title.clone(), names.get(&id).cloned().unwrap_or_default()].into_iter().find(|t| !t.is_empty());
        let mut session = Session {
            agent,
            pid: info.as_ref().and_then(|i| i["pid"].as_u64()).map(|p| p as u32),
            title: String::new(),
            cwd: log.cwd.clone(),
            model: log.model.clone(),
            action: log.action.clone(),
            working: live && info.as_ref().map_or(log.working, |i| i["status"] == "busy"),
            live,
            tokens: log.total(),
            context: log.context,
            window: log.window,
            speed: log.speed,
            started: info.as_ref().and_then(|i| i["startedAt"].as_u64()).unwrap_or(log.started),
            turn: log.turn,
            seen: log.seen,
            ticks: log.ticks.clone(),
            tasks: if live && agent == Agent::Claude { tasks(home, &id) } else { None },
            id,
        };
        session.title = title.unwrap_or_else(|| session.project().to_owned());
        sessions.push(session);
    }
    sessions.sort_by_key(|s| (!s.live, !s.working, std::cmp::Reverse(s.seen)));
    let live = sessions.iter().filter(|s| s.live).count();
    sessions.truncate(live + COMPLETED);
    Snapshot { sessions, hours, updated: now, reading: None }
}

fn codex_names(home: &Path) -> HashMap<String, String> {
    let text = std::fs::read_to_string(home.join(".codex/session_index.jsonl")).unwrap_or_default();
    text.lines().filter_map(|l| serde_json::from_str::<Value>(l).ok()).filter_map(|v| Some((v["id"].as_str()?.to_owned(), v["thread_name"].as_str()?.to_owned()))).collect()
}

pub fn model_name(model: &str) -> String {
    let Some(rest) = model.strip_prefix("claude-") else { return model.to_owned() };
    let parts: Vec<&str> = rest.split('-').filter(|p| p.len() < 8).collect();
    let (words, numbers): (Vec<&str>, Vec<&str>) = parts.into_iter().partition(|p| p.chars().any(char::is_alphabetic));
    let name: String = words.iter().map(|w| w[..1].to_uppercase() + &w[1..]).collect::<Vec<_>>().join(" ");
    format!("{name} {}", numbers.join(".")).trim().to_owned()
}

fn parents() -> HashMap<u32, u32> {
    use windows::Win32::Foundation::CloseHandle;
    use windows::Win32::System::Diagnostics::ToolHelp::{CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W, TH32CS_SNAPPROCESS};
    let mut found = HashMap::new();
    unsafe {
        let Ok(snapshot) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) else { return found };
        let mut entry = PROCESSENTRY32W { dwSize: std::mem::size_of::<PROCESSENTRY32W>() as u32, ..Default::default() };
        let mut more = Process32FirstW(snapshot, &mut entry).is_ok();
        while more {
            found.insert(entry.th32ProcessID, entry.th32ParentProcessID);
            more = Process32NextW(snapshot, &mut entry).is_ok();
        }
        let _ = CloseHandle(snapshot);
    }
    found
}

fn window_of(pid: u32) -> Option<windows::Win32::Foundation::HWND> {
    let (parents, windows) = (parents(), crate::system_actions::app_windows());
    let mut at = pid;
    for _ in 0..12 {
        if let Some(hwnd) = windows.iter().find(|w| crate::system_actions::process_of(**w) == at) {
            return Some(*hwnd);
        }
        at = *parents.get(&at).filter(|p| **p != 0)?;
    }
    None
}

pub fn open_session(session: &Session) -> Result<(), String> {
    use std::os::windows::process::CommandExt;
    use windows::Win32::UI::WindowsAndMessaging::{IsIconic, SetForegroundWindow, ShowWindow, SW_RESTORE};
    if let Some(hwnd) = session.pid.and_then(window_of) {
        unsafe {
            if IsIconic(hwnd).as_bool() {
                let _ = ShowWindow(hwnd, SW_RESTORE);
            }
            let _ = SetForegroundWindow(hwnd);
        }
        return Ok(());
    }
    if session.live {
        return Err("The window of this session was not found".into());
    }
    if session.id.is_empty() || !session.id.chars().all(|c| c.is_ascii_hexdigit() || c == '-') {
        return Err("This session can't be resumed".into());
    }
    let command = match session.agent {
        Agent::Claude => format!("claude --resume {}", session.id),
        Agent::Codex => format!("codex resume {}", session.id),
    };
    const CREATE_NEW_CONSOLE: u32 = 0x10;
    std::process::Command::new("cmd.exe").args(["/k", &command]).current_dir(&session.cwd).creation_flags(CREATE_NEW_CONSOLE).spawn().map(|_| ()).map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn write(path: &Path, rows: &[Value]) {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, rows.iter().map(|r| format!("{r}\n")).collect::<String>()).unwrap();
    }

    fn claude_row(id: &str, minute: u32, output: u64, stop: &str) -> Value {
        json!({ "type": "assistant", "timestamp": format!("2026-12-23T10:{minute:02}:00.000Z"), "cwd": "D:\\work\\site", "message": { "id": id, "model": "claude-opus-5-6", "stop_reason": stop,
            "content": [{ "type": "tool_use", "name": "Bash", "input": { "command": "npm test", "description": "Run npm test" } }],
            "usage": { "input_tokens": 2, "cache_creation_input_tokens": 98, "cache_read_input_tokens": 1000, "output_tokens": output } } })
    }

    #[test]
    fn a_message_split_over_rows_counts_once_and_logs_are_read_from_where_they_stopped() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(".claude/projects/site/abc.jsonl");
        let ask = json!({ "type": "user", "timestamp": "2026-12-23T10:00:00.000Z", "message": { "content": "go" } });
        let mut rows = vec![ask, claude_row("m1", 1, 50, "tool_use"), claude_row("m1", 1, 50, "tool_use"), claude_row("m2", 2, 10, "tool_use")];
        write(&path, &rows);
        let mut logs = HashMap::new();
        assert!(scan(dir.path(), &mut logs, |_, _| {}));
        assert!(!scan(dir.path(), &mut logs, |_, _| {}));
        rows.push(claude_row("m3", 3, 40, "end_turn"));
        rows.push(json!({ "type": "cost-state", "totalCostUSD": 1.5 }));
        write(&path, &rows);
        assert!(scan(dir.path(), &mut logs, |_, _| {}));
        let snapshot = summarize(dir.path(), &logs, iso_ms("2026-12-23T10:05:00").unwrap());
        let session = &snapshot.sessions[0];
        assert_eq!(session.tokens, Tokens { input: 300, output: 100, cache: 3000, cost: 1.5 });
        assert_eq!((session.title.as_str(), session.action.as_str(), session.context, session.live), ("site", "Run npm test", 1100, false));
        assert_eq!(snapshot.sum(Agent::Claude, 0, u64::MAX / 2).total(), 400);
    }

    #[test]
    fn codex_totals_are_turned_into_steps() {
        let count = |input: u64, output: u64| {
            json!({ "timestamp": "2026-12-23T10:01:00.000Z", "type": "event_msg", "payload": { "type": "token_count", "info": {
                "total_token_usage": { "input_tokens": input, "cached_input_tokens": 100, "output_tokens": output },
                "last_token_usage": { "input_tokens": 200, "cached_input_tokens": 100, "output_tokens": 5 }, "model_context_window": 1000 } } })
        };
        let mut log = Log::default();
        log.codex(&json!({ "timestamp": "2026-12-23T10:00:00.000Z", "type": "session_meta", "payload": { "id": "ab-1", "cwd": "D:\\x" } }));
        [count(300, 10), count(300, 10), count(500, 30)].iter().for_each(|r| log.codex(r));
        assert_eq!(log.total(), Tokens { input: 400, output: 30, cache: 100, cost: 0.0 });
        assert_eq!((log.context, log.window, log.id.as_str()), (200, 1000, "ab-1"));
    }

    #[test]
    fn model_ids_become_names() {
        assert_eq!([model_name("claude-opus-5-6"), model_name("claude-haiku-5-5-20260101"), model_name("gpt-5.6")], ["Opus 5.6", "Haiku 5.5", "gpt-5.6"]);
    }

    #[test]
    #[ignore = "reads this machine's logs"]
    fn reads_live_logs() {
        let mut logs = HashMap::new();
        let start = Instant::now();
        scan(&home(), &mut logs, |_, _| {});
        println!("{} logs in {:?}, {} KB cache", logs.len(), start.elapsed(), serde_json::to_vec(&logs).unwrap().len() / 1024);
        let start = Instant::now();
        scan(&home(), &mut logs, |_, _| {});
        println!("again {:?}", start.elapsed());
        let now = now_ms();
        let snapshot = summarize(&home(), &logs, now);
        for agent in Agent::ALL {
            println!("{agent:?} today {:?} month {:?}", snapshot.sum(agent, now - 24 * HOUR, now), snapshot.sum(agent, now - 720 * HOUR, now));
        }
        for s in &snapshot.sessions {
            println!("{:?} {} live {} working {} {} ctx {} {:.0} t/s {:?} turn {}s", s.agent, s.title, s.live, s.working, s.model, s.context, s.speed, s.tasks, (now - s.turn) / 1000);
        }
    }
}
