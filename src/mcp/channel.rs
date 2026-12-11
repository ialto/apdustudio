// SPDX-License-Identifier: Apache-2.0
// Copyright 2026 Ialto

//! The local channel between `apdustudio-cli mcp` and the window: a named pipe on Windows, a
//! Unix socket elsewhere, never the network. One JSON message per line.
//!
//! On a connection, one side writes and the other reads, in turn: a request, then its
//! answer. A synchronous pipe on Windows can't read and write at once, so what goes the other
//! way at any time (the window's Stop) has a connection of its own.

use std::io::{self, BufRead, BufReader, Read, Write};

use serde_json::Value;

/// One end of a connection.
pub struct Stream {
    read: BufReader<Box<dyn Read + Send>>,
    write: Box<dyn Write + Send>,
}

impl Stream {
    fn new(read: Box<dyn Read + Send>, write: Box<dyn Write + Send>) -> Stream {
        Stream {
            read: BufReader::new(read),
            write,
        }
    }

    pub fn send(&mut self, msg: &Value) -> io::Result<()> {
        let mut line = msg.to_string();
        line.push('\n');
        self.write.write_all(line.as_bytes())?;
        self.write.flush()
    }

    /// The next message; None when the other side closed.
    pub fn receive(&mut self) -> io::Result<Option<Value>> {
        let mut line = String::new();
        loop {
            line.clear();
            if self.read.read_line(&mut line)? == 0 {
                return Ok(None);
            }
            if !line.trim().is_empty() {
                break;
            }
        }
        serde_json::from_str(&line)
            .map(Some)
            .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))
    }

    /// A request and its answer.
    pub fn ask(&mut self, msg: &Value) -> io::Result<Value> {
        self.send(msg)?;
        self.receive()?
            .ok_or_else(|| io::Error::new(io::ErrorKind::UnexpectedEof, "the window closed"))
    }
}

/// The channel's name for this user: the window and the terminal program meet there.
pub fn default_name() -> String {
    let user = std::env::var("USERNAME")
        .or_else(|_| std::env::var("USER"))
        .unwrap_or_default();
    let user: String = user
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
        .collect();
    format!("ApduStudio-mcp-{user}")
}

#[cfg(windows)]
mod sys {
    use std::fs::{File, OpenOptions};
    use std::io;
    use std::os::windows::ffi::OsStrExt;
    use std::os::windows::io::{AsRawHandle, FromRawHandle, RawHandle};
    use std::time::Duration;

    use windows_sys::Win32::Foundation::{
        CloseHandle, GetLastError, ERROR_PIPE_BUSY, ERROR_PIPE_CONNECTED, HANDLE,
        INVALID_HANDLE_VALUE,
    };
    use windows_sys::Win32::Security::{
        GetLengthSid, GetTokenInformation, TokenUser, TOKEN_QUERY, TOKEN_USER,
    };
    use windows_sys::Win32::Storage::FileSystem::{
        FILE_FLAG_FIRST_PIPE_INSTANCE, PIPE_ACCESS_DUPLEX,
    };
    use windows_sys::Win32::System::Pipes::{
        ConnectNamedPipe, CreateNamedPipeW, GetNamedPipeServerProcessId, PIPE_READMODE_BYTE,
        PIPE_REJECT_REMOTE_CLIENTS, PIPE_TYPE_BYTE, PIPE_UNLIMITED_INSTANCES, PIPE_WAIT,
    };
    use windows_sys::Win32::System::Threading::{
        GetCurrentProcess, OpenProcess, OpenProcessToken, PROCESS_QUERY_LIMITED_INFORMATION,
    };

    use super::Stream;

    fn path(name: &str) -> String {
        format!(r"\\.\pipe\{name}")
    }

