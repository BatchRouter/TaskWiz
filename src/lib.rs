//! TaskWiz uses one sampler for the desktop, terminal and snapshot commands.
#[cfg(feature = "desktop")]
mod desktop;
mod engine;
#[cfg(feature = "desktop")]
mod machine;
mod model;
mod tui;

use clap::{Parser, Subcommand, ValueEnum};
use model::{Identity, Snapshot, Sort, Task, bytes, rows};
use std::io::{self, IsTerminal, Write};
use std::process::ExitCode;
use std::sync::{Arc, Mutex, OnceLock};
use std::thread;
use std::time::Duration;

#[derive(Parser)]
#[command(
    name = "taskwiz",
    version,
    about = "Monitor processes, CPU, memory and I/O",
    after_help = "Run twz for the terminal monitor, or twz desktop for the desktop app."
)]
struct Cli {
    #[arg(
        long,
        global = true,
        help = "Use simulated activity with End task disabled"
    )]
    demo: bool,
    #[command(subcommand)]
    command: Option<Command>,
}

#[derive(Subcommand)]
enum Command {
    /// Open the interactive terminal monitor
    Tui,
    /// Open TaskWiz in its own window
    #[command(alias = "gui")]
    Desktop,
    /// Print one read-only measurement and exit
    List {
        #[arg(long)]
        json: bool,
        /// Match a name or PID
        #[arg(short, long, default_value = "")]
        filter: String,
        #[arg(long, value_enum, default_value_t = Order::Cpu)]
        sort: Order,
        /// Limit the number of matching processes
        #[arg(short, long)]
        limit: Option<usize>,
    },
}

#[derive(Clone, Copy, ValueEnum)]
enum Order {
    Name,
    Pid,
    Cpu,
    Memory,
    Read,
    Write,
}
impl From<Order> for Sort {
    fn from(order: Order) -> Self {
        match order {
            Order::Name => Self::Name,
            Order::Pid => Self::Pid,
            Order::Cpu => Self::Cpu,
            Order::Memory => Self::Memory,
            Order::Read => Self::Read,
            Order::Write => Self::Write,
        }
    }
}

static DEMO: OnceLock<bool> = OnceLock::new();
fn demo() -> bool {
    *DEMO.get().unwrap_or(&false)
}

fn demo_snapshot(tick: u64) -> Snapshot {
    let names = [
        "BenchWiz",
        "ZipWiz",
        "ChatGPT",
        "Terminal",
        "CopyWiz",
        "FileWiz",
        "ShellWiz",
        "Spotify",
        "Steam",
        "SearchWiz",
        "Visual Studio Code",
        "TaskWiz",
        "GrepWiz",
        "Chrome",
        "Notepad",
        "Weather",
        "WatchWiz",
        "HashWiz",
        "StartWiz",
        "Slack",
        "Clock",
        "Photos",
    ];
    let tasks: Vec<Task> = names
        .into_iter()
        .enumerate()
        .map(|(i, name)| {
            let phase = i as f32 * 2.71 + tick as f32 * (0.27 + (i % 5) as f32 * 0.04);
            let activity =
                ((phase.sin() + 1.0) * 0.46 + (phase * 2.8).cos() * 0.13).clamp(0.0, 1.0);
            let io = (activity * 5_000_000.0) as u64 / (1 + i as u64);
            Task {
                id: Identity {
                    pid: 1076 + i as u32 * 364,
                    started: 100 + i as u64,
                },
                name: name.into(),
                cpu: (activity * 21.0 + 1.0) / (1.0 + 0.8 * i as f32),
                memory: ((1250.0 / (1.0 + (i * 3 % 17) as f32 * 0.4) + activity * 12.0) * 1048576.0)
                    as u64,
                path: format!("Applications/{name}"),
                parent: (i > 3).then_some(2168),
                #[cfg(feature = "desktop")]
                totals: [
                    tick * 1500 / (i as u64 + 1),
                    tick * 10000000 / (i as u64 + 1),
                    tick * 2500000 / (i as u64 + 1),
                ],
                #[cfg(feature = "desktop")]
                runtime: 1000 + tick,
                status: "Running".into(),
                can_end: false,
                read_per_sec: io,
                write_per_sec: io / 3,
            }
        })
        .collect();
    Snapshot {
        cpu: tasks.iter().map(|t| t.cpu).sum::<f32>().min(100.0),
        memory_total: 16 << 30,
        memory_used: (2 << 30) + tasks.iter().map(|t| t.memory).sum::<u64>(),
        tasks,
        #[cfg(feature = "desktop")]
        machine: machine::Machine::demo(tick),
    }
}

