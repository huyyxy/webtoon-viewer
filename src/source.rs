use crate::{comic, i18n::Text};
use crate::{dicom, picture::gif, raster, wsi};
use anyhow::{Context, Result, bail};
use eframe::egui;
use image::RgbaImage;
use std::{
    collections::VecDeque,
    path::{Path, PathBuf},
    sync::{Arc, Condvar, Mutex, mpsc},
    thread,
    time::Duration,
};

pub const WSI_EXTENSIONS: &[&str] = &[
    "svs", "ndpi", "scn", "bif", "mrxs", "vms", "vmu", "tif", "tiff", "kfb", "sxs",
];
const FRAME_BUDGET: usize = 128 * 1024 * 1024;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Selection {
    pub study: usize,
    pub series: usize,
    pub stack: usize,
}

impl Selection {
    pub fn stack(self, catalog: &dicom::Catalog) -> &dicom::Stack {
        &catalog.studies[self.study].series[self.series].stacks[self.stack]
    }
}

pub enum Plan {
    GifNext,
    ComicGif(comic::GifRequest),
    RasterDetail(raster::Key),
    RasterTiles(raster::TileRequest),
    Chapter(PathBuf, Option<String>),
    Bands(Vec<(comic::Band, PathBuf, [u32; 2])>, u32),
    Tiles(Vec<wsi::Tile>),
    Frame {
        selection: Selection,
        index: usize,
        first_available: bool,
    },
    Associated(String),
    Idle,
}

#[derive(Copy, Clone, PartialEq)]
pub enum FolderMode {
    Auto,
    Comic,
}

enum Document {
    Comic(comic::Book),
    Raster(raster::Source),
    Slide(wsi::Slide),
    Exam(Arc<dicom::Catalog>),
}

