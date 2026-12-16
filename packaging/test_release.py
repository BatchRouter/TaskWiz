import hashlib
import struct
import tempfile
import unittest
from pathlib import Path
from unittest.mock import patch

import release
from notices import package_notices


def header_for(target):
    if "-windows-" in target:
        return b"MZ" + bytes(58) + struct.pack("<I", 64) + b"PE\0\0\x64\x86"
    if "-linux-" in target:
        return b"\x7fELF\x02\x01" + bytes(12) + b"\x3e\x00"
    cpu = 0x0100000C if target.startswith("aarch64-") else 0x01000007
    return struct.pack("<II", 0xFEEDFACF, cpu)


class ReleaseTests(unittest.TestCase):
    def test_designwiz_uses_the_pinned_repositories_notices(self):
        with tempfile.TemporaryDirectory() as temp:
            repo = Path(temp)
            (repo / "icons").mkdir()
            (repo / "fonts").mkdir()
            for name in ("LICENSE", "NOTICE", "fonts/Inter-LICENSE.txt"):
                (repo / name).write_text(name, encoding="ascii")
            revision = "012f27d4b07d74f66b9180c3fa627867ffd4e2fe"
            source = f"git+https://github.com/BatchRouter/DesignWiz.git?rev={revision}#{revision}"
            package = {
                "name": "wiz-icons",
                "manifest_path": str(repo / "icons/Cargo.toml"),
                "license_file": None,
                "repository": "https://github.com/BatchRouter/DesignWiz",
                "source": source,
            }
            documents, _ = package_notices(package, {})
            self.assertEqual({name for name, _ in documents}, {"../LICENSE", "../NOTICE", "../fonts/Inter-LICENSE.txt"})
            with self.assertRaisesRegex(ValueError, "outside the release allowlist"):
                package_notices(package | {"source": source.replace(revision, "0" * 40)}, {})

    def test_require_the_named_executable_architecture(self):
        for target in release.TARGETS:
            release.check_architecture(header_for(target), target)
            for other in set(release.TARGETS) - {target}:
                with self.subTest(target=target, actual=other), self.assertRaises(ValueError):
                    release.check_architecture(header_for(other), target)

    def test_assemble_complete_release(self):
        with tempfile.TemporaryDirectory() as temp:
            work = Path(temp)
            dist = work / "dist"
            rust_docs = work / "share/doc/rust"
            rust_docs.mkdir(parents=True)
            (rust_docs / "COPYRIGHT-library.html").write_text("Fixture Rust copyright")
            with (
                patch.object(release.subprocess, "check_output", return_value=str(work)),
                patch.object(release, "release_packages", return_value=[]),
                patch.object(release, "render", return_value="Fixture dependency notices"),
            ):
                for target in release.TARGETS:
                    for command in release.COMMANDS:
                        (work / release.binary_name(target, command)).write_bytes(header_for(target))
                    archive = release.pack(target, work / release.binary_name(target), dist)
                    self.assertEqual(len(release.checked_contents(archive, target)), 5)

            missing = archive.read_bytes()
            archive.unlink()
            with self.assertRaisesRegex(ValueError, "Expected exactly the four native archives"):
                release.assemble(dist)
            archive.write_bytes(missing)

            release.assemble(dist)
            checksums = dist / release.CHECKSUMS
            names = []
            for record in checksums.read_text(encoding="ascii").splitlines():
                digest, name = record.split("  ", 1)
                self.assertEqual(digest, hashlib.sha256((dist / name).read_bytes()).hexdigest())
                names.append(name)
            self.assertEqual(names, sorted(release.asset_names(release.manifest_version()) - {release.CHECKSUMS}))
