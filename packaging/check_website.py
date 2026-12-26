#!/usr/bin/env python3
"""What only TaskWiz's website checks: its download links and version match this release.

BuildWiz runs it with the built website in SITE, from the app's checkout.
"""

import json
import os
from pathlib import Path
import re
import struct
import tomllib


site = Path(os.environ["SITE"])
markup = (site / "index.html").read_text(encoding="utf-8")
version = tomllib.loads(Path("Cargo.toml").read_text(encoding="utf-8"))["package"]["version"]

# BuildWiz checks that the release notes link every file.
files = f"https://github.com/BatchRouter/TaskWiz/releases/download/v{version}/"
notes = Path(f"docs/releases/{version}.md").read_text(encoding="utf-8")
urls = re.findall(re.escape(files) + r"[^)\s]+", notes)
assert urls, files
for url in urls:
    assert url in markup, url
for value in (f"Download TaskWiz v{version}", "/DocWiz/taskwiz/",
              "twz desktop", "twz list --json", "twz --demo"):
    assert value in markup, value
schema = json.loads(markup.split('<script type="application/ld+json">', 1)[1].split("</script>", 1)[0])
assert schema["url"] == "https://batchrouter.github.io/TaskWiz/" and schema["softwareVersion"] == version

preview = (site / "assets/taskwiz-desktop.png").read_bytes()
assert preview[:8] == b"\x89PNG\r\n\x1a\n"
width, height = struct.unpack_from(">II", preview, 16)
assert width >= 640 and height >= 360
