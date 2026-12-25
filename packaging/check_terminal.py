"""Runs the packaged commands in a terminal with demo data, and opens their windows on Linux. BuildWiz runs it."""

import os
from pathlib import Path
import select
import signal
import subprocess
import sys
import tarfile
import tempfile
import time

if sys.platform == "win32":
    sys.exit()  # Windows has no such terminal.

import pty
import termios


def wait_for_terminal_output(master, expected):
    deadline = time.monotonic() + 10
    output = bytearray()
    while (remaining := deadline - time.monotonic()) > 0:
        readable, _, _ = select.select([master], [], [], remaining)
        if readable:
            output.extend(os.read(master, 16384))
            if all(sequence in output for sequence in expected):
                return
    raise ValueError(f"Expected terminal output {expected!r}; received {bytes(output[-512:])!r}")


def smoke_tui(binary, stop_signal=None):
    """End the monitor with q, or with a signal, and expect a restored terminal."""
    master, slave = pty.openpty()
    try:
        termios.tcsetwinsize(slave, (30, 120))
        original = termios.tcgetattr(slave)
        env = os.environ | {"TERM": "xterm-256color"}
        with subprocess.Popen(
            [str(binary), "--demo"], stdin=slave, stdout=slave, stderr=slave, env=env, start_new_session=True,
        ) as app:
            try:
                wait_for_terminal_output(master, (b"\x1b[?1049h", b"TaskWiz"))
                if stop_signal is None:
                    os.write(master, b"q")
                else:
                    app.send_signal(stop_signal)
                wait_for_terminal_output(master, (b"\x1b[?1049l",))
                if app.wait(timeout=10) != 0:
                    raise ValueError(f"{binary.name} did not exit cleanly")
                if termios.tcgetattr(slave) != original:
                    raise ValueError(f"{binary.name} did not restore terminal settings")
            finally:
                if app.poll() is None:
                    app.kill()
    finally:
        os.close(slave)
        os.close(master)


def open_window(binary):
    subprocess.run(["xvfb-run", "-a", "bash", "-euo", "pipefail", "-c", """
        unset WAYLAND_DISPLAY
        "$1" --demo desktop &
        child=$!
        trap "kill $child 2>/dev/null || true" EXIT
        timeout 20s xdotool search --sync --onlyvisible --name "^TaskWiz$"
        """, "_", str(binary)], env=os.environ | {"LIBGL_ALWAYS_SOFTWARE": "1", "WINIT_UNIX_BACKEND": "x11"}, check=True)


if __name__ == "__main__":
    with tempfile.TemporaryDirectory(prefix="taskwiz-terminal-") as temp, tarfile.open(sys.argv[1]) as archive:
        for command in ("twz", "taskwiz"):
            archive.extract(command, temp, filter="data")
            binary = Path(temp) / command
            for stop_signal in (None, signal.SIGTERM, signal.SIGHUP, signal.SIGINT):
                smoke_tui(binary, stop_signal)
            if sys.platform == "linux":
                open_window(binary)
