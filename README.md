# Webtoon Viewer

**English** · [简体中文](README.zh-CN.md)

Webtoon Viewer is an offline vertical comic reader for macOS and Windows. Drop a folder or archive into the window, scroll through each chapter as one continuous strip, and return to the same spot next time. Based on BitPath Viewer, it also opens individual images, PNG masks, whole-slide pathology images and grayscale DICOM studies.

## Supported comic formats

Open any of these images individually or mix them in chapter folders and archives. File extensions are case-insensitive.

| Format | Extensions |
| --- | --- |
| JPEG, PNG, GIF, WebP, BMP, HEIC/HEIF | `.jpg` `.jpeg` `.jfif` `.jpe` `.png` `.apng` `.gif` `.webp` `.bmp` `.heic` `.heif` |
| TIFF, JPEG 2000 | `.tif` `.tiff` `.jp2` `.j2k` `.j2c` `.jpc` |
| Netpbm, Farbfeld | `.pnm` `.pbm` `.pgm` `.ppm` `.pam` `.ff` |
| ICO, TGA, Radiance HDR, DDS | `.ico` `.tga` `.hdr` `.dds` |

**GIFs play automatically** in both viewing modes. The viewer decodes one frame at a time and honors loop counts and frame delays. A comic releases offscreen players and restarts their GIFs when they come back into view. Canvases over 16,777,216 pixels show the first frame. Up to eight visible GIFs can play together within the comic playback budget. Other pages show a still until space becomes available.

Each file counts as one page. The reader displays the default APNG image, the first animated WebP frame or the HEVC-encoded primary HEIC/HEIF still. For ICO it prefers the highest bit depth, then the largest area. A TIFF contributes its first image to a comic. Opening it individually uses the slide viewer.

JPEG 2000 supports grayscale and RGB with optional alpha and equal-sized components. HDR is converted to sRGB with clipped highlights. DDS supports DXT1, DXT3 and DXT5 compression.

The reader supports password-protected ZIP, CBZ, 7Z, CB7, RAR and CBR files, along with plain TAR and CBT files. All eight extensions work without an external extractor. Open one archive as a chapter or mix archives and chapter folders in a single book.

| Archive family | Standard extension | Comic extension | How it opens |
| --- | --- | --- | --- |
| ZIP | `.zip` | `.cbz` | Reads stored and Deflate-compressed pages on demand |
| 7-Zip | `.7z` | `.cb7` | Reads sequentially and caches the chapter’s images on disk |
| RAR | `.rar` | `.cbr` | Reads a single volume and caches its images on disk |
| TAR | `.tar` | `.cbt` | Reads plain TAR without an outer compression layer such as `.tar.gz` |

Use single-volume archives. Encrypted ZIP/CBZ (ZipCrypto or AES), 7z/CB7 and RAR/CBR files prompt for a password per chapter. Passwords are not saved. Images can be nested in subfolders. Each image file is limited to 256 MiB after extraction. For 7-Zip, RAR and TAR, including their comic extensions, the total uncompressed size is limited to 8 GiB. The temporary disk cache is released when you switch or close chapters. See [format coverage](docs/compatibility.md) for details.

## Interface languages

Use the globe in the upper-right toolbar to switch between Simplified Chinese, English, Tibetan, Uyghur, Kazakh (Arabic script), Korean (China), Korean (North Korea, Munhwaŏ), Korean (South Korea, standard), Sichuan Yi, Zhuang, Japanese, Traditional Chinese (繁體中文), Indonesian, Malay, Thai, Vietnamese, Filipino, Burmese, Khmer, Lao and Mongolian (Cyrillic). Singapore English (en-SG), Singapore Mandarin (zh-SG, Simplified Chinese) and Brunei Malay (ms-BN) have separate menu entries. Translations and fonts are bundled for offline use.

When software gets translated, the major languages of wealthier countries often come first. I believe everyone should be able to open a webtoon, browse its episodes, and pick up where they left off in a language they know well, however many people speak it. I want Webtoon Viewer to support more of Asia’s minority languages so more readers can see their own language in the software they use every day.

## Comic folder structure

A chapter can be one long image or several pages. For an unpacked chapter, put the images directly in the chapter folder.

```text
Book/
├── cover.jpg
├── Chapter 1/
│   ├── 1.jpg
│   ├── 2.webp
│   └── 10.png
├── Chapter 2.cb7
├── Chapter 3.cbr
├── Chapter 4.cbt
└── Chapter 10.cbz
```

Choose **Open Folder** or drag the corresponding folder into the window.

