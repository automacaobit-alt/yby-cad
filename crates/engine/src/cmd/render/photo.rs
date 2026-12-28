//! `appearance.photo`: a realistic photo prepared from three choices, what the parts are made of,
//! where they stand and how fine the picture is. It writes the render setup [`PHOTO`] whole each
//! time, so nothing of an earlier photo stays; `render.start` takes the picture.

use std::sync::Arc;

use cad_geom::det::DetMath;
use serde_json::{Value, json};
use solidcraft_doc::render_settings::RenderSetup;
use solidcraft_doc::render_surface::{MAX_SURFACE_BINDINGS, SavedSurface, SurfaceBindings};
use solidcraft_geom::prelude::*;
use solidcraft_render::{ProductMesh, ProductScene, job::textures::PlanarFrame};
use solidcraft_viewport::{Camera, UpAxis};

use crate::params::bad;
use crate::schema::TypedContract;
use crate::schema::render_photo::{PhotoFinish, PhotoParams, PhotoQuality, PhotoReady, PhotoScene};
use crate::{Result, Session};

pub(super) const CONTRACT: TypedContract<PhotoParams> = TypedContract::new();
pub(super) const COMMAND: &str = "appearance.photo";

/// The render setup the photo is saved as.
const PHOTO: &str = "Photo";

/// A board is at most this thick, in mm, and at least this many times as wide.
const BOARD: (f64, f64) = (60.0, 4.0);

/// The vertical angle of view of a photo from a view without perspective, in radians.
const LENS: f64 = 0.5;

/// How many times the design's size the ground reaches: past the edges of the picture.
const GROUND: f64 = 60.0;

/// The surface of the render library a finish shows, and how much larger than life its pattern is.
fn surface(finish: PhotoFinish) -> Option<(&'static str, f64)> {
    Some(match finish {
        PhotoFinish::Own => return None,
        PhotoFinish::Oak => ("SURF-027", 2.0),
        PhotoFinish::Walnut => ("SURF-028", 2.0),
        PhotoFinish::Beech => ("SURF-029", 2.0),
        PhotoFinish::Birch => ("SURF-030", 2.0),
        PhotoFinish::Mdf => ("SURF-032", 1.0),
        PhotoFinish::WhitePaint => ("SURF-013", 1.0),
        PhotoFinish::BlackPaint => ("SURF-014", 1.0),
        PhotoFinish::BrushedSteel => ("SURF-001", 1.0),
        PhotoFinish::Aluminium => ("SURF-007", 1.0),
        PhotoFinish::WhitePlastic => ("SURF-044", 1.0),
        PhotoFinish::BlackPlastic => ("SURF-019", 1.0),
    })
}

/// A scene's light from the render library, its exposure, the ground's colour (linear) and the
/// colour behind it.
struct Place {
    light: &'static str,
    exposure_ev: f64,
    ground: [f64; 3],
    background: [u8; 3],
}

fn place(scene: PhotoScene) -> Place {
    match scene {
        PhotoScene::Studio => Place { light: "HDR-001", exposure_ev: -0.8, ground: [0.5; 3], background: [240, 240, 240] },
        PhotoScene::Workshop => Place { light: "HDR-010", exposure_ev: -1.3, ground: [0.30, 0.25, 0.20], background: [214, 202, 188] },
        PhotoScene::Daylight => Place { light: "HDR-015", exposure_ev: -1.0, ground: [0.30, 0.32, 0.34], background: [214, 224, 234] },
        PhotoScene::Dark => Place { light: "HDR-003", exposure_ev: -1.1, ground: [0.025, 0.03, 0.04], background: [22, 24, 28] },
    }
}

/// Width, height and rays per pixel.
fn picture(quality: PhotoQuality) -> (u32, u32, u32) {
    match quality {
        PhotoQuality::Draft => (640, 480, 8),
        PhotoQuality::Good => (1024, 768, 16),
        PhotoQuality::Best => (1600, 1200, 32),
    }
}

