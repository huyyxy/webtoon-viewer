# Webtoon Viewer

[English](README.md) · **简体中文**

Webtoon Viewer 是一款适用于 macOS 和 Windows 的离线条漫阅读器。把漫画文件夹或压缩包拖进窗口，就能连续往下读。下次打开时，阅读器会回到上次读到的那一格。项目从 BitPath Viewer 派生，也支持单图、PNG 掩膜、全视野病理切片和灰阶 DICOM。

## 支持的漫画格式

以下图片可以单独打开，也可以混放在同一话的文件夹或压缩包中。后缀不区分大小写。

| 图片格式 | 文件后缀 |
| --- | --- |
| JPEG、PNG、GIF、WebP、BMP、HEIC/HEIF | `.jpg` `.jpeg` `.jfif` `.jpe` `.png` `.apng` `.gif` `.webp` `.bmp` `.heic` `.heif` |
| TIFF、JPEG 2000 | `.tif` `.tiff` `.jp2` `.j2k` `.j2c` `.jpc` |
| Netpbm、Farbfeld | `.pnm` `.pbm` `.pgm` `.ppm` `.pam` `.ff` |
| ICO、TGA、Radiance HDR、DDS | `.ico` `.tga` `.hdr` `.dds` |

**GIF 在单图和漫画中均可自动播放**，按文件中的帧时长和循环次数播放。阅读器逐帧解码，不缓存整段动画。漫画仅播放当前可见的 GIF，滚出画面后释放播放器，再次进入时从头播放。单张 GIF 画布超过 16,777,216 像素时显示首帧。漫画中最多同时播放 8 张，超出播放预算的图片先显示静态画面。

每个文件算一页。APNG 显示默认图，动态 WebP 显示首帧，HEIC/HEIF 显示 HEVC 编码的主静态图。ICO 优先选色深较高、面积较大的图标。漫画中的 TIFF 显示第一幅图，单独打开 TIFF 仍使用切片查看器。

JPEG 2000 支持各通道尺寸一致的灰度和 RGB 图片，可带透明通道。HDR 转成 sRGB 显示，超出显示范围的亮部会截断。DDS 支持 DXT1、DXT3 和 DXT5 压缩。

阅读器支持带密码的 ZIP、CBZ、7Z、CB7、RAR 和 CBR，也支持未加密的 TAR 和 CBT。阅读器内置解压功能，无需另装工具。一个压缩包就是一话，可以直接打开，也可以和章节文件夹放在同一部漫画的目录下。

| 归档格式 | 普通扩展名 | 漫画扩展名 | 读取方式 |
| --- | --- | --- | --- |
| ZIP | `.zip` | `.cbz` | 支持存储（Store）和 Deflate，按页读取 |
| 7-Zip | `.7z` | `.cb7` | 顺序读取并临时缓存本话图片 |
| RAR | `.rar` | `.cbr` | 读取单卷文件并临时缓存本话图片 |
| TAR | `.tar` | `.cbt` | 读取普通 TAR 包，不支持 `.tar.gz` 等外层压缩 |

请使用单卷文件。打开加密的 ZIP/CBZ（ZipCrypto 或 AES）、7z/CB7 和 RAR/CBR 时，阅读器会按章节提示输入密码，不会保存密码。包内图片可以放在子目录中，每张图片文件解压后最大 256 MiB。7-Zip、RAR 和 TAR（含漫画扩展名）的整包解压大小上限为 8 GiB，切换或关闭章节时会释放临时磁盘缓存。详见[格式兼容性说明](docs/compatibility.md)。

## 界面语言

点击工具栏右上角的地球图标可切换界面语言。除简体中文、英文外，还支持藏文、维吾尔文、哈萨克文（阿拉伯字母）、中国朝鲜语、朝鲜文化语、韩国标准语、彝文、壮文、日语、繁体中文、印度尼西亚语、马来语、泰语、越南语、菲律宾语、缅甸语、高棉语、老挝语和蒙古语（西里尔字母）。新加坡英语（en-SG）、新加坡华语（zh-SG，简体）和文莱马来语（ms-BN）可独立选择。译文和字体均随程序提供，可离线使用。

许多软件在选择支持哪些语言时，往往优先考虑富裕国家的主流语言。对我来说，语言平权有一个很具体的含义：无论一种语言有多少人使用，读者都应该有机会用自己熟悉的语言打开漫画、翻阅章节、找到上次读到的地方。我希望 Webtoon Viewer 能支持更多亚洲少数民族语言，让读者在日常使用的软件里也能看到自己的文字。

