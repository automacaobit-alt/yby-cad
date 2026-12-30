//! `appearance.photo`: a realistic photo prepared from three choices, what the parts are made of,
//! where they stand and how fine the picture is. It writes the render setup [`PHOTO`] whole each
//! time, so nothing of an earlier photo stays; `render.start` takes the picture.

use std::sync::Arc;

use cad_geom::det::DetMath;
use serde_json::{Value, json};
use solidcraft_doc::render_optics::{OpticalBindings, OpticalBoundary, OpticalMaterial, SavedOptics};
use solidcraft_doc::render_settings::{RenderSettings, RenderSetup};
use solidcraft_doc::render_surface::{
    EmbeddedSurfaceKind, EmbeddedSurfaceSource, MAX_SURFACE_BINDINGS, SavedSurface, SurfaceBindings, SurfaceSource,
};
use solidcraft_doc::render_texture_resources::{TextureProvenance, TextureResource, TextureResources};
use solidcraft_geom::prelude::*;
use solidcraft_geom::{Aabb3, Mesh, MeshGeom};
use solidcraft_render::job::HostKind;
use solidcraft_render::{ProductMesh, ProductScene, glass_model::GlassModel, job::textures::PlanarFrame, stage::StagePanel};
use solidcraft_viewport::pattern::{self, Pattern};
use solidcraft_viewport::surface::srgb8_to_linear;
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

