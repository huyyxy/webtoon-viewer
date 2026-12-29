# Format coverage and known issues

## Comic folders and archives

The reader opens these eight extensions directly, without external extraction tools. Each archive opens as one chapter. Use single-volume archives. Encrypted ZIP/CBZ (ZipCrypto or AES), 7z/CB7 and RAR/CBR files prompt for a password per chapter. Passwords are not saved.

| Archive | Standard | Comic | Notes |
| --- | --- | --- | --- |
| ZIP | `.zip` | `.cbz` | Store and Deflate only. Pages are read by name. |
| 7-Zip | `.7z` | `.cb7` | Encrypted headers are supported. A sequential pass caches decrypted pages for random access, including in solid archives. |
| RAR | `.rar` | `.cbr` | Encrypted filenames and image data are supported. The decoder workspace is limited to 512 MiB. |
| TAR | `.tar` | `.cbt` | Plain TAR only. Outer compression such as `.tar.gz` is unsupported. |

The desktop **Open Folder** action, folder drops and startup directory arguments use the same routing. A readable DICOM study takes precedence, including an extensionless image in a nested folder. Otherwise the reader looks for chapter folders and supported archives directly inside the selected directory. If neither is found, it treats loose page images in that directory as one chapter. The terminal `--inspect` command follows the same routing. For comics it checks each page and prints the center pixel of its first band. Use the desktop reader for password prompts.

