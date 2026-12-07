mod history;
mod pty;

use pty::{Event, Pty};
use std::cell::RefCell;
use std::env;
use std::ffi::{CStr, CString};
use std::fmt::Write as _;
use std::os::raw::c_char;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{
    atomic::{AtomicBool, Ordering},
    mpsc,
};
use std::thread;

extern "C" {
    fn ui_run();
    fn ui_eval(script: *const c_char);
    fn ui_wake();
    fn ui_quit();
    fn ui_remember(folder: *const c_char);
    fn ui_choose_folder(folder: *const c_char);
}

type Recent = (String, String, Option<String>);
struct Session {
    id: u32,
    title: String,
    folder: PathBuf,
    saved_id: Option<String>,
    pty: Pty,
    finished: bool,
    inflight: bool,
}
#[derive(Default)]
struct Workspace {
    sessions: Vec<Session>,
    selected: Option<u32>,
    next_id: u32,
    last_folder: Option<PathBuf>,
    recents: Vec<Recent>,
    loading: Option<mpsc::Receiver<Vec<Recent>>>,
    ready: bool,
}
thread_local! { static APP: RefCell<Workspace> = RefCell::default(); }
static WAKE_PENDING: AtomicBool = AtomicBool::new(false);
fn wake() {
    if !WAKE_PENDING.swap(true, Ordering::AcqRel) {
        unsafe {
            ui_wake();
        }
    }
}
fn json(text: &str) -> String {
    let mut result = String::from("\"");
    for c in text.chars() {
        match c {
            '"' | '\\' => {
                result.push('\\');
                result.push(c);
            }
            '\u{0}'..='\u{1f}' | '\u{2028}' | '\u{2029}' => {
                write!(result, "\\u{:04x}", c as u32).unwrap();
            }
            _ => result.push(c),
        }
    }
    result.push('"');
    result
}
fn base64(bytes: &[u8]) -> String {
    const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity((bytes.len() + 2) / 3 * 4);
    for chunk in bytes.chunks(3) {
        let bits = u32::from_be_bytes([
            0,
            chunk[0],
            *chunk.get(1).unwrap_or(&0),
            *chunk.get(2).unwrap_or(&0),
        ]);
        for i in 0..4 {
            out.push(if i > chunk.len() {
                '='
            } else {
                ALPHABET[((bits >> (18 - 6 * i)) & 63) as usize] as char
            });
        }
    }
    out
}
fn js(call: &str) {
    let script = CString::new(format!("window.codexUI.{call}")).unwrap();
    unsafe { ui_eval(script.as_ptr()) };
}
fn notice(msg: &str) {
    js(&format!("notice({})", json(msg)));
}
fn codex(folder: &Path) -> Result<Command, String> {
    let mut dirs: Vec<PathBuf> = env::split_paths(&env::var_os("PATH").unwrap_or_default())
        .filter(|p| p.is_absolute())
        .collect();
    if let Some(home) = env::var_os("HOME") {
        dirs.push(PathBuf::from(home).join(".local/bin"));
    }
    dirs.extend(
        [
            "/opt/homebrew/bin",
            "/usr/local/bin",
            "/usr/bin",
            "/bin",
            "/usr/sbin",
            "/sbin",
        ]
        .map(PathBuf::from),
    );
    let exe = dirs
        .iter()
        .map(|d| d.join("codex"))
        .find(|p| {
            p.metadata().map_or(false, |m| {
                m.is_file() && m.permissions().mode() & 0o111 != 0
            })
        })
        .ok_or("Couldn’t find the Codex CLI in PATH, ~/.local/bin or Homebrew.")?;
    let mut cmd = Command::new(exe);
    cmd.current_dir(folder)
        .env("PWD", folder)
        .env("TERM", "xterm-256color")
        .env("COLORTERM", "truecolor")
        .env(
            "LANG",
            env::var("LANG").unwrap_or_else(|_| "en_US.UTF-8".into()),
        )
        .env("PATH", env::join_paths(dirs).map_err(|e| e.to_string())?);
    Ok(cmd)
}
impl Workspace {
    fn folder(&self) -> Option<PathBuf> {
        self.sessions
            .iter()
            .find(|s| Some(s.id) == self.selected)
            .map(|s| &s.folder)
            .or(self.last_folder.as_ref())
            .filter(|p| p.is_dir())
            .cloned()
    }
    fn pick(&self) {
        let path = self.folder().unwrap_or_default();
        let folder = CString::new(path.to_string_lossy().as_bytes()).unwrap();
        unsafe {
            ui_choose_folder(folder.as_ptr());
        }
    }
    fn tabs(&self) {
        let tabs: Vec<_> = self
            .sessions
            .iter()
            .map(|s| {
                format!(
                    "{{id:{},title:{},finished:{}}}",
                    s.id,
                    json(&s.title),
                    s.finished
                )
            })
            .collect();
        js(&format!(
            "sessions([{}],{})",
            tabs.join(","),
            self.selected
                .map(|id| id.to_string())
                .unwrap_or("null".into())
        ));
    }
    fn refresh(&mut self) {
        if self.loading.is_some() {
            return;
        }
        let (tx, rx) = mpsc::channel();
        self.loading = Some(rx);
        thread::spawn(move || {
            let _ = tx.send(history::recent());
            wake();
        });
    }
    fn open(&mut self, folder: PathBuf, saved: Option<Recent>, picker: bool) {
        if let Some((id, _, _)) = &saved {
            if let Some(existing) = self
                .sessions
                .iter()
                .find(|s| !s.finished && s.saved_id.as_ref() == Some(id))
            {
                self.selected = Some(existing.id);
                self.tabs();
                return;
            }
        }
        let mut cmd = match codex(&folder) {
            Ok(c) => c,
            Err(e) => {
                notice(&e);
                return;
            }
        };
        let project = folder
            .file_name()
            .unwrap_or(folder.as_os_str())
            .to_string_lossy();
        let id = self.next_id + 1;
        let (title, saved_id) = if let Some((key, title, _)) = saved {
            cmd.args(["resume", &key]);
            (title, Some(key))
        } else if picker {
            cmd.args(["resume", "--all"]);
            ("Session history".into(), None)
        } else {
            (format!("{project} · {id}"), None)
        };
        match Pty::spawn(cmd, 90, 28, wake) {
            Ok(pty) => {
                self.next_id = id;
                if !picker {
                    let path = CString::new(folder.to_string_lossy().as_bytes()).unwrap();
                    unsafe {
                        ui_remember(path.as_ptr());
                    }
                    self.last_folder = Some(folder.clone());
                }
                self.sessions.push(Session {
                    id,
                    title,
                    folder,
                    saved_id,
                    pty,
                    inflight: false,
                    finished: false,
                });
                self.selected = Some(id);
                self.tabs();
            }
            Err(e) => notice(&format!("Couldn’t start a Codex session: {e}")),
        }
    }
    fn close(&mut self, id: u32, confirmed: bool) {
        if let Some(i) = self.sessions.iter().position(|s| s.id == id) {
            if !self.sessions[i].finished && !confirmed {
                js(&format!("confirmClose({id})"));
                return;
            }
            self.sessions.remove(i);
            if self.selected == Some(id) {
                self.selected = self
                    .sessions
                    .get(i)
                    .or_else(|| self.sessions.last())
                    .map(|s| s.id);
            }
            self.tabs();
            self.refresh();
        }
    }
    fn drain(&mut self) {
        if !self.ready {
            return;
        }
        if let Some(Ok(rows)) = self.loading.as_ref().map(|r| r.try_recv()) {
            self.loading = None;
            let titles: Vec<_> = rows
                .iter()
                .map(|(id, t, _)| format!("{{id:{},title:{}}}", json(id), json(t)))
                .collect();
            js(&format!("recents([{}])", titles.join(",")));
            self.recents = rows;
        }
        let mut changed = false;
        for s in &mut self.sessions {
            if s.inflight || s.finished {
                continue;
            }
            let mut out = Vec::new();
            while out.len() < 65536 {
                match s.pty.try_recv() {
                    Ok(Event::Output(bytes)) => out.extend(bytes),
                    Ok(Event::Exit(code)) => {
                        let status = code
                            .map(|n| format!("exit {n}"))
                            .unwrap_or("interrupted".into());
                        out.extend(format!("\r\n[Session finished · {status}]\r\n").bytes());
                        s.finished = true;
                        changed = true;
                        break;
                    }
                    Err(_) => break,
                }
            }
            if !out.is_empty() {
                s.inflight = true;
                js(&format!("output({},'{}')", s.id, base64(&out)));
            }
        }
        if changed {
            self.tabs();
            self.refresh();
        }
    }
    fn handle(&mut self, action: &str, key: &str, data: &str, cols: i32, rows: i32) {
        let target = key.parse::<u32>().ok().or(self.selected);
        if action != "ready" && !self.ready {
            return;
        }
        match action {
            "ready" => {
                let first = !self.ready;
                self.ready = true;
                for s in &mut self.sessions {
                    s.inflight = false;
                }
                self.tabs();
                self.refresh();
                if first && Path::new(data).is_dir() {
                    self.open(PathBuf::from(data), None, false);
                }
                wake();
            }
            "activate" => self.refresh(),
            "new" => {
                if let Some(dir) = self.folder() {
                    self.open(dir, None, false)
                } else {
                    self.pick()
                }
            }
            "project" => self.pick(),
            "folder" if Path::new(data).is_dir() => self.open(PathBuf::from(data), None, false),
            "history" => {
                self.refresh();
                self.open(self.folder().unwrap_or_else(home), None, true);
            }
            "recent" => {
                if let Some(row) = self.recents.iter().find(|r| r.0 == key).cloned() {
                    let folder = row
                        .2
                        .as_ref()
                        .map(PathBuf::from)
                        .filter(|p| p.is_dir())
                        .or_else(|| self.folder())
                        .unwrap_or_else(home);
                    self.open(folder, Some(row), false)
                }
            }
            "select" if self.sessions.iter().any(|s| Some(s.id) == target) => {
                self.selected = target;
                self.tabs();
            }
            "next" | "previous" => {
                if let Some(i) = self
                    .sessions
                    .iter()
                    .position(|s| Some(s.id) == self.selected)
                {
                    let n = self.sessions.len();
                    let j = if action == "next" {
                        (i + 1) % n
                    } else {
                        (i + n - 1) % n
                    };
                    self.selected = Some(self.sessions[j].id);
                    self.tabs();
                }
            }
            "close" | "confirmedClose" => {
                if let Some(id) = target {
                    self.close(id, action == "confirmedClose");
                }
            }
            "confirmedQuit" => unsafe {
                ui_quit();
            },
            "resize" => {
                if let Some(s) = self.sessions.iter().find(|s| Some(s.id) == target) {
                    let _ = s
                        .pty
                        .resize(cols.clamp(2, 1000) as u16, rows.clamp(1, 500) as u16);
                }
            }
            "drained" => {
                if let Some(s) = self.sessions.iter_mut().find(|s| Some(s.id) == target) {
                    s.inflight = false;
                    wake();
                }
            }
            _ => {}
        }
    }
}
fn home() -> PathBuf {
    env::var_os("HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("/"))
}
#[no_mangle]
extern "C" fn app_event(
    action: *const c_char,
    key: *const c_char,
    data: *const c_char,
    cols: i32,
    rows: i32,
) {
    unsafe {
        APP.with(|a| {
            a.borrow_mut().handle(
                &CStr::from_ptr(action).to_string_lossy(),
                &CStr::from_ptr(key).to_string_lossy(),
                &CStr::from_ptr(data).to_string_lossy(),
                cols,
                rows,
            )
        });
    }
}
#[no_mangle]
extern "C" fn app_input(id: i32, ptr: *const u8, len: usize) {
    if ptr.is_null() || len == 0 {
        return;
    }
    APP.with(|a| {
        if let Some(s) = a
            .borrow()
            .sessions
            .iter()
            .find(|s| s.id == id as u32 && !s.finished)
        {
            if let Err(e) = s.pty.write(unsafe { std::slice::from_raw_parts(ptr, len) }) {
                notice(&e.to_string());
            }
        }
    });
}
#[no_mangle]
extern "C" fn app_drain() {
    WAKE_PENDING.store(false, Ordering::Release);
    APP.with(|a| a.borrow_mut().drain());
}
#[no_mangle]
extern "C" fn app_may_quit() -> bool {
    APP.with(|a| {
        let done = a.borrow().sessions.iter().all(|s| s.finished);
        if !done {
            js("confirmQuit()");
        }
        done
    })
}
#[no_mangle]
extern "C" fn app_shutdown() {
    APP.with(|a| a.borrow_mut().sessions.clear());
}
fn main() {
    unsafe { ui_run() };
}
