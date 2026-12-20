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
    /// Whether the other side closed, seen without reading.
    closed: Box<dyn Fn() -> bool + Send>,
}

impl Stream {
    fn new(
        read: Box<dyn Read + Send>,
        write: Box<dyn Write + Send>,
        closed: Box<dyn Fn() -> bool + Send>,
    ) -> Stream {
        Stream {
            read: BufReader::new(read),
            write,
            closed,
        }
    }

    /// Whether the other side closed the connection (its program ended), while this side
    /// waits to answer: nothing is read. Only between a message and its answer, when the other
    /// side sends nothing.
    pub fn closed(&self) -> bool {
        (self.closed)()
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
    use std::os::windows::fs::OpenOptionsExt;
    use std::os::windows::io::{AsRawHandle, FromRawHandle, RawHandle};
    use std::time::Duration;

    use windows_sys::Win32::Foundation::{
        CloseHandle, GetLastError, LocalFree, ERROR_BROKEN_PIPE, ERROR_PIPE_BUSY,
        ERROR_PIPE_CONNECTED, HANDLE, INVALID_HANDLE_VALUE,
    };
    use windows_sys::Win32::Security::Authorization::{
        ConvertSidToStringSidW, ConvertStringSecurityDescriptorToSecurityDescriptorW,
        SDDL_REVISION_1,
    };
    use windows_sys::Win32::Security::{
        GetLengthSid, GetTokenInformation, TokenUser, PSECURITY_DESCRIPTOR, SECURITY_ATTRIBUTES,
        TOKEN_QUERY, TOKEN_USER,
    };
    use windows_sys::Win32::Storage::FileSystem::{
        FILE_FLAG_FIRST_PIPE_INSTANCE, PIPE_ACCESS_DUPLEX, SECURITY_IDENTIFICATION,
    };
    use windows_sys::Win32::System::Pipes::{
        ConnectNamedPipe, CreateNamedPipeW, GetNamedPipeClientProcessId,
        GetNamedPipeServerProcessId, PeekNamedPipe, PIPE_READMODE_BYTE, PIPE_REJECT_REMOTE_CLIENTS,
        PIPE_TYPE_BYTE, PIPE_UNLIMITED_INSTANCES, PIPE_WAIT,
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
        // This user and the system only: the default security lets every user read, and so
        // open an instance. Remote clients are refused.
        let sd = this_user_only();
        let attributes = SECURITY_ATTRIBUTES {
            nLength: std::mem::size_of::<SECURITY_ATTRIBUTES>() as u32,
            lpSecurityDescriptor: sd.unwrap_or(std::ptr::null_mut()),
            bInheritHandle: 0,
        };
        let h = unsafe {
            CreateNamedPipeW(
                wide.as_ptr(),
                flags,
                PIPE_TYPE_BYTE | PIPE_READMODE_BYTE | PIPE_WAIT | PIPE_REJECT_REMOTE_CLIENTS,
                PIPE_UNLIMITED_INSTANCES,
                65536,
                65536,
                0,
                if sd.is_some() {
                    &attributes
                } else {
                    std::ptr::null()
                },
            )
        };
        if let Some(sd) = sd {
            // The pipe keeps a copy.
            unsafe { LocalFree(sd) };
        }
        if h == INVALID_HANDLE_VALUE {
            return Err(io::Error::last_os_error());
        }
        Ok(h)
    }

    /// A security descriptor that lets this user and the system in, no one else (freed with
    /// LocalFree). None if it can't be made: the default security then.
    pub(super) fn this_user_only() -> Option<PSECURITY_DESCRIPTOR> {
        let sid = user_of(unsafe { GetCurrentProcess() })?;
        // A SID's sub-authorities are u32s: an aligned copy.
        let mut aligned = vec![0u32; sid.len().div_ceil(4)];
        unsafe {
            std::ptr::copy_nonoverlapping(sid.as_ptr(), aligned.as_mut_ptr().cast(), sid.len())
        };
        let mut text: *mut u16 = std::ptr::null_mut();
        if unsafe { ConvertSidToStringSidW(aligned.as_mut_ptr().cast(), &mut text) } == 0 {
            return None;
        }
        let len = (0..).take_while(|&i| unsafe { *text.add(i) } != 0).count();
        let user = String::from_utf16_lossy(unsafe { std::slice::from_raw_parts(text, len) });
        unsafe { LocalFree(text.cast()) };
        // Protected (no inherited entries): all access to this user and to the system.
        let sddl: Vec<u16> = format!("D:P(A;;GA;;;{user})(A;;GA;;;SY)")
            .encode_utf16()
            .chain(Some(0))
            .collect();
        let mut sd: PSECURITY_DESCRIPTOR = std::ptr::null_mut();
        let ok = unsafe {
            ConvertStringSecurityDescriptorToSecurityDescriptorW(
                sddl.as_ptr(),
                SDDL_REVISION_1,
                &mut sd,
                std::ptr::null_mut(),
            )
        };
        (ok != 0).then_some(sd)
    }

    /// Waits for a client on `h`; on failure `h` stays open, for the caller to close.
    fn accept(h: HANDLE) -> bool {
        let ok = unsafe { ConnectNamedPipe(h, std::ptr::null_mut()) };
        ok != 0 || unsafe { GetLastError() } == ERROR_PIPE_CONNECTED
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

    /// Whether the program at the other end of the pipe `f` (its server, or its client) runs
    /// as this program's user: another user's program could have taken the name first, or
    /// opened it.
    fn same_user(f: &File, server: bool) -> bool {
        let mut pid = 0u32;
        let h = f.as_raw_handle() as HANDLE;
        let ok = unsafe {
            if server {
                GetNamedPipeServerProcessId(h, &mut pid)
            } else {
                GetNamedPipeClientProcessId(h, &mut pid)
            }
        };
        if ok == 0 {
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
        let peek = f.try_clone()?;
        // A broken pipe: the other side closed its end.
        let closed = move || {
            let mut available = 0u32;
            let h = peek.as_raw_handle() as HANDLE;
            let ok = unsafe {
                PeekNamedPipe(
                    h,
                    std::ptr::null_mut(),
                    0,
                    std::ptr::null_mut(),
                    &mut available,
                    std::ptr::null_mut(),
                )
            };
            ok == 0 && unsafe { GetLastError() } == ERROR_BROKEN_PIPE
        };
        Ok(Stream::new(Box::new(r), Box::new(f), Box::new(closed)))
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
                    let connected = accept(h);
                    // The next instance before this one is handed over or closed: the name is
                    // never free for another user's program to take.
                    let next = instance(&name, false).or_else(|_| {
                        std::thread::sleep(Duration::from_millis(200));
                        instance(&name, false)
                    });
                    let f = unsafe { File::from_raw_handle(h as RawHandle) };
                    // Only this user's programs: another's is closed at once.
                    if connected && same_user(&f, false) {
                        if let Ok(s) = stream(f) {
                            on(s);
                        }
                    } else {
                        drop(f);
                    }
                    match next {
                        Ok(next) => h = next,
                        Err(_) => return,
                    }
                }
            })
            .map(|_| ())
            .map_err(|e| e.to_string())
    }