## 漫画目录结构

每话可以是一张长图，也可以包含多张图片。使用章节文件夹时，把图片直接放在该文件夹下。

```text
漫画名/
├── 封面.jpg
├── 第1话/
│   ├── 1.jpg
│   ├── 2.webp
│   └── 10.png
├── 第2话.cb7
├── 第3话.cbr
├── 第4话.cbt
└── 第10话.cbz
```

点击 **打开文件夹**，或把对应目录拖入窗口：

| 想读什么 | 选择哪一层 | 打开后 |
| --- | --- | --- |
| 整部漫画 | `漫画名/` | 依次列出第 1、2、3、4、10 话。根目录的 `封面.jpg` 不计入任何一话。 |
| 单独一话 | `漫画名/第1话/` | 按 `1.jpg → 2.webp → 10.png` 等宽无缝排列。单话目录也可以独立存放。 |

话目录和图片都按文件名自然排序，数字按数值比较。文件名无需补零。若有多部漫画放在同一个书库目录中，打开时请选择具体的漫画目录。目录中同时有可读取的 DICOM 影像时，程序优先打开 DICOM 检查。

![芒果金主题下的 Webtoon Viewer，漫画中六位身着不同民族礼服的选手同台亮相](./web/mango-pageant.webp)

截图中的[选美大会漫画页](./assets/examples/pageant/chapter-01/1.webp)由 ImageGen 生成。下载仓库后，点击 **打开文件夹** 并选择 [assets/examples/pageant](./assets/examples/pageant)，即可在阅读器中打开这一话。

压缩包里的图片按相对路径逐层自然排序。续读时，阅读器会根据包内完整路径找到上次读到的图片，并恢复图内位置。

底栏左侧显示阅读位置。只有一话时，下拉菜单按文件名列出图片。选择图片即可跳到图首，保持当前缩放比例，仍可连续滚动阅读。多话漫画的菜单列出章节。底栏右侧可以调整缩放。

## 阅读与续读

点击右上角的调色盘打开 **外观主题**。可在基础（日间、夜间）、多巴胺和藏地配色中选择，共 14 款。选中卡片后点击 **应用主题**，下次启动会恢复所选外观。藏地主题在工具栏和状态栏使用砂纹，阅读区只保留淡纹。

| 操作 | 条漫模式下的效果 |
| --- | --- |
| 普通有刻度的鼠标滚轮 | 滚动可上下阅读。按住 Shift 滚动可围绕光标缩放。 |
| 触控板或平滑滚轮 | 双指滑动或平滑滚动可阅读。触控板可捏合缩放，按住 Shift 滚动平滑滚轮也可缩放。 |
| macOS 或 Windows 触控板 | 在阅读区双指左滑进入下一话，右滑回到上一话。画面宽于阅读区时，双指横滑可平移画面。 |
| Windows 鼠标 | 光标在阅读区时，按前进侧键进入下一话，按后退侧键回到上一话。画面宽于阅读区时，按住左键拖动可平移。 |
| 适应窗口 / F | 让图片宽度适应阅读区域。 |
| 1:1（原始大小） / − / + | 以视口顶部图片的原始宽度为 100%，或逐级缩放整话。滚动条可查看超出视口的部分。 |
| 右上角信息面板 / I | 查看视口顶部图片的文件名、页序和原始尺寸。 |

**关闭窗口或退出应用**会保留阅读进度。下次无参数启动时，会回到同一话、同一文件名和图内相对位置。选择 **打开 → 关闭** 会返回首页，并取消下次自动打开。首页的 **继续阅读** 列出最近读过的三部漫画，点击书名即可回到书签位置。书签保存在本机的应用数据目录，漫画文件夹可以是只读的。

## 单图与病理阅片

| 输入 | 操作与范围 |
| --- | --- |
| 普通单图 | 滚轮缩放，拖动平移，悬停查看像素坐标和值。PNG 支持二值、类别和实例掩膜。灰度或索引 PNG 保留原始样本值。Aura RGB 实例 ID 为 `R × 256 + G`，类别为 `B`。 |
| TIFF 和全视野切片 | 打开切片入口文件，保留 MRXS、VMS、VMU 配套文件的相对位置。按需加载图块，可滚轮缩放、拖动平移或点击全景图定位。 |
| 灰阶 DICOM | 可打开文件或检查目录。在侧栏选择序列、时相或回波，滚轮翻层，右键拖动调节窗宽和窗位。 |

