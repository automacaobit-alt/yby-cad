//! `assembly.cut_list`: the flat parts of the design to cut from sheets, each once with its count,
//! size, material and edge tape, and how they lie on the sheets
//! (`solidcraft_feature_fabrication::sheet_cut` lays them). The sheet's size, the saw's cut and the
//! edge tape of each part are kept in the design's own properties under [`SETTINGS`], which
//! `document.metadata.set` writes; a call's parameters come before them.

use std::collections::{BTreeMap, HashMap};

use serde::Deserialize;
use serde_json::Value;
use solidcraft_doc::{BomType, DEFAULT_MATERIAL};
use solidcraft_feature_fabrication::sheet_cut::{self, Piece, Stock};

use super::CommandSpec;
use crate::params::bad;
use crate::schema::cut_list::{CutHardware, CutList, CutListParams, CutPart, CutPlace, CutSheet, CutStock};
use crate::schema::{TypedContract, output_schema_for};
use crate::{Result, Session};

const CONTRACT: TypedContract<CutListParams> = TypedContract::new();
const COMMAND: &str = "assembly.cut_list";

/// The design property the settings are kept under.
pub const SETTINGS: &str = "com.yby.cut_list";

/// The thickest part taken for a sheet part, in mm.
const THICKEST: f64 = 60.0;

/// How much of its bounding box a rectangle with a few drilled holes still fills.
const RECTANGULAR: f64 = 0.98;

/// Sizes are listed to a hundredth of a millimetre.
const STEPS: f64 = 100.0;

pub static COMMANDS: &[CommandSpec] = &[CommandSpec::new(COMMAND, "Cut List", crate::checked!("assembly.cut_list", cut_list))
    .at("SOLID", "INSPECT")
    .icon("bom")
    .noundo()
    .read_only()
    .contract(&CONTRACT)
    .output(output_schema_for::<CutList>)
    .params(
        "sheet_length?: mm (default 2750); sheet_width?: mm (default 1850); kerf?: a saw cut's width in mm (default 4); trim?: mm taken off each side \
         of a new sheet (default 10); turn?: bool, parts may lie across the grain (default false); edging?: {part: [long sides 0-2, short sides 0-2]} with \
         edge tape. What is left out comes from the design's com.yby.cut_list property (document.metadata.set), else the default → parts: [{name, count, \
         length, width, thickness, material, rectangular, edging}] (every body at most 60 mm thick, standard, purchased and reference parts left out), hardware: [{name, count}] (the standard and purchased parts), stock: \
         [{material, thickness, sheets: [{used, parts: [{part, x, y, length, width, turned}]}], too_large}], edging_mm, left_out",
    )];

/// The settings as the design keeps them; one that does not read is the default.
#[derive(Default, Deserialize)]
#[serde(default)]
struct Saved {
    sheet_length: Option<f64>,
    sheet_width: Option<f64>,
    kerf: Option<f64>,
    trim: Option<f64>,
    turn: Option<bool>,
    edging: BTreeMap<String, [u8; 2]>,
}

fn rounded(v: f64) -> f64 {
    (v * STEPS).round() / STEPS
}

