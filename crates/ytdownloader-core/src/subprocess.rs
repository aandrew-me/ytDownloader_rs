//! Own subprocess trees for the duration of a download/probe.

use std::io::{self, Read};
use std::ops::{Deref, DerefMut};
use std::process::{Child, Command, ExitStatus, Output, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock, Weak};
use std::time::Duration;

use crate::subprocess_output::{self, DiagnosticTail};

#[derive(Debug, Default)]
struct ProcessState {
    cancelled: AtomicBool,
    paused: AtomicBool,
    child: Mutex<Option<u32>>,
}

#[derive(Default)]
struct Processes {
    exiting: bool,
    active: Vec<Weak<ProcessState>>,
}

fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

fn processes() -> &'static Mutex<Processes> {
    static PROCESSES: OnceLock<Mutex<Processes>> = OnceLock::new();
    PROCESSES.get_or_init(Mutex::default)
}

/// Cancellation/pause handle shared by a worker and its UI.
#[derive(Debug, Default, Clone)]
pub struct CancelHandle(Arc<ProcessState>);

impl CancelHandle {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn cancel(&self) {
        if !self.0.cancelled.swap(true, Ordering::AcqRel) {
            self.signal();
        }
    }

    pub fn pause(&self) {
        if !self.0.paused.swap(true, Ordering::AcqRel) {
            self.signal();
        }
    }

    pub fn is_cancelled(&self) -> bool {
        self.0.cancelled.load(Ordering::Acquire)
    }

    pub fn is_paused(&self) -> bool {
        self.0.paused.load(Ordering::Acquire)
    }

    fn signal(&self) {
        #[cfg(windows)]
        {
            // taskkill is an external process; never wait for it on the UI thread.
            let state = self.0.clone();
            let _ = std::thread::Builder::new().spawn(move || signal_child(&state));
        }
        #[cfg(unix)]
        signal_child(&self.0);
    }

    pub(crate) fn spawn(&self, command: &mut Command) -> io::Result<TrackedChild> {
        let mut active = lock(processes());
        let mut pid = lock(&self.0.child);
        if active.exiting || self.is_cancelled() || self.is_paused() {
            return Err(io::Error::new(
                io::ErrorKind::Interrupted,
                "process cancelled",
            ));
        }
        if pid.is_some() {
            return Err(io::Error::other("this job already has an active process"));
        }
        #[cfg(unix)]
        {
            use std::os::unix::process::CommandExt;
            command.process_group(0);
        }
        let child = command.spawn()?;
        *pid = Some(child.id());
        let state = Arc::downgrade(&self.0);
        active
            .active
            .retain(|entry| entry.strong_count() > 0 && !entry.ptr_eq(&state));
        active.active.push(state);
        Ok(TrackedChild {
            child,
            state: self.0.clone(),
        })
    }

    /// Signals owned processes and prevents any new tracked spawn. Call on the
    /// quit worker, not when merely hiding a window in the tray.
    pub fn cancel_all_for_exit() {
        let active = {
            let mut registry = lock(processes());
            registry.exiting = true;
            std::mem::take(&mut registry.active)
        };
        let active = active.into_iter().filter_map(|state| state.upgrade());
        #[cfg(unix)]
        for state in active {
            state.cancelled.store(true, Ordering::Release);
            signal_child(&state);
        }
        #[cfg(windows)]
        std::thread::scope(|scope| {
            // Start the independent taskkill helpers together, within GPUI's
            // bounded quit window, rather than serially waiting for each one.
            for state in active {
                state.cancelled.store(true, Ordering::Release);
                scope.spawn(move || signal_child(&state));
            }
        });
    }
}

fn signal_child(state: &ProcessState) {
    // The waiter clears this ID under the same lock when it reaps the child.
    // A late cancellation must never signal a PID already reused by the OS.
    let pid = lock(&state.child);
    if let Some(pid) = *pid {
        terminate_process_tree(pid);
    }
}

#[cfg(windows)]
fn terminate_process_tree(pid: u32) {
    use std::os::windows::process::CommandExt;
    let _ = Command::new("taskkill")
        .args(["/pid", &pid.to_string(), "/T", "/F"])
        .creation_flags(0x0800_0000)
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();
}

#[cfg(unix)]
fn terminate_process_tree(pid: u32) {
    if let Ok(pid) = libc::pid_t::try_from(pid) {
        // SAFETY: this PID is the process group ID of the child we spawned with
        // process_group(0). A negative PID addresses its whole group.
        unsafe { libc::kill(-pid, libc::SIGKILL) };
    }
}

pub(crate) struct TrackedChild {
    child: Child,
    state: Arc<ProcessState>,
}

