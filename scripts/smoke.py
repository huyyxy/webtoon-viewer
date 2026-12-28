#!/usr/bin/env python3
"""Exercise the packaged executable against prepared fixtures."""
import argparse
import os
from pathlib import Path
import subprocess


def run(executable, source, expected, success=True, mode="--inspect"):
    proc = subprocess.run(
        [str(executable.resolve()), mode, str(source.resolve())],
        capture_output=True, text=True, encoding="utf-8", timeout=45,
        env={**os.environ, "RUST_BACKTRACE": "1"},
    )
    output = proc.stdout + proc.stderr
    if proc.returncode != 0 and success or proc.returncode == 0 and not success:
        raise RuntimeError(f"{mode} {source.name} failed:\n{output}")
    cursor = 0
    for value in expected:
        cursor = output.find(value, cursor)
        if cursor < 0:
            raise AssertionError(f"{mode} {source.name} missing {value!r}:\n{output}")
        cursor += len(value)
    print(f"{mode} {source.name}: pass")


def check_comic(exe, root):
    red = [255, 0, 0, 255]
    white = [255, 255, 255, 255]
    pages = [
        ("1.jfif", "Jpeg", white),
        ("2.JPE", "Jpeg", white),
        ("3.ico", "Ico", red),
        ("4.TGA", "Tga", red),
        ("5.pnm", "Pnm", red),
        ("6.pbm", "Pnm", white),
        ("7.pgm", "Pnm", [127, 127, 127, 255]),
        ("8.ppm", "Pnm", red),
        ("9.pam", "Pnm", [255, 0, 0, 128]),
        ("10.ff", "Farbfeld", [255, 0, 0, 128]),
        ("11.hdr", "Hdr", [255, 188, 0, 255]),
        ("12.dds", "Dds", red),
        ("13.tif", "TIFF", red),
        ("14.tiff", "TIFF", red),
        ("15.jp2", "Jpeg2000", red),
        ("16.j2k", "Jpeg2000", red),
        ("17.j2c", "Jpeg2000", red),
        ("18.jpc", "Jpeg2000", red),
        ("19.apng", "Png", red),
        ("20.webp", "WebP", red),
        ("21.ico", "Ico", red),
        ("22.ico", "Ico", red),
        ("23.gif", "Gif", [0, 0, 255, 255]),
        ("24.GIF", "Gif", red),  # Inspection samples frame one, even on an infinite loop.
    ]
    expected = [f"{len(pages)} pages"]
    for name, fmt, rgba in pages:
        # Standalone TIFF keeps the whole-slide viewer. In comics it contributes one page.
        detail = "edge: 16 × 16 · 256" if fmt == "TIFF" else f"RGBA {rgba}"
        run(exe, root / "mixed" / name, [f"{fmt} · 16 × 16", detail])
        expected.append(f"{name} · 16 × 16 · RGBA {rgba}")
    run(exe, root / "mixed", expected)
    run(exe, root / "mixed.cbz", expected)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("executable", type=Path)
    parser.add_argument("fixture_dir", type=Path)
    args = parser.parse_args()
    root = args.fixture_dir
    exe = args.executable
    check_comic(exe, root)
    run(exe, root / "rgb.bmp", ["Bmp · 3 × 2", "RGBA [12, 34, 56, 255]"])
    # The primary image is the second item. The first measures 32 × 48.
    run(exe, root / "primary.heic", ["Heic · 64 × 48", "center (32, 24) RGBA"])
    run(exe, root / "rotated.jpeg", ["Jpeg · 2 × 3", "Stored dimensions: 3 × 2 px", "EXIF orientation:", "Display dimensions: 2 × 3 px"])
    run(exe, root / "rgba.webp", ["WebP", "RGBA [1, 2, 3, 128]", "Decoded pixels: Rgba8"])
    run(exe, root / "rgba.png", ["RGBA [1, 2, 3, 128]", "Aura ID 258 class 3"])
    for name, fmt, size, details in [
        ("large.png", "Png", "4200 × 4000", ["center (2100, 2000) RGBA [34, 56, 78, 255]"]),
        ("large-rotated.jpg", "Jpeg", "4000 × 4200", [
            "Stored dimensions: 4200 × 4000 px", "EXIF orientation:", "Display dimensions: 4000 × 4200 px",
        ]),
        ("large.webp", "WebP", "4200 × 4000", ["center (2100, 2000) RGBA"]),
    ]:
        run(exe, root / name, [f"{fmt} · {size}", *details])
        for mode in ("--inspect-preview", "--inspect-preview-low"):
            run(exe, root / name, ["preview: ", "first rows ", "complete ", f"source {size}"], mode=mode)
    for value in (1, 255, 256, 65535, 258):
        run(exe, root / f"id-{value}.png", [f"value {value}", f"Sample depth: {8 if value <= 255 else 16} bit", f"Sample range: 0 – {value}"])
    run(exe, root / "indexed.png", ["RGBA [17, 17, 17, 255]", "value 3", "Pixel type: Indexed", "Sample depth: 2 bit", "Palette entries: 4", "Distinct values: 3"])
    run(exe, root / "packed.png", ["center (5, 1)", "value 1", "Sample depth: 1 bit", "Sample range: 0 – 1"])
    run(exe, root / "ct-series", ["frame 1/3", "[-1792.0, -258.0] HU", "frame 2/3", "[-1592.0, -58.0] HU", "frame 3/3", "[-1392.0, 142.0] HU"])
    run(exe, root / "mr-enhanced.dcm", ["Phase 1", "frame 1/4", "[108.0, 108.0]", "Phase 2", "frame 1/4", "[409.0, 409.0]", "frame 4/4", "[415.0, 415.0]"])
    run(exe, root / "dx-zero-vr", ["DX", "32 × 32", "12 bits", "[0.0, 1023.0]"])
    run(exe, root / "dx-zero-vr-truncated.dcm", ["Couldn’t recover the legacy DICOM header"], success=False)
    run(exe, root / "cr-mono1.dcm", ["8 bits", "[0.0, 255.0]"])
    run(exe, root / "cr-jpeg-baseline.dcm", ["[0.0, 255.0]", "1.2.840.10008.1.2.4.50"])
    run(exe, root / "cr-unknown.ima", ["No pixel decoder is available for transfer syntax", "1.2.840.10008.9.9.9"], success=False)
    run(exe, root / "pyramid-bigtiff.tiff", ["TIFF", "3 levels", "edge: 1 × 241 · 241"])
    for name in ("single-strip.tif", "planar.tiff"):
        run(exe, root / name, ["TIFF", "1 levels", "edge: 1 × 241 · 241"])
    for suffix, codec in (("kfb", "JPEG"), ("sxs", "JP2K")):
        run(exe, root / f"tiles.{suffix}", [codec, "2 levels", "detail: 256 × 256 · 65536", "edge: 68 × 28 · 1904"])
    if (root / "ct-jpeg2000-lossy.dcm").is_file():
        run(exe, root / "ct-jpeg2000-lossy.dcm", ["1.2.840.10008.1.2.4.91"])


if __name__ == "__main__":
    main()
