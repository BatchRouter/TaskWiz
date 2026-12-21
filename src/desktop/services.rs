use super::{Desktop, Identity, Task, probe::output};
use std::collections::HashMap;
use std::process::Command;

#[derive(Default, Debug, serde::Deserialize)]
pub struct Service {
    pub name: String,
    pub description: String,
    pub state: String,
    pub pid: u32,
    #[serde(skip)]
    pub process: Option<Identity>,
    pub dependencies: Vec<String>,
}

impl Service {
    fn bind(&mut self, identities: &HashMap<u32, Identity>) {
        self.process = identities
            .get(&self.pid)
            .copied()
            .filter(|id| id.pid != 0 && id.started != 0);
    }

    pub fn task<'a>(&self, tasks: &HashMap<Identity, &'a Task>) -> Option<&'a Task> {
        tasks.get(&self.process?).copied()
    }

    pub fn running(&self) -> bool {
        self.state.eq_ignore_ascii_case("running")
    }

    pub fn matches(&self, query: &str) -> bool {
        query.is_empty()
            || self.name.to_lowercase().contains(query)
            || self.description.to_lowercase().contains(query)
            || (self.pid != 0 && self.pid.to_string().contains(query))
    }
}

impl Desktop {
    pub fn poll_services(&mut self, ctx: &eframe::egui::Context, refresh: bool) {
        let start = refresh && !self.services.busy() && self.snapshot.is_some();
        // Pin the process identities before the OS query. A later PID reuse must
        // never turn an old service row into a link to a different process.
        let identities = if start {
            self.snapshot
                .iter()
                .flat_map(|s| &s.tasks)
                .map(|t| (t.id.pid, t.id))
                .collect()
        } else {
            HashMap::new()
        };
        self.services.poll(ctx, start, move || {
            let mut list = read()?;
            for service in &mut list {
                service.bind(&identities);
            }
            Ok(list)
        });
    }
}

pub fn demo() -> Vec<Service> {
    let identities = crate::demo_snapshot(0)
        .tasks
        .into_iter()
        .map(|t| (t.id.pid, t.id))
        .collect();
    [
        ("Audio", "Audio output", 3624, vec!["Device discovery"]),
        (
            "Backup",
            "Scheduled file copies",
            2532,
            vec!["Storage", "Network"],
        ),
        ("Device discovery", "Connected hardware", 2168, vec![]),
        ("Indexing", "Search index", 4352, vec!["Storage"]),
        (
            "Network",
            "Network connectivity",
            2168,
            vec!["Device discovery"],
        ),
        ("Print spooler", "Print queue", 0, vec![]),
        (
            "Storage",
            "Volume management",
            2896,
            vec!["Device discovery"],
        ),
        (
            "Watch",
            "File change notifications",
            6900,
            vec!["Indexing", "Storage"],
        ),
    ]
    .into_iter()
    .map(|(name, description, pid, deps)| Service {
        name: name.into(),
        description: description.into(),
        pid,
        process: None,
        state: if pid == 0 { "Stopped" } else { "Running" }.into(),
        dependencies: deps.into_iter().map(String::from).collect(),
    })
    .map(|mut service| {
        service.bind(&identities);
        service
    })
    .collect()
}

pub fn read() -> Result<Vec<Service>, String> {
    let mut services = platform()?;
    services.sort_by(|a, b| a.name.cmp(&b.name));
    if services.is_empty() {
        return Err("No services were reported by this system.".into());
    }
    Ok(services)
}

#[cfg(target_os = "linux")]
fn platform() -> Result<Vec<Service>, String> {
    let mut cmd = Command::new("/usr/bin/systemctl");
    cmd.args([
        "show",
        "--all",
        "--no-pager",
        "--property=Id,Description,SubState,MainPID,Requires,Wants",
        "*.service",
    ]);
    let bytes = output(cmd, false).map_err(|_| {
        "Cannot read system services. Check that systemd is running and accessible.".to_owned()
    })?;
    Ok(systemd(&String::from_utf8_lossy(&bytes)))
}