// Keep only the newest measurement so pausing or resizing cannot grow a backlog.
struct Feed {
    slot: Arc<Mutex<Option<(std::time::Instant, Snapshot)>>>,
    #[cfg_attr(not(feature = "desktop"), allow(dead_code))]
    interval: Arc<std::sync::atomic::AtomicU64>,
}
impl Feed {
    fn new() -> Self {
        Self::start(demo(), false, || {})
    }
    fn start(simulated: bool, desktop: bool, wake: impl Fn() + Send + 'static) -> Self {
        let slot = Arc::new(Mutex::new(None));
        let interval = Arc::new(std::sync::atomic::AtomicU64::new(1000));
        let delay = interval.clone();
        let weak = Arc::downgrade(&slot);
        thread::spawn(move || {
            let mut tick = 60;
            let mut engine = (!simulated).then(engine::Engine::new);
            #[cfg(not(feature = "desktop"))]
            let _ = desktop;
            if let Some(e) = &mut engine {
                #[cfg(feature = "desktop")]
                if desktop {
                    e.network = sysinfo::Networks::new().ok();
                }
                e.sample();
                thread::sleep(Duration::from_millis(330));
            }
            while let Some(out) = weak.upgrade() {
                let start = std::time::Instant::now();
                let snapshot = engine
                    .as_mut()
                    .map_or_else(|| demo_snapshot(tick), engine::Engine::sample);
                *out.lock().unwrap_or_else(|e| e.into_inner()) =
                    Some((std::time::Instant::now(), snapshot));
                drop(out);
                wake();
                tick += 1;
                let period =
                    Duration::from_millis(delay.load(std::sync::atomic::Ordering::Relaxed));
                thread::sleep(period.saturating_sub(start.elapsed()));
            }
        });
        Self { slot, interval }
    }
    fn latest(&mut self) -> Option<Snapshot> {
        self.take_sample().map(|(_, snapshot)| snapshot)
    }
    fn take_sample(&mut self) -> Option<(std::time::Instant, Snapshot)> {
        self.slot.lock().unwrap_or_else(|e| e.into_inner()).take()
    }
}

/// JSON leaves DEL and the C1 controls as they are, and a terminal can act on them. The escaped
/// form decodes to the same text.
fn json_text(value: &impl serde::Serialize) -> serde_json::Result<String> {
    let text = serde_json::to_string(value)?;
    if !text.contains(char::is_control) {
        return Ok(text);
    }
    let mut escaped = String::with_capacity(text.len() + 16);
    for ch in text.chars() {
        if ch.is_control() {
            escaped.push_str(&format!("\\u{:04x}", ch as u32));
        } else {
            escaped.push(ch);
        }
    }
    Ok(escaped)
}

fn print_list(json: bool, query: &str, sort: Sort, limit: Option<usize>) -> io::Result<()> {
    let mut snapshot = if demo() {
        demo_snapshot(60)
    } else {
        let mut engine = engine::Engine::new();
        engine.sample();
        thread::sleep(Duration::from_millis(400));
        engine.sample()
    };
    snapshot.tasks = rows(&snapshot, query, sort, sort.descending())
        .into_iter()
        .take(limit.unwrap_or(usize::MAX))
        .cloned()
        .collect();
    let mut out = io::BufWriter::new(io::stdout().lock());
    if json {
        writeln!(out, "{}", json_text(&snapshot)?)?;
    } else {
        writeln!(
            out,
            "{:>7} {:>7} {:>13} {:>13} {:>13}  NAME",
            "PID", "CPU %", "MEMORY", "READ/s", "WRITE/s"
        )?;
        for task in snapshot.tasks {
            writeln!(
                out,
                "{:>7} {:>7.1} {:>13} {:>13} {:>13}  {}",
                task.id.pid,
                task.cpu,
                bytes(task.memory),
                bytes(task.read_per_sec),
                bytes(task.write_per_sec),
                task.name.replace(char::is_control, " ")
            )?;
        }
    }
    out.flush()
}
fn dispatch(cli: Cli) -> Result<(), String> {
    let _ = DEMO.set(cli.demo);
    let interactive = io::stdin().is_terminal() && io::stdout().is_terminal();
    let desktop = std::env::current_exe().ok().is_some_and(|p| {
        p.file_stem()
            .is_some_and(|s| s.eq_ignore_ascii_case("taskwiz-desktop"))
    });
    let default = if desktop {
        Command::Desktop
    } else if interactive {
        Command::Tui
    } else {
        Command::List {
            json: false,
            filter: String::new(),
            sort: Order::Cpu,
            limit: None,
        }
    };
    match cli.command.unwrap_or(default) {
        Command::Tui if !interactive => {
            Err("TaskWiz needs an interactive terminal. Try twz list --json.".into())
        }
        Command::Tui => tui::run(),
        #[cfg(feature = "desktop")]
        Command::Desktop => desktop::run(),
        #[cfg(not(feature = "desktop"))]
        Command::Desktop => Err("This terminal-only build does not include the desktop.".into()),
        Command::List {
            json,
            filter,
            sort,
            limit,
        } => match print_list(json, &filter, sort.into(), limit) {
            Err(e) if e.kind() == io::ErrorKind::BrokenPipe => Ok(()),
            result => result.map_err(|e| e.to_string()),
        },
    }
}

