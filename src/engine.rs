use crate::model::{Identity, Snapshot, Task};
use std::collections::HashMap;
use std::time::Instant;
use sysinfo::{MemoryRefreshKind, ProcessRefreshKind, ProcessesToUpdate, System, UpdateKind};

#[cfg(any(windows, target_os = "linux"))]
const STALE_TASK: &str = "The task has exited or its PID was reused.";

#[derive(Clone, Copy)]
struct Counters {
    cpu_ms: u64,
    read: u64,
    written: u64,
}

impl Counters {
    fn rates(self, previous: Self, elapsed: f64, logical_cpus: usize) -> (f32, u64, u64) {
        let cpu_ms = self.cpu_ms.saturating_sub(previous.cpu_ms) as f64;
        let cpu = cpu_ms / (10.0 * elapsed * logical_cpus as f64);
        let read = self.read.saturating_sub(previous.read) as f64 / elapsed;
        let written = self.written.saturating_sub(previous.written) as f64 / elapsed;
        (cpu.clamp(0.0, 100.0) as f32, read as u64, written as u64)
    }
}

pub struct Engine {
    system: Option<System>,
    #[cfg(feature = "desktop")]
    pub network: Option<sysinfo::Networks>,
    platform: platform::Sampler,
    previous_time: Option<Instant>,
    previous: HashMap<Identity, Counters>,
}

impl Engine {
    pub fn new() -> Self {
        Self {
            system: System::new().ok(),
            #[cfg(feature = "desktop")]
            network: None,
            platform: platform::Sampler::new(),
            previous_time: None,
            previous: HashMap::new(),
        }
    }

    pub fn sample(&mut self) -> Snapshot {
        if self.system.is_none() {
            self.system = System::new().ok();
        }
        let Some(system) = self.system.as_mut() else {
            return Snapshot::default();
        };
        system.refresh_memory_specifics(MemoryRefreshKind::nothing().with_ram().with_swap());
        system.refresh_cpu_usage();
        system.refresh_processes_specifics(
            ProcessesToUpdate::All,
            true,
            ProcessRefreshKind::nothing()
                .without_tasks()
                .with_cpu()
                .with_memory()
                .with_disk_usage()
                .with_exe(UpdateKind::OnlyIfNotSet),
        );

        let now = Instant::now();
        let elapsed = self
            .previous_time
            .replace(now)
            .map(|then| now.duration_since(then).as_secs_f64());
        let logical_cpus = system.cpus().len().max(1);
        let mut current = HashMap::with_capacity(system.processes().len());
        let mut tasks = Vec::with_capacity(system.processes().len());

        for process in system.processes().values() {
            let (started, can_end) = self.platform.inspect(process);
            let id = Identity {
                pid: process.pid().as_u32(),
                started,
            };
            let io = process.disk_usage();
            let counters = Counters {
                cpu_ms: process.accumulated_cpu_time(),
                read: io.total_read_bytes,
                written: io.total_written_bytes,
            };
            let rates = elapsed
                .filter(|seconds| *seconds > 0.0 && id.started != 0)
                .zip(self.previous.get(&id))
                .map(|(seconds, previous)| counters.rates(*previous, seconds, logical_cpus))
                .unwrap_or_default();
            current.insert(id, counters);

            let path = process.exe();
            // Windows can obtain the executable directly from the sampling handle.
            let name = if cfg!(windows) {
                path.and_then(std::path::Path::file_name)
                    .unwrap_or(process.name())
            } else {
                process.name()
            };
            tasks.push(Task {
                id,
                name: name.to_string_lossy().into_owned(),
                parent: process.parent().map(|pid| pid.as_u32()),
                status: process.status().to_string(),
                path: path
                    .map(|path| path.to_string_lossy().into_owned())
                    .unwrap_or_default(),
                cpu: rates.0,
                memory: process.memory(),
                read_per_sec: rates.1,
                write_per_sec: rates.2,
                can_end,
                #[cfg(feature = "desktop")]
                totals: [counters.cpu_ms, counters.read, counters.written],
                #[cfg(feature = "desktop")]
                runtime: process.run_time(),
            });
        }
        self.previous = current;

        Snapshot {
            cpu: system.global_cpu_usage(),
            memory_used: system.used_memory(),
            memory_total: system.total_memory(),
            tasks,
            #[cfg(feature = "desktop")]
            machine: crate::machine::Machine::sample(system, self.network.as_mut(), elapsed),
        }
    }
}

pub fn end(id: Identity) -> Result<(), String> {
    if id.pid == std::process::id() {
        return Err("TaskWiz cannot end itself.".into());
    }
    if id.pid <= 1 {
        return Err("This is a protected system task.".into());
    }
    if id.started == 0 {
        return Err("The task's identity could not be verified.".into());
    }
    platform::end(id)
}

