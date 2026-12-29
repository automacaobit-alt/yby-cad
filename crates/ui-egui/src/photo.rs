//! The Realistic Photo window: what the parts are made of, where they stand and how fine the
//! picture is, then the photo as it forms and a button to save it. `appearance.photo` prepares it
//! and `render.start` takes it, off the window's thread; where the graphics card can, it takes the
//! photo instead, in a process of its own (`photo_apart`). `ui.start` of `appearance.photo` (its
//! ribbon button) opens it.

use std::sync::Arc;
use std::time::Duration;

use serde_json::{Value, json};
use solidcraft_engine::Sel;
use solidcraft_engine::render::job::JobId;
use solidcraft_theme::Tokens;

use crate::SolveApp;
use crate::ui_kit::{self, PairButton, Text};

const COMMAND: &str = "appearance.photo";

const FINISHES: [&str; 12] =
    ["own", "oak", "walnut", "beech", "birch", "mdf", "white_paint", "black_paint", "brushed_steel", "aluminium", "white_plastic", "black_plastic"];
const SCENES: [&str; 6] = ["studio", "room", "loft", "workshop", "daylight", "dark"];
const QUALITIES: [&str; 3] = ["draft", "good", "best"];

/// How often the photo is looked at while it forms.
const LOOK: Duration = Duration::from_millis(300);

/// Who takes a photo.
#[cfg_attr(target_arch = "wasm32", allow(dead_code))]
enum Work {
    /// The processor, as a render job of this design.
    Job(JobId),
    /// The graphics card, in a process of its own.
    #[cfg(not(target_arch = "wasm32"))]
    Apart(crate::photo_apart::Apart),
    /// The graphics card took it: the PNG file's bytes.
    Taken(Arc<Vec<u8>>),
}

/// A photo being taken, or taken.
struct Shot {
    work: Work,
    /// The window's time when it started, in seconds.
    started: f64,
    /// How much of it is done, 0 to 1.
    done: f32,
    finished: bool,
}

/// The open window.
pub struct PhotoWindow {
    document: String,
    finish: usize,
    scene: usize,
    quality: usize,
    whole: bool,
    shot: Option<Shot>,
    /// The last picture shown and which pass of which render job it is (`None`: the finished one,
    /// and the graphics card's).
    picture: Option<(Option<JobId>, Option<u64>, egui::TextureHandle)>,
    /// The graphics card failed at a photo: the processor takes them from then on.
    by_processor: bool,
    error: Option<String>,
}

/// Open the window on the design.
pub fn open(app: &mut SolveApp) {
    // Wood for a design of boards would be a guess: the parts start in their own colours.
    app.photo = Some(PhotoWindow {
        document: app.session.document_id.clone(),
        finish: 0,
        scene: 0,
        quality: 0,
        whole: true,
        shot: None,
        picture: None,
        by_processor: false,
        error: None,
    });
}

/// Close the window; a photo not yet finished is given up.
pub fn close(app: &mut SolveApp) {
    if let Some(d) = app.photo.take() {
        give_up(app, &d);
    }
}

fn give_up(app: &mut SolveApp, d: &PhotoWindow) {
    // The graphics card's process ends as its shot is dropped.
    if let Some(Shot { work: Work::Job(job), finished: false, .. }) = &d.shot {
        // It may have ended meanwhile: then there is nothing to give up.
        let _ = app.run("render.cancel", json!({"job": job}));
    }
}

fn finishes() -> [&'static str; 12] {
    [
        tr!("photo.own"),
        tr!("photo.oak"),
        tr!("photo.walnut"),
        tr!("photo.beech"),
        tr!("photo.birch"),
        tr!("photo.mdf"),
        tr!("photo.white_paint"),
        tr!("photo.black_paint"),
        tr!("photo.brushed_steel"),
        tr!("photo.aluminium"),
        tr!("photo.white_plastic"),
        tr!("photo.black_plastic"),
    ]
}