| Input or condition | Current behavior |
| --- | --- |
| Chapter layout | Folders and archives can mix all [supported image extensions](../README.md#supported-comic-formats). Extensions are case-insensitive. Hidden entries whose names begin with a dot are skipped. A chapter can consist of one tall image. TIFF uses the slide viewer through **Open File**. |
| Still images | APNG uses the default PNG image, which may be separate from the animation. Animated WebP uses its first composited frame. A TIFF in a comic uses its first image, subject to the comic budget. ICO selects one entry by bit depth, then area. |
| JPEG 2000 | JP2 and raw J2K codestreams use the existing OpenJPEG backend. Supported layouts have 1–16 bits per component, equal component dimensions and grayscale or RGB with optional alpha. The compressed input limit is 256 MiB. |
| Other rasters | TGA needs the `.tga` suffix. Netpbm accepts P1–P7. Radiance HDR uses an SDR sRGB conversion with highlights clipped at 1.0. DDS supports DXT1, DXT3 and DXT5 (BC1–BC3) with dimensions divisible by four. |
| HEIC/HEIF | The built-in `heifer` decoder reads the HEVC-encoded primary still image, both as a standalone file and as one comic page. Other photos, depth maps and animation frames do not appear as pages. Live Photo video playback and AVIF are unsupported. |
| Ordering | Chapters and pages are sorted by filename, comparing runs of ASCII digits numerically. If the book contains chapter folders or archives, loose images in its root are skipped. |
| All archives | Nested pages are ordered naturally by path component. Each image file is limited to 256 MiB after extraction, before image decoding. |
| 7Z/CB7, RAR/CBR and TAR/CBT | The total declared uncompressed size is limited to 8 GiB, including non-image entries. Encoded images are cached in a temporary file until the chapter is closed or replaced. |
| Comic decode budget | Up to 67,108,864 pixels and 256 MiB of decoded samples per source page. The reader keeps one decoded static source page alongside active GIF players and paints bands around the viewport. A failed page displays its filename and error in place. |
| Display resolution | The layout uses the oriented source dimensions. Bands from images wider than 2,048 pixels are downsampled for display, including at the Actual Size layout width. |
| Single-image budget | In-memory decoding supports up to 67,108,864 pixels and 256 MiB of decoded samples. Larger non-interlaced RGB(A)8 PNGs use temporary storage as described below. Files other than PNG/APNG are capped at 256 MiB. Standalone TIFF uses the separate slide reader. |
| DICOM budget | A single DICOM frame is limited to 16,777,216 pixels. The DICOM object size limit is 384 MiB. |
| Bookmarks | Stored under `~/Library/Application Support/webtoon-viewer/session.toml` on macOS or `%LOCALAPPDATA%\webtoon-viewer\session.toml` on Windows. The key is the opened root path. For an archived chapter, the bookmark includes the full page path inside the archive and the relative position within that page. Moving or renaming the book changes that key. |

Run `cargo test --locked` to check mixed formats, a 105-page chapter, mixed folder/archive ordering, resuming within a nested archive page, DICOM-first folder routing, gap-free layout, cursor-centered wheel zoom and reading position after a restart or resize. These tests exercise reader logic and simulated GUI input. The packaged executable checks also exercise a mixed chapter as individual images, a folder and a CBZ archive.

## GIF playback

Standalone images and comic pages use the same streaming decoder. It composites indexed rows onto a transparent canvas, saving only the affected rectangle for restore-previous disposal. Frame delays of 0 or 10 ms use 100 ms. Finite loops stop on the last frame. The desktop reader requests one update at a time. `--inspect` reports the first frame.

Animation is limited to 16,777,216 pixels per logical screen. Larger GIFs use still-image limits. The comic reader admits up to eight visible players within an estimated 144 MiB budget for canvases, disposal buffers, decoder state and encoded input buffers. This excludes the displayed textures, frame transfers, static pages and other application memory. Archive members over 256 KiB use temporary files during GIF playback. Offscreen players are dropped and restart from frame one when visible again.

## Large individual images

The original single-image path handles up to 16,777,216 pixels. Larger images use a background worker and a preview in original image coordinates. JPEG previews use reduced decoding where available and honor EXIF orientation. Non-interlaced PNGs stream in rows, including 16-bit, grayscale and indexed data. Static WebP uses the bundled libwebp decoder with incremental input and scaling. Animated WebP, interlaced PNGs, some JPEGs and the other raster formats need a full decode before the first preview.

At most one original is decoded at a time. Within the in-memory budget, the viewer can retain RGB(A)8 PNG pixels during the initial pass on a higher-memory device. Otherwise, zooming, requesting a mask or hovering to inspect a pixel can require a second decode. The viewer uses the preview until detail tiles arrive. Exact pixel values and mask IDs always come from the original. The 256 MiB sample budget excludes codec workspace, original mask IDs, display textures and other application memory.

For larger standalone non-interlaced 8-bit RGB or RGBA PNGs, the same pass that creates the overview writes expanded rows to a private temporary file. The limits are 268,435,456 pixels and 1,048,576 pixels per side. Allow 3 bytes per pixel for RGB or 4 for RGBA and RGB with a transparency key (up to 1 GiB). A 1200 × 91980 RGBA image uses about 421 MiB of temporary storage. Switching images or closing the document releases this file after outstanding reads stop. If storage fails, the overview remains available and the information panel shows the error.

The worker reads visible 512-pixel tiles first, then adjacent rows within the same texture budget. At reduced scales, a tile can sample up to 2048 × 2048 source pixels. Hover inspection reads the exact source pixel. Mask controls require an in-memory original. Temporary storage applies only to standalone images. Pages inside comic folders and archives keep the comic decode budget.

| Resource | Up to 8 GiB of RAM or 4 logical CPUs | Other devices |
| --- | ---: | ---: |
| Maximum preview long edge | 1,280 px | 1,920 px |
| In-process preview cache | 12 MiB | 32 MiB |
| Detail texture cache | 32 MiB | 96 MiB |
| Maximum detail tiles per batch | 2 | 4 |

Beyond the full-resolution budget, the viewer can still preview non-interlaced PNGs, supported sequential JPEGs and lossy WebP without alpha, up to 268,435,456 source pixels and 1,048,576 pixels per side, subject to codec limits. The status bar shows **Preview** when original pixels are unavailable. The preview cache uses the source path, dimensions, format, length, modification time and requested preview size. It disappears on exit.

Run `webtoon-viewer --inspect-preview FILE` or `webtoon-viewer --inspect-preview-low FILE` to time the standard or reduced preview in a fresh process. Timings include header parsing and preparing the first and last preview rows for upload. They exclude GPU presentation. `--inspect FILE` exercises full-resolution decoding and center-pixel inspection.

To exercise the renderer with a local oversized PNG, set `WEBTOON_TEST_PNG` to its path and run `cargo test --locked --release long_png_renders_source_tiles -- --ignored --nocapture`. The test checks the textures selected by the canvas and compares sampled colors against an independent sequential read at four zoom levels.

## Inherited imaging coverage

The following sample-specific observations come from the upstream BitPath Viewer baseline on Apple Silicon with macOS 26.5 (package 0.1.0, with the DX check on 0.1.1). The [current smoke suite](../scripts/smoke.py) checks BMP colors, primary image selection in a two-image HEIC file, JPEG orientation, WebP alpha, PNG masks, grayscale DICOM and slide tiles.

## Whole-slide images

| Format | Sample coverage |
| --- | --- |
| SVS, NDPI, MRXS | Aperio SVS, Hamamatsu CMU-1 NDPI, and MIRAX CMU-1 1/16 opened on macOS. The MRXS check included detail tiles, blank edges, associated images, and the error for missing companion files. |
| TIFF, BigTIFF | A public tiled pyramid and generated strip, planar, and BigTIFF SubIFD fixtures passed. |
| KFB, SXS | JPEG tiles from real KFB slides passed at multiple levels and edges. SXS coverage uses a generated KFB-layout file with JPEG 2000 tiles. Vendor SXS samples still need testing. |
| SCN, BIF | OpenSlide reported “Can't find main image” for the Leica fluorescence SCN and `Bad direction attribute "LEFT"` for Ventana-1 BIF. Brightfield SCN and other BIF scan directions remain unverified. |
| VMS, VMU | The viewer delegates these multifile formats to OpenSlide. Complete sample sets remain unverified. |

Public slide samples come from the [OpenSlide test data collection](https://openslide.cs.cmu.edu/download/openslide-testdata/).

## Grayscale DICOM

The reader handles 1-, 8-, and 16-bit allocated samples. When geometry is available, it sorts slices by position along the slice normal. The sidebar reports the fallback sort order when geometry is incomplete.

| Transfer syntax | UID | Sample |
| --- | --- | --- |
| Implicit VR Little Endian | `1.2.840.10008.1.2` | Generated oblique CT |
| Explicit VR Little Endian | `1.2.840.10008.1.2.1` | Public CT and MR, generated CR and enhanced MR |
| RLE Lossless | `1.2.840.10008.1.2.5` | MR |
| JPEG Baseline | `1.2.840.10008.1.2.4.50` | Generated MONOCHROME1 CR |
| JPEG Lossless, first-order prediction | `1.2.840.10008.1.2.4.70` | Public grayscale sample |
| JPEG-LS Lossless | `1.2.840.10008.1.2.4.80` | Public MR |
| JPEG 2000 Lossless | `1.2.840.10008.1.2.4.90` | Public MR |
| JPEG 2000 Lossy | `1.2.840.10008.1.2.4.91` | Generated CT |

The oblique CT fixture puts filenames, instance numbers, and Z coordinates in a different order from the actual slices. The enhanced MR fixture checks two phases at the same positions and per-frame rescaling. An unknown-syntax fixture checks that readable metadata stays available and pixel decoding reports the unsupported UID. Public DICOM samples come from [pydicom](https://github.com/pydicom/pydicom/tree/main/src/pydicom/data/test_files) and [pydicom-data](https://github.com/pydicom/pydicom-data).

A 2,318 × 3,056 DX image with 12 stored bits also passed. Its Explicit VR Little Endian header contained zeroed VR bytes in top-level short-form elements. The reader recovers those fields in memory and rejects truncated pixel data.

## Package checks

Release CI mounts the Apple Silicon and Intel DMGs and silently installs the Windows x64 package. On all three platforms it runs the packaged executable against image, slide and DICOM fixtures using `--inspect`.

The upstream macOS baseline ran the executable from a mounted DMG with network and Homebrew library access blocked. A separate Metal window check confirmed CT slice changes and orientation labels. The cross-built Windows x64 installer passed integrity and contents checks. The baseline left Windows offline GUI testing, real enhanced multiframe studies, and cross-platform comparisons with reference viewers open.

To reproduce the generated-fixture checks, use a Python virtual environment and pass the path to the executable inside the installed package:

```sh
python -m pip install "pydicom>=3,<4" numpy pillow tifffile pylibjpeg pylibjpeg-openjpeg
python scripts/make-smoke-fixtures.py smoke-fixtures --lossy-jpeg2000
python scripts/smoke.py "/path/to/webtoon-viewer" smoke-fixtures
```
