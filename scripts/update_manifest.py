"""Build the updater manifest from the completed GitHub release assets."""

import hashlib
import json
import subprocess
import sys
from pathlib import Path


def describe(asset: Path) -> dict:
    with asset.open("rb") as file:
        digest = hashlib.file_digest(file, "sha256").hexdigest()
    return {"name": asset.name, "size": asset.stat().st_size, "sha256": digest}


def build_manifest(tag: str, assets: Path, block_map_tool: Path) -> dict:
    version = tag.removeprefix("v")
    platforms = {}
    for target, (package_target, extension) in {
        "windows-x86_64": ("windows-x64", "exe"),
        "linux-x86_64": ("linux-x64", "AppImage"),
        "linux-aarch64": ("linux-arm64", "AppImage"),
    }.items():
        matches = list(assets.glob(f"*-{package_target}-{version}.{extension}"))
        if len(matches) != 1:
            raise SystemExit(f"Expected one update asset for {target}, found {len(matches)}")
        asset = matches[0]
        block_map = asset.with_name(f"{asset.name}.blockmap")
        subprocess.run([block_map_tool.resolve(), asset, block_map], check=True)
        platforms[target] = {
            **describe(asset),
            "block_map": describe(block_map),
        }
    return {"version": version, "platforms": platforms}


if __name__ == "__main__":
    print(json.dumps(build_manifest(sys.argv[1], Path(sys.argv[2]), Path(sys.argv[3])), indent=2))
