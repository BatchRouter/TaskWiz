<p align="center"><img src="assets/taskwiz.svg" width="96" height="96" alt=""></p>
<h1 align="center">TaskWiz</h1>
<p align="center">A Rust process monitor for the terminal and desktop.</p>

Open **`twz`** in a terminal to see what’s using your computer. Choose **`twz desktop`** for the same live measurements in a window. Search by name or PID, compare processes, and pause the display to inspect one row.

![TaskWiz desktop with simulated processes and activity charts](docs/assets/taskwiz-desktop.png)

## Install

**[Download the universal installer for TaskWiz (.ewz)](https://github.com/BatchRouter/StartWiz/releases/latest/download/TaskWiz-Setup.ewz)**

Windows x64 · Linux x64 · macOS Intel and Apple silicon

Open the file with [ExeWiz](https://batchrouter.github.io/ExeWiz/#download). StartWiz opens with TaskWiz selected and downloads it after you confirm. [Installer SHA-256 checksums](https://github.com/BatchRouter/StartWiz/releases/latest/download/SHA256SUMS)

[Download offline app (.ewz)](https://github.com/BatchRouter/StartWiz/releases/download/v0.3.0/TaskWiz.ewz). Run the downloaded app with [ExeWiz 0.5.0](https://batchrouter.github.io/ExeWiz/#download). [Offline app SHA-256](https://github.com/BatchRouter/StartWiz/releases/download/v0.3.0/SHA256SUMS)

Choose the archive for your system in [TaskWiz releases](https://github.com/BatchRouter/TaskWiz/releases) and compare its SHA-256 digest with the corresponding entry in `SHA256SUMS`. You can extract the archive to a new folder and run the tool directly. If you prefer a per-user installation, download the corresponding installer script from the same release and check its digest too.

| Platform | Native archive | Installer for v0.1.0 |
| --- | --- | --- |
| Windows x64 | `taskwiz-0.1.0-x86_64-pc-windows-msvc.zip` | `./install.ps1 -Tag v0.1.0` in 64-bit PowerShell |
| Linux x64 | `taskwiz-0.1.0-x86_64-unknown-linux-gnu.tar.gz` | `sh install.sh v0.1.0` |
| Intel Mac | `taskwiz-0.1.0-x86_64-apple-darwin.tar.gz` | `sh install.sh v0.1.0` |
| Apple silicon Mac | `taskwiz-0.1.0-aarch64-apple-darwin.tar.gz` | `sh install.sh v0.1.0` |

The installers download a native archive. Extract the archive yourself to work offline. The Windows installer creates a Start menu shortcut. Use `-NoPath` to leave PATH alone. These builds are unsigned. The macOS archives are command-line distributions without Apple notarization.

## Choose a view

```sh
twz
twz desktop
twz tui
twz list --sort memory --limit 10
twz list --filter chrome --json
twz desktop --demo
```

`taskwiz` accepts the same arguments. When input or output is redirected, the default command prints one snapshot and exits. Use `twz list --json` for scripts. The JSON object contains CPU utilization, used and total memory in bytes and a `tasks` array. Use `--demo` for a synthetic, read-only view suitable for screenshots.

| In the terminal | Action |
| --- | --- |
| ↑ / ↓, Home / End, PgUp / PgDn | Move through the process list |
| / | Filter by process name or PID. Enter applies and Esc cancels |
| ← / → or 1–6 | Choose a sort column |
| r | Reverse the sort |
| p | Pause or resume the display |
| Enter | Show process details |
| Delete | Review the process before ending it. Y confirms and Esc cancels |
| ? | Open keyboard help |
| q or Ctrl+C | Quit |

### Desktop pages

Open **View** on Processes to choose columns, compact rows, activity charts and the details pane. Press Ctrl+F or ⌘F to search. **Settings** lets you save the opening page, view options, refresh interval (0.5 to 5 seconds), chart history (30 seconds to 5 minutes) and low-space threshold. Demo mode keeps changes in memory.

- **Performance** shows logical CPU activity, memory, swap, uptime, process I/O and available graphics counters.
- **App history** adds up observed CPU time and I/O by process name. Peak memory is the largest single instance observed. Reset clears the session totals.
- **[Services](docs/assets/taskwiz-services.png)** shows running services by default. Expand a service to see its process, dependencies, dependents and shared process where available. Select its PID to inspect it in Processes. Windows uses PowerShell and CIM. Linux shows loaded systemd services and their Requires and Wants links. On macOS, launchd lists jobs in the current domain without dependency links.
- **[Storage](docs/assets/taskwiz-storage.png)** shows capacity, available space and device I/O counters where reported. Choose **Check SMART** to read physical drive health with [smartmontools](https://www.smartmontools.org/). TaskWiz looks for a standard installation of `smartctl` with JSON support. It requests no extra privileges and starts no self-test. A drive can be unavailable because it is asleep, access is restricted or the device does not expose SMART data.
- **Network** shows traffic, error counters and addresses for each interface. Virtual adapters can count the same traffic more than once.
- **Health** brings together space warnings, available memory, network errors, the latest SMART result and temperature sensors that the OS exposes.

Services refresh every 10 seconds, volumes every 15 seconds and hardware sensors every 5 seconds while their pages are open. SMART runs on request. Pause freezes the view. TaskWiz keeps only the newest process sample while paused.

In the desktop app, click a heading to sort, then choose a row to see its executable path, parent PID, memory, CPU and I/O activity. The row selection follows the same process when the order changes. The desktop uses [DesignWiz](https://batchrouter.github.io/DesignWiz/) icons and [CoreWiz](https://github.com/BatchRouter/CoreWiz) controls.

## What the numbers mean

- CPU is the percentage of total processing capacity across all logical CPUs. Individual values are sampled over time and may differ from other monitors.
- Memory shows each process's resident footprint. Shared pages can be counted in more than one process.
- Reads and writes show average bytes per second between samples. On Windows the counters can include device and network I/O. They do not measure physical disk throughput.
- A missing path or zero activity may mean the operating system restricted access. New processes need a second sample to show rates.

## End a process

Save work and try the app’s normal Quit command first. Ending a process can lose unsaved work. Review the process name and PID before confirming. TaskWiz checks its creation time again to avoid acting on a different program that reused the PID.

On Windows, TaskWiz checks the session and excludes critical and protected processes. On supported Linux kernels it sends SIGTERM to an eligible process belonging to the current user. The app can respond by cleaning up or declining to exit. macOS currently supports monitoring only. Neither interface requests administrator access. The snapshot command cannot end a process.

## Build and test

Use Rust 1.95 or later with the platform dependencies listed in the [native build workflow](.github/workflows/native-release.yml).

```sh
cargo build --locked --release --bins
cargo test --locked
cargo clippy --locked --all-targets -- -D warnings
cargo run --locked --no-default-features --bin twz -- tui
```

The terminal-only build omits the desktop. To exercise process control against a disposable child on Windows or Linux, run `cargo test --locked --lib end_only_the_identified_test_child -- --ignored`. This test first checks that an incorrect creation time is rejected.

[Wiz tools](https://batchrouter.github.io/) · [License](LICENSE)
