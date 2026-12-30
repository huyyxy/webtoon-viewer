use super::*;
use egui::{Event, FullOutput, Pos2, Shape};
use theme::NIGHT_PALETTE;

fn chapter(sizes: &[[u32; 2]]) -> (Reader, impl FnMut(&mut Reader, Vec<Event>) -> FullOutput) {
    let ctx = egui::Context::default();
    let worker = Worker::new(ctx.clone());
    let mut ticket = Ticket::default();
    let mut reader = Reader::new(
        Book {
            root: "book".into(),
            chapters: vec!["book/first".into(), "book/second".into()],
        },
        None,
    );
    reader.info = true;
    reader.install(
        sizes
            .iter()
            .enumerate()
            .map(|(i, &size)| Page {
                path: format!("book/first/{i}.png").into(),
                size,
                gif: false,
                error: None,
            })
            .collect(),
    );
    let mut frame = move |reader: &mut Reader, events| {
        let input = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1044., 768.))),
            events,
            ..Default::default()
        };
        ctx.run_ui(input, |root| {
            egui::Panel::right("info")
                .exact_size(276.)
                .show(root, |ui| {
                    egui::ScrollArea::vertical().show(ui, |ui| {
                        reader.details(ui, Language::English, NIGHT_PALETTE)
                    });
                });
            egui::CentralPanel::default()
                .frame(egui::Frame::NONE)
                .show(root, |ui| {
                    reader.show(ui, Language::English, &worker, &mut ticket)
                });
        })
    };
    frame(&mut reader, vec![]);
    (reader, frame)
}

fn click(pos: Pos2) -> Vec<Event> {
    let button = |pressed| Event::PointerButton {
        pos,
        pressed,
        button: egui::PointerButton::Primary,
        modifiers: Default::default(),
    };
    vec![Event::PointerMoved(pos), button(true), button(false)]
}

fn track(output: &FullOutput) -> Rect {
    output
        .shapes
        .iter()
        .find_map(|s| match &s.shape {
            Shape::Rect(r) if r.fill == NIGHT_PALETTE.border_control => Some(r.rect),
            _ => None,
        })
        .expect("chapter progress track")
}

#[test]
fn rail_moves_by_content_height_and_updates_the_chapter_bookmark() {
    let (mut reader, mut frame) = chapter(&[[100, 30], [100, 70], [100, 500], [100, 100]]);
    let rail = track(&frame(&mut reader, vec![]));
    assert!(rail.height() > rail.width());
    frame(&mut reader, click(rail.center()));
    let output = frame(&mut reader, vec![]);
    let saved = reader.bookmark().unwrap();
    assert_eq!(saved.chapter, std::path::Path::new("first"));
    assert_eq!(saved.page, std::path::Path::new("2.png"));
    // The first two slices together occupy one reading width, the third five.
    let middle = (7. * reader.width - reader.canvas.unwrap().0.height()) / 2.;
    assert!((saved.fraction - (middle / reader.width - 1.) / 5.).abs() < 0.001);
    let label = |text: &str| {
        output.shapes.iter().find_map(|s| match &s.shape {
            Shape::Text(t) if t.galley.text() == text => Some(t.visual_bounding_rect().center()),
            _ => None,
        })
    };
    assert!(label("50.0%").is_some());
    frame(&mut reader, click(label("Next screen").unwrap()));
    let delta = reader.bookmark().unwrap().fraction - saved.fraction;
    let step = PAGE_FRACTION * reader.canvas.unwrap().0.height();
    assert!((delta * 5. * reader.width - step).abs() < 0.1);
}

#[test]
fn horizontal_rail_moves_along_the_wide_chapter() {
    let (mut reader, mut frame) = chapter(&[[1200, 200]]);
    let rail = track(&frame(&mut reader, vec![]));
    assert!(rail.width() > rail.height());
    frame(&mut reader, click(rail.center()));
    let travel = reader.width - reader.canvas.unwrap().0.width();
    assert!(travel > 0.);
    assert!((reader.offset_x - travel * 0.5).abs() < 0.1);
    assert_eq!(reader.anchor, (0, 0.));
}

#[test]
fn overview_only_appears_when_clipped_and_clicking_it_moves_both_axes() {
    let (mut reader, mut frame) = chapter(&[[2400, 1200], [2400, 1200]]);
    let overview = |out: &FullOutput| {
        out.shapes.iter().find_map(|s| match &s.shape {
            Shape::Rect(r) if r.fill == NIGHT_PALETTE.canvas_bg => Some(r.rect),
            _ => None,
        })
    };
    assert!(overview(&frame(&mut reader, vec![])).is_none());
    reader.action(ViewAction::Mode(DisplayMode::Actual));
    frame(&mut reader, vec![]);
    let slot = overview(&frame(&mut reader, vec![])).expect("overview");
    // The two pages form a square, centered in the overview slot.
    let side = slot.width().min(slot.height());
    frame(&mut reader, click(slot.center() + vec2(-0.25, 0.25) * side));
    let canvas = reader.canvas.unwrap().0;
    assert!((reader.offset_x + canvas.width() / 2. - 600.).abs() < 0.1);
    assert_eq!(reader.anchor.0, 1);
    assert!((reader.anchor.1 * 1200. + canvas.height() / 2. - 600.).abs() < 0.1);
}

