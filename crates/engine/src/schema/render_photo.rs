//! Contract and result types of `appearance.photo` (`cmd/render/photo.rs`).

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::Value;

/// What the parts are made of in the photo.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum PhotoFinish {
    /// Each part's own look: a wood's or a stone's pattern where its look's name says one, a bare
    /// metal's finish, else its colour.
    #[default]
    Own,
    Oak,
    Walnut,
    Beech,
    Birch,
    Mdf,
    WhitePaint,
    BlackPaint,
    BrushedSteel,
    Aluminium,
    WhitePlastic,
    BlackPlastic,
}

/// Where the photo is taken: the light around the design and the ground under it.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum PhotoScene {
    /// A white studio with soft light from the side.
    #[default]
    Studio,
    /// A workshop's wide window, with a warm ground.
    Workshop,
    /// An overcast day.
    Daylight,
    /// A dark studio, for bright metal.
    Dark,
    /// A room: against a light wall with a skirting board, on a wooden floor.
    Room,
    /// A room with a concrete-grey wall and a dark wooden floor.
    Loft,
}

/// How large and how clean the photo is. Each step takes several times as long as the one before.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum PhotoQuality {
    /// 640 × 480, to see how it will look.
    #[default]
    Draft,
    /// 1024 × 768.
    Good,
    /// 1600 × 1200.
    Best,
}

/// Prepare a realistic photo of the visible design: its light, ground, camera and the finish of
/// its parts, saved as the render setup `Photo` in one undo step. `render.start {"setup":
/// "Photo"}` then takes it. Shapes, colours and materials of the design stay as they are.
#[derive(Debug, Default, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct PhotoParams {
    #[serde(default)]
    pub finish: PhotoFinish,
    #[serde(default)]
    pub scene: PhotoScene,
    #[serde(default)]
    pub quality: PhotoQuality,
    /// The bodies the finish is given to, by name; the others show their own looks. Default: the boards (at most 60 mm thick and
    /// at least four times as wide), or every body when there are none.
    pub bodies: Option<Vec<String>>,
    /// The view the photo is taken from, as `render.camera.get` gives it. Default: the present one.
    pub camera: Option<Value>,
    /// Move the camera so that the whole design is in the photo. Default true.
    pub whole: Option<bool>,
    /// Prepare the photo for the graphics card (`gpu_path`), which takes a cleaner one in less time but needs a Vulkan or
    /// Metal driver. Default false: the processor takes it.
    pub graphics_card: Option<bool>,
}

/// What `appearance.photo` returns.
#[derive(Debug, Serialize, JsonSchema)]
pub struct PhotoReady {
    /// The render setup to give `render.start`.
    pub setup: String,
    pub width: u32,
    pub height: u32,
    /// The bodies given the finish.
    pub finished: Vec<String>,
    /// The bodies shown in the wood, stone or metal that their own look names.
    pub own_material: Vec<String>,
    /// Bodies that keep their own colour although the finish was meant for them: see-through
    /// ones, and the smallest of more than 128.
    pub left_out: Vec<String>,
    /// In the warn parameter-check mode: what the call's parameters got wrong.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub param_warnings: Vec<String>,
}
