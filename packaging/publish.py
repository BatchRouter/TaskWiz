"""Publish the draft only after GitHub reports the full checked asset set."""

import argparse
import json
from pathlib import Path
import subprocess

from release import CHECKSUMS, PRODUCT, ROOT, asset_names, checksum_manifest, manifest_version, sha256sum


def gh(*arguments, capture=False, check=True):
    return subprocess.run(["gh", *arguments], cwd=ROOT, check=check, capture_output=capture, text=True)


def release_view(tag):
    result = gh("release", "view", tag, "--json", "tagName,isDraft,isPrerelease,assets", capture=True, check=False)
    if result.returncode == 0:
        return json.loads(result.stdout)
    if result.stderr.strip() != "release not found":
        raise RuntimeError(f"GitHub release query failed: {result.stderr.strip()}")
    return None


def checked_remote_assets(release, tag, expected):
    if release is None or release["tagName"] != tag or release["isPrerelease"]:
        raise ValueError("GitHub returned an unexpected release")
    assets = set()
    for asset in release["assets"]:
        name = asset["name"]
        if name in assets or name not in expected or asset["state"] != "uploaded" or expected[name] != asset["digest"]:
            raise ValueError(f"Unexpected GitHub release asset, state or digest: {name}")
        assets.add(name)
    return assets


def publish(dist):
    version = manifest_version()
    tag = f"v{version}"
    names = asset_names(version) | {f"{PRODUCT}-Setup.ewz"}
    files = list(dist.iterdir())
    if {path.name for path in files} != names or any(path.is_symlink() or not path.is_file() for path in files):
        raise ValueError("Local release asset set is incomplete or contains unexpected files")
    digests = {name: sha256sum(dist / name) for name in names}
    if (dist / CHECKSUMS).read_bytes() != checksum_manifest({name: digests[name] for name in names - {CHECKSUMS}}):
        raise ValueError("Local assets do not match SHA256SUMS")
    expected = {name: "sha256:" + digest for name, digest in digests.items()}

    release = release_view(tag)
    if release is None:
        gh("release", "create", tag, "--verify-tag", "--draft", "--title", f"{PRODUCT} {tag}", "--generate-notes")
        release = release_view(tag)
    assets = checked_remote_assets(release, tag, expected)
    if not release["isDraft"]:
        if assets != names:
            raise ValueError("Published release is missing checked assets")
        return

    missing = sorted(names - assets)
    if missing:
        gh("release", "upload", tag, *(str(dist / name) for name in missing))
    if checked_remote_assets(release_view(tag), tag, expected) != names:
        raise ValueError("GitHub asset digests do not match the complete checked release")
    gh("release", "edit", tag, "--draft=false", "--latest")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("dist", type=Path)
    publish(parser.parse_args().dist.resolve())