fn cut_list(s: &mut Session, p: &Value) -> Result<Value> {
    let asked: CutListParams = match p {
        Value::Null => CutListParams::default(),
        _ => serde_json::from_value(p.clone()).map_err(|e| bad(COMMAND, e.to_string()))?,
    };
    let saved: Saved = s.doc.metadata.get(SETTINGS).and_then(|v| serde_json::from_value(v.clone()).ok()).unwrap_or_default();
    let stock = Stock {
        length: asked.sheet_length.or(saved.sheet_length).unwrap_or(2750.0),
        width: asked.sheet_width.or(saved.sheet_width).unwrap_or(1850.0),
        kerf: asked.kerf.or(saved.kerf).unwrap_or(4.0),
        trim: asked.trim.or(saved.trim).unwrap_or(10.0),
        turn: asked.turn.or(saved.turn).unwrap_or(false),
    };
    let edging = asked.edging.unwrap_or(saved.edging);
    if edging.values().flatten().any(|sides| *sides > 2) {
        return Err(bad(COMMAND, "`edging` is how many long and short sides take tape, 0 to 2 of each"));
    }
    let (mut parts, hardware, left_out) = parts(s, &edging)?;
    let key = |part: &CutPart| (part.material.clone(), (part.thickness * STEPS).round() as i64);
    parts.sort_by(|a, b| key(a).cmp(&key(b)).then(b.length.total_cmp(&a.length)).then(b.width.total_cmp(&a.width)).then(a.name.cmp(&b.name)));
    let mut groups: Vec<Vec<&CutPart>> = Vec::new();
    for part in &parts {
        match groups.last_mut() {
            Some(group) if group.last().is_some_and(|last| key(last) == key(part)) => group.push(part),
            _ => groups.push(vec![part]),
        }
    }
    let stocks = groups.iter().map(|group| lay(&stock, group)).collect::<Result<Vec<_>>>()?;
    let edging_mm =
        parts.iter().map(|part| part.count as f64 * (f64::from(part.edging[0]) * part.length + f64::from(part.edging[1]) * part.width)).sum::<f64>();
    let reply = CutList {
        sheet_length: stock.length,
        sheet_width: stock.width,
        kerf: stock.kerf,
        trim: stock.trim,
        turn: stock.turn,
        edging_mm: rounded(edging_mm),
        stock: stocks,
        parts,
        hardware,
        left_out,
        param_warnings: Vec::new(),
    };
    serde_json::to_value(reply).map_err(|e| bad(COMMAND, e.to_string()))
}

/// Every body the design places, measured where it was made so that a turned placement keeps its
/// size, the bought parts by their components' names, and the names of the ones that are no sheet
/// part.
fn parts(s: &Session, edging: &BTreeMap<String, [u8; 2]>) -> Result<(Vec<CutPart>, Vec<CutHardware>, Vec<String>)> {
    let world = s.world_state()?;
    let mut counts: HashMap<&str, usize> = HashMap::new();
    for body in &world.bodies {
        let count = counts.entry(body.definition_name()).or_default();
        *count = count.saturating_add(1);
    }
    let state = s.model.state();
    let mut hardware: BTreeMap<String, usize> = BTreeMap::new();
    let bodies: Vec<_> = state
        .bodies
        .iter()
        .filter_map(|body| {
            let count = *counts.get(body.name.as_str())?;
            let id = s.doc.body_component(&body.name, body.feature);
            let component = s.doc.components.iter().find(|c| c.id == id);
            match component.map(|c| (c, c.metadata.bom_type())) {
                Some((_, BomType::Reference)) => None,
                Some((c, kind)) if kind == BomType::Purchased || s.doc.parts.contains_key(&c.id) => {
                    let sum = hardware.entry(c.name.clone()).or_default();
                    *sum = sum.saturating_add(count);
                    None
                }
                _ => Some((body, count, component)),
            }
        })
        .collect();
    let measured = solidcraft_kernel::map_on_threads(&bodies, 16, |(body, ..)| super::inspect::measure_body(body, Some(&state)).ok());
    let (mut parts, mut left_out) = (Vec::new(), Vec::new());
    for ((body, count, component), measure) in bodies.iter().zip(measured) {
        let flat = measure.flatten().filter(|_| super::inspect::encloses_volume(&body.body)).and_then(|m| {
            let (min, max): ([f64; 3], [f64; 3]) = (m.bbox.min.into(), m.bbox.max.into());
            let mut sides = [max[0] - min[0], max[1] - min[1], max[2] - min[2]];
            sides.sort_by(|a, b| b.total_cmp(a));
            let [length, width, thickness] = sides;
            (thickness > 0.0 && thickness <= THICKEST && length.is_finite())
                .then(|| (rounded(length), rounded(width), rounded(thickness), m.volume >= RECTANGULAR * length * width * thickness))
        });
        let Some((length, width, thickness, rectangular)) = flat else {
            left_out.push(body.name.clone());
            continue;
        };
        let material = component.and_then(|c| c.metadata.material()).map_or_else(|| s.doc.body_material(&body.name), str::to_owned);
        parts.push(CutPart {
            name: body.name.clone(),
            count: *count,
            length,
            width,
            thickness,
            material: if material == DEFAULT_MATERIAL { String::new() } else { material },
            rectangular,
            edging: edging.get(&body.name).copied().unwrap_or_default(),
        });
    }
    Ok((parts, hardware.into_iter().map(|(name, count)| CutHardware { name, count }).collect(), left_out))
}