#[cfg(windows)]
mod platform {
    use super::{Identity, STALE_TASK};
    use std::io;
    use std::mem::size_of;
    use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
    use sysinfo::Process;
    use windows_sys::Win32::Foundation::{
        ERROR_INVALID_PARAMETER, FILETIME, WAIT_OBJECT_0, WAIT_TIMEOUT,
    };
    use windows_sys::Win32::System::RemoteDesktop::ProcessIdToSessionId;
    use windows_sys::Win32::System::Threading::{
        GetProcessInformation, GetProcessTimes, IsProcessCritical, OpenProcess,
        PROCESS_PROTECTION_LEVEL_INFORMATION, PROCESS_QUERY_LIMITED_INFORMATION,
        PROCESS_SYNCHRONIZE, PROCESS_TERMINATE, PROTECTION_LEVEL_NONE, ProcessProtectionLevelInfo,
        TerminateProcess, WaitForSingleObject,
    };

    pub struct Sampler {
        session: Option<u32>,
    }

    impl Sampler {
        pub fn new() -> Self {
            Self {
                session: session_id(std::process::id()).ok(),
            }
        }

        pub fn inspect(&self, process: &Process) -> (u64, bool) {
            let pid = process.pid().as_u32();
            let may_end = pid > 4
                && pid != std::process::id()
                && process.exe().is_some()
                && self.session.is_some_and(|session| session != 0);
            let terminable = may_end
                .then(|| open_for_termination(pid))
                .and_then(Result::ok);
            let has_terminate_access = terminable.is_some();
            let handle = terminable.or_else(|| open(pid, PROCESS_QUERY_LIMITED_INFORMATION).ok());
            let Some(handle) = handle else {
                return (0, false);
            };
            let Ok(started) = creation_time(&handle) else {
                return (0, false);
            };
            let unix_seconds = (started / 10_000_000).saturating_sub(11_644_473_600);
            if started == 0 || unix_seconds != process.start_time() {
                return (0, false);
            }
            let can_end = has_terminate_access
                && self
                    .session
                    .is_some_and(|session| check_target(&handle, pid, session).is_ok());
            (started, can_end)
        }
    }

    fn open(pid: u32, access: u32) -> io::Result<OwnedHandle> {
        // The returned handle owns one reference to this process object.
        let raw = unsafe { OpenProcess(access, 0, pid) };
        if raw.is_null() {
            return Err(io::Error::last_os_error());
        }
        Ok(unsafe { OwnedHandle::from_raw_handle(raw) })
    }

    fn open_for_termination(pid: u32) -> io::Result<OwnedHandle> {
        open(
            pid,
            PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_TERMINATE | PROCESS_SYNCHRONIZE,
        )
    }

    fn creation_time(handle: &OwnedHandle) -> io::Result<u64> {
        let mut creation = FILETIME::default();
        let mut exit = FILETIME::default();
        let mut kernel = FILETIME::default();
        let mut user = FILETIME::default();
        let result = unsafe {
            GetProcessTimes(
                handle.as_raw_handle(),
                &mut creation,
                &mut exit,
                &mut kernel,
                &mut user,
            )
        };
        if result == 0 {
            return Err(io::Error::last_os_error());
        }
        Ok((u64::from(creation.dwHighDateTime) << 32) | u64::from(creation.dwLowDateTime))
    }

    fn session_id(pid: u32) -> io::Result<u32> {
        let mut session = 0;
        if unsafe { ProcessIdToSessionId(pid, &mut session) } == 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(session)
    }

    fn check_target(handle: &OwnedHandle, pid: u32, own_session: u32) -> Result<(), String> {
        let raw = handle.as_raw_handle();
        match unsafe { WaitForSingleObject(raw, 0) } {
            WAIT_OBJECT_0 => return Err(STALE_TASK.into()),
            WAIT_TIMEOUT => {}
            _ => {
                return Err(format!(
                    "Could not verify the task state. {}",
                    io::Error::last_os_error()
                ));
            }
        }
        // The process object remains referenced by the handle during the PID-based session check.
        let session = session_id(pid)
            .map_err(|error| format!("Could not verify the task session. {error}"))?;
        if session == 0 || session != own_session {
            return Err("This task belongs to Windows services or another session.".into());
        }
        let mut critical = 0;
        if unsafe { IsProcessCritical(raw, &mut critical) } == 0 {
            return Err(format!(
                "Could not check whether the task is critical. {}",
                io::Error::last_os_error()
            ));
        }
        if critical != 0 {
            return Err("Windows marks this task as critical.".into());
        }
        let mut protection = PROCESS_PROTECTION_LEVEL_INFORMATION::default();
        let result = unsafe {
            GetProcessInformation(
                raw,
                ProcessProtectionLevelInfo,
                (&mut protection as *mut PROCESS_PROTECTION_LEVEL_INFORMATION).cast(),
                size_of::<PROCESS_PROTECTION_LEVEL_INFORMATION>() as u32,
            )
        };
        if result == 0 {
            return Err(format!(
                "Could not verify task protection. {}",
                io::Error::last_os_error()
            ));
        }
        if protection.ProtectionLevel != PROTECTION_LEVEL_NONE {
            return Err("Windows marks this task as protected.".into());
        }
        Ok(())
    }

