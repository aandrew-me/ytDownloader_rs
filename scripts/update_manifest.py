"""Build the updater manifest from the completed GitHub release assets."""

import hashlib
import json
import sys
from pathlib import Path


def build_manifest(tag: str, assets: Path) -> dict:
    platforms = {}
    for target, pattern in {
        "windows-x86_64": "*-setup.exe",
        "linux-x86_64": "*_x86_64.AppImage",
        "linux-aarch64": "*_aarch64.AppImage",
    }.items():
        matches = list(assets.glob(pattern))
        if len(matches) != 1:
            raise SystemExit(f"Expected one update asset for {target}, found {len(matches)}")
        asset = matches[0]
        with asset.open("rb") as file:
            digest = hashlib.file_digest(file, "sha256").hexdigest()
        platforms[target] = {
            "name": asset.name,
            "size": asset.stat().st_size,
            "sha256": digest,
        }
    return {"version": tag.removeprefix("v"), "platforms": platforms}


if __name__ == "__main__":
    print(json.dumps(build_manifest(sys.argv[1], Path(sys.argv[2])), indent=2))
