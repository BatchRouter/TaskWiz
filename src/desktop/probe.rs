//! Slow OS queries run independently of one another and of process sampling.
use std::io::Read;
use std::process::{Command, Stdio};
use std::sync::mpsc::{self, Receiver};
use std::time::{Duration, Instant};

pub struct Probe<T> {
    pub result: Option<Result<T, String>>,
    pub updated: Option<Instant>,
    pending: Option<Receiver<Result<T, String>>>,
}

impl<T: Send + 'static> Probe<T> {
    pub fn new(fixture: Option<T>) -> Self {
        Self {
            updated: fixture.as_ref().map(|_| Instant::now()),
            result: fixture.map(Ok),
            pending: None,
        }
    }

    pub fn busy(&self) -> bool {
        self.pending.is_some()
    }

    pub fn poll(
        &mut self,
        ctx: &eframe::egui::Context,
        due: bool,
        read: impl FnOnce() -> Result<T, String> + Send + 'static,
    ) {
        if let Some(rx) = &self.pending {
            self.result = Some(match rx.try_recv() {
                Ok(data) => data,
                Err(mpsc::TryRecvError::Empty) => return,
                Err(_) => Err("The system query stopped. Try refreshing.".into()),
            });
            self.pending = None;
            self.updated = Some(Instant::now());
        } else if due {
            let (tx, rx) = mpsc::channel();
            self.pending = Some(rx);
            let ctx = ctx.clone();
            std::thread::spawn(move || {
                let _ = tx.send(read());
                ctx.request_repaint();
            });
        }
    }

    pub fn due(&self, seconds: u64) -> bool {
        self.updated
            .is_none_or(|t| t.elapsed() >= Duration::from_secs(seconds))
    }
}

// Read stdout concurrently so a long service list cannot fill a pipe and deadlock.
pub fn output(mut command: Command, allow_health_flags: bool) -> Result<Vec<u8>, String> {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x08000000);
    }
    let mut child = command
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .stdout(Stdio::piped())
        .spawn()
        .map_err(|e| format!("Could not start the system query. {e}"))?;
    let stdout = child.stdout.take().unwrap();
    let reader = std::thread::spawn(move || {
        let mut data = Vec::new();
        stdout
            .take(16 * 1024 * 1024)
            .read_to_end(&mut data)
            .map(|_| data)
    });
    let started = Instant::now();
    loop {
        match child.try_wait() {
            Ok(Some(status)) => {
                if !status.success() && !allow_health_flags {
                    return Err(
                        "The system query failed. Check service manager access and refresh.".into(),
                    );
                }
                return reader
                    .join()
                    .ok()
                    .and_then(Result::ok)
                    .ok_or_else(|| "Could not read the system response.".into());
            }
            Ok(None) if started.elapsed().as_secs() < 15 => {
                std::thread::sleep(Duration::from_millis(40))
            }
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                return Err("The system query timed out. Try refreshing.".into());
            }
        }
    }
}
