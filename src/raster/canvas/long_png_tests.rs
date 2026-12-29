use super::{Budget, Camera, Color32, Plan, Rect, SIDE, Tile, egui};
use crate::{
    i18n::Language,
    raster::{Cache, View, probe},
};
use anyhow::{Context, Result};
use egui::Pos2;
use std::{
    collections::HashMap,
    fs::File,
    io::BufReader,
    path::{Path, PathBuf},
    sync::Arc,
};

#[test]
fn cached_png_prioritizes_visible_tiles_then_reads_ahead_and_releases_rows() -> Result<()> {
    use crate::picture::Format;
    use crate::raster::{Metadata, Raster, Strip, bands::Writer};
    let ctx = egui::Context::default();
    let size = (64, 2049);
    let mut writer = Writer::new(size)?;
    for y in 0..size.1 {
        writer.write_row(&[4, 5, (y % 256) as u8, 0].repeat(size.0 as usize))?;
    }
    let bands = Arc::new(writer.finish()?);
    let weak = Arc::downgrade(&bands);
    let strip = Strip {
        format: Format::Png,
        size,
        target: (1, 32),
        y: 0,
        pixels: Arc::new(egui::ColorImage::filled([1, 32], Color32::WHITE)),
    };
    let mut view = View::start(&ctx, &strip, Budget::for_window(&ctx));
    view.finish(Raster {
        format: Format::Png,
        size,
        metadata: Metadata::default(),
        original: None,
        detail: None,
        bands: Some(bands),
    });
    assert!(view.take_open_at_top() && !view.take_open_at_top());
    let mut camera = Camera::default();
    let rect = Rect::from_min_size(Pos2::ZERO, egui::vec2(64., 128.));
    camera.actual_size(1., rect, view.size());
    camera.center_on([32., 700.], view.size());
    let mut draw = || {
        let mut plan = None;
        let _ = ctx.run_ui(Default::default(), |ui| {
            plan = view.large.as_mut().unwrap().draw(
                ui.painter(),
                rect,
                &camera,
                &mut view.data,
                super::Style {
                    mode: super::Mode::Original,
                    aura: true,
                    selected: None,
                },
                None,
                Some((32, 700)),
            );
        });
        let Some(Plan::RasterTiles(request)) = plan else {
            return Ok(vec![]);
        };
        let batch = request.prepare(|| false)?;
        let keys: Vec<_> = batch.items.iter().map(|(key, _)| *key).collect();
        view.tiles(&ctx, batch);
        Ok::<_, anyhow::Error>(keys)
    };
    assert_eq!(draw()?, [(0, 512, 1)]);
    assert_eq!(draw()?, [(0, 1024, 1), (0, 0, 1)]);
    assert!(draw()?.is_empty());
    assert_eq!(
        view.large.as_ref().unwrap().sample((32, 700)),
        Some([4, 5, 188, 0])
    );
    drop(view);
    assert!(weak.upgrade().is_none());
    Ok(())
}