fn open_document(path: &Path, mode: FolderMode, cancelled: impl Fn() -> bool) -> Result<Document> {
    let metadata = path.metadata().with_context(|| {
        Text::template(
            "无法访问 {0}",
            "Couldn’t access {0}",
            &[path.display().to_string()],
        )
    })?;
    if metadata.is_dir() {
        if mode == FolderMode::Auto {
            match dicom::catalog(path, &cancelled) {
                Ok(exam) => return Ok(Document::Exam(Arc::new(exam))),
                Err(error) if error.is::<dicom::NoDicomImages>() => {
                    if !cancelled()
                        && let Some(book) = comic::Book::scan(path, &cancelled)?
                    {
                        return Ok(Document::Comic(book));
                    }
                    return Err(error).context(Text::pair(
                        "目录中未找到可打开的 DICOM 影像或漫画页",
                        "No readable DICOM images or comic pages in this folder",
                    ));
                }
                Err(error) => return Err(error),
            }
        }
        return comic::Book::scan(path, &cancelled)?
            .map(Document::Comic)
            .with_context(|| {
                Text::template(
                    "未找到 {0} 漫画页",
                    "No {0} comic pages found",
                    &[crate::picture::LABEL.to_owned()],
                )
            });
    }
    if !metadata.is_file() {
        bail!(Text::pair(
            "请选择影像文件或 DICOM 检查目录",
            "Choose an image file or a DICOM study folder"
        ));
    }
    if comic::is_archive(path) {
        let root = path.canonicalize()?;
        return Ok(Document::Comic(comic::Book {
            chapters: vec![root.clone()],
            root,
        }));
    }
    if let Some(slide) = wsi::Slide::probe(path)? {
        return Ok(Document::Slide(slide));
    }
    if let Some(image) = raster::probe(path)? {
        return Ok(Document::Raster(image));
    }
    dicom::catalog(path, cancelled)
        .map(|exam| Document::Exam(Arc::new(exam)))
        .with_context(|| {
            let hint = path
                .extension()
                .and_then(|ext| ext.to_str())
                .unwrap_or_default()
                .to_ascii_lowercase();
            if matches!(hint.as_str(), "mrxs" | "vms" | "vmu") {
                Text::pair("切片格式未识别，请检查入口文件及同目录配套数据", "Unrecognized slide format. Check that the main slide file and its companion files are in the same folder")
            } else {
                Text::pair("影像文件无法读取", "Couldn’t read the image file")
            }
        })
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Ticket {
    pub source: u64,
    pub view: u64,
}

pub enum Event {
    GifFrame(Option<RgbaImage>, Option<Duration>),
    ComicGif(comic::GifUpdate),
    Comic(comic::Book),
    Pages(Vec<comic::Page>),
    Band(comic::Band, Result<RgbaImage>),
    Raster(raster::Raster),
    RasterRows(raster::Strip, raster::Budget),
    RasterTiles(Result<raster::TileBatch>),
    Slide(wsi::Info),
    Exam(Arc<dicom::Catalog>),
    Preview(Result<RgbaImage>),
    Tile(wsi::Tile, Result<RgbaImage>),
    Frame {
        index: usize,
        data: Arc<dicom::GrayFrame>,
    },
    Associated(String, RgbaImage),
    Failure(anyhow::Error),
}

struct Pending {
    mode: FolderMode,
    ticket: Ticket,
    path: Option<PathBuf>,
    plan: Option<Plan>,
    stopped: bool,
}

struct Inbox {
    latest: Mutex<Pending>,
    ready: Condvar,
}

pub struct Worker {
    inbox: Arc<Inbox>,
    pub events: mpsc::Receiver<(Ticket, Event)>,
}

impl Worker {
    pub fn new(ctx: egui::Context) -> Self {
        let inbox = Arc::new(Inbox {
            latest: Mutex::new(Pending {
                mode: FolderMode::Auto,
                ticket: Ticket::default(),
                path: None,
                plan: None,
                stopped: false,
            }),
            ready: Condvar::new(),
        });
        let (sender, events) = mpsc::sync_channel(8);
        let queue = inbox.clone();
        thread::spawn(move || run(&queue, &sender, &ctx));
        Self { inbox, events }
    }

    pub fn open(&self, path: Option<PathBuf>, mode: FolderMode) -> Ticket {
        let mut pending = self.inbox.latest.lock().unwrap();
        pending.mode = mode;
        pending.ticket.source += 1;
        pending.ticket.view = 0;
        pending.path = path;
        pending.plan = None;
        self.inbox.ready.notify_one();
        pending.ticket
    }

    pub fn plan(&self, plan: Plan) -> Ticket {
        let mut pending = self.inbox.latest.lock().unwrap();
        pending.ticket.view += 1;
        pending.plan = Some(plan);
        self.inbox.ready.notify_one();
        pending.ticket
    }
}

impl Drop for Worker {
    fn drop(&mut self) {
        self.inbox.latest.lock().unwrap().stopped = true;
        self.inbox.ready.notify_one();
    }
}

// The UI requests one frame only after the previous frame's display delay.
// Transfer the last canvas directly and release the decoder at end of stream.
fn next_gif(slot: &mut Option<gif::Player>) -> Result<(RgbaImage, Option<Duration>)> {
    let mut player = slot.take().context("No active GIF")?;
    let (_, delay) = player.next_frame()?.context("Missing GIF frame")?;
    if player.has_next()? {
        let image = player.canvas().clone();
        *slot = Some(player);
        Ok((image, Some(delay)))
    } else {
        Ok((player.into_canvas(), None))
    }
}

fn run(inbox: &Inbox, tx: &mpsc::SyncSender<(Ticket, Event)>, ctx: &egui::Context) {
    let mut decoder = comic::Decoder::default();
    let mut current_source = 0;
    let mut animation = None;
    let mut doc = None;
    let mut frames = FrameCache::default();
    let mut previews = raster::Cache::default();
    loop {
        let (ticket, mode, path, plan) = {
            let pending = inbox.latest.lock().unwrap();
            let mut pending = inbox
                .ready
                .wait_while(pending, |p| {
                    p.ticket.source == current_source && p.plan.is_none() && !p.stopped
                })
                .unwrap();
            if pending.stopped {
                break;
            }
            (
                pending.ticket,
                pending.mode,
                pending.path.take(),
                pending.plan.take(),
            )
        };
        let cancelled = |view: bool| {
            let active = inbox.latest.lock().unwrap();
            active.stopped
                || active.ticket.source != ticket.source
                || (view && active.ticket.view != ticket.view)
        };
        let send = |event, view| {
            if !cancelled(view) {
                // Wake the UI before attempting to enqueue behind a full buffer.
                ctx.request_repaint();
                if tx.send((ticket, event)).is_ok() {
                    ctx.request_repaint();
                }
            }
        };
        if ticket.source != current_source {
            current_source = ticket.source;
            animation = None;
            decoder = comic::Decoder::default();
            doc = None;
            frames = FrameCache::default();
        }
        if let Some(path) = path {
            match open_document(&path, mode, || cancelled(false)) {
                Ok(Document::Slide(mut slide)) => {
                    send(Event::Slide(slide.info.clone()), false);
                    let preview = slide.preview(|| cancelled(false));
                    send(Event::Preview(preview), false);
                    doc = Some(Document::Slide(slide));
                }
                Ok(Document::Comic(book)) => send(Event::Comic(book), false),
                Ok(Document::Raster(source)) => {
                    let result = (|| -> Result<_> {
                        animation = source.gif_player()?;
                        if animation.is_some() {
                            let (image, delay) = next_gif(&mut animation)?;
                            return Ok((source.gif_first(image), delay));
                        }
                        let budget = raster::Budget::for_window(ctx);
                        let image =
                            source.load(budget, &mut previews, &|| cancelled(false), |strip| {
                                send(Event::RasterRows(strip, budget), false)
                            })?;
                        Ok((image, None))
                    })();
                    match result {
                        Ok((image, delay)) => {
                            send(Event::Raster(image), false);
                            if delay.is_some() {
                                send(Event::GifFrame(None, delay), false);
                            }
                        }
                        Err(error) => send(Event::Failure(error), false),
                    }
                }
                Ok(Document::Exam(exam)) => {
                    send(Event::Exam(exam.clone()), false);
                    doc = Some(Document::Exam(exam));
                }
                Err(error) => send(Event::Failure(error), false),
            }
        }
        if cancelled(true) {
            continue;
        }
        match (doc.as_mut(), plan) {
            (_, Some(Plan::GifNext)) => match next_gif(&mut animation) {
                Ok((image, delay)) => send(Event::GifFrame(Some(image), delay), true),
                Err(err) => send(Event::Failure(err), true),
            },
            (_, Some(Plan::ComicGif(request))) => {
                send(Event::ComicGif(decoder.gif_update(request)), true);
            }
            (_, Some(Plan::RasterDetail(key))) => {
                let result = key.detail(&|| cancelled(true));
                send(result.map_or_else(Event::Failure, Event::Raster), true);
            }
            (_, Some(Plan::RasterTiles(request))) => {
                send(
                    Event::RasterTiles(request.prepare(|| cancelled(true))),
                    true,
                );
            }
            (_, Some(Plan::Chapter(path, password))) => {
                decoder = comic::Decoder::default();
                match decoder.open_pages(&path, password, || cancelled(true)) {
                    Ok(pages) => send(Event::Pages(pages), true),
                    Err(e) => send(Event::Failure(e), true),
                }
            }
            (_, Some(Plan::Bands(bands, limit))) => {
                for (key, path, size) in bands {
                    if cancelled(true) {
                        break;
                    }
                    let image = decoder.band(&path, size, key.index).map(|img| {
                        if img.width() <= limit {
                            return img;
                        }
                        let height = (img.height() * limit).div_ceil(img.width());
                        image::imageops::thumbnail(&img, limit, height)
                    });
                    send(Event::Band(key, image), true);
                }
            }
            (Some(Document::Slide(slide)), Some(Plan::Tiles(tiles))) => {
                for tile in tiles {
                    if cancelled(true) {
                        break;
                    }
                    send(Event::Tile(tile, slide.tile(tile)), true);
                }
            }
            (Some(Document::Slide(slide)), Some(Plan::Associated(name))) => {
                match slide.associated(&name) {
                    Ok(img) => send(Event::Associated(name, img), true),
                    Err(error) => send(Event::Failure(error), true),
                }
            }
            (
                Some(Document::Exam(exam)),
                Some(Plan::Frame {
                    selection,
                    index,
                    first_available,
                }),
            ) => {
                if frames.selection != Some(selection) {
                    frames = FrameCache {
                        selection: Some(selection),
                        ..FrameCache::default()
                    };
                }
                let stack = selection.stack(exam);
                let mut error = None;
                let mut shown = None;
                let stop = if first_available {
                    stack.frames.len()
                } else {
                    index + 1
                };
                let mut unsupported = std::collections::HashSet::new();
                for i in index..stop {
                    if cancelled(true) {
                        break;
                    }
                    let reference = &stack.frames[i];
                    if unsupported.contains(&reference.syntax) {
                        continue;
                    }
                    match frames.get(i, reference) {
                        Ok(data) => {
                            send(Event::Frame { index: i, data }, true);
                            shown = Some(i);
                            break;
                        }
                        Err(err) => {
                            if !dicom::can_decode(&reference.syntax) {
                                unsupported.insert(reference.syntax.clone());
                            }
                            error.get_or_insert(err);
                        }
                    }
                }
                if let Some(index) = shown {
                    for neighbor in [index.checked_add(1), index.checked_sub(1)]
                        .into_iter()
                        .flatten()
                    {
                        if cancelled(true) {
                            break;
                        }
                        if let Some(frame) = stack.frames.get(neighbor) {
                            let _ = frames.get(neighbor, frame);
                        }
                    }
                } else if let Some(error) = error {
                    send(Event::Failure(error), true);
                }
            }
            _ => {}
        }
    }
}

#[derive(Default)]
struct FrameCache {
    selection: Option<Selection>,
    decoder: dicom::Decoder,
    entries: VecDeque<(usize, Arc<dicom::GrayFrame>)>,
    bytes: usize,
}

impl FrameCache {
    fn get(&mut self, i: usize, frame: &dicom::FrameRef) -> Result<Arc<dicom::GrayFrame>> {
        if let Some(index) = self.entries.iter().position(|(key, _)| *key == i) {
            let entry = self.entries.remove(index).unwrap();
            let value = entry.1.clone();
            self.entries.push_back(entry);
            return Ok(value);
        }
        let value = Arc::new(self.decoder.decode(frame)?);
        let size = value.byte_len();
        while self.entries.len() >= 5 || self.bytes + size > FRAME_BUDGET {
            let Some((_, old)) = self.entries.pop_front() else {
                break;
            };
            self.bytes -= old.byte_len();
        }
        if size <= FRAME_BUDGET {
            self.entries.push_back((i, value.clone()));
            self.bytes += size;
        }
        Ok(value)
    }
}

/// Terminal smoke test uses the same readers as the desktop UI.
pub fn inspect(path: &Path) -> Result<()> {
    let started = std::time::Instant::now();
    match open_document(path, FolderMode::Auto, || false)? {
        Document::Comic(book) => {
            let mut decoder = comic::Decoder::default();
            for chapter in book.chapters {
                let pages = decoder.open_pages(&chapter, None, || false)?;
                println!("{} · {} pages", chapter.display(), pages.len());
                for page in pages {
                    if let Some(error) = page.error {
                        return Err(error).with_context(|| page.path.display().to_string());
                    }
                    let band = decoder
                        .band(&page.path, page.size, 0)
                        .with_context(|| page.path.display().to_string())?;
                    let center = band.get_pixel(band.width() / 2, band.height() / 2);
                    println!(
                        "{} · {} × {} · RGBA {:?}",
                        page.path.file_name().unwrap_or_default().to_string_lossy(),
                        page.size[0],
                        page.size[1],
                        center.0
                    );
                }
            }
        }
        Document::Slide(mut slide) => {
            let info = slide.info.clone();
            let base = info.levels[0];
            println!(
                "{} · {} × {} · {} levels · ICC {}",
                info.format,
                base.width,
                base.height,
                info.levels.len(),
                info.has_icc
            );
            let summary = |img: &RgbaImage| {
                let rgb = img.pixels().filter(|p| p[3] != 0).count();
                format!(
                    "{} × {} · {rgb} opaque or translucent pixels",
                    img.width(),
                    img.height()
                )
            };
            let preview = slide.preview(|| false)?;
            println!(
                "preview: {} · first image {} ms",
                summary(&preview),
                started.elapsed().as_millis()
            );
            let (px, py) = preview
                .enumerate_pixels()
                .filter(|(_, _, rgba)| rgba[3] > 0)
                .min_by_key(|(x, y, _)| {
                    x.abs_diff(preview.width() / 2).pow(2) + y.abs_diff(preview.height() / 2).pow(2)
                })
                .map_or((preview.width() / 2, preview.height() / 2), |(x, y, _)| {
                    (x, y)
                });
            let base_coordinate = |at: u32, length: u32, full: u32| {
                ((u64::from(2 * at + 1) * u64::from(full)) / (2 * u64::from(length))) as u32
            };
            let size = wsi::TILE;
            let center = wsi::Tile {
                level: 0,
                x: base_coordinate(px, preview.width(), base.width) / size,
                y: base_coordinate(py, preview.height(), base.height) / size,
            };
            let edge = wsi::Tile {
                level: 0,
                x: (base.width - 1) / size,
                y: (base.height - 1) / size,
            };
            println!(
                "detail: {} · level-0 origin ({}, {})",
                summary(&slide.tile(center)?),
                center.x * size,
                center.y * size
            );
            println!("edge: {}", summary(&slide.tile(edge)?));
            for name in &info.associated {
                println!("{name}: {}", summary(&slide.associated(name)?));
            }
        }
        Document::Raster(source) => println!("{}", source.full(&|| false)?.inspect()?),
        Document::Exam(exam) => {
            let mut decoder = dicom::Decoder::default();
            let mut failure = None;
            let mut first = true;
            for study in &exam.studies {
                for series in &study.series {
                    for stack in &series.stacks {
                        let indices = [0, stack.frames.len() / 2, stack.frames.len() - 1];
                        for index in std::collections::BTreeSet::from(indices) {
                            let reference = &stack.frames[index];
                            match decoder.decode(reference) {
                                Ok(img) => {
                                    if first {
                                        println!(
                                            "first image {} ms",
                                            started.elapsed().as_millis()
                                        );
                                        first = false;
                                    }
                                    println!(
                                        "{} · {} · frame {}/{} · {} × {} · {} bits · {:?} {} · {} · {}",
                                        series.modality,
                                        stack.label,
                                        index + 1,
                                        stack.frames.len(),
                                        img.width,
                                        img.height,
                                        img.bits,
                                        img.range,
                                        img.units.as_deref().unwrap_or(""),
                                        reference.syntax,
                                        stack.sort
                                    );
                                }
                                Err(error) => {
                                    eprintln!("{error:#}");
                                    failure = Some(error);
                                }
                            }
                        }
                    }
                }
            }
            if let Some(error) = failure {
                return Err(error);
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod worker_tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn mixed_folder_prefers_nested_extensionless_dicom() -> Result<()> {
        use dicom_core::{DataElement, PrimitiveValue, VR};
        use dicom_dictionary_std::{tags, uids};
        use dicom_object::{FileMetaTableBuilder, InMemDicomObject};

        let folder = tempfile::tempdir()?;
        image::RgbImage::new(2, 2).save(folder.path().join("1.png"))?;
        let hidden = folder.path().join(".series");
        std::fs::create_dir(&hidden)?;
        std::fs::write(folder.path().join(".DS_Store"), b"Finder metadata")?;
        let obj = InMemDicomObject::from_element_iter([
            DataElement::new(tags::ROWS, VR::US, PrimitiveValue::from(2u16)),
            DataElement::new(tags::COLUMNS, VR::US, PrimitiveValue::from(2u16)),
            DataElement::new(tags::STUDY_INSTANCE_UID, VR::UI, "2.25.1"),
            DataElement::new(tags::SERIES_INSTANCE_UID, VR::UI, "2.25.2"),
        ]);
        let obj = obj.with_meta(
            FileMetaTableBuilder::new()
                .transfer_syntax(uids::EXPLICIT_VR_LITTLE_ENDIAN)
                .media_storage_sop_class_uid(uids::CT_IMAGE_STORAGE)
                .media_storage_sop_instance_uid("2.25.3"),
        )?;
        obj.write_to_file(hidden.join("0001"))?;
        obj.write_to_file(folder.path().join(".hidden.dcm"))?;
        assert!(matches!(
            open_document(folder.path(), FolderMode::Auto, || false)?,
            Document::Comic(_)
        ));
        assert!(matches!(
            open_document(&hidden, FolderMode::Auto, || false)?,
            Document::Exam(_)
        ));
        let nested = folder.path().join("series");
        std::fs::create_dir(&nested)?;
        obj.write_to_file(nested.join("0001"))?;
        let Document::Exam(exam) = open_document(folder.path(), FolderMode::Auto, || false)? else {
            panic!("expected visible DICOM series");
        };
        assert_eq!(exam.skipped, 1); // Only the visible PNG was probed and skipped.
        Ok(())
    }

    #[test]
    fn open_standalone_archive_as_single_chapter() -> Result<()> {
        let tmp = tempfile::tempdir()?;
        let path = tmp.path().join("第1话.zip");
        zip::ZipWriter::new(std::fs::File::create(&path)?).finish()?;
        for mode in [FolderMode::Auto, FolderMode::Comic] {
            let Document::Comic(book) = open_document(&path, mode, || false)? else {
                panic!("expected standalone comic");
            };
            assert_eq!(book.root, path.canonicalize()?);
            assert_eq!(book.chapters, [book.root]);
        }
        Ok(())
    }

    #[test]
    fn comic_worker_opens_hundred_page_chapter_and_decodes_requested_band() -> Result<()> {
        let tmp = tempfile::tempdir()?;
        let chapter = tmp.path().join("第1话");
        std::fs::create_dir(&chapter)?;
        let image = image::RgbImage::from_pixel(2, 5, image::Rgb([21, 42, 84]));
        for index in 1..=105 {
            let ext = ["png", "jpg", "webp"][index % 3];
            image.save(chapter.join(format!("{index}.{ext}")))?;
        }
        let worker = Worker::new(egui::Context::default());
        let receive = |expected| -> Result<Event> {
            let (ticket, event) = worker.events.recv_timeout(Duration::from_secs(10))?;
            assert_eq!(ticket, expected);
            Ok(event)
        };
        let ticket = worker.open(Some(tmp.path().into()), FolderMode::Auto);
        let Event::Comic(book) = receive(ticket)? else {
            panic!("expected book");
        };
        let ticket = worker.plan(Plan::Chapter(book.chapters[0].clone(), None));
        let Event::Pages(pages) = receive(ticket)? else {
            panic!("expected chapter");
        };
        assert_eq!(pages.len(), 105);
        let page = &pages[104];
        assert_eq!(page.path.file_name().unwrap(), "105.png");
        let band = comic::Band {
            page: 104,
            index: 2,
        };
        let first = comic::Band { index: 0, ..band };
        // Request an overview, then the same band at full resolution.
        let preview = worker.plan(Plan::Bands(vec![(first, page.path.clone(), page.size)], 1));
        let Event::Band(key, result) = receive(preview)? else {
            panic!("expected overview thumbnail");
        };
        assert_eq!(key, first);
        assert_eq!(result?.dimensions(), (1, 1));
        let ticket = worker.plan(Plan::Bands(
            [band, first]
                .map(|key| (key, page.path.clone(), page.size))
                .into(),
            2048,
        ));
        for (expected, height) in [(band, 1), (first, 2)] {
            let Event::Band(key, result) = receive(ticket)? else {
                panic!("expected page band");
            };
            assert_eq!(key, expected);
            let result = result?;
            assert_eq!(result.dimensions(), (2, height));
            assert_eq!(result.get_pixel(0, 0).0, [21, 42, 84, 255]);
        }
        Ok(())
    }

    #[test]
    fn closing_invalidates_old_events_and_allows_reopening() {
        let worker = Worker::new(egui::Context::default());
        let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("assets/bitpath.png");
        let first = worker.open(Some(path.clone()), FolderMode::Auto);
        let closed = worker.open(None, FolderMode::Auto);
        assert_ne!(closed.source, first.source);
        let reopened = worker.open(Some(path), FolderMode::Auto);
        loop {
            let (ticket, event) = worker.events.recv_timeout(Duration::from_secs(5)).unwrap();
            if ticket.source == reopened.source {
                assert!(matches!(event, Event::Raster(_)));
                break;
            }
            assert_eq!(ticket.source, first.source);
        }
    }
}
