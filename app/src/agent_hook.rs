use serde_json::{json, Value};
use std::io::{Read, Write};
use std::os::windows::io::{AsRawHandle, FromRawHandle};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{channel, RecvTimeoutError, Sender};
use std::sync::{Mutex, Once};
use std::time::Duration;
use windows::Win32::Foundation::HANDLE;
use windows::Win32::Storage::FileSystem::PIPE_ACCESS_DUPLEX;
use windows::Win32::System::Pipes::{ConnectNamedPipe, CreateNamedPipeW, PeekNamedPipe, PIPE_READMODE_BYTE, PIPE_REJECT_REMOTE_CLIENTS, PIPE_TYPE_BYTE, PIPE_UNLIMITED_INSTANCES, PIPE_WAIT};

pub const ARG: &str = "--agent-hook";
const PIPE: &str = r"\\.\pipe\dev.openray.app.agents";
const LIMIT: u64 = 4 * 1024 * 1024;
const TIMEOUT_S: u64 = 600;
const ALIVE: Duration = Duration::from_millis(300);
const NEEDS_ANSWERS: [&str; 2] = ["AskUserQuestion", "ExitPlanMode"];

pub struct Request {
    pub id: u64,
    pub tool: String,
    pub detail: String,
    pub project: String,
    answer: Sender<bool>,
}

static REQUESTS: Mutex<Vec<Request>> = Mutex::new(Vec::new());
static NEXT: AtomicU64 = AtomicU64::new(1);

fn requests() -> std::sync::MutexGuard<'static, Vec<Request>> {
    REQUESTS.lock().unwrap_or_else(|e| e.into_inner())
}

fn decision(allow: bool) -> Value {
    let decision = if allow { json!({ "behavior": "allow" }) } else { json!({ "behavior": "deny", "message": "Denied by the user in Openray" }) };
    json!({ "hookSpecificOutput": { "hookEventName": "PermissionRequest", "decision": decision } })
}

pub fn run() {
    let mut input = Vec::new();
    if std::io::stdin().take(LIMIT).read_to_end(&mut input).is_err() {
        return;
    }
    let tool = serde_json::from_slice::<Value>(&input).ok().and_then(|v| v["tool_name"].as_str().map(str::to_owned));
    if tool.is_none_or(|t| NEEDS_ANSWERS.contains(&t.as_str())) {
        return;
    }
    let Ok(mut pipe) = std::fs::OpenOptions::new().read(true).write(true).open(PIPE) else { return };
    let mut answer = [0u8; 1];
    if pipe.write_all(&(input.len() as u32).to_le_bytes()).and_then(|_| pipe.write_all(&input)).and_then(|_| pipe.read_exact(&mut answer)).is_ok() {
        println!("{}", decision(answer[0] == 1));
    }
}

fn describe(request: &Value) -> (String, String) {
    let input = &request["tool_input"];
    let text = |key: &str| input[key].as_str().map(str::to_owned);
    let detail = text("command").or_else(|| text("file_path")).or_else(|| text("notebook_path")).or_else(|| text("url")).unwrap_or_else(|| input.to_string());
    (request["tool_name"].as_str().unwrap_or_default().to_owned(), detail)
}

fn serve(mut pipe: std::fs::File, ctx: &egui::Context) -> std::io::Result<()> {
    let mut size = [0u8; 4];
    pipe.read_exact(&mut size)?;
    let size = u64::from(u32::from_le_bytes(size));
    if size > LIMIT {
        return Ok(());
    }
    let mut body = vec![0; size as usize];
    pipe.read_exact(&mut body)?;
    let Ok(request) = serde_json::from_slice::<Value>(&body) else { return Ok(()) };
    let (tool, detail) = describe(&request);
    let project = request["cwd"].as_str().unwrap_or_default().rsplit(['/', '\\']).next().unwrap_or_default().to_owned();
    let (answer, answers) = channel();
    let id = NEXT.fetch_add(1, Ordering::SeqCst);
    requests().push(Request { id, tool, detail, project, answer });
    ctx.request_repaint();
    let result = loop {
        match answers.recv_timeout(ALIVE) {
            Ok(allow) => break pipe.write_all(&[u8::from(allow)]),
            Err(RecvTimeoutError::Disconnected) => break Ok(()),
            Err(RecvTimeoutError::Timeout) if unsafe { PeekNamedPipe(HANDLE(pipe.as_raw_handle()), None, 0, None, None, None) }.is_err() => break Ok(()),
            Err(RecvTimeoutError::Timeout) => {}
        }
    };
    requests().retain(|r| r.id != id);
    ctx.request_repaint();
    result
}

pub fn listen(ctx: &egui::Context) {
    static STARTED: Once = Once::new();
    let ctx = ctx.clone();
    STARTED.call_once(move || {
        std::thread::spawn(move || loop {
            let name: Vec<u16> = PIPE.encode_utf16().chain([0]).collect();
            let handle = unsafe { CreateNamedPipeW(windows::core::PCWSTR(name.as_ptr()), PIPE_ACCESS_DUPLEX, PIPE_TYPE_BYTE | PIPE_READMODE_BYTE | PIPE_WAIT | PIPE_REJECT_REMOTE_CLIENTS, PIPE_UNLIMITED_INSTANCES, 4096, 65536, 0, None) };
            if handle.is_invalid() {
                eprintln!("openray: agent pipe failed: {}", windows::core::Error::from_win32());
                return;
            }
            let pipe = unsafe { std::fs::File::from_raw_handle(handle.0) };
            let connected = unsafe { ConnectNamedPipe(handle, None) };
            if connected.is_err_and(|e| e.code() != windows::Win32::Foundation::ERROR_PIPE_CONNECTED.to_hresult()) {
                continue;
            }
            let ctx = ctx.clone();
            std::thread::spawn(move || {
                if let Err(e) = serve(pipe, &ctx) {
                    eprintln!("openray: agent request failed: {e}");
                }
            });
        });
    });
}

