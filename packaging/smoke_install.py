"""Exercise the native installer against local copies of the release downloads."""

import argparse
import os
from pathlib import Path
import shutil
import subprocess
import tempfile

from release import BINARY, CHECKSUMS, COMMANDS, PRODUCT, ROOT, TARGETS, binary_name, checked_contents, checksum_manifest, manifest_version, sha256sum


SHELL_DOWNLOAD = """#!/bin/sh
set -eu
while [ "$1" != --output ]; do shift; done
shift
case "$2" in
    "$WIZ_RELEASE_URL/"*) cp "$WIZ_RELEASE_FILES/${2##*/}" "$1" ;;
    *) exit 2 ;;
esac
"""

SHELL_MOVE = """#!/bin/sh
if [ "${WIZ_FAIL_ALIAS:-}" = 1 ] && [ "$2" = "$XDG_BIN_HOME/.taskwiz-install/taskwiz" ]; then
    exit 1
fi
exec "$WIZ_SYSTEM_MV" "$@"
"""

POWERSHELL_DOWNLOAD = r"""
$ErrorActionPreference = 'Stop'
function curl.exe {
    $location = $args[-1]
    if (!$location.StartsWith($env:WIZ_RELEASE_URL + '/')) { throw "Unexpected URL $location" }
    $name = ([uri] $location).Segments[-1]
    Copy-Item -LiteralPath (Join-Path $env:WIZ_RELEASE_FILES $name) -Destination $args[-2]
    $global:LASTEXITCODE = 0
}
$lock = if ($env:WIZ_FAIL_ALIAS -eq '1') {
    [IO.File]::Open((Join-Path $env:LOCALAPPDATA 'TaskWiz\taskwiz.exe'), 'Open', 'Read', 'Read')
}
try {
    & $env:WIZ_INSTALLER $env:WIZ_TAG -NoPath
} finally {
    if ($lock) { $lock.Dispose() }
}
$shortcutPath = Join-Path $env:APPDATA 'Microsoft\Windows\Start Menu\Programs\TaskWiz.lnk'
if (!(Test-Path -LiteralPath $shortcutPath -PathType Leaf)) { throw 'TaskWiz shortcut is missing.' }
$shell = New-Object -ComObject WScript.Shell
$shortcut = $shell.CreateShortcut($shortcutPath)
$expected = Join-Path $env:LOCALAPPDATA 'TaskWiz\twz.exe'
if ($shortcut.TargetPath -ne $expected -or $shortcut.Arguments -ne 'desktop' -or $shortcut.WindowStyle -ne 7) {
    throw 'TaskWiz shortcut does not launch twz desktop.'
}
"""


def smoke_install(archive, target):
    executables = [binary_name(target, command) for command in COMMANDS]
    contents = checked_contents(archive, target)
    tag = "v" + manifest_version()
    with tempfile.TemporaryDirectory(prefix=f"{BINARY}-installer-") as temp:
        # Windows shortcuts expand 8.3 profile aliases such as RUNNER~1.
        work = Path(temp).resolve()
        downloads = work / "release files"
        downloads.mkdir()
        local_archive = downloads / archive.name
        shutil.copyfile(archive, local_archive)
        sums = downloads / CHECKSUMS
        sums.write_bytes(checksum_manifest({archive.name: sha256sum(local_archive)}))
        env = os.environ | {
            "WIZ_RELEASE_URL": f"https://github.com/BatchRouter/{PRODUCT}/releases/download/{tag}",
            "WIZ_RELEASE_FILES": str(downloads),
        }
        if "-windows-" in target:
            profile = work / "user data"
            wrapper = work / "download.ps1"
            wrapper.write_text(POWERSHELL_DOWNLOAD, encoding="ascii")
            env.update({"LOCALAPPDATA": str(profile), "APPDATA": str(work / "roaming data"), "WIZ_INSTALLER": str(ROOT / "install.ps1"), "WIZ_TAG": tag})
            command = ["powershell", "-NoProfile", "-NonInteractive", "-ExecutionPolicy", "Bypass", "-File", str(wrapper)]
            installed = profile / PRODUCT
        else:
            stub = work / "curl"
            stub.write_text(SHELL_DOWNLOAD, encoding="ascii")
            stub.chmod(0o755)
            move_stub = work / "mv"
            move_stub.write_text(SHELL_MOVE, encoding="ascii")
            move_stub.chmod(0o755)
            bin_dir = work / "user bin"
            env.update({"PATH": f"{work}{os.pathsep}{os.environ['PATH']}", "XDG_BIN_HOME": str(bin_dir), "WIZ_SYSTEM_MV": shutil.which("mv")})
            command = ["sh", str(ROOT / "install.sh"), tag]
            installed = bin_dir

        subprocess.run(command, env=env, check=True, timeout=30)
        for name in executables:
            if (installed / name).read_bytes() != contents[name]:
                raise ValueError(f"Fresh installation did not install the verified {name}")
            (installed / name).write_bytes(b"old version")
        subprocess.run(command, env=env, check=True, timeout=30)
        for name in executables:
            if (installed / name).read_bytes() != contents[name]:
                raise ValueError(f"An upgrade did not replace the existing {name}")
            (installed / name).write_bytes(b"old version")

        failing_env = env | {"WIZ_FAIL_ALIAS": "1"}
        result = subprocess.run(command, env=failing_env, capture_output=True, text=True, timeout=30)
        if result.returncode == 0:
            raise ValueError("An upgrade with a failed second alias unexpectedly succeeded")
        for name in executables:
            if (installed / name).read_bytes() != b"old version":
                raise ValueError(f"A partial upgrade was not rolled back for {name}")

        local_archive.write_bytes(b"corrupt download")
        result = subprocess.run(command, env=env, capture_output=True, text=True, timeout=30)
        if result.returncode == 0 or f"Checksum mismatch for {archive.name}" not in result.stderr:
            raise ValueError(f"Expected a checksum failure, got {result.returncode} with {result.stderr!r}")
        for name in executables:
            if (installed / name).read_bytes() != b"old version":
                raise ValueError(f"A failed upgrade changed the installed {name}")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--target", required=True, choices=TARGETS)
    parser.add_argument("archive", type=Path)
    args = parser.parse_args()
    smoke_install(args.archive, args.target)