/// What the choices ask of `appearance.photo`. The selected bodies take the finish, if any are.
fn request(app: &SolveApp, d: &PhotoWindow) -> Value {
    let pick = |all: &[&'static str], at: usize| all.get(at).copied().unwrap_or_default();
    let mut asked = json!({
        "finish": pick(&FINISHES, d.finish), "scene": pick(&SCENES, d.scene), "quality": pick(&QUALITIES, d.quality),
        "whole": d.whole, "camera": app.cam,
    });
    let selected: Vec<&str> =
        app.session.selection.iter().filter_map(|s| if let Sel::Body { name } = s { Some(name.as_str()) } else { None }).collect();
    if d.finish > 0 && !selected.is_empty() {
        asked["bodies"] = json!(selected);
    }
    asked
}

/// Have the graphics card take the photo, from a copy: the design itself gets no render setup.
#[cfg(not(target_arch = "wasm32"))]
fn take_apart(app: &SolveApp, mut asked: Value) -> Result<crate::photo_apart::Apart, String> {
    asked["graphics_card"] = json!(true);
    let mut copy = app.session.scratch();
    let ready = copy.execute(COMMAND, &asked).map_err(|e| e.to_string())?;
    crate::photo_apart::start(copy.doc.clone(), ready["setup"].as_str().unwrap_or_default().to_owned())
}

fn take(app: &mut SolveApp, d: &mut PhotoWindow, now: f64) {
    let asked = request(app, d);
    #[cfg(not(target_arch = "wasm32"))]
    if !d.by_processor && crate::photo_apart::possible(app) {
        match take_apart(app, asked.clone()) {
            Ok(apart) => {
                d.shot = Some(Shot { work: Work::Apart(apart), started: now, done: 0.0, finished: false });
                d.error = None;
                return;
            }
            Err(e) => log::warn!("the graphics card takes no photo: {e}"),
        }
    }
    let started = app
        .run(COMMAND, asked)
        .and_then(|ready| app.run("render.start", json!({"setup": ready["setup"]})))
        .and_then(|started| serde_json::from_value::<JobId>(started["job"].clone()).map_err(|e| e.to_string()));
    match started {
        Ok(job) => {
            d.shot = Some(Shot { work: Work::Job(job), started: now, done: 0.0, finished: false });
            d.error = None;
        }
        Err(e) => d.error = Some(e),
    }
}

/// Bring the graphics card's photo up to date. Whether it could not take it.
#[cfg(not(target_arch = "wasm32"))]
fn follow_apart(ctx: &egui::Context, d: &mut PhotoWindow) -> bool {
    use crate::photo_apart::Told;
    let Some(shot) = &mut d.shot else { return false };
    let Work::Apart(apart) = &shot.work else { return false };
    let mut ended = None;
    while let Some(told) = apart.next() {
        match told {
            Told::Share(share) => shot.done = shot.done.max(share),
            Told::Done(png) => ended = Some(decode_photo(ctx, &png).map(|image| (png, image))),
            Told::Failed(e) => ended = Some(Err(e)),
        }
    }
    match ended {
        None => ctx.request_repaint_after(LOOK),
        Some(Ok((png, image))) => {
            (shot.work, shot.done, shot.finished) = (Work::Taken(Arc::new(png)), 1.0, true);
            d.picture = Some((None, None, ctx.load_texture("sc_photo", image, egui::TextureOptions::LINEAR)));
        }
        Some(Err(e)) => {
            log::warn!("the graphics card could not take the photo: {e}");
            return true;
        }
    }
    false
}

/// A whole photo from its file's bytes, whatever its size.
#[cfg(not(target_arch = "wasm32"))]
fn decode_photo(ctx: &egui::Context, png: &[u8]) -> Result<egui::ColorImage, String> {
    let (width, height) =
        image::ImageReader::with_format(std::io::Cursor::new(png), image::ImageFormat::Png).into_dimensions().map_err(|e| e.to_string())?;
    let limits = solidcraft_engine::render::RenderLimits::default();
    crate::render_workspace::decode_render_image(png, width, height, limits, ctx.input(|i| i.max_texture_side))
}

/// Bring the photo up to date: how far it is, and its newest picture.
fn follow(app: &SolveApp, ctx: &egui::Context, d: &mut PhotoWindow) {
    let Some(shot) = &mut d.shot else { return };
    let Work::Job(job) = shot.work else { return };
    if shot.finished && matches!(&d.picture, Some((shown, None, _)) if *shown == Some(job)) {
        return;
    }
    let looked = (|| -> Result<(), String> {
        let handle = app.session.render_job_handle(job).map_err(|e| e.to_string())?;
        let status = handle.status().map_err(|e| e.to_string())?;
        if let Some(error) = &status.error {
            return Err(error.to_string());
        }
        // The rays are nearly all of the work; the picture is only written after them.
        let share = status.progress.done as f32 / status.progress.total.max(1) as f32;
        shot.done = shot.done.max(share.clamp(0.0, 1.0));
        let limits = crate::render_workspace::captured_image_limits(&status.request);
        let (pass, image) = if let Some(frame) = handle.frame().map_err(|e| e.to_string())? {
            shot.finished = true;
            (None, decode(ctx, frame.png(), &frame.info, limits)?)
        } else if let Some(preview) = handle.preview().map_err(|e| e.to_string())? {
            let pass = Some(u64::from(preview.info.frame_sequence));
            if matches!(&d.picture, Some((shown, seen, _)) if *shown == Some(job) && *seen == pass) {
                return Ok(());
            }
            (pass, decode(ctx, preview.png(), &preview.info.frame, limits)?)
        } else {
            return Ok(());
        };
        d.picture = Some((Some(job), pass, ctx.load_texture("sc_photo", image, egui::TextureOptions::LINEAR)));
        Ok(())
    })();
    if let Err(e) = looked {
        d.error = Some(e);
        d.shot = None;
        return;
    }
    if !shot.finished {
        ctx.request_repaint_after(LOOK);
    }
}

fn decode(
    ctx: &egui::Context,
    png: &[u8],
    info: &solidcraft_engine::render::job::FrameInfo,
    limits: solidcraft_engine::render::RenderLimits,
) -> Result<egui::ColorImage, String> {
    crate::render_workspace::decode_render_image(png, info.width, info.height, limits, ctx.input(|i| i.max_texture_side))
}

/// How much longer the photo takes, from how long it has taken: `None` while that says little.
fn remaining(shot: &Shot, now: f64) -> Option<String> {
    let (done, took) = (f64::from(shot.done), now - shot.started);
    if done < 0.05 || took < 3.0 {
        return None;
    }
    let seconds = took * (1.0 - done) / done;
    Some(if seconds < 60.0 {
        tr!("photo.seconds_left", n = &format!("{:.0}", (seconds / 10.0).ceil() * 10.0))
    } else {
        tr!("photo.minutes_left", n = &format!("{:.0}", (seconds / 60.0).ceil()))
    })
}

/// What the window asks for in a frame.
#[derive(Default)]
struct Asked {
    take: bool,
    stop: bool,
    save: bool,
}

/// Why there is no photo, in the user's language.
fn refusal(error: &str) -> String {
    let small = error.split_once("only a small part of `").and_then(|(_, rest)| rest.split_once("` is see-through"));
    match small {
        Some((name, _)) => tr!("photo.small_glass", name = &crate::i18n::tr_name(name)),
        None => crate::i18n::tr_diagnostic(error),
    }
}

fn body(ui: &mut egui::Ui, d: &mut PhotoWindow, now: f64) -> Asked {
    let mut asked = Asked::default();
    ui_kit::choice_row(ui, tr!("photo.finish"), "photo_finish", &mut d.finish, &finishes());
    if d.finish > 0 {
        ui_kit::text(ui, tr!("photo.finish_help"), Text::Note("photo_finish_help"));
    }
    let scenes = [tr!("photo.studio"), tr!("photo.room"), tr!("photo.loft"), tr!("photo.workshop"), tr!("photo.daylight"), tr!("photo.dark")];
    ui_kit::choice_row(ui, tr!("photo.scene"), "photo_scene", &mut d.scene, &scenes);
    let qualities = [tr!("photo.draft"), tr!("photo.good"), tr!("photo.best")];
    ui_kit::choice_row(ui, tr!("photo.quality"), "photo_quality", &mut d.quality, &qualities);
    ui_kit::checkbox(ui, tr!("photo.whole"), &mut d.whole);
    if let Some((_, _, picture)) = &d.picture {
        let size = picture.resolution_vec2();
        let scale = (ui.available_width() / size.x.max(1.0)).min(Tokens::get().form_card_width / size.y.max(1.0));
        ui.vertical_centered(|ui| ui.image(egui::load::SizedTexture::new(picture.id(), size * scale)));
    }
    if let Some(error) = &d.error {
        ui_kit::text(ui, &refusal(error), Text::Error("photo_error"));
    }
    let button = |key, label| PairButton { key, label, icon: None };
    match &d.shot {
        Some(shot) if !shot.finished => {
            if d.by_processor {
                ui_kit::text(ui, tr!("photo.by_processor"), Text::Note("photo_by_processor"));
            }
            ui_kit::progress(ui, "photo_progress", shot.done);
            let left = remaining(shot, now);
            ui_kit::text(ui, left.as_deref().unwrap_or(tr!("photo.taking")), Text::Note("photo_left"));
            [asked.stop] = ui_kit::button_row_in_card(ui, "photo_stop", [button("stop", tr!("photo.stop"))]);
        }
        Some(_) => {
            [asked.take, asked.save] =
                ui_kit::button_row_in_card(ui, "photo_done", [button("take", tr!("photo.take")), button("save", tr!("photo.save"))]);
        }
        None => [asked.take] = ui_kit::button_row_in_card(ui, "photo_take", [button("take", tr!("photo.take"))]),
    }
    asked
}

/// What `Save Photo…` writes: a render job's picture, or a photo the graphics card took.
enum Photo {
    Job(JobId),
    File(Arc<Vec<u8>>),
}

fn save(app: &mut SolveApp, photo: Photo) {
    let name = format!("{} - {}.png", crate::cut_list::design_name(app), solidcraft_ui_text::tr_label("Realistic Photo"));
    let document = app.session.document_id.clone();
    app.pick_save(&name, &["png"], move |app, path| {
        let Some(path) = path else { return };
        if app.session.document_id != document {
            app.set_status(tr!("render.error_export_document"), true);
            return;
        }
        // The file dialog has already asked about a file that is there.
        let written = match &photo {
            Photo::Job(job) => app.run("render.export", json!({"job": job, "path": path, "overwrite": true})).map(drop),
            Photo::File(png) => solidcraft_engine::io::vfs::write(&path, png).map_err(|e| e.to_string()),
        };
        if let Err(e) = written {
            app.set_status(e, true);
        }
    });
}

/// Draw the window when it is open. Called once per frame.
pub fn show(app: &mut SolveApp, ctx: &egui::Context) {
    let Some(mut d) = app.photo.take() else { return };
    if d.document != app.session.document_id {
        return;
    }
    let now = ctx.input(|i| i.time);
    #[cfg(not(target_arch = "wasm32"))]
    if follow_apart(ctx, &mut d) {
        d.by_processor = true;
        take(app, &mut d, now);
    }
    follow(app, ctx, &mut d);
    let mut asked = Asked::default();
    let closed = ui_kit::Window::new(egui::Id::unique("sc_photo"), "camera", solidcraft_ui_text::tr_label("Realistic Photo"))
        .cards(2.0)
        .fields()
        .actions("", "", None)
        .show(ctx, true, |ui| asked = body(ui, &mut d, now))
        .0;
    if closed || asked.stop {
        give_up(app, &d);
        d.shot = None;
    }
    if asked.take {
        take(app, &mut d, now);
        ctx.request_repaint();
    } else if asked.save
        && let Some(shot) = &d.shot
    {
        match &shot.work {
            Work::Job(job) => save(app, Photo::Job(*job)),
            Work::Taken(png) => save(app, Photo::File(png.clone())),
            #[cfg(not(target_arch = "wasm32"))]
            Work::Apart(_) => {}
        }
    }
    if !closed {
        app.photo = Some(d);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scenario::Harness;

    fn board(h: &mut Harness) {
        h.app.home.open = false;
        for (at, name) in ["Left", "Right"].into_iter().enumerate() {
            h.app
                .run(
                    "solid.box",
                    json!({"length": 15, "width": 300, "height": 400, "corner": [at * 200, 0, 0], "body_name": name, "operation": "new"}),
                )
                .unwrap();
        }
        h.settle();
    }

    #[test]
    fn every_choice_of_the_window_is_one_the_command_takes() {
        let mut h = Harness::new();
        board(&mut h);
        h.app.start(COMMAND);
        h.frames(4);
        assert!(h.app.photo.is_some());
        for (at, finish) in FINISHES.iter().enumerate() {
            let mut d = h.app.photo.take().unwrap();
            (d.finish, d.scene, d.quality) = (at, at % SCENES.len(), at % QUALITIES.len());
            let asked = request(&h.app, &d);
            let ready = h.app.run(COMMAND, asked).unwrap();
            assert_eq!(ready["finished"].as_array().unwrap().len(), if at == 0 { 0 } else { 2 }, "{finish}");
            h.app.photo = Some(d);
            h.frames(2);
        }
        // With a body selected, only that one takes the finish.
        h.app.run("select.set", json!({"items": [{"type": "body", "name": "Left"}]})).unwrap();
        let mut d = h.app.photo.take().unwrap();
        d.finish = 1;
        assert_eq!(request(&h.app, &d)["bodies"], json!(["Left"]));
    }

    #[test]
    fn the_time_left_follows_how_long_the_photo_has_taken() {
        crate::i18n::install();
        let job = JobId { session: 1, serial: 1, generation: 1 };
        let shot = |done| Shot { work: Work::Job(job), started: 10.0, done, finished: false };
        assert_eq!(remaining(&shot(0.01), 100.0), None);
        assert_eq!(remaining(&shot(0.5), 11.0), None);
        assert!(remaining(&shot(0.5), 34.0).unwrap().contains("30"));
        assert!(remaining(&shot(0.25), 70.0).unwrap().contains('3'));
    }

    #[test]
    fn a_part_with_too_little_glass_is_named_in_the_user_s_language() {
        crate::i18n::install();
        let said =
            refusal("invalid parameters for `appearance.photo`: only a small part of `Shelf 2` is see-through: give the glass to the whole body");
        assert!(said.contains("Shelf 2") && !said.contains("see-through"), "{said}");
    }
}
