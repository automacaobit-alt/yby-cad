//! The Cut List window: the flat parts of the design with their sizes and edge tape, the sheet
//! they are cut from, and how they lie on each sheet (`assembly.cut_list`). What is set here is
//! kept in the design. Save writes a page to print, with the list and every sheet drawn, or a
//! table for a spreadsheet. `ui.start` of `assembly.cut_list` (its ribbon button) opens it.

use std::fmt::Write as _;

use egui::{Align2, FontId, Rect, Sense, Stroke, StrokeKind, pos2, vec2};
use serde_json::{Value, json};
use solidcraft_engine::cmd::cut_list::SETTINGS;
use solidcraft_engine::doc::sheet::compact_number;
use solidcraft_theme::Tokens;

use crate::SolveApp;
use crate::ui_kit::{self, Column, PairButton, Text};

const COMMAND: &str = "assembly.cut_list";

/// The sheet's measures as edited: the setting each one is, and the most it may be.
const MEASURES: [(&str, f64); 4] = [("sheet_length", 10_000.0), ("sheet_width", 10_000.0), ("kerf", 20.0), ("trim", 200.0)];

/// The open window.
pub struct CutListWindow {
    document: String,
    /// The design revision the list was read at, and the list or why there is none.
    read: Option<(u64, Result<Value, String>)>,
    /// The sheet's measures as edited, in [`MEASURES`]' order, and whether parts may turn.
    measures: [f64; 4],
    turn: bool,
    /// The sheet shown.
    sheet: usize,
}

/// Open the window on the design.
pub fn open(app: &mut SolveApp) {
    app.cut_list = Some(CutListWindow { document: app.session.document_id.clone(), read: None, measures: [0.0; 4], turn: false, sheet: 0 });
}

fn millimetres(list: &Value, key: &str) -> f64 {
    list[key].as_f64().unwrap_or_default()
}

fn rows<'a>(list: &'a Value, key: &str) -> &'a [Value] {
    list[key].as_array().map_or(&[], Vec::as_slice)
}

/// `value` with at most two decimals, as the language writes it.
fn number(value: f64) -> String {
    let text = compact_number(value, 2);
    if comma() { text.replace('.', ",") } else { text }
}

/// Whether the language writes a decimal comma, and so a spreadsheet splits cells at semicolons.
fn comma() -> bool {
    solidcraft_engine::doc::drawing::portuguese::is(solidcraft_ui_text::language())
}

fn tape_of(part: &Value) -> [u64; 2] {
    [0, 1].map(|side| part["edging"][side].as_u64().unwrap_or_default().min(2))
}

/// What the edge tape of a part says: its long sides, then its short ones.
fn tape_text([long, short]: [u64; 2]) -> String {
    match (long, short) {
        (0, 0) => tr!("cut.tape_none").to_owned(),
        (2, 2) => tr!("cut.tape_all").to_owned(),
        _ => [(long, "cut.tape_long"), (short, "cut.tape_short")]
            .into_iter()
            .filter(|(count, _)| *count > 0)
            .map(|(count, side)| format!("{count} {}", solidcraft_ui_text::tr_by_id(side)))
            .collect::<Vec<_>>()
            .join(" + "),
    }
}

/// A part's material, or that it has none.
fn material(row: &Value) -> &str {
    match row["material"].as_str() {
        Some(name) if !name.is_empty() => solidcraft_ui_text::tr_label(name),
        _ => "—",
    }
}

/// A part's name; one that is not a plain rectangle is marked.
fn name_of(part: &Value) -> String {
    let mark = if part["rectangular"].as_bool() == Some(false) { " *" } else { "" };
    format!("{}{mark}", part["name"].as_str().unwrap_or_default())
}

/// The parts' cells in the order of the columns: name, count, length, width, thickness, material, tape.
fn cells(part: &Value) -> [String; 7] {
    let size = |key| number(millimetres(part, key));
    [name_of(part), part["count"].to_string(), size("length"), size("width"), size("thickness"), material(part).to_owned(), tape_text(tape_of(part))]
}

fn headings() -> [&'static str; 7] {
    [
        tr!("cut.part"),
        tr!("cut.count"),
        tr!("cut.length"),
        tr!("cut.width"),
        tr!("cut.thickness"),
        solidcraft_ui_text::tr_label("Material"),
        tr!("cut.tape"),
    ]
}