pub fn run() -> ExitCode {
    let mut args = std::env::args_os();
    let program = args.next().unwrap_or_default();
    let program = match std::path::Path::new(&program).file_name() {
        Some(name) if name.eq_ignore_ascii_case("ewz-cli") => "twz".into(),
        Some(name) if name.eq_ignore_ascii_case("ewz-cli.exe") => "twz.exe".into(),
        _ => program,
    };
    match dispatch(Cli::parse_from(std::iter::once(program).chain(args))) {
        Ok(()) => ExitCode::SUCCESS,
        Err(message) => {
            eprintln!("TaskWiz: {message}");
            ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[cfg(any(windows, target_os = "linux"))]
    #[test]
    #[ignore = "Starts a disposable child under the current account"]
    fn end_only_the_identified_test_child() {
        let mut child = std::process::Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "tests::idle_fixture", "--ignored"])
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::null())
            .spawn()
            .unwrap();
        let mut engine = engine::Engine::new();
        thread::sleep(Duration::from_millis(300));
        let fixture = engine
            .sample()
            .tasks
            .into_iter()
            .find(|t| t.id.pid == child.id())
            .expect("fixture should be listed");
        assert!(fixture.can_end, "own unprivileged child should be eligible");
        assert_ne!(fixture.id.started, 0);
        assert!(
            engine::end(Identity {
                started: fixture.id.started + 1,
                ..fixture.id
            })
            .is_err()
        );
        assert!(child.try_wait().unwrap().is_none());
        engine::end(fixture.id).expect("end disposable fixture");
        assert!(!child.wait().unwrap().success());
        assert!(engine::end(fixture.id).is_err());
    }

    #[cfg(any(windows, target_os = "linux"))]
    #[test]
    #[ignore = "Private child fixture"]
    fn idle_fixture() {
        let _ = io::stdin().read_line(&mut String::new());
    }
    #[test]
    fn default_demo_is_read_only() {
        let s = demo_snapshot(60);
        assert!(s.tasks.iter().all(|t| !t.can_end));
        assert!(s.cpu > 0.0 && s.cpu <= 100.0 && s.memory_used < s.memory_total);
        assert_eq!(rows(&s, "taskWIZ", Sort::Cpu, true).len(), 1);
        assert_eq!(rows(&s, "1076", Sort::Name, false)[0].name, "BenchWiz");
        for sort in Sort::ALL {
            let asc = rows(&s, "", sort, false);
            let desc = rows(&s, "", sort, true);
            assert_ne!(asc[0].id, desc[0].id);
        }
    }
    #[test]
    fn global_flag_works_on_both_sides() {
        for args in [
            ["twz", "--demo", "desktop"],
            ["taskwiz", "desktop", "--demo"],
        ] {
            let cli = Cli::try_parse_from(args).unwrap();
            assert!(cli.demo && matches!(cli.command, Some(Command::Desktop)));
        }
    }

    #[test]
    fn json_escapes_the_controls_a_terminal_acts_on() {
        let name = "a\u{9b}31m\u{7f}\u{1b}é";
        let text = super::json_text(&name).unwrap();
        assert_eq!(text, r#""a\u009b31m\u007f\u001bé""#);
        assert_eq!(serde_json::from_str::<String>(&text).unwrap(), name);
    }
}
