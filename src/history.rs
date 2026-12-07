//! Recently used interactive conversations from Codex's local metadata index.
//! If the index is absent, busy, or incompatible, the CLI history picker still works.

use std::{
    env,
    ffi::{CStr, CString},
    fs,
    os::{
        raw::{c_char, c_int, c_uchar, c_void},
        unix::ffi::OsStrExt,
    },
    path::{Path, PathBuf},
    ptr,
};

#[link(name = "sqlite3")]
extern "C" {
    fn sqlite3_open_v2(
        path: *const c_char,
        db: *mut *mut c_void,
        flags: c_int,
        vfs: *const c_char,
    ) -> c_int;
    fn sqlite3_close(db: *mut c_void) -> c_int;
    fn sqlite3_prepare_v2(
        db: *mut c_void,
        sql: *const c_char,
        bytes: c_int,
        stmt: *mut *mut c_void,
        tail: *mut *const c_char,
    ) -> c_int;
    fn sqlite3_step(stmt: *mut c_void) -> c_int;
    fn sqlite3_column_text(stmt: *mut c_void, column: c_int) -> *const c_uchar;
    fn sqlite3_finalize(stmt: *mut c_void) -> c_int;
}

struct Database(*mut c_void);
impl Drop for Database {
    fn drop(&mut self) {
        unsafe {
            sqlite3_close(self.0);
        }
    }
}

struct Statement(*mut c_void);
impl Drop for Statement {
    fn drop(&mut self) {
        unsafe {
            sqlite3_finalize(self.0);
        }
    }
}
impl Statement {
    fn text(&self, column: c_int) -> String {
        // Copy while this row is current. SQLite owns the nul-terminated result.
        let ptr = unsafe { sqlite3_column_text(self.0, column) };
        if ptr.is_null() {
            return String::new();
        }
        unsafe { CStr::from_ptr(ptr.cast()) }
            .to_string_lossy()
            .into_owned()
    }
}

pub fn recent() -> Vec<(String, String, Option<String>)> {
    let directory = ["CODEX_SQLITE_HOME", "CODEX_HOME"]
        .iter()
        .find_map(|name| {
            env::var_os(name)
                .filter(|v| !v.is_empty())
                .map(PathBuf::from)
        })
        .or_else(|| env::var_os("HOME").map(|v| PathBuf::from(v).join(".codex")));
    let Some(directory) = directory else {
        return Vec::new();
    };
    let Ok(items) = fs::read_dir(directory) else {
        return Vec::new();
    };
    let latest = items
        .flatten()
        .filter_map(|item| {
            let name = item.file_name();
            let version: u32 = name
                .to_str()?
                .strip_prefix("state_")?
                .strip_suffix(".sqlite")?
                .parse()
                .ok()?;
            Some((version, item.path()))
        })
        .max_by_key(|(version, _)| *version);
    latest
        .map(|(_, path)| read_index(&path))
        .unwrap_or_default()
}

fn read_index(path: &Path) -> Vec<(String, String, Option<String>)> {
    let wal = path.with_extension("sqlite-wal");
    let journal = path.with_extension("sqlite-journal");
    let active_writer = || wal.exists() || journal.exists();
    let Ok(plain) = CString::new(path.as_os_str().as_bytes()) else {
        return Vec::new();
    };
    if !active_writer() {
        // Apple's read-only SQLite cannot open an idle WAL database with no sidecars.
        // An immutable snapshot avoids creating them. Retry with locking if a writer
        // appears or checkpoints while the snapshot is open.
        let modified = || fs::metadata(path).and_then(|meta| meta.modified()).ok();
        let before = modified();
        let mut uri = String::from("file:");
        for &b in path.as_os_str().as_bytes() {
            if b.is_ascii_alphanumeric() || b"/_-.".contains(&b) {
                uri.push(char::from(b));
            } else {
                use std::fmt::Write;
                let _ = write!(uri, "%{b:02X}");
            }
        }
        uri.push_str("?immutable=1");
        if let Ok(uri) = CString::new(uri) {
            const SQLITE_OPEN_URI: c_int = 0x40;
            let rows = query_index(&uri, SQLITE_OPEN_URI);
            if before.is_some() && before == modified() && !active_writer() {
                return rows;
            }
        }
    }
    query_index(&plain, 0)
}

fn query_index(path: &CStr, extra_flags: c_int) -> Vec<(String, String, Option<String>)> {
    let mut raw = ptr::null_mut();
    const SQLITE_OPEN_READONLY: c_int = 1;
    let rc = unsafe {
        sqlite3_open_v2(
            path.as_ptr(),
            &mut raw,
            SQLITE_OPEN_READONLY | extra_flags,
            ptr::null(),
        )
    };
    let db = Database(raw);
    if rc != 0 {
        return Vec::new();
    }

    // The first predicate mirrors the CLI's indexed set of visible interactive threads.
    // The second query handles older schemas whose usable rows lack preview/name columns.
    let statements: [&[u8]; 2] = [
        b"SELECT id, substr(coalesce(nullif(trim(name), ''), nullif(trim(title), ''), preview), 1, 200),
                 cwd, rollout_path FROM threads
          WHERE archived = 0 AND preview <> '' AND attached_thread_parent_id IS NULL
            AND source IN ('cli', 'vscode', '{\"custom\":\"atlas\"}', '{\"custom\":\"chatgpt\"}')
          ORDER BY recency_at_ms DESC, id DESC LIMIT 96\0",
        b"SELECT id, substr(title, 1, 200), cwd, rollout_path FROM threads
          WHERE archived = 0 AND trim(title) <> '' AND source IN ('cli', 'vscode')
            AND (has_user_event = 1 OR first_user_message <> '')
          ORDER BY updated_at DESC, id DESC LIMIT 96\0",
    ];
    let mut result = Vec::new();
    for sql in statements {
        let mut raw_stmt = ptr::null_mut();
        if unsafe {
            sqlite3_prepare_v2(
                db.0,
                sql.as_ptr().cast(),
                -1,
                &mut raw_stmt,
                ptr::null_mut(),
            )
        } != 0
        {
            continue;
        }
        let stmt = Statement(raw_stmt);
        const SQLITE_ROW: c_int = 100;
        while result.len() < 12 && unsafe { sqlite3_step(stmt.0) } == SQLITE_ROW {
            let id = stmt.text(0);
            let valid_id = id.len() == 36
                && id.bytes().enumerate().all(|(i, b)| {
                    if matches!(i, 8 | 13 | 18 | 23) {
                        b == b'-'
                    } else {
                        b.is_ascii_hexdigit()
                    }
                });
            if !valid_id || !fs::metadata(stmt.text(3)).is_ok_and(|f| f.is_file() && f.len() > 0) {
                continue;
            }
            let title: String = stmt
                .text(1)
                .chars()
                .filter(|c| !c.is_control() || c.is_whitespace())
                .filter(|c| !matches!(c, '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}'))
                .collect();
            let title = title.split_whitespace().collect::<Vec<_>>().join(" ");
            if title.is_empty() {
                continue;
            }
            let cwd = stmt.text(2);
            let cwd = Path::new(&cwd).is_absolute().then_some(cwd);
            result.push((id, title, cwd));
        }
        break;
    }
    result
}
