"""Exercise the staged FFmpeg and ffprobe without a GUI or media download."""

import json
import os
from pathlib import Path
import subprocess
import sys
import tempfile


def check_conversion(bin_dir: Path) -> None:
    suffix = ".exe" if os.name == "nt" else ""
    ffmpeg = (bin_dir / f"ffmpeg{suffix}").resolve(strict=True)
    ffprobe = (bin_dir / f"ffprobe{suffix}").resolve(strict=True)

    # Use raw YUV rather than requiring the optional lavfi test source.
    with tempfile.TemporaryDirectory() as temp_dir:
        source = Path(temp_dir) / "sample.yuv"
        output = Path(temp_dir) / "converted.mp4"
        gray_frame = bytes([64]) * (32 * 32) + bytes([128]) * (32 * 16)
        source.write_bytes(gray_frame * 3)
        subprocess.run(
            [
                ffmpeg, "-v", "error", "-nostdin", "-n",
                "-f", "rawvideo", "-pixel_format", "yuv420p", "-video_size", "32x32",
                "-i", source, "-c:v", "libx264", "-preset", "medium", output,
            ],
            check=True,
            timeout=30,
        )
        probe = subprocess.run(
            [
                ffprobe, "-v", "error", "-select_streams", "v:0", "-count_frames",
                "-show_entries", "stream=codec_name,width,height,nb_read_frames",
                "-of", "json", output,
            ],
            check=True,
            timeout=30,
            stdout=subprocess.PIPE,
        )
        streams = json.loads(probe.stdout)["streams"]
        expected = {"codec_name": "h264", "width": 32, "height": 32, "nb_read_frames": "3"}
        if len(streams) != 1 or any(streams[0].get(k) != v for k, v in expected.items()):
            raise SystemExit(f"Unexpected converted video: {streams!r}")


if __name__ == "__main__":
    check_conversion(Path(sys.argv[1]))