/// What a body is made of in the photo.
#[derive(Clone, Copy, PartialEq)]
enum Material {
    /// A wood or a stone in a colour, as the working view shows it.
    Pattern(Pattern, [u8; 3]),
    /// A surface of the render library.
    Library(&'static str),
}

fn finish(finish: PhotoFinish) -> Option<Material> {
    Some(match finish {
        PhotoFinish::Own => return None,
        PhotoFinish::Oak => Material::Pattern(Pattern::Oak, [190, 146, 92]),
        PhotoFinish::Walnut => Material::Pattern(Pattern::Walnut, [110, 76, 50]),
        PhotoFinish::Beech => Material::Pattern(Pattern::Beech, [212, 168, 124]),
        PhotoFinish::Birch => Material::Pattern(Pattern::Birch, [226, 200, 156]),
        PhotoFinish::Mdf => Material::Pattern(Pattern::Mdf, [196, 164, 120]),
        PhotoFinish::WhitePaint => Material::Library("SURF-013"),
        PhotoFinish::BlackPaint => Material::Library("SURF-014"),
        PhotoFinish::BrushedSteel => Material::Library("SURF-001"),
        PhotoFinish::Aluminium => Material::Library("SURF-007"),
        PhotoFinish::WhitePlastic => Material::Library("SURF-044"),
        PhotoFinish::BlackPlastic => Material::Library("SURF-019"),
    })
}

/// A bare metal by a word of its look's name, the colour such a look has and its surface.
const METALS: [(&[&str], [u8; 3], &str); 7] = [
    (&["stainless", "inox"], [190, 195, 200], "SURF-001"),
    (&["galvanized", "galvanizado"], [176, 180, 184], "SURF-004"),
    (&["titanium", "titânio"], [150, 148, 158], "SURF-008"),
    (&["copper", "cobre"], [204, 122, 80], "SURF-009"),
    (&["brass", "latão"], [208, 172, 88], "SURF-010"),
    (&["nickel", "níquel"], [188, 184, 172], "SURF-011"),
    (&["aluminum", "aluminium", "alumínio"], [206, 209, 214], "SURF-007"),
];

/// How far a look's colour may be from its metal's, each channel: an anodized one is another.
const METAL_COLOUR: u8 = 40;

/// The most patterns in as many colours that a photo holds; each adds up to half a megabyte to the
/// design until the next photo.
const MOST_PATTERNS: usize = 8;

/// What a body's own look is made of, when its name says more than a colour.
fn material(look: &str, color: [u8; 3]) -> Option<Material> {
    if let Some(pattern) = Pattern::of(look) {
        return Some(Material::Pattern(pattern, color));
    }
    let look = look.to_lowercase();
    let (.., id) = METALS.iter().find(|(words, metal, _)| {
        look.split(|c: char| !c.is_alphanumeric()).any(|word| words.contains(&word))
            && metal.iter().zip(&color).all(|(a, b)| a.abs_diff(*b) <= METAL_COLOUR)
    })?;
    Some(Material::Library(id))
}

/// The pattern in this colour as a picture the design keeps.
fn picture_of(pattern: Pattern, color: [u8; 3]) -> Result<TextureResource> {
    let mut png = Vec::new();
    {
        let mut encoder = png::Encoder::new(&mut png, pattern::SIZE[0], pattern::SIZE[1]);
        encoder.set_color(png::ColorType::Rgb);
        encoder.set_depth(png::BitDepth::Eight);
        // Few colours in no order: a row's bytes themselves pack best.
        encoder.set_filter(png::Filter::NoFilter);
        let mut writer = encoder.write_header().map_err(|e| bad(COMMAND, e.to_string()))?;
        writer.write_image_data(&pattern.photo(color)).map_err(|e| bad(COMMAND, e.to_string()))?;
    }
    let provenance =
        TextureProvenance { author: "SolidCraft".to_owned(), source: format!("Computed pattern: {}", pattern.word()), license: "CC0-1.0".to_owned() };
    TextureResource::new(png, provenance).map_err(|e| bad(COMMAND, e.to_string()))
}

/// The material's surface, and how much of a body one copy of its picture covers, across and up it,
/// in mm. A pattern's picture is added to `pictures`.
fn surface(material: Material, pictures: &mut TextureResources) -> Result<(SurfaceSource, [f64; 2])> {
    match material {
        Material::Pattern(pattern, color) => {
            let picture = pictures.insert(picture_of(pattern, color)?).map_err(|e| bad(COMMAND, e.to_string()))?;
            let source = EmbeddedSurfaceSource {
                kind: EmbeddedSurfaceKind::Embedded,
                base_color: Some(picture),
                normal_open_gl: None,
                roughness: None,
                metallic: None,
                flip_v: false,
            };
            Ok((SurfaceSource::Embedded(source), pattern.photo_tile_mm()))
        }
        Material::Library(id) => {
            let tile = super::library::item("surfaces", id, COMMAND)?["tile_mm"].clone();
            let tile = serde_json::from_value(tile).map_err(|e| bad(COMMAND, e.to_string()))?;
            Ok((super::surface_bindings::source(id, COMMAND)?.into(), tile))
        }
    }
}

/// A scene's light from the render library, its exposure, the ground's colour (linear) and the
/// colour behind it.
struct Place {
    light: &'static str,
    exposure_ev: f64,
    ground: [f64; 3],
    background: [u8; 3],
    /// The colour (linear) of the wall behind the design: then the ground is a floor of planks.
    wall: Option<[f64; 3]>,
}

fn place(scene: PhotoScene) -> Place {
    match scene {
        PhotoScene::Studio => Place { light: "HDR-001", exposure_ev: -0.8, ground: [0.5; 3], background: [240, 240, 240], wall: None },
        PhotoScene::Workshop => Place { light: "HDR-010", exposure_ev: -1.3, ground: [0.30, 0.25, 0.20], background: [214, 202, 188], wall: None },
        PhotoScene::Daylight => Place { light: "HDR-015", exposure_ev: -1.0, ground: [0.30, 0.32, 0.34], background: [214, 224, 234], wall: None },
        PhotoScene::Dark => Place { light: "HDR-003", exposure_ev: -1.1, ground: [0.025, 0.03, 0.04], background: [22, 24, 28], wall: None },
        PhotoScene::Room => {
            Place { light: "HDR-001", exposure_ev: -1.0, ground: [0.36, 0.22, 0.12], background: [236, 233, 227], wall: Some([0.62, 0.60, 0.56]) }
        }
        PhotoScene::Loft => {
            Place { light: "HDR-010", exposure_ev: -1.0, ground: [0.11, 0.08, 0.06], background: [150, 147, 142], wall: Some([0.24, 0.235, 0.225]) }
        }
    }
}

/// Width, height and rays per pixel. In a browser, on a phone too, one core takes the photo
/// between the page's frames (`by_page`): smaller pictures, or it would take the better part of an hour.
fn picture(quality: PhotoQuality, by_page: bool) -> (u32, u32, u32) {
    match quality {
        PhotoQuality::Draft if by_page => (480, 360, 8),
        PhotoQuality::Good if by_page => (640, 480, 16),
        PhotoQuality::Best if by_page => (1024, 768, 16),
        PhotoQuality::Draft => (640, 480, 8),
        PhotoQuality::Good => (1024, 768, 16),
        PhotoQuality::Best => (1600, 1200, 32),
    }
}

/// How many rays the graphics card gives each pixel: more than the processor, in a fraction of its time.
fn card_rays(quality: PhotoQuality) -> u32 {
    match quality {
        PhotoQuality::Draft => 16,
        PhotoQuality::Good => 32,
        PhotoQuality::Best => 64,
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

/// How much of a body's surface must be see-through for the body to be a glass one: a pane painted
/// on one broad side has nearly half.
const GLASS: f64 = 1.0 / 3.0;

/// The refusal of a body with too little glass, round its name.
const SMALL_PART_START: &str = "only a small part of `";
const SMALL_PART_END: &str = "` is see-through: give the glass to the whole body, or make it a body of its own";

/// How opaque a pale look is from which it is frosted glass.
const FROSTED: f64 = 0.55;

/// How far light bounces in a photo, without and with glass: it goes in and out of each pane.
const BOUNCES: [u32; 2] = [4, 12];

/// The glass a body with a see-through look is in the photo, or `None` for one without. The
/// renderers take glass for whole bodies only, so a body with too little of it is refused.
fn glass_of(body: &ProductMesh, closed: bool, graphics_card: bool) -> Result<Option<OpticalMaterial>> {
    if !see_through(body) {
        return Ok(None);
    }
    let looks: std::collections::HashMap<u32, _> = body.faces.iter().map(|f| (f.face, (f.color, f.opacity))).collect();
    // The triangles of each see-through look, in the order met.
    let mut clear: Vec<(([u8; 3], f64), Vec<[u32; 3]>)> = Vec::new();
    for (triangle, face) in body.mesh.triangles.iter().zip(&body.mesh.tri_face) {
        let look = looks.get(face).copied().unwrap_or((body.color, body.opacity));
        if look.1 == 1.0 {
            continue;
        }
        match clear.iter_mut().find(|(known, _)| *known == look) {
            Some((_, triangles)) => triangles.push(*triangle),
            None => clear.push((look, vec![*triangle])),
        }
    }
    let mut part = Mesh { positions: body.mesh.positions.clone(), ..Mesh::default() };
    let mut share = 0.0;
    let mut most: Option<(([u8; 3], f64), f64)> = None;
    for (look, triangles) in clear {
        part.triangles = triangles;
        let area = part.measure().area;
        share += area;
        if most.is_none_or(|(_, known)| area > known) {
            most = Some((look, area));
        }
    }
    let Some(((color, opacity), _)) = most else { return Ok(None) };
    if share < body.mesh.measure().area * GLASS {
        return Err(bad(COMMAND, format!("{SMALL_PART_START}{}{SMALL_PART_END}", body.name)));
    }
    // Straight through the body, as much light gets by as the look lets through.
    let [_, _, (_, thin)] = sides(body);
    let through = board(body).map_or(thin, |board| board.sizes.into_iter().fold(thin, f64::min)).max(0.1);
    let absorption = color.map(|c| {
        let light = 1.0 - opacity.clamp(0.0, 1.0) * (1.0 - srgb8_to_linear(c));
        (-light.max(0.01).det_ln() / through).clamp(0.0, 100.0)
    });
    // Frosted glass is the one see-through look that scatters light: pale, and the least clear.
    let frosted = opacity >= FROSTED && color.iter().all(|c| *c >= 200);
    Ok(Some(OpticalMaterial {
        model: frosted.then_some(GlassModel { roughness: 0.4, dispersion: None, thin_film: None }),
        absorption_per_mm: absorption,
        boundary: if closed { OpticalBoundary::ClosedMesh } else { OpticalBoundary::ThinSheet },
        thickness_mm: if closed { 0.0 } else { through },
        // The processor's renderer takes no straight light through a closed body.
        shadow_transmission: graphics_card && !frosted,
        ..OpticalMaterial::default()
    }))
}

/// How the body lies ([`cad_geom::board`]): its broad side, and its longest along which a grain runs.
fn board(body: &ProductMesh) -> Option<cad_geom::board::Board> {
    let mesh = &body.mesh;
    cad_geom::board::board(mesh.triangles.iter().filter_map(|t| {
        let at = |k: usize| mesh.positions.get(*t.get(k)? as usize).map(|p| [p.x, p.y, p.z]);
        Some([at(0)?, at(1)?, at(2)?])
    }))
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

/// What a body has in the photo beside its own colour.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Given {
    Finish,
    Own,
    /// The finish was meant for it, but it keeps its colour.
    Nothing,
}

struct Finishes {
    surfaces: SurfaceBindings,
    optics: OpticalBindings,
    reply: Vec<(String, Given)>,
}

/// The surfaces of the photo's bodies: the finish asked for on the ones it is for, and on the
/// others the wood, stone or metal that their own look names. Patterns are added to `pictures`.
fn finishes(s: &Session, scene: &ProductScene, input: &PhotoParams, pictures: &mut TextureResources) -> Result<Finishes> {
    let finish = finish(input.finish);
    let asked = if finish.is_some() { chosen(scene, input.bodies.as_deref())? } else { Vec::new() };
    let asked: std::collections::HashSet<&str> = asked.into_iter().map(|body| body.name.as_str()).collect();
    let targets = super::surface_bindings::targets(s, COMMAND)?;
    let world = s.world_state()?;
    let mut bodies: Vec<&ProductMesh> = scene.meshes.iter().collect();
    // The largest first: the ones a photo of very many parts must show.
    bodies.sort_by(|a, b| {
        let broad = |body: &ProductMesh| sides(body)[0].1 * sides(body)[1].1;
        broad(b).total_cmp(&broad(a))
    });
    let mut made: Vec<(Material, (SurfaceSource, [f64; 2]))> = Vec::new();
    let (mut surfaces, mut optics, mut reply) = (SurfaceBindings::default(), OpticalBindings::default(), Vec::new());
    let mut bound = 0;
    for body in bodies {
        let wanted = asked.contains(body.name.as_str());
        let placed = world.body(&body.name);
        if let Some(glass) = glass_of(body, placed.is_some_and(|b| b.is_closed()), input.graphics_card.unwrap_or(false))? {
            let target = targets.iter().find(|(_, name)| **name == body.name).map(|(target, _)| target.clone());
            let target = target.ok_or_else(|| bad(COMMAND, format!("`{}` cannot be glass in the photo", body.name)))?;
            optics.set(SavedOptics { target, optics: glass }, true).map_err(|e| bad(COMMAND, e.to_string()))?;
        }
        // A look of its own on one of its faces would be lost under the body's.
        let own = || {
            let look = body.faces.is_empty().then(|| s.doc.model_body_look(placed?)).flatten()?;
            material(&look.name, body.color)
        };
        let Some(material) = (if wanted { finish } else { own() }) else { continue };
        let lies = || {
            let target = targets.iter().find(|(_, name)| **name == body.name).map(|(target, _)| target.clone())?;
            let inverse = solidcraft_doc::mat_inverse(&placed?.source_transform)?;
            (!see_through(body) && bound < MAX_SURFACE_BINDINGS).then_some(())?;
            Some((target, inverse, board(body)?))
        };
        let Some((target, inverse, board)) = lies() else {
            if wanted {
                reply.push((body.name.clone(), Given::Nothing));
            }
            continue;
        };
        let at = match made.iter().position(|(known, _)| *known == material) {
            Some(at) => at,
            None => {
                let patterns = made.iter().filter(|(made, _)| matches!(made, Material::Pattern(..))).count();
                if patterns >= MOST_PATTERNS && matches!(material, Material::Pattern(..)) {
                    continue;
                }
                made.push((material, surface(material, pictures)?));
                made.len() - 1
            }
        };
        let Some((_, (source, tile))) = made.get(at) else { continue };
        let start = pattern::start(&body.name);
        let laid = match material {
            Material::Pattern(..) => {
                // As the working view lays it: from the same place, on a picture half as wide.
                let [origin, u, v] = board.frame(*tile, [start[0], start[1] / 2.0]);
                PlanarFrame { origin, u, v }
            }
            Material::Library(_) => {
                // A library picture's grain runs up it, and its relief would show inside out on a
                // left-handed frame.
                let [across, along] = *tile;
                let [origin, v, u] = board.frame([along, -across], start);
                PlanarFrame { origin, u, v }
            }
        };
        let local_frame = super::surface_bindings::transform(laid, &inverse, COMMAND)?;
        surfaces
            .set(SavedSurface { target, source: source.clone(), local_frame, normal_strength: 1.0 }, true)
            .map_err(|e| bad(COMMAND, e.to_string()))?;
        bound += 1;
        reply.push((body.name.clone(), if wanted { Given::Finish } else { Given::Own }));
    }
    Ok(Finishes { surfaces, optics, reply })
}

/// Drops the pictures only the photo before this one used, so that a design does not grow with
/// each photo.
fn forget_unused(settings: &mut RenderSettings, before: &RenderSettings) {
    let pictures = |setup: &RenderSetup| -> Vec<_> {
        let embedded = |source: &SurfaceSource| match source {
            SurfaceSource::Embedded(source) => source.resources().collect(),
            SurfaceSource::Builtin(_) => Vec::new(),
        };
        setup.surfaces.iter().flat_map(|bound| embedded(&bound.source)).collect()
    };
    let used: Vec<_> = settings.setups.values().flat_map(pictures).collect();
    for old in before.setups.get(PHOTO).map(pictures).unwrap_or_default() {
        if !used.contains(&old) {
            settings.texture_resources.remove(&old);
        }
    }
}

fn panel(id: &str, center: [f64; 3], half_u: [f64; 3], half_v: [f64; 3], reflectance: [f64; 3]) -> StagePanel {
    StagePanel { id: id.to_owned(), center_mm: center, half_u_mm: half_u, half_v_mm: half_v, reflectance_linear: reflectance }
}

/// How light each plank of a room's floor is, from -1 to 1, in no order one sees.
const PLANKS: [f64; 21] = [0.1, -0.7, 0.5, -0.2, 0.9, -0.5, 0.3, -0.9, 0.6, 0.0, -0.4, 0.8, -0.6, 0.2, -0.1, 0.7, -0.8, 0.4, -0.3, 1.0, -0.5];

/// A room round the design: a floor of planks and, behind the design as seen from `eye` (how far
/// the camera is from it, in x and y), a wall with its skirting board. All of it is as large as the
/// design asks: the room of a wardrobe and the shelf of a hinge.
fn room(bounds: &Aabb3, eye: [f64; 2], floor: [f64; 3], wall: [f64; 3]) -> Vec<StagePanel> {
    let (center, size) = (bounds.center(), (bounds.max - bounds.min).len());
    let reach = (size * GROUND).clamp(1.0, 1e6);
    // The wall stands across the axis the camera looks along the most, on its far side.
    let depth = usize::from(eye[1].abs() >= eye[0].abs());
    let side = 1 - depth;
    let (low, high, middle) = ([bounds.min.x, bounds.min.y], [bounds.max.x, bounds.max.y], [center.x, center.y]);
    let away = if eye[depth] > 0.0 { -1.0 } else { 1.0 };
    // Room behind the design for the skirting board.
    let face = (if away > 0.0 { high[depth] } else { low[depth] }) + away * size * 0.03;
    let ground = bounds.min.z - 0.1;
    let at = |along: f64, deep: f64, up: f64| {
        let mut p = [0.0, 0.0, up];
        p[side] = along;
        p[depth] = deep;
        p
    };
    let (width, long) = (size * 0.13, size * 6.0);
    let row = width * PLANKS.len() as f64 * 0.5;
    let deep = face - away * long;
    let shade = |by: f64| floor.map(|c| (c * by).clamp(0.0, 1.0));
    // What shows between the planks.
    let mut panels =
        vec![panel("ground", at(middle[side], middle[depth], ground - size * 0.001), at(reach, 0.0, 0.0), at(0.0, reach, 0.0), shade(0.25))];
    for (nth, light) in PLANKS.iter().enumerate() {
        let along = middle[side] - row + width * (nth as f64 + 0.5);
        panels.push(panel(
            &format!("plank_{nth}"),
            at(along, deep, ground),
            at(width * 0.494, 0.0, 0.0),
            at(0.0, long, 0.0),
            shade(1.0 + 0.12 * light),
        ));
    }
    for (id, way) in [("floor_left", -1.0), ("floor_right", 1.0)] {
        let half = reach * 0.5;
        panels.push(panel(id, at(middle[side] + way * (row + half), deep, ground), at(half, 0.0, 0.0), at(0.0, long, 0.0), floor));
    }
    let (tall, skirting, thick) = (size * 1.9, size * 0.045, size * 0.012);
    let front = face - away * thick;
    let white = [0.8, 0.8, 0.78];
    panels.push(panel("wall", at(middle[side], face, ground + tall), at(reach, 0.0, 0.0), at(0.0, 0.0, tall), wall));
    panels.push(panel("skirting", at(middle[side], front, ground + skirting), at(reach, 0.0, 0.0), at(0.0, 0.0, skirting), white));
    let top = at(middle[side], (face + front) * 0.5, ground + 2.0 * skirting);
    panels.push(panel("skirting_top", top, at(reach, 0.0, 0.0), at(0.0, thick * 0.5, 0.0), white));
    panels
}

pub(super) fn prepare(s: &mut Session, params: &Value) -> Result<Value> {
    super::library::require_bundled(COMMAND)?;
    let input: PhotoParams = match params {
        Value::Null => PhotoParams::default(),
        _ => serde_json::from_value(params.clone()).map_err(|e| bad(COMMAND, e.to_string()))?,
    };
    let by_page = s.render_job_host().is_some_and(|host| host.kind() == HostKind::Cooperative);
    let scene = crate::product_scene::extract(s)?;
    if scene.bounds.is_empty() {
        return Err(bad(COMMAND, "there is nothing visible to take a photo of"));
    }
    let (width, height, rays) = picture(input.quality, by_page);
    let camera = camera(s, &scene, &input, f64::from(width) / f64::from(height))?;
    let place = place(input.scene);
    let light = super::library::hdr_resource(place.light, COMMAND)?;

    let mut settings = (*s.doc.render).clone();
    let finishes = finishes(s, &scene, &input, &mut settings.texture_resources)?;
    let named = |kind: Given| finishes.reply.iter().filter(|(_, k)| *k == kind).map(|(name, _)| name.clone()).collect::<Vec<_>>();
    let (finished, own_material, left_out) = (named(Given::Finish), named(Given::Own), named(Given::Nothing));

    let (center, low) = (scene.bounds.center(), scene.bounds.min.z);
    let size = (scene.bounds.max - scene.bounds.min).len();
    // From below, the ground would hide the design.
    let ground = camera.up == UpAxis::Z && camera.frame.is_none() && camera.eye().z > low + size * 0.01;
    let reach = (size * GROUND).clamp(1.0, 1e6);
    let stage = match place.wall {
        _ if !ground => json!([]),
        Some(wall) => {
            let eye = camera.eye();
            json!(room(&scene.bounds, [eye.x - center.x, eye.y - center.y], place.ground, wall))
        }
        None => json!([panel("ground", [center.x, center.y, low - 0.1], [reach, 0.0, 0.0], [0.0, reach, 0.0], place.ground)]),
    };
    let read = |value: Value| -> Result<RenderSetup> { serde_json::from_value(value).map_err(|e| bad(COMMAND, e.to_string())) };
    let turn = super::library::hdr_rotation(0.35, COMMAND)?;
    let glass = !finishes.optics.is_empty();
    let [plain, through_glass] = BOUNCES;
    let bounces = if glass { through_glass } else { plain };
    // Glass is grainier; a draft stays quick.
    let card_rays = card_rays(input.quality) * if glass && input.quality != PhotoQuality::Draft { 2 } else { 1 };
    let job = if input.graphics_card.unwrap_or(false) {
        json!({"method": "gpu_path", "options": {
            "samples": card_rays, "max_depth": bounces, "seed": 81, "denoise": true, "tone_map": "aces_fitted",
            "hdr": {"resource": light.id(), "intensity": 1.0, "rotation_rad": turn, "assume_linear_srgb": true},
        }})
    } else {
        json!({"method": "cpu_raytrace", "options": {
            "budget": if by_page { "compact" } else { "studio" }, "path": {"max_depth": bounces}, "progressive": {"samples_per_pixel": rays, "seed": 81}, "denoise": true,
            "output": {"tone_map": "aces_fitted"}, "lights": [], "punctual_lights": [], "area_lights": [],
            "hdr": {"resource": light.id(), "intensity": 1.0, "rotation_rad": turn, "samples": if by_page { 4 } else { 16 }},
        }})
    };
    let mut setup = read(json!({
        "width": width, "height": height, "exposure_ev": place.exposure_ev, "background": place.background, "stage": stage, "job": job,
    }))?;
    setup.camera = camera;
    setup.surfaces = finishes.surfaces;
    setup.optics = finishes.optics;
    setup.validate().map_err(|e| bad(COMMAND, e.to_string()))?;

    settings.resources.insert(light).map_err(|e| bad(COMMAND, e.to_string()))?;
    settings.setups.insert(PHOTO.to_owned(), setup);
    forget_unused(&mut settings, &s.doc.render);
    settings.validate().map_err(|e| bad(COMMAND, e.to_string()))?;
    let reply = super::typed_reply(
        COMMAND,
        PhotoReady { setup: PHOTO.to_owned(), width, height, finished, own_material, left_out, param_warnings: Vec::new() },
    )?;
    if settings != *s.doc.render {
        s.doc_mut().render = Arc::new(settings);
    }
    Ok(reply)
}

#[cfg(all(test, feature = "bundled-render-library"))]
#[allow(clippy::unwrap_used)]
mod tests {
    use cad_values::Vec3;
    use solidcraft_render::job::CpuHost;

    use super::*;

    fn cupboard() -> Session {
        let mut s = Session::default();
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
            assert!(bound.local_frame.u[2].abs() > 100.0, "the grain runs up the tallest side: {bound:?}");
        }
        assert!(setup.camera.fov > 0.0 && !setup.stage.is_empty());
        assert_eq!(s.execute("inspect.measure", &json!({})).unwrap(), shape);
        // One undo step takes it back, and the same photo again changes nothing.
        let revision = s.revision;
        s.execute(COMMAND, &json!({"finish": "oak"})).unwrap();
        assert_eq!(s.doc.render.setups.get(PHOTO), Some(&setup));
        assert!(s.revision >= revision);
        s.execute("edit.undo", &json!({})).unwrap();
        assert!(!s.doc.render.setups.contains_key(PHOTO));
    }

    #[test]
    fn every_choice_makes_a_photo_the_renderer_takes() {
        let mut s = cupboard();
        s.set_render_job_host(Some(CpuHost::for_platform().unwrap())).unwrap();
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
        for scene in ["studio", "workshop", "daylight", "dark", "room", "loft"] {
            for quality in ["draft", "good", "best"] {
                s.execute(COMMAND, &json!({"finish": "white_paint", "scene": scene, "quality": quality})).unwrap();
                s.execute("render.preflight", &json!({"setup": PHOTO})).unwrap_or_else(|e| panic!("{scene}, {quality}: {e}"));
            }
        }
        assert_eq!(s.doc.render.setups.len(), 1, "one setup, written again");
        // For the graphics card, the same picture of another method.
        let by_processor = s.doc.render.setups[PHOTO].clone();
        s.execute(COMMAND, &json!({"finish": "white_paint", "scene": "loft", "quality": "best", "graphics_card": true})).unwrap();
        let by_card = s.doc.render.setups[PHOTO].clone();
        assert!(matches!(by_card.job, Some(solidcraft_doc::render_job::RenderJob::GpuPath { .. })));
        assert_eq!(RenderSetup { job: by_processor.job.clone(), ..by_card }, by_processor);
        assert!(s.execute(COMMAND, &json!({"finish": "oak", "bodies": ["Nothing"]})).is_err());
        assert!(Session::default().execute(COMMAND, &json!({})).is_err(), "an empty design has no photo");
    }

    /// A body in a wood's or a metal's look has that material in the photo, laid as the working
    /// view lays it, beside bodies given a finish; the pictures of the photo before go.
    #[test]
    fn a_part_s_own_look_is_its_material_in_the_photo() {
        let mut s = cupboard();
        s.set_render_job_host(Some(CpuHost::for_platform().unwrap())).unwrap();
        for (body, look) in [("Side", "Wood - Walnut"), ("Door", "Stone - White Marble"), ("Foot", "Stainless Steel - Brushed")] {
            s.execute("appearance.assign", &json!({"bodies": [body], "appearance": look})).unwrap();
        }
        let ready = s.execute(COMMAND, &json!({"scene": "room"})).unwrap();
        assert_eq!((&ready["finished"], ready["own_material"].as_array().unwrap().len()), (&json!([]), 3));
        assert_eq!(s.doc.render.texture_resources.len(), 2);
        assert!(s.doc.render.texture_resources.total_bytes() < 2_000_000, "{}", s.doc.render.texture_resources.total_bytes());
        s.execute("render.preflight", &json!({"setup": PHOTO})).unwrap();
        let ready = s.execute(COMMAND, &json!({"finish": "oak", "bodies": ["Door"]})).unwrap();
        assert_eq!((&ready["finished"], ready["own_material"].as_array().unwrap().len()), (&json!(["Door"]), 2));
        let mut pictures: Vec<&str> = s.doc.render.texture_resources.iter().map(|(_, picture)| picture.provenance().source.as_str()).collect();
        pictures.sort_unstable();
        assert_eq!(pictures, [Pattern::Oak, Pattern::Walnut].map(|p| format!("Computed pattern: {}", p.word())), "the marble is not in this photo");
        // A painted look has no material of its own, nor has a metal's name in another colour.
        assert!(material("Paint - Gloss White", [246, 246, 244]).is_none());
        assert!(material("Aluminum - Anodized Blue", [52, 92, 160]).is_none());
        assert!(material("Copper", [204, 122, 80]) == Some(Material::Library("SURF-009")));
    }

    /// A see-through part is glass in the photo, by the processor and by the graphics card: a whole
    /// body, a pane painted on its broad side, and one beside wooden parts.
    #[test]
    fn a_see_through_part_is_glass_in_the_photo() {
        let mut s = cupboard();
        s.set_render_job_host(Some(CpuHost::for_platform().unwrap())).unwrap();
        s.execute("appearance.assign", &json!({"bodies": ["Side"], "appearance": "Wood - Oak"})).unwrap();
        for (look, frosted) in [("Glass - Clear", false), ("Glass - Smoked", false), ("Glass - Frosted", true), ("Plastic - Clear Acrylic", false)] {
            s.execute("appearance.assign", &json!({"bodies": ["Door"], "appearance": look})).unwrap();
            for card in [false, true] {
                s.execute(COMMAND, &json!({"graphics_card": card})).unwrap();
                let optics = &s.doc.render.setups[PHOTO].optics;
                let glass = optics.iter().next().unwrap().optics;
                assert_eq!((optics.len(), glass.boundary, glass.model.is_some()), (1, OpticalBoundary::ClosedMesh, frosted), "{look}");
                assert_eq!(glass.shadow_transmission, card && !frosted, "{look}");
                assert!(glass.absorption_per_mm.iter().all(|a| *a > 0.0 && *a < 0.2), "{look}: {glass:?}");
            }
            s.execute(COMMAND, &json!({})).unwrap();
            s.execute("render.preflight", &json!({"setup": PHOTO})).unwrap_or_else(|e| panic!("{look}: {e}"));
        }
        // The processor takes the picture itself, not only the preparations.
        s.execute("render.settings.set", &json!({"name": PHOTO, "set": {"width": 16, "height": 12}})).unwrap();
        let job = s.execute("render.start", &json!({"setup": PHOTO})).unwrap()["job"].clone();
        let job = serde_json::from_value(job).unwrap();
        let done = s.render_job_handle(job).unwrap().wait_timeout(std::time::Duration::from_secs(60)).unwrap();
        assert!(done.error.is_none() && done.progress.phase == solidcraft_render::job::Phase::Completed, "{:?}", done.error);

        let mut s = cupboard();
        s.execute("appearance.assign", &json!({"faces": [[200, -15, 300]], "body": "Door", "appearance": "Glass - Clear"})).unwrap();
        s.execute(COMMAND, &json!({})).unwrap();
        assert_eq!(s.doc.render.setups[PHOTO].optics.len(), 1, "a pane painted on its broad side");
        let mut s = cupboard();
        s.execute("appearance.assign", &json!({"faces": [[200, -7.5, 720]], "body": "Door", "appearance": "Glass - Clear"})).unwrap();
        let refused = s.execute(COMMAND, &json!({})).unwrap_err().to_string();
        assert!(refused.contains("only a small part of `Door` is see-through"), "{refused}");
    }

    /// A browser, on a phone too, has no worker: the page itself takes the photo, a little at every
    /// frame, in the smallest memory profile.
    #[test]
    fn a_page_takes_the_photo_itself_a_little_at_a_time() {
        let mut s = cupboard();
        let host = CpuHost::cooperative_tracing();
        s.set_render_job_host(Some(host.clone())).unwrap();
        s.execute("appearance.assign", &json!({"bodies": ["Side"], "appearance": "Wood - Walnut"})).unwrap();
        s.execute("appearance.assign", &json!({"bodies": ["Door"], "appearance": "Glass - Clear"})).unwrap();
        for scene in ["studio", "workshop", "daylight", "dark", "room", "loft"] {
            for quality in ["draft", "good", "best"] {
                s.execute(COMMAND, &json!({"scene": scene, "quality": quality})).unwrap();
                s.execute("render.preflight", &json!({"setup": PHOTO})).unwrap_or_else(|e| panic!("{scene}, {quality}: {e}"));
            }
        }
        s.execute(COMMAND, &json!({})).unwrap();
        s.execute("render.settings.set", &json!({"name": PHOTO, "set": {"width": 16, "height": 12}})).unwrap();
        let job = s.execute("render.start", &json!({"setup": PHOTO})).unwrap()["job"].clone();
        let handle = s.render_job_handle(serde_json::from_value(job).unwrap()).unwrap();
        assert!(handle.frame().unwrap().is_none(), "nothing happens until the page gives it time");
        let mut turns = 0;
        while host.pump(1024).unwrap() {
            turns += 1;
            assert!(turns < 1_000_000, "the photo never ends");
        }
        let done = handle.status().unwrap();
        assert!(done.error.is_none(), "{:?}", done.error);
        assert!(turns > 10 && handle.frame().unwrap().is_some());
    }

    /// The wall stands behind the design whichever side the photo is taken from, clear of it.
    #[test]
    fn a_room_s_wall_is_behind_the_design() {
        let bounds = Aabb3 { min: Vec3::new(0.0, -20.0, -100.0), max: Vec3::new(800.0, 560.0, 720.0) };
        for (eye, axis, beyond) in [([300.0, -2000.0], 1, 560.0), ([0.0, 2000.0], 1, -20.0), ([2000.0, 10.0], 0, 0.0), ([-2000.0, 900.0], 0, 800.0)] {
            let panels = room(&bounds, eye, [0.36, 0.22, 0.12], [0.6; 3]);
            assert!(panels.len() <= solidcraft_render::stage::MAX_STAGE_PANELS);
            let wall = panels.iter().find(|p| p.id == "wall").unwrap();
            assert_eq!(wall.center_mm[axis] > beyond, eye[axis] < 0.0, "{eye:?}: {wall:?}");
            assert!(panels.iter().all(|p| p.separated_from(bounds).unwrap()), "{eye:?}");
        }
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