    /// A pipe's instance, waiting for a client. The first one fails when another program has
    /// the name.
    fn instance(name: &str, first: bool) -> io::Result<HANDLE> {
        let wide: Vec<u16> = std::ffi::OsStr::new(&path(name))
            .encode_wide()
            .chain(Some(0))
            .collect();
        let flags = PIPE_ACCESS_DUPLEX
            | if first {
                FILE_FLAG_FIRST_PIPE_INSTANCE
            } else {
                0
            };
        // The default security: its creator (this user), the system and the administrators
        // may write; no other user can open it to talk. Remote clients are refused.
        let h = unsafe {
            CreateNamedPipeW(
                wide.as_ptr(),
                flags,
                PIPE_TYPE_BYTE | PIPE_READMODE_BYTE | PIPE_WAIT | PIPE_REJECT_REMOTE_CLIENTS,
                PIPE_UNLIMITED_INSTANCES,
                65536,
                65536,
                0,
                std::ptr::null(),
            )
        };
        if h == INVALID_HANDLE_VALUE {
            return Err(io::Error::last_os_error());
        }
        Ok(h)
    }

    /// Waits for a client on `h`.
    fn accept(h: HANDLE) -> Option<File> {
        let ok = unsafe { ConnectNamedPipe(h, std::ptr::null_mut()) };
        if ok == 0 && unsafe { GetLastError() } != ERROR_PIPE_CONNECTED {
            unsafe { CloseHandle(h) };
            return None;
        }
        Some(unsafe { File::from_raw_handle(h as RawHandle) })
    }

    /// The user `process` runs as: its token's SID.
    fn user_of(process: HANDLE) -> Option<Vec<u8>> {
        let mut token: HANDLE = std::ptr::null_mut();
        if unsafe { OpenProcessToken(process, TOKEN_QUERY, &mut token) } == 0 {
            return None;
        }
        // u64s: the TOKEN_USER the call writes there is aligned.
        let mut buf = vec![0u64; 64];
        let mut len = 0u32;
        let ok = unsafe {
            GetTokenInformation(
                token,
                TokenUser,
                buf.as_mut_ptr().cast(),
                (buf.len() * 8) as u32,
                &mut len,
            )
        };
        unsafe { CloseHandle(token) };
        if ok == 0 {
            return None;
        }
        let sid = unsafe { (*(buf.as_ptr() as *const TOKEN_USER)).User.Sid };
        let n = unsafe { GetLengthSid(sid) } as usize;
        Some(unsafe { std::slice::from_raw_parts(sid as *const u8, n) }.to_vec())
    }

    /// Whether the program serving the pipe `f` runs as this program's user: another user's
    /// program could have taken the name first.
    fn same_user(f: &File) -> bool {
        let mut pid = 0u32;
        if unsafe { GetNamedPipeServerProcessId(f.as_raw_handle() as HANDLE, &mut pid) } == 0 {
            return false;
        }
        let server = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid) };
        if server.is_null() {
            return false;
        }
        let theirs = user_of(server);
        unsafe { CloseHandle(server) };
        theirs.is_some() && theirs == user_of(unsafe { GetCurrentProcess() })
    }

    fn stream(f: File) -> io::Result<Stream> {
        let r = f.try_clone()?;
        Ok(Stream::new(Box::new(r), Box::new(f)))
    }

    pub fn listen(name: &str, on: Box<dyn Fn(Stream) + Send>) -> Result<(), String> {
        let first = instance(name, true).map_err(|e| e.to_string())?;
        let name = name.to_string();
        // A raw handle isn't Send: the thread gets its number.
        let first = first as usize;
        std::thread::Builder::new()
            .name("mcp channel".into())
            .spawn(move || {
                let mut h = first as HANDLE;
                loop {
                    if let Some(f) = accept(h) {
                        if let Ok(s) = stream(f) {
                            on(s);
                        }
                    }
                    match instance(&name, false) {
                        Ok(next) => h = next,
                        Err(_) => {
                            std::thread::sleep(Duration::from_millis(200));
                            match instance(&name, false) {
                                Ok(next) => h = next,
                                Err(_) => return,
                            }
                        }
                    }
                }
            })
            .map(|_| ())
            .map_err(|e| e.to_string())
    }

    pub fn connect(name: &str) -> Option<Stream> {
        for _ in 0..25 {
            match OpenOptions::new().read(true).write(true).open(path(name)) {
                Ok(f) if same_user(&f) => return stream(f).ok(),
                Ok(_) => return None,
                // Every instance is taken for a moment: the window makes another.
                Err(e) if e.raw_os_error() == Some(ERROR_PIPE_BUSY as i32) => {
                    std::thread::sleep(Duration::from_millis(20))
                }
                Err(_) => return None,
            }
        }
        None
    }
}