#[cfg(any(target_os = "linux", test))]
fn systemd(text: &str) -> Vec<Service> {
    text.split("\n\n")
        .filter_map(|block| {
            let mut s = Service::default();
            for (key, value) in block.lines().filter_map(|line| line.split_once('=')) {
                match key {
                    "Id" => s.name = value.into(),
                    "Description" => s.description = value.into(),
                    "SubState" => s.state = value.into(),
                    "MainPID" => s.pid = value.parse().unwrap_or_default(),
                    "Requires" | "Wants" => s.dependencies.extend(
                        value
                            .split_whitespace()
                            .filter(|v| v.ends_with(".service"))
                            .map(String::from),
                    ),
                    _ => {}
                }
            }
            s.dependencies.sort();
            s.dependencies.dedup();
            (!s.name.is_empty()).then_some(s)
        })
        .collect()
}

#[cfg(windows)]
fn platform() -> Result<Vec<Service>, String> {
    let root = std::env::var_os("SystemRoot").ok_or("Windows directory unavailable.")?;
    let mut cmd = Command::new(
        std::path::PathBuf::from(root).join(r"System32\WindowsPowerShell\v1.0\powershell.exe"),
    );
    cmd.args(["-NoProfile", "-NonInteractive", "-Command", r#"
        $ErrorActionPreference='Stop'
        [Console]::OutputEncoding=[Text.UTF8Encoding]::new($false)
        $deps=@{}
        Get-Service -ErrorAction SilentlyContinue | ForEach-Object {
            try { $deps[$_.Name]=@($_.ServicesDependedOn | ForEach-Object { $_.Name }) } catch { }
        }
        $items=@(Get-CimInstance Win32_Service | ForEach-Object {
            [PSCustomObject]@{name=$_.Name; description=$_.DisplayName; state=$_.State; pid=$_.ProcessId; dependencies=@($deps[$_.Name] | Where-Object { $_ })}
        })
        ConvertTo-Json -InputObject $items -Depth 4 -Compress
    "#]);
    serde_json::from_slice(&output(cmd, false)?)
        .map_err(|_| "Could not read Windows service records.".into())
}

#[cfg(target_os = "macos")]
fn platform() -> Result<Vec<Service>, String> {
    let mut cmd = Command::new("/bin/launchctl");
    cmd.arg("list");
    let bytes = output(cmd, false)?;
    Ok(String::from_utf8_lossy(&bytes)
        .lines()
        .skip(1)
        .filter_map(|line| {
            let mut fields = line.split_whitespace();
            let pid = fields.next()?.parse().unwrap_or_default();
            let status = fields.next()?;
            Some(Service {
                name: fields.next()?.into(),
                pid,
                state: if pid > 0 { "Running" } else { "Idle" }.into(),
                description: format!("Last exit status {status}"),
                ..Default::default()
            })
        })
        .collect())
}

#[cfg(not(any(windows, target_os = "linux", target_os = "macos")))]
fn platform() -> Result<Vec<Service>, String> {
    Err("Service monitoring is unavailable on this system.".into())
}

#[test]
fn parses_links_without_inventing_dependencies() {
    let list = systemd(
        "Id=a.service\nDescription=Test=a\nMainPID=17\nSubState=running\nRequires=b.service c.target\nWants=b.service d.service\n\nId=b.service\nSubState=dead\n",
    );
    assert_eq!(list.len(), 2);
    assert_eq!(list[0].dependencies, ["b.service", "d.service"]);
    assert!(list[0].matches("test=a") && list[0].running());
    assert!(!list[1].running() && list[1].pid == 0);
}

#[test]
fn service_link_is_disabled_when_a_pid_is_reused_or_unverified() {
    let mut service = Service {
        pid: 42,
        ..Default::default()
    };
    let original = Identity {
        pid: 42,
        started: 100,
    };
    let mut task = Task {
        id: original,
        ..Default::default()
    };
    service.bind(&HashMap::from([(42, original)]));
    assert!(service.task(&HashMap::from([(original, &task)])).is_some());
    task.id.started += 1;
    assert!(service.task(&HashMap::from([(task.id, &task)])).is_none());
    task.id.started = 0;
    service.bind(&HashMap::from([(42, task.id)]));
    assert!(service.process.is_none());
}
