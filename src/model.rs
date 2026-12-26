use serde::Serialize;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize)]
pub struct Identity {
    pub pid: u32,
    pub started: u64,
}
#[derive(Clone, Debug, Default, Serialize)]
pub struct Task {
    pub id: Identity,
    pub name: String,
    pub parent: Option<u32>,
    pub status: String,
    pub path: String,
    /// CPU usage as a percentage of the whole computer.
    pub cpu: f32,
    /// Resident memory in bytes.
    pub memory: u64,
    pub read_per_sec: u64,
    pub write_per_sec: u64,
    pub can_end: bool,
    #[cfg(feature = "desktop")]
    #[serde(skip)]
    pub totals: [u64; 3],
    #[cfg(feature = "desktop")]
    #[serde(skip)]
    pub runtime: u64,
}
#[derive(Clone, Debug, Default, Serialize)]
pub struct Snapshot {
    pub cpu: f32,
    pub memory_used: u64,
    pub memory_total: u64,
    pub tasks: Vec<Task>,
    #[cfg(feature = "desktop")]
    #[serde(skip)]
    pub machine: crate::machine::Machine,
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Sort {
    Name,
    Pid,
    #[default]
    Cpu,
    Memory,
    Read,
    Write,
}
impl Sort {
    pub const ALL: [Self; 6] = [
        Self::Name,
        Self::Pid,
        Self::Cpu,
        Self::Memory,
        Self::Read,
        Self::Write,
    ];
    pub fn label(self) -> &'static str {
        match self {
            Self::Name => "Name",
            Self::Pid => "PID",
            Self::Cpu => "CPU",
            Self::Memory => "Memory",
            Self::Read => "Read/s",
            Self::Write => "Write/s",
        }
    }
    pub fn descending(self) -> bool {
        !matches!(self, Self::Name | Self::Pid)
    }
}
pub fn rows<'a>(s: &'a Snapshot, query: &str, sort: Sort, descending: bool) -> Vec<&'a Task> {
    let q = query.trim().to_lowercase();
    let mut list: Vec<_> = s
        .tasks
        .iter()
        .filter(|t| {
            q.is_empty() || t.name.to_lowercase().contains(&q) || t.id.pid.to_string().contains(&q)
        })
        .collect();
    list.sort_by(|a, b| {
        let c = match sort {
            Sort::Name => a.name.to_lowercase().cmp(&b.name.to_lowercase()),
            Sort::Pid => a.id.pid.cmp(&b.id.pid),
            Sort::Cpu => a.cpu.total_cmp(&b.cpu),
            Sort::Memory => a.memory.cmp(&b.memory),
            Sort::Read => a.read_per_sec.cmp(&b.read_per_sec),
            Sort::Write => a.write_per_sec.cmp(&b.write_per_sec),
        };
        (if descending { c.reverse() } else { c }).then(a.id.pid.cmp(&b.id.pid))
    });
    list
}
/// Memory keeps binary units. Disk and network amounts use `wiz_base::size`.
pub fn bytes(n: u64) -> String {
    let mut f = n as f64;
    for unit in ["B", "KiB", "MiB", "GiB", "TiB"] {
        if f < 1024.0 || unit == "TiB" {
            return if unit == "B" {
                format!("{n} B")
            } else {
                format!("{f:.1} {unit}")
            };
        }
        f /= 1024.0;
    }
    unreachable!()
}