#[test]
#[ignore = "set WEBTOON_TEST_PNG to a non-interlaced RGB(A)8 long PNG exceeding the full decode budget"]
fn long_png_renders_source_tiles() -> Result<()> {
    let path = PathBuf::from(std::env::var_os("WEBTOON_TEST_PNG").context("Set WEBTOON_TEST_PNG")?);
    let ctx = egui::Context::default();
    let budget = Budget::for_window(&ctx);
    let mut view = None;
    let image = probe(&path)?.context("Expected PNG")?.load(
        budget,
        &mut Cache::default(),
        &|| false,
        |strip| {
            view.get_or_insert_with(|| View::start(&ctx, &strip, budget))
                .receive(strip);
        },
    )?;
    let (w, h) = image.size;
    assert!(image.original.is_none(), "Expected an oversized image");
    let mut view = view.expect("Missing preview");
    view.finish(image);
    assert!(!view.preview_only());

    let mut samples = HashMap::new();
    let rect = Rect::from_min_size(Pos2::ZERO, egui::vec2(1280., 800.));
    for (x, y, zoom, step, sidebar) in [
        (0, 0, 1.602, 1, false),
        (w / 2, h / 2, 1., 1, false),
        (w / 2, h / 2, 0.5, 2, false),
        (w - 1, h - 1, 0.25, 4, false),
        (w - 1, h - 1, 1., 1, false),
        (w / 2, h / 3, 1.64, 1, true),
    ] {
        let mut camera = Camera::default();
        camera.actual_size(ctx.pixels_per_point(), rect, view.size());
        camera.scale_for_toolbar(zoom, rect);
        camera.center_on([x.into(), y.into()], view.size());
        view.navigator.update(camera.visible(rect));
        let mut batches = 0;
        loop {
            let mut plan = None;
            let mut nearby = Vec::new();
            let frame = ctx.run_ui(Default::default(), |ui| {
                if sidebar {
                    ui.set_max_width(248.);
                    view.sidebar(
                        ui,
                        &mut camera,
                        Language::English,
                        crate::theme::NIGHT_PALETTE,
                    );
                    nearby = view.large.as_ref().unwrap().nearby.clone();
                }
                let response = ui.allocate_rect(rect, egui::Sense::hover());
                if let Some(request) =
                    view.draw(ui.painter(), &response, &camera, rect, Language::English)
                {
                    plan = Some(request);
                }
            });
            let Some(plan) = plan else {
                let span = SIDE * step;
                let key = (x / span * span, y / span * span, step);
                let id = view.large.as_ref().unwrap().tiles[&key].0.id();
                assert!(frame.shapes.iter().any(|s| s.shape.texture_id() == id));
                if sidebar {
                    assert!(!nearby.is_empty());
                    for key in &nearby {
                        let id = view.large.as_ref().unwrap().tiles[key].0.id();
                        assert!(frame.shapes.iter().any(|s| s.shape.texture_id() == id));
                    }
                    println!("Navigator rendered {} detail tiles", nearby.len());
                }
                break;
            };
            let Plan::RasterTiles(request) = plan else {
                panic!("Expected tile reads without decoding the entire image");
            };
            batches += 1;
            assert!(
                batches <= budget.tile_count(),
                "Tile requests never settled"
            );
            let batch = request.prepare(|| false)?;
            for (tile, image) in &batch.items {
                let (tx, ty, stride) = *tile;
                assert!(stride == step || nearby.contains(tile));
                let cols = (w - tx).div_ceil(stride).min(SIDE);
                let rows = (h - ty).div_ceil(stride).min(SIDE);
                assert_eq!(image.size, [cols as usize, rows as usize]);
                for j in [0, rows / 2, rows - 1] {
                    for i in [0, cols / 2, cols - 1] {
                        let pixel = image[(i as usize, j as usize)];
                        samples.insert((tx + i * stride, ty + j * stride, stride), pixel);
                    }
                }
            }
            view.tiles(&ctx, batch);
        }
    }
    assert!(samples.contains_key(&(0, 0, 1)));
    assert!(samples.contains_key(&(w - 1, h - 1, 1)));
    println!("Checking {} source samples across {w} × {h}", samples.len());
    compare_source_pixels(&path, samples)
}

// Decode independently, retaining just the rows needed for the sampled boxes.
fn compare_source_pixels(path: &Path, samples: HashMap<Tile, Color32>) -> Result<()> {
    let mut decoder = png::Decoder::new(BufReader::new(File::open(path)?));
    decoder.set_transformations(png::Transformations::EXPAND);
    let mut reader = decoder.read_info()?;
    let (w, h) = reader.info().size();
    let channels = reader.output_color_type().0.samples();
    let mut rows = HashMap::new();
    for &(_, y, step) in samples.keys() {
        for sy in y..(y + step).min(h) {
            rows.insert(sy, Vec::new());
        }
    }
    for y in 0..h {
        let row = reader.next_row()?.context("Missing PNG row")?;
        if let Some(bytes) = rows.get_mut(&y) {
            bytes.extend_from_slice(row.data());
        }
    }
    for ((x, y, step), actual) in samples {
        let mut sum = [0u32; 4];
        let mut count = 0;
        for sy in y..(y + step).min(h) {
            for sx in x..(x + step).min(w) {
                let offset = sx as usize * channels;
                let p = &rows[&sy][offset..offset + channels];
                let color = Color32::from_rgba_unmultiplied(
                    p[0],
                    p[1],
                    p[2],
                    p.get(3).copied().unwrap_or(255),
                );
                for (total, value) in sum.iter_mut().zip(color.to_array()) {
                    *total += u32::from(value);
                }
                count += 1;
            }
        }
        let expected = sum.map(|v| ((v + count / 2) / count) as u8);
        assert_eq!(actual.to_array(), expected, "({x}, {y}) step {step}");
    }
    Ok(())
}