impl TrackedChild {
    pub(crate) fn wait(&mut self) -> io::Result<ExitStatus> {
        loop {
            let mut pid = lock(&self.state.child);
            if let Some(status) = self.child.try_wait()? {
                if *pid == Some(self.child.id()) {
                    *pid = None;
                }
                return Ok(status);
            }
            drop(pid);
            std::thread::sleep(Duration::from_millis(10));
        }
    }
}

impl Deref for TrackedChild {
    type Target = Child;

    fn deref(&self) -> &Child {
        &self.child
    }
}

impl DerefMut for TrackedChild {
    fn deref_mut(&mut self) -> &mut Child {
        &mut self.child
    }
}

impl Drop for TrackedChild {
    fn drop(&mut self) {
        let mut pid = lock(&self.state.child);
        if *pid == Some(self.child.id()) {
            terminate_process_tree(self.child.id());
            // Fall back to the owned Child handle if the tree helper failed.
            let _ = self.child.kill();
            let _ = self.child.wait();
            *pid = None;
        }
        drop(pid);
        let mut registry = lock(processes());
        // A completed row may keep its CancelHandle for display. Only active
        // processes should remain in the process registry.
        if lock(&self.state.child).is_none() {
            let state = Arc::downgrade(&self.state);
            registry.active.retain(|entry| !entry.ptr_eq(&state));
        }
    }
}

#[cfg(unix)]
use std::os::fd::AsRawFd as PipeHandle;
#[cfg(windows)]
use std::os::windows::io::AsRawHandle as PipeHandle;

#[cfg(unix)]
fn readable(pipe: &impl PipeHandle) -> io::Result<bool> {
    let mut fd = libc::pollfd {
        fd: pipe.as_raw_fd(),
        events: libc::POLLIN,
        revents: 0,
    };
    // SAFETY: fd is live for this call and poll receives one initialized descriptor.
    match unsafe { libc::poll(&mut fd, 1, 0) } {
        -1 => Err(io::Error::last_os_error()),
        n => Ok(n > 0),
    }
}

#[cfg(windows)]
fn readable(pipe: &impl PipeHandle) -> io::Result<bool> {
    use std::ptr::null_mut;
    use windows_sys::Win32::System::Pipes::PeekNamedPipe;
    let mut available = 0;
    // SAFETY: the owned pipe stays open, and only the byte count is requested.
    let ok = unsafe {
        PeekNamedPipe(
            pipe.as_raw_handle(),
            null_mut(),
            0,
            null_mut(),
            &mut available,
            null_mut(),
        )
    };
    if ok == 0 {
        let err = io::Error::last_os_error();
        if err.kind() != io::ErrorKind::BrokenPipe {
            return Err(err);
        }
        // Read the closed pipe normally so ChildStdout/ChildStderr report EOF.
        return Ok(true);
    }
    Ok(available > 0)
}

// A descendant may inherit either pipe. After reaping the parent, drain buffered
// data without waiting for that descendant or signalling the now unowned PID.
struct CapturePipe<'a, P> {
    pipe: P,
    cancel: &'a CancelHandle,
    exited: &'a OnceLock<std::time::Instant>,
}

impl<P: Read + PipeHandle> Read for CapturePipe<'_, P> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        loop {
            if self.cancel.is_cancelled() || self.cancel.is_paused() {
                return Err(io::Error::other("process cancelled"));
            }
            let exited = self.exited.get();
            if exited.is_some_and(|at| at.elapsed() >= Duration::from_secs(1)) {
                return Err(io::Error::new(
                    io::ErrorKind::TimedOut,
                    "pipe drain timed out",
                ));
            }
            if readable(&self.pipe)? {
                return self.pipe.read(buf);
            }
            if exited.is_some() {
                return Ok(0);
            }
            std::thread::sleep(Duration::from_millis(1));
        }
    }
}

/// Captures metadata output while draining stderr independently and retaining
/// only a bounded diagnostic tail. Playlist JSON needs a larger stdout budget.
pub(crate) fn capture(command: &mut Command, cancel: &CancelHandle) -> io::Result<Output> {
    capture_with_limit(command, cancel, 128)
}