/// The headings of a saved file, where nothing else says what the sizes are in.
fn file_headings() -> Vec<String> {
    headings().iter().enumerate().map(|(at, head)| if (2..5).contains(&at) { format!("{head} (mm)") } else { (*head).to_owned() }).collect()
}

/// Every sheet with the stock it is of.
fn sheets(list: &Value) -> Vec<(&Value, &Value)> {
    rows(list, "stock").iter().flat_map(|stock| rows(stock, "sheets").iter().map(move |sheet| (stock, sheet))).collect()
}

/// A sheet's title: which one it is, its material and thickness, and how much of it is used.
fn sheet_title(at: usize, count: usize, stock: &Value, sheet: &Value) -> String {
    let used = number((sheet["used"].as_f64().unwrap_or_default() * 100.0).round());
    let made_of = format!("{} {} mm", material(stock), number(millimetres(stock, "thickness")));
    tr!("cut.sheet_of", n = &at.saturating_add(1).to_string(), count = &count.to_string(), of = &made_of, used = &used)
}

/// What the person should know before cutting.
fn warnings(list: &Value) -> Vec<String> {
    let mut all = Vec::new();
    let too_large: Vec<&str> = rows(list, "stock").iter().flat_map(|stock| rows(stock, "too_large")).filter_map(Value::as_str).collect();
    if !too_large.is_empty() {
        all.push(tr!("cut.too_large", parts = &too_large.join(", ")));
    }
    if rows(list, "parts").iter().any(|part| part["rectangular"].as_bool() == Some(false)) {
        all.push(tr!("cut.not_rectangular").to_owned());
    }
    let left_out: Vec<&str> = rows(list, "left_out").iter().filter_map(Value::as_str).collect();
    if !left_out.is_empty() {
        all.push(tr!("cut.left_out", parts = &left_out.join(", ")));
    }
    all
}

fn total(list: &Value) -> String {
    let count: u64 = rows(list, "parts").iter().filter_map(|part| part["count"].as_u64()).sum();
    let metres = number(millimetres(list, "edging_mm") / 1000.0);
    tr!("cut.total", parts = &count.to_string(), sheets = &sheets(list).len().to_string(), metres = &metres)
}

/// What to buy: each bought part's name and count.
fn hardware(list: &Value) -> Vec<[String; 2]> {
    rows(list, "hardware").iter().map(|part| [part["name"].as_str().unwrap_or_default().to_owned(), part["count"].to_string()]).collect()
}

/// The settings as the design keeps them, with what the window changed.
fn settings(list: &Value, d: &CutListWindow, tape: Option<(&str, [u64; 2])>) -> Value {
    let mut edging = serde_json::Map::new();
    for part in rows(list, "parts") {
        let Some(name) = part["name"].as_str() else { continue };
        let sides = tape.filter(|(changed, _)| *changed == name).map_or_else(|| tape_of(part), |(_, sides)| sides);
        if sides != [0, 0] {
            edging.insert(name.to_owned(), json!(sides));
        }
    }
    let mut saved = json!({"turn": d.turn, "edging": edging});
    for ((key, _), value) in MEASURES.iter().zip(d.measures) {
        saved[*key] = json!(value);
    }
    saved
}

/// Draw one sheet as wide as the window, with its parts, their names and sizes.
fn draw_sheet(ui: &mut egui::Ui, list: &Value, sheet: &Value) {
    let t = Tokens::get();
    let (length, width) = (millimetres(list, "sheet_length").max(1.0) as f32, millimetres(list, "sheet_width").max(1.0) as f32);
    let scale = (ui.available_width() / length).min(t.form_card_width / width);
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), width * scale), Sense::hover());
    if !(scale.is_finite() && ui.is_rect_visible(rect)) {
        return;
    }
    let board = Rect::from_center_size(rect.center(), vec2(length, width) * scale);
    let painter = ui.painter_at(rect);
    painter.rect(board, 0.0, t.control_fill, Stroke::new(1.0, t.form_dim), StrokeKind::Inside);
    for part in rows(sheet, "parts") {
        let at = |key| millimetres(part, key) as f32 * scale;
        let piece = Rect::from_min_size(board.min + vec2(at("x"), at("y")), vec2(at("length"), at("width")));
        painter.rect(piece, 0.0, t.selected_bg, Stroke::new(1.0, t.form_ink), StrokeKind::Inside);
        let name = part["part"].as_str().unwrap_or_default();
        let size = format!("{} × {}", number(millimetres(part, "length")), number(millimetres(part, "width")));
        // The name and size where both fit, else the size, else nothing: the list says it.
        for text in [format!("{name}\n{size}"), size] {
            let galley = painter.layout_no_wrap(text, FontId::proportional(t.font_label), t.selected_ink);
            if galley.size().x + t.space_4 <= piece.width() && galley.size().y <= piece.height() {
                let corner = Align2::CENTER_CENTER.anchor_size(piece.center(), galley.size()).min;
                painter.galley(pos2(corner.x, corner.y), galley, t.selected_ink);
                break;
            }
        }
    }
}

