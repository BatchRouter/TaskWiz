<p align="center"><img src=".github/wiz-mark.svg" width="96" height="96" alt=""></p>
<h1 align="center">TaskWiz</h1>
<p align="center">See which programs use your processor, memory and disk, from the desktop or the terminal.</p>

## Install

**[Download the universal installer for TaskWiz (.ewz)](https://github.com/BatchRouter/TaskWiz/releases/latest/download/TaskWiz-Setup.ewz)**

Windows, macOS and Linux, on x64 and ARM64.

Open the file with [ExeWiz](https://batchrouter.github.io/ExeWiz/). To install several apps at once, use [StoreWiz](https://batchrouter.github.io/StoreWiz/). Native downloads are also available below. [Installer SHA-256 checksums](https://github.com/BatchRouter/TaskWiz/releases/latest/download/SHA256SUMS)

---

| System | Installer | Without installing |
| --- | --- | --- |
| Every system, with [ExeWiz](https://github.com/BatchRouter/ExeWiz) | [TaskWiz-Setup.ewz](https://github.com/BatchRouter/TaskWiz/releases/download/v0.3.3/TaskWiz-Setup.ewz) |  |
| Windows x64 | [Setup](https://github.com/BatchRouter/TaskWiz/releases/download/v0.3.3/taskwiz-windows-x64-setup.exe) | [ZIP](https://github.com/BatchRouter/TaskWiz/releases/download/v0.3.3/taskwiz-0.3.3-x86_64-pc-windows-msvc.zip) |
| Windows ARM64 | [Setup](https://github.com/BatchRouter/TaskWiz/releases/download/v0.3.3/taskwiz-windows-arm64-setup.exe) | [ZIP](https://github.com/BatchRouter/TaskWiz/releases/download/v0.3.3/taskwiz-0.3.3-aarch64-pc-windows-msvc.zip) |
| macOS 11 or later | [Disk image](https://github.com/BatchRouter/TaskWiz/releases/download/v0.3.3/taskwiz-macos-universal.dmg), [Package](https://github.com/BatchRouter/TaskWiz/releases/download/v0.3.3/taskwiz-macos-universal.pkg) | [Apple silicon](https://github.com/BatchRouter/TaskWiz/releases/download/v0.3.3/taskwiz-0.3.3-aarch64-apple-darwin.tar.gz), [Intel](https://github.com/BatchRouter/TaskWiz/releases/download/v0.3.3/taskwiz-0.3.3-x86_64-apple-darwin.tar.gz) |
| Linux x64 | [DEB](https://github.com/BatchRouter/TaskWiz/releases/download/v0.3.3/taskwiz-linux-x64.deb), [RPM](https://github.com/BatchRouter/TaskWiz/releases/download/v0.3.3/taskwiz-linux-x64.rpm) | [AppImage](https://github.com/BatchRouter/TaskWiz/releases/download/v0.3.3/taskwiz-linux-x64.AppImage), [tar.gz](https://github.com/BatchRouter/TaskWiz/releases/download/v0.3.3/taskwiz-0.3.3-x86_64-unknown-linux-gnu.tar.gz) |
| Linux ARM64 | [DEB](https://github.com/BatchRouter/TaskWiz/releases/download/v0.3.3/taskwiz-linux-arm64.deb), [RPM](https://github.com/BatchRouter/TaskWiz/releases/download/v0.3.3/taskwiz-linux-arm64.rpm) | [AppImage](https://github.com/BatchRouter/TaskWiz/releases/download/v0.3.3/taskwiz-linux-arm64.AppImage), [tar.gz](https://github.com/BatchRouter/TaskWiz/releases/download/v0.3.3/taskwiz-0.3.3-aarch64-unknown-linux-gnu.tar.gz) |

The Windows setup, DEB and RPM put TaskWiz in the app menu and `twz` on your `PATH`. On macOS the disk image and the package have the app. The package also puts the commands on your `PATH`, and the archives have the commands only. [SHA256SUMS](https://github.com/BatchRouter/TaskWiz/releases/download/v0.3.3/SHA256SUMS) lists the checksum of every file. The programs are not signed by Microsoft or Apple, so your system can warn when you open one. On Linux you need glibc 2.35 or later and OpenGL.

You can also install the commands for your account with a script from the release. It downloads the archive and checks it against `SHA256SUMS`:

| System | Script | Command |
| --- | --- | --- |
| Windows, in 64-bit PowerShell | [install.ps1](https://github.com/BatchRouter/TaskWiz/releases/download/v0.3.3/install.ps1) | `./install.ps1 -Tag v0.3.3` |
| macOS and Linux | [install.sh](https://github.com/BatchRouter/TaskWiz/releases/download/v0.3.3/install.sh) | `sh install.sh v0.3.3` |

The Windows script creates a Start menu shortcut. Use `-NoPath` to leave PATH alone.

[Website](https://batchrouter.github.io/TaskWiz/) · [Downloads](https://github.com/BatchRouter/TaskWiz/releases) · [Docs](https://batchrouter.github.io/DocWiz/taskwiz/)

![TaskWiz desktop with simulated processes and activity charts](docs/assets/taskwiz-desktop.png)

## Quick start

### Choose a view

Run `twz` in a terminal to see what is using your computer. `twz desktop` shows the same live measurements in a window. Search by name or PID, compare processes, and pause the display to look at one row.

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
| Delete | Resume with p if paused, then review the process. Y confirms and Esc cancels |
| ? | Open keyboard help |
| q or Ctrl+C | Quit |

### Desktop pages

Open **View** on Processes to choose columns, compact rows, activity charts and the details pane. Press Ctrl+F or ⌘F to search. **Settings** lets you save the opening page, view options, refresh interval (0.5 to 5 seconds), chart history (30 seconds to 5 minutes) and low-space threshold. Demo mode keeps changes in memory.

- **Performance** shows logical CPU activity, memory, swap, uptime, process I/O and available graphics counters.
- **App history** adds up observed CPU time and I/O by process name. Peak memory is the largest single instance observed. After 4,096 names, TaskWiz drops the oldest inactive entries first. Reset clears the session totals.
- **[Services](docs/assets/taskwiz-services.png)** shows running services by default. Expand a service to see its process, dependencies, dependents and shared process where available. Select its PID to inspect it in Processes. Windows uses PowerShell and CIM. Linux shows loaded systemd services and their Requires and Wants links. On macOS, launchd lists jobs in the current domain without dependency links.
- **[Storage](docs/assets/taskwiz-storage.png)** shows capacity, available space and device I/O counters where reported. Choose **Check SMART** to read physical drive health with [smartmontools](https://www.smartmontools.org/). TaskWiz looks for a standard installation of `smartctl` with JSON support. It requests no extra privileges and starts no self-test. A drive can be unavailable because it is asleep, access is restricted or the device does not expose SMART data.
- **Network** shows traffic, error counters and addresses for each interface. Virtual adapters can count the same traffic more than once.
- **Health** brings together space warnings, available memory, network errors, the latest SMART result and temperature sensors that the OS exposes.

Services refresh every 10 seconds, volumes every 15 seconds and hardware sensors every 5 seconds while their pages are open. SMART runs on request. Pause freezes the view. TaskWiz keeps only the newest process sample while paused.

In the desktop app, click a heading to sort, then choose a row to see its executable path, parent PID, memory, CPU and I/O activity. The row selection follows the same process when the order changes. The desktop uses [DesignWiz](https://batchrouter.github.io/DesignWiz/) icons and [CoreWiz](https://github.com/BatchRouter/CoreWiz) controls.

## Features

### What the numbers mean

- CPU is the percentage of total processing capacity across all logical CPUs. Individual values are sampled over time and may differ from other monitors.
- Memory shows each process's resident footprint. Shared pages can be counted in more than one process.
- Reads and writes show average bytes per second between samples. On Windows the counters can include device and network I/O. They do not measure physical disk throughput.
- A missing path or zero activity may mean the operating system restricted access. New processes need a second sample to show rates.

### End a process

Save work and try the app’s normal Quit command first. Ending a process can lose unsaved work. Review the process name and PID before confirming. TaskWiz checks its creation time again to avoid acting on a different program that reused the PID.

The terminal quotes process names with control or direction characters and shows those characters as escapes. JSON preserves the original name when decoded.

On Windows, TaskWiz checks the session and excludes critical and protected processes. On supported Linux kernels it sends SIGTERM to an eligible process belonging to the current user. The app can respond by cleaning up or declining to exit. macOS currently supports monitoring only. Neither interface requests administrator access. The snapshot command cannot end a process.

## Research and benchmarks

Use `twz list --demo --json` to compare output on the same simulated processes. This fixture skips live [process sampling](src/engine.rs). Report the OS, process count and sampling interval when measuring the cost of live updates.

## Build from source

Keep `wiz-ui`, `wiz-icons` and the Linux `winit` patch on the same DesignWiz revision. After updating the lockfile, check that process icons and text scale together in the desktop app.

### Build and test

Use Rust 1.95 or later. On Linux you also need the packages that [BuildWiz](https://github.com/BatchRouter/BuildWiz/blob/main/scripts/app.py) lists as `LINUX_BUILD`.

```sh
cargo build --locked --release --bins
cargo test --locked
cargo clippy --locked --all-targets -- -D warnings
cargo run --locked --no-default-features --bin twz -- tui
```

The terminal-only build omits the desktop. To exercise process control against a disposable child on Windows or Linux, run `cargo test --locked --lib end_only_the_identified_test_child -- --ignored`. This test first checks that an incorrect creation time is rejected.

To see changes in the window while you write them, use [live mode](https://github.com/BatchRouter/CoreWiz/blob/dev/AI/instructions/live.md) from CoreWiz.

## The Wiz family

TaskWiz shows what your programs are doing. [SpaceWiz](https://batchrouter.github.io/SpaceWiz/) shows what fills a disk, and [BenchWiz](https://batchrouter.github.io/BenchWiz/) measures how long a command takes. Browse [StartWiz](https://batchrouter.github.io/StartWiz/), read the [suite documentation](https://batchrouter.github.io/DocWiz/), or explore the [CoreWiz developer workspace](https://github.com/BatchRouter/CoreWiz). The Wiz family is published by [BatchRouter](https://batchrouter.com).

## License

TaskWiz uses the [Apache 2.0 license](LICENSE).
