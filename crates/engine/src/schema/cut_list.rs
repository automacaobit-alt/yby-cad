//! Contract and result types of `assembly.cut_list` (`cmd/cut_list.rs`).

use std::collections::BTreeMap;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// Lists the flat parts of the design to cut from sheets (MDF, plywood), with their sizes and edge
/// tape, and lays them on as few sheets as it finds. What is left out comes from the settings
/// saved in the design, else from the defaults.
#[derive(Debug, Default, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct CutListParams {
    /// The sheet's length in mm, along the grain. Default 2750.
    #[schemars(range(min = 1.0, max = 100_000.0))]
    pub sheet_length: Option<f64>,
    /// The sheet's width in mm. Default 1850.
    #[schemars(range(min = 1.0, max = 100_000.0))]
    pub sheet_width: Option<f64>,
    /// The width of a saw cut in mm. Default 4.
    #[schemars(range(min = 0.0, max = 100.0))]
    pub kerf: Option<f64>,
    /// What is trimmed off each side of a new sheet in mm. Default 10.
    #[schemars(range(min = 0.0, max = 1000.0))]
    pub trim: Option<f64>,
    /// Whether parts may lie across the sheet: it has no grain. Default false.
    pub turn: Option<bool>,
    /// The sides with edge tape by part: how many of its two long and of its two short sides.
    pub edging: Option<BTreeMap<String, [u8; 2]>>,
}

/// What `assembly.cut_list` returns. Lengths are in mm.
#[derive(Debug, Serialize, JsonSchema)]
pub struct CutList {
    pub sheet_length: f64,
    pub sheet_width: f64,
    pub kerf: f64,
    pub trim: f64,
    pub turn: bool,
    /// The parts to cut, by material and thickness, then the largest first.
    pub parts: Vec<CutPart>,
    /// The sheets, for each material and thickness.
    pub stock: Vec<CutStock>,
    /// How much edge tape all the parts take, without any waste.
    pub edging_mm: f64,
    /// What is bought and not cut: standard parts (hinges, slides, screws) and purchased ones, each
    /// once with its count.
    pub hardware: Vec<CutHardware>,
    /// Bodies left out: too thick for a sheet, or with no volume.
    pub left_out: Vec<String>,
    /// In the warn parameter-check mode: what the call's parameters got wrong.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub param_warnings: Vec<String>,
}

/// One part, as many times as the design places it.
#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct CutPart {
    pub name: String,
    pub count: usize,
    /// Its longest side.
    pub length: f64,
    pub width: f64,
    /// Its shortest side.
    pub thickness: f64,
    /// Its material's name; empty when it was given none.
    pub material: String,
    /// False when the part is not a plain rectangle: the sides are those of the piece it is cut from.
    pub rectangular: bool,
    /// How many of its two long and of its two short sides take edge tape.
    pub edging: [u8; 2],
}

/// A bought part, as many times as the design places it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, JsonSchema)]
pub struct CutHardware {
    pub name: String,
    pub count: usize,
}

/// The sheets of one material and thickness.
#[derive(Debug, Serialize, JsonSchema)]
pub struct CutStock {
    pub material: String,
    pub thickness: f64,
    pub sheets: Vec<CutSheet>,
    /// Parts larger than a sheet.
    pub too_large: Vec<String>,
}

/// One sheet and the parts on it.
#[derive(Debug, Serialize, JsonSchema)]
pub struct CutSheet {
    /// How much of the sheet the parts take, 0 to 1.
    pub used: f64,
    pub parts: Vec<CutPlace>,
}

/// Where a part lies: its corner nearest the sheet's, and its sides along the sheet's length and width.
#[derive(Debug, Serialize, JsonSchema)]
pub struct CutPlace {
    pub part: String,
    pub x: f64,
    pub y: f64,
    pub length: f64,
    pub width: f64,
    /// The part lies across the sheet.
    pub turned: bool,
}