/// What the window asks for in a frame.
#[derive(Default)]
struct Asked {
    tape: Option<(String, [u64; 2])>,
    print: bool,
    table: bool,
}

fn parts_table(ui: &mut egui::Ui, list: &Value, asked: &mut Asked) {
    let heads = headings();
    let widths = [1.6, 0.4, 0.8, 0.8, 0.7, 1.0, 1.5];
    let columns: Vec<Column<'_>> = heads.iter().zip(widths).map(|(label, width)| Column::new(label, width).flex()).collect();
    ui_kit::table_fitted(ui, "cut_list", &columns, tr!("cut.empty"), |ui, table| {
        table.headers(ui, |_, _| false);
        for (at, part) in rows(list, "parts").iter().enumerate() {
            let [name, count, length, width, thickness, material, tape] = cells(part);
            table.row(ui, &at.to_string(), false, |row| {
                for text in [name, count, length, width, thickness, material] {
                    row.cell(|ui| ui_kit::text(ui, &text, Text::Inline));
                }
                row.cell(|ui| {
                    ui_kit::dropdown_menu(ui, ("cut_tape", at), &tape, |ui| {
                        for long in 0..=2 {
                            for short in 0..=2 {
                                let sides = [long, short];
                                let picked = sides == tape_of(part);
                                if ui_kit::list_picker(ui, &format!("cut_tape:{at}:{long}{short}"), &tape_text(sides), picked).clicked() && !picked {
                                    asked.tape = Some((part["name"].as_str().unwrap_or_default().to_owned(), sides));
                                }
                            }
                        }
                    });
                });
            });
        }
    });
}

fn body(ui: &mut egui::Ui, d: &mut CutListWindow, list: &Value) -> Asked {
    let mut asked = Asked::default();
    parts_table(ui, list, &mut asked);
    if rows(list, "parts").is_empty() {
        ui_kit::text(ui, tr!("cut.empty_hint"), Text::Hint("cut_list_empty"));
        return asked;
    }
    ui_kit::text(ui, &total(list), Text::Note("cut_list_total"));
    let bought = hardware(list);
    if !bought.is_empty() {
        ui_kit::text(ui, tr!("cut.hardware"), Text::Heading("cut_list_hardware"));
        for (at, [name, count]) in bought.iter().enumerate() {
            ui_kit::text(ui, &format!("{count} × {name}"), Text::Note(&format!("cut_list_hardware:{at}")));
        }
    }
    for (at, warning) in warnings(list).iter().enumerate() {
        ui_kit::text(ui, warning, Text::Note(&format!("cut_list_warning:{at}")));
    }
    let labels = [tr!("cut.sheet_length"), tr!("cut.sheet_width"), tr!("cut.kerf"), tr!("cut.trim")];
    for (((_, most), value), label) in MEASURES.iter().zip(&mut d.measures).zip(labels) {
        let least = if *most > 1000.0 { 100.0 } else { 0.0 };
        ui_kit::row(ui, label, |ui| ui_kit::number_field(ui, value, least..=*most, 1.0, " mm"));
    }
    ui_kit::checkbox(ui, tr!("cut.turn"), &mut d.turn);
    let all = sheets(list);
    d.sheet = d.sheet.min(all.len().saturating_sub(1));
    if let Some((stock, sheet)) = all.get(d.sheet) {
        ui_kit::text(ui, &sheet_title(d.sheet, all.len(), stock, sheet), Text::Heading("cut_list_sheet"));
        draw_sheet(ui, list, sheet);
        if all.len() > 1 {
            let button = |key, label| PairButton { key, label, icon: None };
            let [back, next] =
                ui_kit::button_row_in_card(ui, "cut_list_sheets", [button("back", tr!("cut.previous")), button("next", tr!("cut.next"))]);
            if back {
                d.sheet = d.sheet.checked_sub(1).unwrap_or(all.len() - 1);
            } else if next {
                d.sheet = (d.sheet + 1) % all.len();
            }
        }
    }
    let button = |key, label| PairButton { key, label, icon: None };
    let [print, table] =
        ui_kit::button_row_in_card(ui, "cut_list_save", [button("print", tr!("cut.save_page")), button("table", tr!("cut.save_table"))]);
    asked.print = print;
    asked.table = table;
    asked
}