在这些查看模式中，双击画布或按 **F** 可适应窗口。单图超过 16,777,216 像素时，程序会先准备适合窗口的预览。常见的非交错 PNG 和 WebP 可分批显示。放大或移动鼠标后停留在图片上，可读取原图细节和精确像素值。低配置电脑会自动使用较小的预览和缓存，预览只缓存在内存中。

原图读取上限为 67,108,864 像素，解码输出最多 256 MiB。部分更大的图片可以预览，底栏会显示“预览”。支持条件、切片样本和 DICOM 传输语法见[格式兼容性记录](docs/compatibility.md)。

## 从源码运行与打包

需要稳定版 Rust、CMake 和 C++ 工具链。macOS 使用 Xcode 命令行工具，Windows 使用 Visual Studio C++ 生成工具和 Windows SDK。以下命令在仓库根目录运行。

```sh
cargo run --locked                           # 启动或续读
cargo run --locked -- "/path/to/comic"       # 打开指定漫画或话目录
cargo run --locked -- assets/bitpath.png      # 查看项目自带的单图
cargo run --locked -- --inspect assets/bitpath.png
```

`--inspect` 可检查单图、漫画目录、未加密漫画压缩包、病理切片和 DICOM。检查漫画时会逐页解码，并输出每页的尺寸和首个图像分带的中心像素值。开发环境读取依赖 OpenSlide 的厂商切片需要 OpenSlide 4。macOS 可用 `brew install openslide`，Windows 将 x64 运行库放在可执行文件旁。打包脚本会将该运行库放入安装包。

```sh
cargo fmt --check
cargo test --locked
bash scripts/package-macos.sh --app-only
open "dist/Webtoon Viewer.app"
```

最后两条命令在 Mac 上执行，生成并打开适用于本机架构的应用。要同时生成 DMG，运行 `bash scripts/package-macos.sh`。Windows 使用 PowerShell 7、NSIS 和 [Windows 打包脚本](scripts/package-windows.ps1)。两端打包均需要 Python 3，产物写入 `dist/`。

推送与项目版本一致的新 `vMAJOR.MINOR.PATCH` 标签时，CI 会构建并测试 Apple Silicon、Intel Mac 和 Windows x64 安装包，再将安装包和下载页部署到 GitHub Pages。Pages 发布源应设为 **GitHub Actions**，部署环境须允许发布标签和 `main` 分支。仅更新网站时，在 `main` 上手动运行同一工作流即可。它会按 `Cargo.toml` 中的版本号，复用对应标签最近一次成功构建的安装包，前提是该次构建的产物仍可下载。本地预览可运行 `python3 web/build.py`，然后打开 `dist/site/index.html`。[发布工作流](.github/workflows/packages.yml)

## 代码入口

[文件和目录识别](src/source.rs) · [条漫索引和解码](src/comic/mod.rs) · [条漫排版、滚动与缩放](src/comic/view.rs) · [书签与会话](src/comic/session.rs) · [窗口与工具栏](src/app.rs) · [单图与掩膜](src/raster.rs) · [病理切片](src/wsi/) · [DICOM](src/dicom/)

## 许可证

Webtoon Viewer 采用 [MIT 许可证](LICENSE)。随包分发的第三方组件各自遵循其许可证。

### 第三方组件

安装包包含 [OpenSlide 4.0.1 运行库](https://github.com/openslide/openslide-bin/releases/tag/v4.0.1.2)、许可声明和对应的源码归档。Rust 依赖版本由 [Cargo.lock](Cargo.lock) 锁定。原生组件包括用于静态 WebP 大图的 libwebp、用于 JPEG-LS 的 CharLS、用于 JPEG 2000 的 OpenJPEG，以及负责色彩管理的 Little CMS。

BitPath Sans SC 是 Noto Sans CJK SC Regular 的字体子集，按 [SIL 开源字体许可证](assets/OFL-NotoSansCJK.txt) 分发。KFB 文件头和图块的数据布局来自 Bitroc AI 的 `bitpath` 仓库（提交 `b8232f0` 中的 `src-tauri/src/kfb.rs`）。