    pub fn connect(name: &str) -> Option<Stream> {
        for _ in 0..25 {
            // The window may know who connects, not act as this user.
            let opened = OpenOptions::new()
                .read(true)
                .write(true)
                .security_qos_flags(SECURITY_IDENTIFICATION)
                .open(path(name));
            match opened {
                Ok(f) if same_user(&f, true) => return stream(f).ok(),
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
    use std::os::fd::AsRawFd;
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
        let peek = s.try_clone()?;
        // The end of the stream, seen without waiting and without taking a byte: recv with
        // MSG_PEEK and MSG_DONTWAIT (UnixStream::peek isn't stable). Setting the stream
        // non-blocking instead would change the connection for the thread that reads it.
        let closed = move || {
            let mut byte = 0u8;
            // SAFETY: the descriptor is open while `peek` lives, and the buffer is one byte
            // that outlives the call.
            let n = unsafe {
                libc::recv(
                    peek.as_raw_fd(),
                    (&mut byte as *mut u8).cast(),
                    1,
                    libc::MSG_PEEK | libc::MSG_DONTWAIT,
                )
            };
            match n {
                0 => true,
                n if n > 0 => false,
                _ => !matches!(
                    io::Error::last_os_error().kind(),
                    io::ErrorKind::WouldBlock | io::ErrorKind::Interrupted
                ),
            }
        };
        Ok(Stream::new(Box::new(r), Box::new(s), Box::new(closed)))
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
            .spawn(move || loop {
                match listener.accept() {
                    Ok((s, _)) => {
                        if let Ok(s) = stream(s) {
                            on(s);
                        }
                    }
                    // Out of files for a moment, say: not a loop that spins.
                    Err(_) => std::thread::sleep(std::time::Duration::from_millis(100)),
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

    /// The pipe is made with this user's security, not the default one that lets every user
    /// read.
    #[cfg(windows)]
    #[test]
    fn the_pipe_is_this_user_s_only() {
        let sd = sys::this_user_only().expect("a security descriptor");
        unsafe { windows_sys::Win32::Foundation::LocalFree(sd) };
    }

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

    #[test]
    fn a_side_sees_when_the_other_closes() {
        use std::time::{Duration, Instant};
        let name = format!("{}-closed-{}", default_name(), std::process::id());
        let (tx, rx) = std::sync::mpsc::channel();
        let (seen, read) = std::sync::mpsc::channel();
        listen(&name, move |mut s| {
            let (tx, seen) = (tx.clone(), seen.clone());
            std::thread::spawn(move || {
                let _ = s.receive();
                // Waits to answer, as the window does during an approval.
                let open = !s.closed();
                let _ = seen.send(());
                let end = Instant::now() + Duration::from_secs(10);
                while !s.closed() && Instant::now() < end {
                    std::thread::sleep(Duration::from_millis(10));
                }
                let _ = tx.send((open, s.closed()));
            });
        })
        .expect("the channel is free");
        let mut c = connect(&name).expect("connects");
        c.send(&json!({ "call": 1 })).unwrap();
        // The client goes once the window has its call, however long that takes: a client gone
        // before the window takes the connection is never seen (on Windows, ConnectNamedPipe
        // then fails).
        read.recv_timeout(Duration::from_secs(20))
            .expect("the window reads the call");
        drop(c);
        let (open, closed) = rx.recv_timeout(Duration::from_secs(20)).expect("an answer");
        assert!(open, "open while the client waits");
        assert!(closed, "closed once the client is gone");
    }
}