pub fn first<T>(read: impl FnOnce(&Request, usize) -> T) -> Option<T> {
    let all = requests();
    all.first().map(|r| read(r, all.len()))
}

pub fn answer(id: u64, allow: bool) {
    let mut all = requests();
    if let Some(i) = all.iter().position(|r| r.id == id) {
        let _ = all.remove(i).answer.send(allow);
    }
}

fn settings_path() -> PathBuf {
    crate::agents::home().join(".claude").join("settings.json")
}

fn is_ours(hook: &Value) -> bool {
    hook["command"].as_str().is_some_and(|c| c.contains(ARG) && c.to_lowercase().contains("openray"))
}

fn has_hook(settings: &Value) -> bool {
    settings["hooks"]["PermissionRequest"].as_array().is_some_and(|groups| groups.iter().any(|g| g["hooks"].as_array().is_some_and(|h| h.iter().any(is_ours))))
}

fn with_hook(mut settings: Value, exe: Option<&str>) -> Result<Value, String> {
    let root = settings.as_object_mut().ok_or("settings.json is not an object")?;
    let hooks = root.entry("hooks").or_insert_with(|| json!({})).as_object_mut().ok_or("hooks is not an object")?;
    let groups = hooks.entry("PermissionRequest").or_insert_with(|| json!([])).as_array_mut().ok_or("PermissionRequest is not a list")?;
    for group in groups.iter_mut() {
        if let Some(list) = group["hooks"].as_array_mut() {
            list.retain(|h| !is_ours(h));
        }
    }
    groups.retain(|g| g["hooks"].as_array().is_none_or(|h| !h.is_empty()));
    if let Some(exe) = exe {
        groups.push(json!({ "matcher": "*", "hooks": [{ "type": "command", "command": format!("\"{}\" {ARG}", exe.replace('\\', "/")), "timeout": TIMEOUT_S }] }));
    }
    if groups.is_empty() {
        hooks.remove("PermissionRequest");
    }
    if hooks.is_empty() {
        root.remove("hooks");
    }
    Ok(settings)
}

pub fn installed() -> bool {
    std::fs::read(settings_path()).ok().and_then(|b| serde_json::from_slice(&b).ok()).is_some_and(|s| has_hook(&s))
}

fn change(path: &Path, exe: Option<&str>) -> Result<(), String> {
    let settings = match std::fs::read_to_string(path) {
        Ok(text) => {
            let parsed = serde_json::from_str(&text).map_err(|e| format!("Claude's settings.json can't be read: {e}"))?;
            std::fs::copy(path, path.with_extension("json.openray.bak")).map_err(|e| e.to_string())?;
            parsed
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => json!({}),
        Err(e) => return Err(e.to_string()),
    };
    crate::store::write_json(path, &with_hook(settings, exe)?).map_err(|e| e.to_string())
}

pub fn install(on: bool) -> Result<(), String> {
    let path = settings_path();
    if !path.parent().is_some_and(Path::is_dir) {
        return Err("Claude Code was not found on this computer".into());
    }
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    change(&path, on.then(|| exe.to_string_lossy().into_owned()).as_deref())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_hook_is_added_once_and_removed_without_touching_others() {
        let before = json!({ "theme": "dark", "hooks": { "Stop": [], "PermissionRequest": [{ "matcher": "*", "hooks": [{ "type": "command", "command": "other.cmd" }] }] } });
        let on = with_hook(with_hook(before.clone(), Some("C:\\a b\\openray.exe")).unwrap(), Some("C:\\a b\\openray.exe")).unwrap();
        assert!(has_hook(&on) && !has_hook(&before));
        assert_eq!(on["hooks"]["PermissionRequest"].as_array().unwrap().len(), 2);
        assert_eq!(on["hooks"]["PermissionRequest"][1]["hooks"][0]["command"], "\"C:/a b/openray.exe\" --agent-hook");
        assert_eq!(with_hook(on, None).unwrap(), before);
        assert_eq!(with_hook(with_hook(json!({}), Some("openray.exe")).unwrap(), None).unwrap(), json!({}));
        assert!(with_hook(json!({ "hooks": 3 }), None).is_err());
    }

    #[test]
    fn broken_settings_are_left_alone() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.json");
        std::fs::write(&path, "{ not json").unwrap();
        assert!(change(&path, Some("openray.exe")).is_err());
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "{ not json");
    }

    #[test]
    fn requests_show_the_whole_command() {
        let request = |tool: &str, input: Value| describe(&json!({ "tool_name": tool, "tool_input": input })).1;
        assert_eq!(request("Bash", json!({ "command": "npm run deploy", "description": "Deploy" })), "npm run deploy");
        assert_eq!(request("mcp__x__y", json!({ "a": 1 })), "{\"a\":1}");
    }
}
