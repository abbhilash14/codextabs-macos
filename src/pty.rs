use std::fs::File;
use std::io::{self, Read, Write};
use std::os::fd::{AsRawFd, FromRawFd, RawFd};
use std::os::unix::process::CommandExt;
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::{self, Receiver, SyncSender, TryRecvError, TrySendError};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

pub enum Event {
    Output(Vec<u8>),
    Exit(Option<i32>),
}

pub struct Pty {
    master: File,
    child: Arc<Mutex<Option<Child>>>,
    input: SyncSender<Vec<u8>>,
    output: Receiver<Event>,
}

fn window_size(cols: u16, rows: u16) -> libc::winsize {
    libc::winsize {
        ws_row: rows.max(1),
        ws_col: cols.max(1),
        ws_xpixel: 0,
        ws_ypixel: 0,
    }
}

fn open_pair(cols: u16, rows: u16) -> io::Result<(File, File)> {
    let (mut master, mut slave) = (-1, -1);
    let mut size = window_size(cols, rows);
    let result = unsafe {
        libc::openpty(
            &mut master,
            &mut slave,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            &mut size,
        )
    };
    if result == -1 {
        return Err(io::Error::last_os_error());
    }
    // openpty transfers ownership of both descriptors to this process.
    let pair = unsafe { (File::from_raw_fd(master), File::from_raw_fd(slave)) };
    for fd in [master, slave] {
        if unsafe { libc::fcntl(fd, libc::F_SETFD, libc::FD_CLOEXEC) } == -1 {
            return Err(io::Error::last_os_error());
        }
    }
    Ok(pair)
}

impl Pty {
    pub fn spawn(mut command: Command, cols: u16, rows: u16, wake: fn()) -> io::Result<Self> {
        let (master, slave) = open_pair(cols, rows)?;
        let mut reader = master.try_clone()?;
        let mut writer = master.try_clone()?;
        command.stdin(Stdio::from(slave.try_clone()?));
        command.stdout(Stdio::from(slave.try_clone()?));
        command.stderr(Stdio::from(slave));
        unsafe {
            // Post-fork, execute only async-signal-safe syscalls before exec.
            command.pre_exec(|| {
                if libc::setsid() == -1 || libc::ioctl(0, libc::TIOCSCTTY.into(), 0) == -1 {
                    return Err(io::Error::last_os_error());
                }
                Ok(())
            });
        }
        let child = Arc::new(Mutex::new(Some(command.spawn()?)));
        drop(command); // Release the parent's slave descriptors so EOF reaches the reader.
        let (write_tx, write_rx) = mpsc::sync_channel::<Vec<u8>>(16);
        let (event_tx, event_rx) = mpsc::sync_channel(16);
        let pty = Self {
            master,
            child: Arc::clone(&child),
            input: write_tx,
            output: event_rx,
        };
        thread::Builder::new()
            .name("pty-input".into())
            .spawn(move || {
                for bytes in write_rx {
                    if writer.write_all(&bytes).is_err() {
                        break;
                    }
                }
            })?;
        thread::Builder::new()
            .name("pty-output".into())
            .spawn(move || {
                let mut buffer = [0; 8192];
                loop {
                    match reader.read(&mut buffer) {
                        Ok(0) => break,
                        Ok(n) => {
                            if event_tx.send(Event::Output(buffer[..n].to_vec())).is_err() {
                                return;
                            }
                            wake();
                        }
                        Err(err) if err.kind() == io::ErrorKind::Interrupted => continue,
                        Err(_) => break, // Darwin may report EIO when the slave closes.
                    }
                }
                // After EOF the process normally has already exited. A child may also
                // close stdio early; let Drop acquire the lock to terminate it then.
                let code = loop {
                    {
                        let mut slot = child.lock().unwrap();
                        let Some(process) = slot.as_mut() else { return };
                        match process.try_wait() {
                            Ok(Some(status)) => {
                                *slot = None;
                                break status.code();
                            }
                            Err(_) => break None,
                            Ok(None) => {}
                        }
                    }
                    thread::sleep(Duration::from_millis(20));
                };
                if event_tx.send(Event::Exit(code)).is_ok() {
                    wake();
                }
            })?;
        Ok(pty)
    }

    pub fn try_recv(&self) -> Result<Event, TryRecvError> {
        self.output.try_recv()
    }

    pub fn write(&self, bytes: &[u8]) -> io::Result<()> {
        // Bound both the number of pending requests and the size of one paste.
        if bytes.len() > 1024 * 1024 {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "Paste is larger than 1 MiB",
            ));
        }
        self.input
            .try_send(bytes.to_vec())
            .map_err(|error| match error {
                TrySendError::Full(_) => {
                    io::Error::new(io::ErrorKind::WouldBlock, "Terminal input is busy")
                }
                TrySendError::Disconnected(_) => {
                    io::Error::new(io::ErrorKind::BrokenPipe, "Terminal has closed")
                }
            })
    }

    pub fn resize(&self, cols: u16, rows: u16) -> io::Result<()> {
        let size = window_size(cols, rows);
        if unsafe { libc::ioctl(self.master.as_raw_fd(), libc::TIOCSWINSZ, &size) } == -1 {
            return Err(io::Error::last_os_error());
        }
        Ok(())
    }
}

fn signal_groups(fd: RawFd, pid: libc::pid_t, signal: libc::c_int) {
    // The session leader starts its own group. Interactive children may be in
    // a separate foreground process group on this particular terminal.
    unsafe {
        let foreground = libc::tcgetpgrp(fd);
        if foreground > 0 && foreground != pid {
            libc::kill(-foreground, signal);
        }
        libc::kill(-pid, signal);
    }
}

impl Drop for Pty {
    fn drop(&mut self) {
        let Some(mut child) = self.child.lock().unwrap().take() else {
            return;
        };
        let pid = child.id() as libc::pid_t;
        signal_groups(self.master.as_raw_fd(), pid, libc::SIGHUP);
        // Keep the leader unreaped until escalation: a helper can ignore HUP
        // and outlive its leader, and an unreaped PID cannot be recycled.
        thread::sleep(Duration::from_millis(50));
        signal_groups(self.master.as_raw_fd(), pid, libc::SIGKILL);
        let _ = child.wait();
    }
}