/// A body's sides along the world axes, the longest first, each with its axis.
fn sides(body: &ProductMesh) -> [(usize, f64); 3] {
    let b = body.mesh.bounds();
    let mut sides = [(0, b.max.x - b.min.x), (1, b.max.y - b.min.y), (2, b.max.z - b.min.z)];
    sides.sort_by(|a, b| b.1.total_cmp(&a.1));
    sides
}

fn is_board(body: &ProductMesh) -> bool {
    let [_, (_, width), (_, thickness)] = sides(body);
    thickness > 0.0 && thickness <= BOARD.0 && width >= BOARD.1 * thickness
}

fn see_through(body: &ProductMesh) -> bool {
    body.opacity != 1.0 || body.transmission.is_some() || body.faces.iter().any(|f| f.opacity != 1.0 || f.transmission.is_some())
}

/// The surface's pattern laid on the body's broad side, its grain along the longest. Each body
/// takes another part of the pattern, so that two doors side by side are not alike.
fn frame(body: &ProductMesh, nth: usize, [across, along]: [f64; 2]) -> PlanarFrame {
    let [(long, _), (middle, _), (thin, _)] = sides(body);
    let center = body.mesh.bounds().center();
    let mut origin = [center.x, center.y, center.z];
    let shift = |step: f64| (nth as f64 * step).fract();
    origin[middle] += across * shift(0.37);
    origin[long] += along * shift(0.61);
    let (mut u, mut v) = ([0.0; 3], [0.0; 3]);
    // Right-handed about the thin axis, or the relief would show inside out.
    u[middle] = if (middle + 1) % 3 == long && (long + 1) % 3 == thin { across } else { -across };
    v[long] = along;
    PlanarFrame { origin, u, v }
}

/// The bodies the finish is for: the named ones, else the boards, else all of them.
fn chosen<'a>(scene: &'a ProductScene, bodies: Option<&[String]>) -> Result<Vec<&'a ProductMesh>> {
    if let Some(names) = bodies {
        return names
            .iter()
            .map(|name| scene.meshes.iter().find(|body| body.name == *name).ok_or_else(|| bad(COMMAND, format!("no visible body is named `{name}`"))))
            .collect();
    }
    let boards: Vec<_> = scene.meshes.iter().filter(|body| is_board(body)).collect();
    Ok(if boards.is_empty() { scene.meshes.iter().collect() } else { boards })
}

fn camera(s: &Session, scene: &ProductScene, input: &PhotoParams, aspect: f64) -> Result<Camera> {
    let mut camera = match &input.camera {
        Some(asked) => {
            solidcraft_viewport::stated_frame(asked).map_err(|e| bad(COMMAND, e))?;
            let setup: RenderSetup = serde_json::from_value(json!({"camera": asked})).map_err(|e| bad(COMMAND, e.to_string()))?;
            setup.camera
        }
        None => s.effective_render_camera().unwrap_or_default(),
    };
    if camera.fov <= 0.0 {
        // The same part of the design, seen with perspective.
        camera.distance = camera.half_height() / (LENS * 0.5).det_tan();
        camera.fov = LENS;
    }
    if input.whole.unwrap_or(true) && !camera.fit_aspect(&solidcraft_render::view_bounds(&scene.bounds), aspect) {
        return Err(bad(COMMAND, "the design cannot be framed from this view"));
    }
    Ok(camera)
}

