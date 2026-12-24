"""Run the packaged default command in a POSIX terminal with demo data."""

import argparse
import os
from pathlib import Path
import pty
import select
import signal
import subprocess
import tempfile
import termios
import time

from release import COMMANDS, TARGETS, checked_contents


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


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--target", required=True, choices=[target for target in TARGETS if "-windows-" not in target])
    parser.add_argument("archive", type=Path)
    args = parser.parse_args()
    contents = checked_contents(args.archive, args.target)
    with tempfile.TemporaryDirectory(prefix="taskwiz-tui-") as temp:
        for command in COMMANDS:
            binary = Path(temp) / command
            binary.write_bytes(contents[command])
            binary.chmod(0o755)
            for stop_signal in (None, signal.SIGTERM, signal.SIGHUP, signal.SIGINT):
                smoke_tui(binary, stop_signal)