    pub fn end(id: Identity) -> Result<(), String> {
        if id.pid <= 4 {
            return Err("This is a protected Windows system task.".into());
        }
        let handle = open_for_termination(id.pid).map_err(|error| {
            if error.raw_os_error() == Some(ERROR_INVALID_PARAMETER as i32) {
                STALE_TASK.into()
            } else {
                format!("Could not open the task with permission to end it. {error}")
            }
        })?;
        let started = creation_time(&handle)
            .map_err(|error| format!("Could not verify the task's identity. {error}"))?;
        if started != id.started {
            return Err(STALE_TASK.into());
        }
        let own_session = session_id(std::process::id())
            .map_err(|error| format!("Could not verify the TaskWiz session. {error}"))?;
        check_target(&handle, id.pid, own_session)?;
        if unsafe { TerminateProcess(handle.as_raw_handle(), 1) } == 0 {
            return Err(format!(
                "Windows could not end the task. {}",
                io::Error::last_os_error()
            ));
        }
        Ok(())
    }
}

#[cfg(target_os = "linux")]
mod platform {
    use super::{Identity, STALE_TASK};
    use std::fs::{self, File};
    use std::io::{self, Read};
    use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
    use std::os::unix::fs::MetadataExt;
    use std::path::PathBuf;
    use sysinfo::{Process, System};

    #[derive(Debug, PartialEq, Eq)]
    pub(super) struct ProcStat {
        pub started: u64,
        pub alive: bool,
        pub kernel: bool,
    }

    pub struct Sampler {
        can_signal: bool,
        uid: u32,
        clock_ticks: u64,
        boot_time: Option<u64>,
    }

    impl Sampler {
        pub fn new() -> Self {
            let can_signal = proc_matches_namespace()
                && pidfd_open(std::process::id())
                    .and_then(|fd| send_signal(&fd, 0))
                    .is_ok();
            Self {
                can_signal,
                uid: unsafe { libc::geteuid() },
                clock_ticks: unsafe { libc::sysconf(libc::_SC_CLK_TCK) }.max(1) as u64,
                boot_time: System::boot_time().ok(),
            }
        }

        pub fn inspect(&self, process: &Process) -> (u64, bool) {
            let pid = process.pid().as_u32();
            let directory = proc_path(pid);
            let Some(stat) = fs::read(directory.join("stat"))
                .ok()
                .and_then(|data| stat_identity(&data))
            else {
                return (0, false);
            };
            let started = stat.started;
            if self
                .boot_time
                .map(|boot| boot.saturating_add(started / self.clock_ticks))
                != Some(process.start_time())
            {
                return (0, false);
            }
            let can_end = started != 0
                && stat.alive
                && !stat.kernel
                && pid > 1
                && pid != std::process::id()
                && self.can_signal
                && self.uid != 0
                && fs::metadata(directory).is_ok_and(|metadata| metadata.uid() == self.uid);
            (started, can_end)
        }
    }

    fn proc_matches_namespace() -> bool {
        fs::read_link("/proc/self")
            .is_ok_and(|path| path.as_os_str() == std::process::id().to_string().as_str())
    }

    fn proc_path(pid: u32) -> PathBuf {
        PathBuf::from(format!("/proc/{pid}"))
    }

    fn pidfd_open(pid: u32) -> io::Result<OwnedFd> {
        let fd = unsafe { libc::syscall(libc::SYS_pidfd_open, pid, 0u32) };
        if fd < 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(unsafe { OwnedFd::from_raw_fd(fd as i32) })
    }

    fn send_signal(handle: &OwnedFd, signal: libc::c_int) -> io::Result<()> {
        let result = unsafe {
            libc::syscall(
                libc::SYS_pidfd_send_signal,
                handle.as_raw_fd(),
                signal,
                std::ptr::null::<libc::siginfo_t>(),
                0u32,
            )
        };
        if result < 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(())
    }