| To read | Select | What opens |
| --- | --- | --- |
| The whole book | `Book/` | Chapters appear in the order 1, 2, 3, 4, 10. The root-level `cover.jpg` is skipped. |
| One chapter | `Book/Chapter 1/` | Pages appear in the order `1.jpg → 2.webp → 10.png`, at equal width without gaps. A chapter folder can also stand on its own. |

Chapters and pages use natural filename order. Numbers are compared by value, so zero-padding is optional. If your library contains several books, select the folder for the book you want to read. When a folder also contains readable DICOM images, the viewer opens the DICOM study first.

![Webtoon Viewer in the Mango Gold theme displaying a comic of six contestants on stage at an Asian beauty pageant](./assets/mango-pageant-en.webp)

The [sample comic page](./assets/examples/pageant/chapter-01/1.webp) was created with ImageGen. To read it locally, choose **Open Folder** and select [assets/examples/pageant](./assets/examples/pageant).

Pages inside archives are sorted naturally by each part of their path. Bookmarks retain the full path inside the archive and your position within the page.

The bottom bar shows your reading position on the left and zoom controls on the right. When there is only one chapter, the navigation menu lists image filenames. Select a file to jump to it without changing zoom or interrupting continuous reading. With multiple chapters, the menu lists chapters.

## Reading controls and bookmarks

Open the palette icon in the upper-right toolbar to choose from 14 appearance themes, including Daylight and Night, six Dopamine colors, and six Tibetan palettes. Select a card and click **Apply theme** to save the choice for the next launch. The Tibetan palettes use a sandy texture on the toolbar and status bar, with a subtler grain behind the artwork.

These controls work on both macOS and Windows. Scrolling over the canvas moves only the parts of the image that extend beyond the viewport. It stops at the edges and keeps fully visible images centered.

| Action | Result |
| --- | --- |
| Mouse wheel or two-finger scroll | Scroll to read. Pan horizontally or diagonally with two fingers when zoomed in. |
| Left or middle drag | Pan the image. |
| Pinch or Shift + wheel | Zoom around the pointer. You can also hold ⌘ on macOS or Ctrl on Windows while scrolling. |
| Double-click | View the clicked detail at 1:1. Double-click again to restore the previous zoom and position. |
| Arrow keys | Move in small steps. |
| Space / Shift + Space or Page Down / Page Up | Read forward / back with a 10% overlap between screens. |
| Home / End | Go to the beginning / end of the current image or chapter. |
| + / −, I | Zoom in / out, toggle the info panel. |
| Esc | Dismiss a popup or leave full screen. |

Use the **display mode** menu in the bottom bar to choose Auto (0), Fit to Window (F), Fit to Width (W), Fit to Height (H) or Actual Size (1). Manual zoom shows Custom. Auto centers ordinary images and fits the entire image. If the longer side is at least three times the shorter side, tall images open at the top fitted to the width, and wide images open at the left fitted to the height. Whole slides and DICOM start with a full overview.

Folders and archives such as CBZ use the entire chapter as a continuous strip. Auto applies the single-image rules to the combined aspect ratio after aligning all pages to a common width. Fit to Window shows the full chapter. Fit to Width and Fit to Height match the corresponding dimension of the whole strip to the reading area. Actual Size preserves each page’s native pixel dimensions and centers narrower pages. Selecting a page from a chapter overview switches to Fit to Width and jumps to that page. In a multi-chapter book, swipe left for the next chapter or right for the previous one, or use the mouse forward and back buttons. If the page is wider than the viewport, horizontal swipes only pan.

When only part of a single image or chapter is visible, press **I** to open the info sidebar. In comic folders and archives, the navigator spans the current chapter. Click the preview or drag the yellow frame to move across page boundaries. Use the bottom bar to jump by filename or chapter.

If the longer side of the image or chapter is at least three times the shorter side, the **Long image navigator** shows a close-up of nearby screens. Click or drag the progress bar to jump by scroll position, or use **Previous screen** and **Next screen** to read one screen at a time. For horizontal strips, the bar runs below the preview. For other aspect ratios, the **Image navigator** shows the whole image or chapter.

**Quit or close the window** to resume on the next launch without arguments. The bookmark identifies the chapter, filename and relative position within that page. **Open → Close** returns to the start screen and disables automatic reopening. Under **Continue reading**, select one of your three most recently read comics to return to its bookmark. Progress is stored in the local application data directory, so read-only comic folders work too.

## Image and pathology viewing