pub(super) fn prepare(s: &mut Session, params: &Value) -> Result<Value> {
    super::library::require_bundled(COMMAND)?;
    let input: PhotoParams = match params {
        Value::Null => PhotoParams::default(),
        _ => serde_json::from_value(params.clone()).map_err(|e| bad(COMMAND, e.to_string()))?,
    };
    let scene = crate::product_scene::extract(s)?;
    if scene.bounds.is_empty() {
        return Err(bad(COMMAND, "there is nothing visible to take a photo of"));
    }
    let (width, height, rays) = picture(input.quality);
    let camera = camera(s, &scene, &input, f64::from(width) / f64::from(height))?;
    let place = place(input.scene);
    let light = super::library::hdr_resource(place.light, COMMAND)?;

    let (mut finished, mut left_out) = (Vec::new(), Vec::new());
    let mut surfaces = SurfaceBindings::default();
    if let Some((id, larger)) = surface(input.finish) {
        let mut bodies = chosen(&scene, input.bodies.as_deref())?;
        // The largest first: the ones a photo of very many parts must show.
        bodies.sort_by(|a, b| {
            let broad = |body: &ProductMesh| sides(body)[0].1 * sides(body)[1].1;
            broad(b).total_cmp(&broad(a))
        });
        bodies.dedup_by(|a, b| a.name == b.name);
        let tile: [f64; 2] =
            serde_json::from_value(super::library::item("surfaces", id, COMMAND)?["tile_mm"].clone()).map_err(|e| bad(COMMAND, e.to_string()))?;
        let tile = tile.map(|side| side * larger);
        let source = super::surface_bindings::source(id, COMMAND)?;
        let targets = super::surface_bindings::targets(s, COMMAND)?;
        let world = s.world_state()?;
        for (nth, body) in bodies.into_iter().enumerate() {
            let target = targets.iter().find(|(_, name)| **name == body.name).map(|(target, _)| target.clone());
            let placed = world.body(&body.name).and_then(|placed| solidcraft_doc::mat_inverse(&placed.source_transform));
            let (Some(target), Some(inverse), false) = (target, placed, see_through(body) || finished.len() >= MAX_SURFACE_BINDINGS) else {
                left_out.push(body.name.clone());
                continue;
            };
            let local_frame = super::surface_bindings::transform(frame(body, nth, tile), &inverse, COMMAND)?;
            let bound = SavedSurface { target, source: source.clone().into(), local_frame, normal_strength: 1.0 };
            surfaces.set(bound, true).map_err(|e| bad(COMMAND, e.to_string()))?;
            finished.push(body.name.clone());
        }
    }

    let (center, low) = (scene.bounds.center(), scene.bounds.min.z);
    let size = (scene.bounds.max - scene.bounds.min).len();
    // From below, the ground would hide the design.
    let ground = camera.up == UpAxis::Z && camera.frame.is_none() && camera.eye().z > low + size * 0.01;
    let reach = (size * GROUND).clamp(1.0, 1e6);
    let stage = if ground {
        json!([{"id": "ground", "center_mm": [center.x, center.y, low - 0.1], "half_u_mm": [reach, 0.0, 0.0], "half_v_mm": [0.0, reach, 0.0],
            "reflectance_linear": place.ground}])
    } else {
        json!([])
    };
    let read = |value: Value| -> Result<RenderSetup> { serde_json::from_value(value).map_err(|e| bad(COMMAND, e.to_string())) };
    let mut setup = read(json!({
        "width": width, "height": height, "exposure_ev": place.exposure_ev, "background": place.background, "stage": stage,
        "job": {"method": "cpu_raytrace", "options": {
            "budget": "studio", "path": {"max_depth": 4}, "progressive": {"samples_per_pixel": rays, "seed": 81}, "denoise": true,
            "output": {"tone_map": "aces_fitted"}, "lights": [], "punctual_lights": [], "area_lights": [],
            "hdr": {"resource": light.id(), "intensity": 1.0, "rotation_rad": super::library::hdr_rotation(0.35, COMMAND)?, "samples": 16},
        }},
    }))?;
    setup.camera = camera;
    setup.surfaces = surfaces;
    setup.validate().map_err(|e| bad(COMMAND, e.to_string()))?;
    let resolved = super::surface_bindings::resolve(s, &scene, &setup.surfaces, COMMAND)?;
    super::textures::validate_targets(&scene, &resolved, COMMAND)?;

    let mut settings = (*s.doc.render).clone();
    settings.resources.insert(light).map_err(|e| bad(COMMAND, e.to_string()))?;
    settings.setups.insert(PHOTO.to_owned(), setup);
    settings.validate().map_err(|e| bad(COMMAND, e.to_string()))?;
    let reply = super::typed_reply(COMMAND, PhotoReady { setup: PHOTO.to_owned(), width, height, finished, left_out, param_warnings: Vec::new() })?;
    if settings != *s.doc.render {
        s.doc_mut().render = Arc::new(settings);
    }
    Ok(reply)
}