fn capture_with_limit(
    command: &mut Command,
    cancel: &CancelHandle,
    limit_mib: u64,
) -> io::Result<Output> {
    let limit = limit_mib * 1024 * 1024;
    let mut child = cancel.spawn(command.stdout(Stdio::piped()).stderr(Stdio::piped()))?;
    let exited = OnceLock::new();
    let stdout = child
        .stdout
        .take()
        .ok_or_else(|| io::Error::other("missing stdout"))?;
    let stderr = child
        .stderr
        .take()
        .ok_or_else(|| io::Error::other("missing stderr"))?;
    std::thread::scope(|scope| {
        let stderr = scope.spawn(|| {
            let mut tail = DiagnosticTail::default();
            let reader = CapturePipe {
                pipe: stderr,
                cancel,
                exited: &exited,
            };
            for line in subprocess_output::lines(reader) {
                tail.push(&line);
            }
            tail.into_text().into_bytes()
        });
        let stdout = scope.spawn(|| {
            let reader = CapturePipe {
                pipe: stdout,
                cancel,
                exited: &exited,
            };
            let mut bytes = Vec::new();
            let error = match reader.take(limit + 1).read_to_end(&mut bytes) {
                Ok(len) if len as u64 <= limit => return Ok(bytes),
                Ok(_) => io::Error::other(format!(
                    "yt-dlp metadata exceeded the {limit_mib} MiB limit"
                )),
                Err(error) => error,
            };
            // Keep the original error distinct from user cancellation.
            if !cancel.is_cancelled() && !cancel.is_paused() {
                signal_child(&cancel.0);
            }
            Err(error)
        });
        let status = child.wait();
        exited.get_or_init(std::time::Instant::now);
        Ok(Output {
            status: status?,
            stdout: stdout
                .join()
                .map_err(|_| io::Error::other("stdout reader failed"))??,
            stderr: stderr
                .join()
                .map_err(|_| io::Error::other("stderr reader failed"))?,
        })
    })
}

#[test]
fn metadata_limit_preserves_error_and_handle() -> io::Result<()> {
    let cancel = CancelHandle::new();
    let mut command = Command::new(std::env::current_exe()?);
    command.arg("--list");
    #[cfg(windows)]
    std::os::windows::process::CommandExt::creation_flags(&mut command, 0x0800_0000);
    let error = capture_with_limit(&mut command, &cancel, 0).expect_err("metadata limit");
    assert!(!cancel.is_cancelled());
    assert!(matches!(crate::ytdlp::process_error(&cancel, error),
        crate::ytdlp::YtdlError::Spawn(e) if e.to_string().contains("metadata exceeded")));
    assert!(capture(&mut command, &cancel)?.status.success());
    cancel.cancel();
    let error = capture(&mut command, &cancel).expect_err("cancelled");
    assert!(matches!(
        crate::ytdlp::process_error(&cancel, error),
        crate::ytdlp::YtdlError::Cancelled
    ));
    Ok(())
}

#[test]
fn capture_finishes_when_descendant_keeps_pipes_open() -> io::Result<()> {
    #[cfg(unix)]
    let mut command = {
        let mut cmd = Command::new("sh");
        cmd.args(["-c", "sleep 5 & echo done; echo diagnostic >&2"]);
        cmd
    };
    #[cfg(windows)]
    let mut command = {
        use std::os::windows::process::CommandExt;
        let mut cmd = Command::new("cmd.exe");
        cmd.creation_flags(0x0800_0000).args([
            "/d",
            "/c",
            "start /b ping -n 6 127.0.0.1 >nul & echo done& echo diagnostic 1>&2",
        ]);
        cmd
    };
    let cancel = CancelHandle::new();
    let start = std::time::Instant::now();
    let output = capture(&mut command, &cancel)?;
    assert!(start.elapsed() < Duration::from_secs(3));
    assert_eq!(String::from_utf8_lossy(&output.stdout).trim(), "done");
    assert!(String::from_utf8_lossy(&output.stderr).contains("diagnostic"));
    assert!(lock(&cancel.0.child).is_none());
    Ok(())
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use std::io::{BufRead, BufReader};

    #[test]
    fn cancellation_closes_pipes_held_by_a_grandchild() -> io::Result<()> {
        let cancel = CancelHandle::new();
        let mut child = cancel.spawn(
            Command::new("sh")
                .args(["-c", "sleep 20 & printf 'started\\n'; wait"])
                .stdout(Stdio::piped()),
        )?;
        let mut reader = BufReader::new(
            child
                .stdout
                .take()
                .ok_or_else(|| io::Error::other("no pipe"))?,
        );
        let mut line = String::new();
        reader.read_line(&mut line)?;
        assert_eq!(line, "started\n");
        cancel.cancel();
        let (send, receive) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let _ = send.send(reader.read_line(&mut String::new()));
        });
        assert_eq!(
            receive
                .recv_timeout(Duration::from_secs(3))
                .expect("child group stopped")?,
            0
        );
        assert!(!child.wait()?.success());
        assert!(super::lock(&cancel.0.child).is_none());
        Ok(())
    }
}