#[cfg(unix)]
mod sys {
    use std::io;
    use std::os::unix::fs::{DirBuilderExt, MetadataExt, PermissionsExt};
    use std::os::unix::net::{UnixListener, UnixStream};
    use std::path::PathBuf;

    use super::Stream;

    /// The socket's file, in a folder only this user may enter.
    fn path(name: &str) -> io::Result<PathBuf> {
        let dir = match std::env::var_os("XDG_RUNTIME_DIR") {
            Some(d) => PathBuf::from(d),
            None => {
                let uid = std::env::var_os("HOME")
                    .and_then(|h| std::fs::metadata(h).ok())
                    .map(|m| m.uid())
                    .unwrap_or(0);
                let d = std::env::temp_dir().join(format!("apdustudio-{uid}"));
                if !d.is_dir() {
                    std::fs::DirBuilder::new().mode(0o700).create(&d)?;
                }
                let m = std::fs::symlink_metadata(&d)?;
                // Another user could have made it first.
                if !m.is_dir() || m.uid() != uid {
                    return Err(io::Error::new(
                        io::ErrorKind::PermissionDenied,
                        format!("{} isn't this user's folder", d.display()),
                    ));
                }
                if m.permissions().mode() & 0o077 != 0 {
                    std::fs::set_permissions(&d, std::fs::Permissions::from_mode(0o700))?;
                }
                d
            }
        };
        Ok(dir.join(format!("{name}.sock")))
    }

    fn stream(s: UnixStream) -> io::Result<Stream> {
        let r = s.try_clone()?;
        Ok(Stream::new(Box::new(r), Box::new(s)))
    }

    pub fn listen(name: &str, on: Box<dyn Fn(Stream) + Send>) -> Result<(), String> {
        let p = path(name).map_err(|e| e.to_string())?;
        let listener = match UnixListener::bind(&p) {
            Ok(l) => l,
            Err(e) if e.kind() == io::ErrorKind::AddrInUse => {
                if UnixStream::connect(&p).is_ok() {
                    return Err("another window serves agents".into());
                }
                // A window that ended without removing it.
                std::fs::remove_file(&p).map_err(|e| e.to_string())?;
                UnixListener::bind(&p).map_err(|e| e.to_string())?
            }
            Err(e) => return Err(e.to_string()),
        };
        let _ = std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o600));
        std::thread::Builder::new()
            .name("mcp channel".into())
            .spawn(move || {
                for s in listener.incoming().flatten() {
                    if let Ok(s) = stream(s) {
                        on(s);
                    }
                }
            })
            .map(|_| ())
            .map_err(|e| e.to_string())
    }

    pub fn connect(name: &str) -> Option<Stream> {
        let p = path(name).ok()?;
        UnixStream::connect(p).ok().and_then(|s| stream(s).ok())
    }
}

/// Serves the channel `name`: `on` gets each connection, on the channel's thread (it hands
/// the connection to a thread of its own). Err when another window serves it.
pub fn listen(name: &str, on: impl Fn(Stream) + Send + 'static) -> Result<(), String> {
    sys::listen(name, Box::new(on))
}

/// Connects to the window serving `name`, if one does.
pub fn connect(name: &str) -> Option<Stream> {
    sys::connect(name)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn a_connection_carries_requests_and_answers() {
        let name = format!("{}-test-{}", default_name(), std::process::id());
        listen(&name, |mut s| {
            std::thread::spawn(move || {
                while let Ok(Some(m)) = s.receive() {
                    let _ = s.send(&json!({ "echo": m }));
                }
            });
        })
        .expect("the channel is free");
        assert!(listen(&name, |_| {}).is_err(), "one window serves a name");
        let mut a = connect(&name).expect("connects");
        let mut b = connect(&name).expect("a second connection");
        assert_eq!(
            a.ask(&json!({ "n": 1 })).unwrap(),
            json!({ "echo": { "n": 1 } })
        );
        assert_eq!(b.ask(&json!("two")).unwrap(), json!({ "echo": "two" }));
        assert_eq!(a.ask(&json!([3])).unwrap(), json!({ "echo": [3] }));
        assert!(connect(&format!("{name}-nobody")).is_none());
    }
}