#[cfg(all(test, feature = "bundled-render-library"))]
mod tests {
    use super::*;

    fn cupboard() -> Session {
        let mut s = Session::new();
        for (name, [length, width, height], corner) in
            [("Side", [15, 550, 720], [0, 0, 0]), ("Door", [400, 15, 720], [15, -15, 0]), ("Foot", [40, 40, 100], [0, 0, -100])]
        {
            let body = json!({"length": length, "width": width, "height": height, "corner": corner, "body_name": name, "operation": "new"});
            s.execute("solid.box", &body).unwrap();
        }
        s
    }

    #[test]
    fn a_photo_gives_the_boards_their_wood_and_leaves_the_design_alone() {
        let mut s = cupboard();
        let shape = s.execute("inspect.measure", &json!({})).unwrap();
        let ready = s.execute(COMMAND, &json!({"finish": "oak"})).unwrap();
        assert_eq!((&ready["setup"], &ready["width"], &ready["left_out"]), (&json!(PHOTO), &json!(640), &json!([])));
        let mut finished: Vec<_> = ready["finished"].as_array().unwrap().iter().filter_map(Value::as_str).collect();
        finished.sort_unstable();
        assert_eq!(finished, ["Door", "Side"], "a foot is no board");
        let setup = s.doc.render.setups.get(PHOTO).unwrap().clone();
        for bound in setup.surfaces.iter() {
            assert!(bound.local_frame.v[2].abs() > 100.0, "the grain runs up the tallest side: {bound:?}");
        }
        assert!(setup.camera.fov > 0.0 && !setup.stage.is_empty());
        assert_eq!(s.execute("inspect.measure", &json!({})).unwrap(), shape);
        // One undo step takes it back, and the same photo again changes nothing.
        let revision = s.revision;
        s.execute(COMMAND, &json!({"finish": "oak"})).unwrap();
        assert_eq!(s.doc.render.setups.get(PHOTO), Some(&setup));
        assert!(s.revision >= revision);
        s.execute("edit.undo", &json!({})).unwrap();
        assert!(s.doc.render.setups.get(PHOTO).is_none());
    }

    #[test]
    fn every_choice_makes_a_photo_the_renderer_takes() {
        let mut s = cupboard();
        for finish in [
            "own",
            "oak",
            "walnut",
            "beech",
            "birch",
            "mdf",
            "white_paint",
            "black_paint",
            "brushed_steel",
            "aluminium",
            "white_plastic",
            "black_plastic",
        ] {
            let ready = s.execute(COMMAND, &json!({"finish": finish, "bodies": ["Foot"]})).unwrap();
            assert_eq!(ready["finished"].as_array().unwrap().len(), usize::from(finish != "own"), "{finish}");
        }
        for scene in ["studio", "workshop", "daylight", "dark"] {
            for quality in ["draft", "good", "best"] {
                s.execute(COMMAND, &json!({"finish": "white_paint", "scene": scene, "quality": quality})).unwrap();
                s.execute("render.preflight", &json!({"setup": PHOTO})).unwrap_or_else(|e| panic!("{scene}, {quality}: {e}"));
            }
        }
        assert_eq!(s.doc.render.setups.len(), 1, "one setup, written again");
        assert!(s.execute(COMMAND, &json!({"finish": "oak", "bodies": ["Nothing"]})).is_err());
        assert!(Session::new().execute(COMMAND, &json!({})).is_err(), "an empty design has no photo");
    }

    #[test]
    fn a_photo_from_below_has_no_ground_in_the_way() {
        let mut s = cupboard();
        let below = json!({"target": [0, 0, 0], "yaw": 0.0, "pitch": -0.6, "distance": 900.0, "fov": 0.0});
        s.execute(COMMAND, &json!({"camera": below, "whole": false})).unwrap();
        let setup = s.doc.render.setups.get(PHOTO).unwrap();
        assert!(setup.stage.is_empty());
        assert!((setup.camera.half_height() - 360.0).abs() < 1e-6, "as much of the design as the flat view showed");
    }
}