/// Draw the window when it is open. Called once per frame.
pub fn show(app: &mut SolveApp, ctx: &egui::Context) {
    let Some(mut d) = app.cut_list.take() else { return };
    if d.document != app.session.document_id {
        return;
    }
    let revision = app.session.revision;
    if d.read.as_ref().is_none_or(|(read, _)| *read != revision) {
        let list = app.session.execute(COMMAND, &json!({})).map_err(|e| e.to_string());
        if let Ok(list) = &list {
            d.measures = MEASURES.map(|(key, _)| millimetres(list, key));
            d.turn = list["turn"].as_bool().unwrap_or_default();
        }
        d.read = Some((revision, list));
    }
    let Some((_, list)) = d.read.take() else { return };
    let (closed, asked) = {
        let mut asked = Asked::default();
        let closed = ui_kit::Window::new(egui::Id::unique("sc_cut_list"), "bom", solidcraft_ui_text::tr_label("Cut List"))
            .cards(3.0)
            .fields()
            .actions("", "", None)
            .show(ctx, true, |ui| match &list {
                Ok(list) => asked = body(ui, &mut d, list),
                Err(e) => {
                    ui_kit::text(ui, &crate::i18n::tr_diagnostic(e), Text::Error("cut_list_error"));
                }
            })
            .0;
        (closed, asked)
    };
    if let Ok(list) = &list {
        let kept = MEASURES.iter().zip(d.measures).all(|((key, _), value)| millimetres(list, key) == value) && list["turn"].as_bool() == Some(d.turn);
        // A measure is kept once it is typed or dragged to its end, in one undo step.
        let editing = ctx.input(|i| i.pointer.any_down()) || ctx.memory(|m| m.focused().is_some()) && ctx.egui_wants_keyboard_input();
        if asked.tape.is_some() || !kept && (closed || !editing) {
            let tape = asked.tape.as_ref().map(|(name, sides)| (name.as_str(), *sides));
            let saved = settings(list, &d, tape);
            if let Err(e) = app.run("document.metadata.set", json!({"key": SETTINGS, "value": saved})) {
                app.set_status(e, true);
                // The window goes back to what the design holds.
                d.measures = MEASURES.map(|(key, _)| millimetres(list, key));
                d.turn = list["turn"].as_bool().unwrap_or_default();
            }
        }
        if asked.print {
            save(app, "html", page(&design_name(app), list));
        } else if asked.table {
            save(app, "csv", table_file(list));
        }
    }
    d.read = Some((revision, list));
    if !closed {
        app.cut_list = Some(d);
    }
}

pub(crate) fn design_name(app: &SolveApp) -> String {
    let path = app.session.path.as_deref().map(std::path::Path::new);
    path.and_then(|p| p.file_stem()).map_or_else(|| tr!("ui.untitled").to_owned(), |name| name.to_string_lossy().into_owned())
}

fn save(app: &mut SolveApp, extension: &'static str, text: String) {
    let name = format!("{} - {}.{extension}", design_name(app), solidcraft_ui_text::tr_label("Cut List"));
    app.pick_save(&name, &[extension], move |app, path| {
        if let Some(path) = path
            && let Err(e) = solidcraft_engine::io::vfs::write(&path, text.as_bytes())
        {
            app.set_status(e.to_string(), true);
        }
    });
}

/// The list as a table for a spreadsheet, split the way the language's spreadsheets expect.
fn table_file(list: &Value) -> String {
    let split = if comma() { ";" } else { "," };
    let line = |cells: Vec<String>| {
        let quoted: Vec<String> = cells.iter().map(|cell| format!("\"{}\"", safe_cell(cell).replace('"', "\"\""))).collect();
        format!("{}\r\n", quoted.join(split))
    };
    // The mark says the file is UTF-8: without it a spreadsheet breaks the accents.
    let mut out = String::from("\u{feff}");
    out.push_str(&line(file_headings()));
    for part in rows(list, "parts") {
        out.push_str(&line(cells(part).to_vec()));
    }
    let bought = hardware(list);
    if !bought.is_empty() {
        out.push_str("\r\n");
        out.push_str(&line(vec![tr!("cut.hardware").to_owned(), tr!("cut.count").to_owned()]));
        for part in bought {
            out.push_str(&line(part.to_vec()));
        }
    }
    out
}