    pub(super) fn stat_identity(data: &[u8]) -> Option<ProcStat> {
        // The command name may contain whitespace, parentheses, or non-UTF-8 bytes.
        let command_end = data.iter().rposition(|&byte| byte == b')')?;
        let fields = std::str::from_utf8(data.get(command_end + 1..)?).ok()?;
        let mut fields = fields.split_ascii_whitespace();
        let state = fields.next()?;
        let flags: libc::c_ulong = fields.nth(5)?.parse().ok()?;
        let started = fields.nth(12)?.parse().ok()?;
        Some(ProcStat {
            started,
            alive: !matches!(state, "Z" | "X" | "x"),
            kernel: flags & libc::PF_KTHREAD as libc::c_ulong != 0,
        })
    }

    fn open_stat(directory: &File) -> io::Result<File> {
        let fd = unsafe {
            libc::openat(
                directory.as_raw_fd(),
                c"stat".as_ptr(),
                libc::O_RDONLY | libc::O_CLOEXEC,
            )
        };
        if fd < 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(unsafe { File::from_raw_fd(fd) })
    }

    fn task_error(action: &str, error: io::Error) -> String {
        match error.raw_os_error() {
            Some(libc::ESRCH | libc::ENOENT) => STALE_TASK.into(),
            Some(libc::ENOSYS) => "Safe task termination requires Linux pidfd support.".into(),
            _ => format!("{action} {error}"),
        }
    }

    pub fn end(id: Identity) -> Result<(), String> {
        if !proc_matches_namespace() {
            return Err(
                "Could not verify that /proc lists tasks in the current PID namespace.".into(),
            );
        }
        let directory = File::open(proc_path(id.pid))
            .map_err(|error| task_error("Could not access the task.", error))?;
        let handle = pidfd_open(id.pid)
            .map_err(|error| task_error("Could not open a safe task handle.", error))?;
        // Opening stat relative to the original proc directory fails if that process was reaped.
        // This verifies the same generation even if the numeric PID was reused during opening.
        let mut stat = Vec::new();
        open_stat(&directory)
            .and_then(|mut file| file.read_to_end(&mut stat))
            .map_err(|error| task_error("Could not read the task's identity.", error))?;
        let stat = stat_identity(&stat).ok_or("Could not read the task's start time.")?;
        if stat.started != id.started || !stat.alive {
            return Err(STALE_TASK.into());
        }
        if stat.kernel {
            return Err("This is a protected kernel task.".into());
        }
        let owner = directory
            .metadata()
            .map_err(|error| task_error("Could not verify the task owner.", error))?
            .uid();
        if owner == 0 || owner != unsafe { libc::geteuid() } {
            return Err("This is a system task or belongs to another user.".into());
        }
        send_signal(&handle, libc::SIGTERM)
            .map_err(|error| task_error("Could not send the termination signal.", error))
    }
}

#[cfg(not(any(windows, target_os = "linux")))]
mod platform {
    use super::Identity;
    use sysinfo::Process;

    pub struct Sampler;

    impl Sampler {
        pub fn new() -> Self {
            Self
        }

        pub fn inspect(&self, process: &Process) -> (u64, bool) {
            (process.start_time(), false)
        }
    }

    pub fn end(_: Identity) -> Result<(), String> {
        Err("Safe task termination is unavailable on this operating system.".into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rates_use_elapsed_time_and_whole_machine_cpu() {
        let first = Counters {
            cpu_ms: 100,
            read: 100,
            written: 100,
        };
        let second = Counters {
            cpu_ms: 1100,
            read: 6100,
            written: 4100,
        };
        assert_eq!(second.rates(first, 2.0, 4), (12.5, 3000, 2000));
        assert_eq!(first.rates(second, 2.0, 4), (0.0, 0, 0));
    }

    #[test]
    fn self_and_system_pids_are_protected() {
        assert!(
            end(Identity {
                pid: std::process::id(),
                started: 1
            })
            .is_err()
        );
        assert!(end(Identity { pid: 0, started: 1 }).is_err());
        assert!(end(Identity { pid: 1, started: 1 }).is_err());
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn linux_stat_identity_handles_unusual_names() {
        let stat = b"43 (task ) spaced \xff) S 1 43 43 0 0 0 0 0 0 0 0 0 0 0 20 0 1 0 12345";
        assert_eq!(
            platform::stat_identity(stat),
            Some(platform::ProcStat {
                started: 12345,
                alive: true,
                kernel: false
            })
        );
        let zombie = b"43 (task) Z 1 43 43 0 0 0 0 0 0 0 0 0 0 0 20 0 1 0 12345";
        assert!(!platform::stat_identity(zombie).unwrap().alive);
        let kernel = b"43 (task) S 1 43 43 0 0 2097152 0 0 0 0 0 0 0 0 20 0 1 0 12345";
        assert!(platform::stat_identity(kernel).unwrap().kernel);
        assert_eq!(platform::stat_identity(b"43 (task) S 1 2"), None);
    }
}
