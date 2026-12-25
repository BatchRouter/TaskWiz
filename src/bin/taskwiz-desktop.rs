// The app menu starts this one. On Windows it opens no terminal behind the window.
#![cfg_attr(windows, windows_subsystem = "windows")]

fn main() -> std::process::ExitCode {
    taskwiz::run()
}