/// `cell` as text: a name that starts like a formula would run in a spreadsheet.
fn safe_cell(cell: &str) -> String {
    if cell.starts_with(['=', '+', '-', '@', '\t', '\r']) { format!("'{cell}") } else { cell.to_owned() }
}

fn escaped(text: &str) -> String {
    text.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

/// A page to print: the list, then each sheet drawn to scale on a page of its own.
fn page(design: &str, list: &Value) -> String {
    let title = escaped(&format!("{} - {design}", solidcraft_ui_text::tr_label("Cut List")));
    let language = solidcraft_ui_text::language();
    let direction = if matches!(language, "ar" | "he" | "fa" | "ur") { "rtl" } else { "ltr" };
    let mut out = format!(
        "<!DOCTYPE html>\n<html lang=\"{language}\" dir=\"{direction}\"><head><meta charset=\"utf-8\"><title>{title}</title><style>\
         @page{{size:A4 landscape;margin:12mm}}body{{font:14px sans-serif;color:#111;margin:24px}}\
         table{{border-collapse:collapse;width:100%}}th,td{{border:1px solid #888;padding:5px 8px;text-align:start}}th{{background:#eee}}\
         section{{break-before:page;margin-top:28px}}svg{{width:100%;max-height:165mm}}</style></head><body><h1>{title}</h1>\n<table><tr>"
    );
    // Writing to a string does not fail.
    for head in file_headings() {
        let _ = write!(out, "<th>{}</th>", escaped(&head));
    }
    out.push_str("</tr>\n");
    for part in rows(list, "parts") {
        out.push_str("<tr>");
        for cell in cells(part) {
            let _ = write!(out, "<td>{}</td>", escaped(&cell));
        }
        out.push_str("</tr>\n");
    }
    let _ = writeln!(out, "</table>\n<p>{}</p>", escaped(&total(list)));
    let bought = hardware(list);
    if !bought.is_empty() {
        let _ = writeln!(out, "<h2>{}</h2>\n<ul>", escaped(tr!("cut.hardware")));
        for [name, count] in bought {
            let _ = writeln!(out, "<li>{} × {}</li>", escaped(&count), escaped(&name));
        }
        out.push_str("</ul>\n");
    }
    for warning in warnings(list) {
        let _ = writeln!(out, "<p>{}</p>", escaped(&warning));
    }
    let (length, width) = (millimetres(list, "sheet_length"), millimetres(list, "sheet_width"));
    let all = sheets(list);
    for (at, (stock, sheet)) in all.iter().enumerate() {
        let _ = write!(
            out,
            "<section><h2>{}</h2>\n<p>{} × {} mm</p>\n<svg viewBox=\"-5 -5 {} {}\" direction=\"ltr\" font-family=\"sans-serif\" text-anchor=\"middle\">\
             <rect width=\"{length}\" height=\"{width}\" fill=\"#fff\" stroke=\"#111\" stroke-width=\"5\"/>",
            escaped(&sheet_title(at, all.len(), stock, sheet)),
            number(length),
            number(width),
            length + 10.0,
            width + 10.0,
        );
        for part in rows(sheet, "parts") {
            let [x, y, along, across] = ["x", "y", "length", "width"].map(|key| millimetres(part, key));
            let _ =
                write!(out, "<rect x=\"{x}\" y=\"{y}\" width=\"{along}\" height=\"{across}\" fill=\"#f3ead9\" stroke=\"#111\" stroke-width=\"3\"/>");
            let lines = [part["part"].as_str().unwrap_or_default().to_owned(), format!("{} × {}", number(along), number(across))];
            // Text runs along the part's longer side, as large as it fits there.
            let (long, short) = (along.max(across), along.min(across));
            let letters = lines.iter().map(|line| line.chars().count()).max().unwrap_or(1).max(1) as f64;
            let size = 44.0_f64.min(short * 0.36).min(long * 0.9 / (letters * 0.6));
            let (cx, cy) = (x + along / 2.0, y + across / 2.0);
            let turned = if across > along { format!(" transform=\"rotate(-90 {cx} {cy})\"") } else { String::new() };
            let _ = write!(
                out,
                "<text x=\"{cx}\" y=\"{}\" font-size=\"{size}\"{turned}><tspan x=\"{cx}\">{}</tspan><tspan x=\"{cx}\" dy=\"1.15em\">{}</tspan></text>",
                cy - size * 0.2,
                escaped(&lines[0]),
                escaped(&lines[1]),
            );
        }
        out.push_str("</svg></section>\n");
    }
    out.push_str("</body></html>\n");
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scenario::Harness;

    fn cupboard(h: &mut Harness) {
        h.app.home.open = false;
        h.app.run("solid.box", json!({"length": 15, "width": 550, "height": 720, "body_name": "Side <1>", "operation": "new"})).unwrap();
        h.app
            .run("solid.box", json!({"length": 500, "width": 300, "height": 15, "corner": [100, 0, 0], "body_name": "Shelf", "operation": "new"}))
            .unwrap();
        h.settle();
    }

    fn list(h: &Harness) -> Value {
        h.app.cut_list.as_ref().and_then(|d| d.read.as_ref()).and_then(|(_, list)| list.clone().ok()).expect("the window shows a list")
    }

    #[test]
    fn the_window_lists_the_parts_and_keeps_its_settings_in_the_design() {
        let mut h = Harness::new();
        cupboard(&mut h);
        h.app.start(COMMAND);
        h.frames(4);
        assert_eq!(rows(&list(&h), "parts").len(), 2);
        assert_eq!(sheets(&list(&h)).len(), 1);
        // A changed measure is kept in the design, and the list follows it.
        h.app.cut_list.as_mut().unwrap().measures[0] = 2440.0;
        h.frames(4);
        assert_eq!(h.app.session.doc.metadata.get(SETTINGS).unwrap()["sheet_length"], 2440.0);
        assert_eq!(millimetres(&list(&h), "sheet_length"), 2440.0);
        // Undo gives the sheet back, in the window too.
        h.app.run("edit.undo", json!({})).unwrap();
        h.frames(4);
        assert_eq!(millimetres(&list(&h), "sheet_length"), 2750.0);
        assert_eq!(h.app.cut_list.as_ref().unwrap().measures[0], 2750.0);
    }

    #[test]
    fn the_saved_files_hold_every_part_and_no_markup_of_theirs() {
        let mut h = Harness::new();
        cupboard(&mut h);
        h.app.start(COMMAND);
        h.frames(4);
        let mut d = h.app.cut_list.take().unwrap();
        d.turn = true;
        let kept = settings(&list_of(&d), &d, Some(("Shelf", [1, 2])));
        assert_eq!((&kept["turn"], &kept["edging"]), (&json!(true), &json!({"Shelf": [1, 2]})));
        h.app.run("document.metadata.set", json!({"key": SETTINGS, "value": kept})).unwrap();
        let list = h.app.session.execute(COMMAND, &json!({})).unwrap();
        let page = page("Test", &list);
        assert!(page.contains("Side &lt;1&gt;") && !page.contains("Side <1>"));
        assert_eq!(page.matches("<svg").count(), 1);
        let table = table_file(&list);
        assert_eq!(table.lines().count(), 3, "{table}");
        assert!(table.contains(&tape_text([1, 2])), "{table}");
        assert_eq!(safe_cell("=1+1"), "'=1+1");
        assert!(!page.contains("<ul>"), "nothing to buy, no list of it");
    }

    /// The hardware put in from the parts library is on the list to buy, in the window's files too.
    #[test]
    fn the_hardware_is_on_the_list_to_buy() {
        let mut h = Harness::new();
        cupboard(&mut h);
        let at = json!({"family": "bar_handle", "size": "160", "placements": [{"point": [0, 0, 900]}, {"point": [0, 100, 900]}]});
        h.app.run("parts.insert", at).unwrap();
        h.app.start(COMMAND);
        h.frames(4);
        let list = list(&h);
        assert_eq!(rows(&list, "parts").len(), 2);
        let [name, count] = hardware(&list).into_iter().next().unwrap();
        assert!(name.contains("160") && count == "2", "{name}: {count}");
        assert!(page("Test", &list).contains(&format!("<li>2 × {name}</li>")));
        assert!(table_file(&list).lines().last().unwrap().contains(&name));
    }

    fn list_of(d: &CutListWindow) -> Value {
        d.read.as_ref().and_then(|(_, list)| list.clone().ok()).unwrap()
    }
}