/// The sheets one material and thickness takes.
fn lay(stock: &Stock, group: &[&CutPart]) -> Result<CutStock> {
    let total = group.iter().fold(0_usize, |n, part| n.saturating_add(part.count));
    if total > sheet_cut::MAX_PIECES {
        return Err(bad(COMMAND, format!("{total} parts of one material are more than the {} a plan takes", sheet_cut::MAX_PIECES)));
    }
    let pieces: Vec<&CutPart> = group.iter().flat_map(|part| std::iter::repeat_n(*part, part.count)).collect();
    let sizes: Vec<Piece> = pieces.iter().map(|part| Piece { length: part.length, width: part.width }).collect();
    let plan = sheet_cut::plan(stock, &sizes).map_err(|e| bad(COMMAND, e.reason))?;
    let name = |piece: usize| pieces.get(piece).map(|part| part.name.clone()).unwrap_or_default();
    let mut too_large: Vec<String> = plan.too_large.iter().map(|&piece| name(piece)).collect();
    too_large.dedup();
    let sheets = plan
        .sheets
        .iter()
        .map(|sheet| CutSheet {
            used: sheet.iter().map(|p| p.length * p.width).sum::<f64>() / (stock.length * stock.width),
            parts: sheet
                .iter()
                .map(|p| CutPlace { part: name(p.piece), x: rounded(p.x), y: rounded(p.y), length: p.length, width: p.width, turned: p.turned })
                .collect(),
        })
        .collect();
    let (material, thickness) = group.first().map(|part| (part.material.clone(), part.thickness)).unwrap_or_default();
    Ok(CutStock { material, thickness, sheets, too_large })
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use serde_json::json;

    use super::*;

    /// Two sides of 720 x 550 and a shelf of 568 x 540, 15 mm MDF, and a leg too thick for a sheet.
    fn cupboard() -> Session {
        let mut s = Session::default();
        let mut run = |id: &str, p: Value| s.execute(id, &p).unwrap_or_else(|e| panic!("{id}: {e}"));
        run("material.create", json!({"name": "MDF", "density_g_cm3": 0.75}));
        run("component.create", json!({"name": "Side"}));
        run("solid.box", json!({"length": 15, "width": 550, "height": 720, "body_name": "Side"}));
        run("component.activate", json!({"component": 0}));
        run("occurrence.copy", json!({"component": "Side", "translate": [583, 0, 0]}));
        run("solid.box", json!({"length": 568, "width": 540, "height": 15, "corner": [15, 0, 300], "body_name": "Shelf", "operation": "new"}));
        run("solid.box", json!({"length": 80, "width": 80, "height": 100, "corner": [0, 0, -100], "body_name": "Leg", "operation": "new"}));
        run("material.assign", json!({"bodies": ["Side", "Shelf"], "material": "MDF"}));
        s
    }

    #[test]
    fn each_part_is_listed_once_with_its_count_and_laid_on_a_sheet() {
        let mut s = cupboard();
        let undo = s.undo.len();
        let list = s.execute("assembly.cut_list", &json!({"edging": {"Side": [1, 0], "Shelf": [1, 2]}})).unwrap();
        let row = |i: usize| {
            let part = &list["parts"][i];
            (
                part["name"].as_str().unwrap(),
                part["count"].as_u64().unwrap(),
                [&part["length"], &part["width"], &part["thickness"]].map(|v| v.as_f64().unwrap()),
            )
        };
        assert_eq!(row(0), ("Side", 2, [720.0, 550.0, 15.0]), "{list}");
        assert_eq!(row(1), ("Shelf", 1, [568.0, 540.0, 15.0]), "{list}");
        assert_eq!(list["parts"].as_array().unwrap().len(), 2);
        assert_eq!(list["left_out"], json!(["Leg"]));
        assert_eq!(list["parts"][0]["rectangular"], true);
        assert_eq!(list["stock"].as_array().unwrap().len(), 1);
        assert_eq!(list["stock"][0]["material"], "MDF");
        assert_eq!(list["stock"][0]["sheets"][0]["parts"].as_array().unwrap().len(), 3);
        // Two sides with one long side each, and a shelf with one long and two short sides.
        assert_eq!(list["edging_mm"].as_f64().unwrap(), 2.0 * 720.0 + 568.0 + 2.0 * 540.0);
        assert_eq!(s.undo.len(), undo, "it only reads");
    }

    /// The model cabinet goes to the saw as it opens: its boards on one sheet of each thickness,
    /// its bought handles and feet not on them.
    #[test]
    fn the_model_cabinet_is_ready_to_cut() {
        let sample = crate::sample::samples().into_iter().find(|s| s.name == "Kitchen Cabinet").unwrap();
        let mut s = Session::default();
        s.run_script(&(sample.script)()).unwrap();
        let list = s.execute("assembly.cut_list", &json!({})).unwrap();
        assert_eq!(list["parts"].as_array().unwrap().len(), 9, "{list}");
        assert_eq!(list["left_out"], json!([]));
        assert_eq!(list["hardware"], json!([{"name": "Puxadores", "count": 2}, {"name": "Pés", "count": 4}]));
        assert!(list["parts"].as_array().unwrap().iter().all(|part| part["rectangular"] == true && part["material"] == "MDF"));
        let stock: Vec<_> =
            list["stock"].as_array().unwrap().iter().map(|k| (k["thickness"].as_f64().unwrap(), k["sheets"].as_array().unwrap().len())).collect();
        assert_eq!(stock, [(6.0, 1), (15.0, 1)], "{list}");
    }

    /// The model furniture opens with every board on the list, none too large for a sheet or left
    /// out, and the hardware counted; it keeps so with other measures, and no part runs into another.
    #[test]
    fn the_model_furniture_is_ready_to_cut_and_follows_its_measures() {
        let boards = |list: &Value| list["parts"].as_array().unwrap().iter().map(|part| part["count"].as_u64().unwrap()).sum::<u64>();
        let bought = |list: &Value| -> Vec<(String, u64)> {
            list["hardware"].as_array().unwrap().iter().map(|h| (h["name"].as_str().unwrap().to_owned(), h["count"].as_u64().unwrap())).collect()
        };
        let named = |rows: &[(&str, u64)]| -> Vec<(String, u64)> { rows.iter().map(|(name, count)| ((*name).to_owned(), *count)).collect() };
        for (sample, change, before, after) in [
            (
                "Wall Cabinet",
                [("largura", "1000 mm"), ("altura", "700 mm")],
                (9, vec![("Dobradiça 35 mm", 4), ("Puxador", 2)]),
                (9, vec![("Dobradiça 35 mm", 4), ("Puxador", 2)]),
            ),
            (
                "Drawer Unit",
                [("gavetas", "3"), ("largura", "600 mm")],
                (29, vec![("Corrediça telescópica", 8), ("Puxador", 4), ("Pé", 4)]),
                (23, vec![("Corrediça telescópica", 6), ("Puxador", 3), ("Pé", 4)]),
            ),
            (
                "Wardrobe",
                [("prateleiras", "3"), ("dobradicas", "5")],
                (14, vec![("Cabideiro", 1), ("Dobradiça 35 mm", 8), ("Puxador", 2)]),
                (13, vec![("Cabideiro", 1), ("Dobradiça 35 mm", 10), ("Puxador", 2)]),
            ),
        ] {
            let model = crate::sample::samples().into_iter().find(|s| s.name == sample).unwrap();
            let mut s = Session::default();
            s.run_script(&(model.script)()).unwrap();
            for (at, (count, hardware)) in [before, after].into_iter().enumerate() {
                if at == 1 {
                    for (name, expression) in change {
                        s.execute("parameters.change", &json!({"name": name, "expression": expression})).unwrap();
                    }
                }
                let list = s.execute("assembly.cut_list", &json!({})).unwrap();
                assert_eq!((boards(&list), bought(&list)), (count, named(&hardware)), "{sample}: {list}");
                assert_eq!(list["left_out"], json!([]), "{sample}");
                assert!(list["stock"].as_array().unwrap().iter().all(|stock| stock["too_large"] == json!([])), "{sample}: {list}");
                assert!(list["parts"].as_array().unwrap().iter().all(|part| part["material"] == "MDF"), "{sample}: {list}");
                assert_eq!(s.execute("inspect.interference", &json!({})).unwrap()["count"], 0, "{sample}");
            }
        }
    }

    /// The doors of the cabinet without handles stand off it as far as a touch presses them in, and
    /// open without running into anything, also once its measures changed.
    #[test]
    fn the_touch_cabinet_s_doors_open_clear_of_it() {
        let model = crate::sample::samples().into_iter().find(|s| s.name == "Touch Cabinet").unwrap();
        let mut s = Session::default();
        s.run_script(&(model.script)()).unwrap();
        for (name, expression) in [("largura", "1000 mm"), ("espessura", "18 mm"), ("curso", "4 mm")] {
            s.execute("parameters.change", &json!({"name": name, "expression": expression})).unwrap();
        }
        let list = s.execute("assembly.cut_list", &json!({})).unwrap();
        assert_eq!(list["parts"].as_array().unwrap().len(), 9, "{list}");
        assert_eq!(list["hardware"], json!([{"name": "Dobradiça sem mola 35 mm", "count": 4}, {"name": "Fecho de toque", "count": 2}]));
        for angle in [0, 45, 100] {
            for joint in ["Abrir porta esquerda", "Abrir porta direita"] {
                s.execute("joint.drive", &json!({"joint": joint, "value": angle})).unwrap();
            }
            let hits = s.execute("inspect.interference", &json!({})).unwrap();
            assert_eq!(hits["count"], 0, "at {angle} degrees: {hits}");
        }
    }

    #[test]
    fn the_design_keeps_the_settings_and_a_call_comes_before_them() {
        let mut s = cupboard();
        s.execute("document.metadata.set", &json!({"key": SETTINGS, "value": {"sheet_length": 2440, "turn": true, "edging": {"Shelf": [2, 0]}}}))
            .unwrap();
        let list = s.execute("assembly.cut_list", &json!({"kerf": 3})).unwrap();
        assert_eq!([&list["sheet_length"], &list["sheet_width"], &list["kerf"]].map(|v| v.as_f64().unwrap()), [2440.0, 1850.0, 3.0]);
        assert_eq!(list["turn"], true);
        assert_eq!(list["parts"][1]["edging"], json!([2, 0]));
        assert!(s.execute("assembly.cut_list", &json!({"edging": {"Shelf": [3, 0]}})).is_err());
        assert!(s.execute("assembly.cut_list", &json!({"sheet_length": -5})).is_err());
        // Turned, as the design allows, a side fits a short sheet; along the grain it does not.
        let list = s.execute("assembly.cut_list", &json!({"sheet_length": 600})).unwrap();
        assert_eq!(list["stock"][0]["too_large"], json!([]), "{list}");
        let list = s.execute("assembly.cut_list", &json!({"sheet_length": 600, "turn": false})).unwrap();
        assert_eq!(list["stock"][0]["too_large"], json!(["Side"]), "{list}");
    }
}