#[test]
fn file_jump_can_pin_a_short_last_slice_but_the_rail_ends_at_content() {
    let (mut reader, mut frame) = chapter(&[[1200, 5267], [1200, 24]]);
    reader.book.chapters.truncate(1);
    let pages = std::mem::take(&mut reader.pages);
    reader.install(pages);
    reader.jump = Some(1);
    frame(&mut reader, vec![]);
    let out = frame(&mut reader, vec![]);
    assert_eq!(reader.anchor, (1, 0.));
    assert!(
        out.shapes
            .iter()
            .any(|s| matches!(&s.shape, Shape::Text(t) if t.galley.text() == "100.0%"))
    );
    frame(&mut reader, click(track(&out).center_bottom()));
    assert_eq!(reader.anchor.0, 0);
    let bottom = reader.anchor.1 * 5267. + reader.canvas.unwrap().0.height() * 1200. / reader.width;
    assert!((bottom - 5291.).abs() < 0.1);
    let bookmark = reader.bookmark().unwrap();
    reader.action(ViewAction::Mode(DisplayMode::Fit));
    frame(&mut reader, vec![]);
    let out = frame(&mut reader, vec![]);
    assert!(
        !out.shapes.iter().any(
            |s| matches!(&s.shape, Shape::Text(t) if t.galley.text() == "Long image navigator")
        )
    );
    assert_eq!(reader.bookmark().unwrap(), bookmark);
}

#[test]
fn native_overview_centers_narrow_pages_and_shares_band_textures() {
    let (mut reader, mut frame) = chapter(&[[1600, 800], [800, 800]]);
    reader.action(ViewAction::Mode(DisplayMode::Actual));
    frame(&mut reader, vec![]);
    let ctx = egui::Context::default();
    let ids = [0, 1].map(|page| {
        let key = Band { page, index: 0 };
        reader.receive(&ctx, key, Ok(image::RgbaImage::new(16, 16)));
        reader.textures[&key].id()
    });
    let output = frame(&mut reader, vec![]);
    let [top, bottom] = ids.map(|id| {
        output
            .shapes
            .iter()
            .find_map(|s| match &s.shape {
                Shape::Mesh(mesh)
                    if mesh.texture_id == id
                        && mesh.calc_bounds().left() >= reader.canvas.unwrap().0.right() =>
                {
                    Some(mesh.calc_bounds())
                }
                _ => None,
            })
            .expect("existing texture projected into the sidebar")
    });
    assert_eq!(top.bottom(), bottom.top());
    assert_eq!(top.center().x, bottom.center().x);
    assert_eq!(top.width(), bottom.width() * 2.);
}

#[test]
fn last_screen_fills_preview_after_read_ahead_and_upgrades_on_scroll() -> anyhow::Result<()> {
    use crate::source::Event as WorkerEvent;
    let tmp = tempfile::tempdir()?;
    let root = tmp.path().to_owned();
    image::RgbImage::new(384, 3840).save(root.join("long.png"))?;
    let ctx = egui::Context::default();
    let worker = Worker::new(ctx.clone());
    let mut reader = Reader::new(
        Book {
            root: root.clone(),
            chapters: vec![root.clone()],
        },
        None,
    );
    reader.info = true;
    let mut ticket = worker.plan(Plan::Chapter(root, None));
    let timeout = std::time::Duration::from_secs(5);
    let (_, WorkerEvent::Pages(pages)) = worker.events.recv_timeout(timeout)? else {
        panic!("missing pages")
    };
    reader.install(pages);
    reader.action(ViewAction::End);
    let frame = |r: &mut Reader, ticket: &mut Ticket| {
        let _ = ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1044., 768.))),
                ..Default::default()
            },
            |root| {
                if r.info {
                    egui::Panel::right("info")
                        .exact_size(276.)
                        .show(root, |ui| r.details(ui, Language::English, NIGHT_PALETTE));
                }
                egui::CentralPanel::default()
                    .frame(egui::Frame::NONE)
                    .show(root, |ui| r.show(ui, Language::English, &worker, ticket));
            },
        );
    };
    let drain = |r: &mut Reader, ticket: Ticket| -> anyhow::Result<()> {
        while !r.pending.is_empty() {
            let (received, event) = worker.events.recv_timeout(timeout)?;
            if received == ticket {
                let WorkerEvent::Band(key, result) = event else {
                    panic!("expected a band")
                };
                r.receive(&ctx, key, result);
            }
        }
        Ok(())
    };
    let outside = Band { page: 0, index: 7 };
    frame(&mut reader, &mut ticket);
    assert_eq!(
        reader.pending.iter().map(|b| b.index).collect::<Vec<_>>(),
        [9, 8]
    );
    drain(&mut reader, ticket)?;
    frame(&mut reader, &mut ticket);
    assert!(reader.navigator.pending);
    assert_eq!(reader.pending, [outside]);
    drain(&mut reader, ticket)?;
    assert_eq!(reader.textures[&outside].size(), [256; 2]);
    frame(&mut reader, &mut ticket);
    assert!(reader.pending.is_empty());
    reader.info = false;
    frame(&mut reader, &mut ticket);
    assert!(!reader.textures.contains_key(&outside));

    // A jump into the missing region preempts an in-flight preview request.
    reader.info = true;
    frame(&mut reader, &mut ticket);
    frame(&mut reader, &mut ticket);
    assert!(reader.navigator.pending);
    let old = ticket;
    reader.action(ViewAction::Page(-2.));
    frame(&mut reader, &mut ticket);
    assert_ne!(old, ticket);
    assert!(!reader.navigator.pending);
    assert_eq!(reader.pending[0], outside);
    drain(&mut reader, ticket)?;
    assert_eq!(reader.textures[&outside].size(), [384; 2]);
    Ok(())
}