| Input | Controls and coverage |
| --- | --- |
| Individual raster images | Hover to inspect pixels. PNG supports binary, class and instance masks. Grayscale and indexed PNGs retain the original sample IDs. Aura RGB instance IDs use `R × 256 + G`, with `B` as the class. |
| TIFF and whole-slide images | Open the slide entry file and keep MRXS, VMS or VMU companion files in their relative locations. Tiles load on demand. Pan, zoom or click the overview to navigate. |
| Grayscale DICOM | Open a file or a study folder. Select a series, phase or echo in the sidebar. Use the wheel, two-finger scroll, Up/Down or Page Up/Down to step through a stack. Scrolling pans single frames. Right-drag to adjust window and level. |

For individual images over 16,777,216 pixels, the viewer prepares a window-sized preview first. Non-interlaced PNGs and many WebP images appear in strips. Zoom in or move the pointer over the image and pause to request original detail and inspect exact pixels. The viewer automatically reduces preview resolution and cache sizes on lower-spec computers. Previews are cached only in memory.

**Open long PNGs directly without splitting them.** Standalone non-interlaced 8-bit RGB and RGBA PNGs beyond the usual 67,108,864-pixel or 256 MiB decode budget use a temporary file for full-resolution viewing, up to 268,435,456 pixels. Press **F** to see the full image or **W** to fit its width.

The temporary file uses 3 or 4 bytes per pixel and is released on close or when switching images. If temporary storage runs out, the status bar shows **Preview** and the overview remains available. Masks and other single-image formats retain the usual decode limits. See [format coverage](docs/compatibility.md) for details.

## Run and package from source

Install stable Rust, CMake and a C++ toolchain. Use Xcode Command Line Tools on macOS or Visual Studio C++ Build Tools and the Windows SDK on Windows. From the repository root, run:

```sh
cargo run --locked                           # Start or resume
cargo run --locked -- "/path/to/comic"       # Open a book or chapter folder
cargo run --locked -- assets/bitpath.png      # Open the bundled standalone image
cargo run --locked -- --inspect assets/bitpath.png
```

Use `--inspect` for standalone images, comic folders, unencrypted archives, slides and DICOM files or study folders. For comics it decodes each page and prints the dimensions and center pixel of its first band. For vendor slides that require OpenSlide, install OpenSlide 4 in the development environment. On macOS, use `brew install openslide`. On Windows, place the x64 runtime DLLs beside the executable. The packaging scripts bundle the runtime.

```sh
cargo fmt --check
cargo test --locked
bash scripts/package-macos.sh --app-only
open "dist/Webtoon Viewer.app"
```

The last two commands build and open an app for the current Mac's architecture. Run `bash scripts/package-macos.sh` to also build the DMG. Windows packaging uses PowerShell 7, NSIS and the [Windows packaging script](scripts/package-windows.ps1). Both platforms require Python 3 for packaging and write artifacts to `dist/`.

Push a new `vMAJOR.MINOR.PATCH` tag matching the package version to build and smoke-test the Apple Silicon, Intel Mac, and Windows x64 packages and deploy the tested installers and download site to GitHub Pages. Set the Pages source to **GitHub Actions** and allow release tags and the `main` branch in the deployment environment. For a website-only update, run the same workflow manually on `main`. It uses the installer artifacts from the latest successful tag build for the version in `Cargo.toml`. Those artifacts must still be available. For a local preview, run `python3 web/build.py` and open `dist/site/index.html`. [Release workflow](.github/workflows/packages.yml)

## Code guide

[File and folder routing](src/source.rs) · [Comic discovery and decoding](src/comic/mod.rs) · [Comic layout, scrolling and zoom](src/comic/view.rs) · [Bookmarks and sessions](src/comic/session.rs) · [Window and toolbar](src/app.rs) · [Single images and masks](src/raster.rs) · [Whole-slide images](src/wsi/) · [DICOM](src/dicom/)

## License

Webtoon Viewer is licensed under the [MIT License](LICENSE). Bundled third-party components carry their own licenses.

### Third-party components

Packages bundle the [OpenSlide 4.0.1 runtime](https://github.com/openslide/openslide-bin/releases/tag/v4.0.1.2), its license notices, and corresponding source archives. Cargo pins the Rust dependencies in [Cargo.lock](Cargo.lock). Native components include libwebp for large static WebP images, CharLS for JPEG-LS, OpenJPEG for JPEG 2000, and Little CMS for color management.

BitPath Sans SC is a subset of Noto Sans CJK SC Regular distributed under the [SIL Open Font License](assets/OFL-NotoSansCJK.txt). The KFB header and tile layouts come from Bitroc AI’s `bitpath` repository (`src-tauri/src/kfb.rs` at `b8232f0`).
