//! The built-in templates' words in Portuguese: a drawing whose language is Portuguese has the
//! built-in title block's labels, the general tolerances, the document type and the names of new
//! sheets in it, names the built-in materials in it, and writes its numbers with a decimal comma. Only the built-ins' own English
//! words are replaced, so what a person typed or a company's template says is kept.

use std::sync::Arc;

use solidcraft_geom::title_block::TitleBlock;

use super::Drawing;
use super::template::{ASSEMBLY_NOTE, ASSEMBLY_TYPE, PART_NOTE, PART_TYPE};
use crate::display_units::DecimalMarker;
use crate::drafting_profile::DraftingProfile;

/// The built-in block's labels, by cell. Each fits its cell as the English one does.
const LABELS: [(&str, &str, &str); 18] = [
    ("title", "Title", "Título"),
    ("identification_number", "Identification number", "Número de identificação"),
    ("created_by", "Created by", "Elaborado por"),
    ("approved_by", "Approved by", "Aprovado por"),
    ("date_of_issue", "Date of issue", "Data de emissão"),
    ("sheet", "Sheet", "Folha"),
    ("finish", "Finish", "Acabamento"),
    ("mass", "Mass", "Massa"),
    ("legal_owner", "Legal owner", "Proprietário legal"),
    ("general_tolerances", "General tolerances", "Tolerâncias gerais"),
    ("projection", "Projection", "Projeção"),
    ("scale", "Scale", "Escala"),
    ("document_type", "Document type", "Tipo de documento"),
    ("document_status", "Document status", "Situação"),
    ("language", "Lang.", "Idioma"),
    ("revision", "Revision", "Revisão"),
    ("units", "Dimensions in", "Medidas em"),
    ("department", "Department", "Setor"),
];

/// The text the built-ins type over their cells.
const TEXTS: [(&str, &str); 4] = [
    (PART_NOTE, "Salvo indicação: linear ±0,2 mm, ângulos ±0,5°. Quebrar cantos 0,2 mm."),
    (ASSEMBLY_NOTE, "Salvo indicação: posições ±0,5 mm, ângulos ±1°. Peças: ver seus desenhos."),
    (PART_TYPE, "Peça"),
    (ASSEMBLY_TYPE, "Conjunto"),
];

/// The built-in materials' names; the default one is what a part has until one is chosen. A name
/// that is the same word (PLA) isn't listed.
const MATERIALS: [(&str, &str); 13] = [
    (crate::DEFAULT_MATERIAL, "Não definido"),
    ("Steel", "Aço"),
    ("Stainless Steel", "Aço inoxidável"),
    ("Aluminum", "Alumínio"),
    ("Brass", "Latão"),
    ("Copper", "Cobre"),
    ("Titanium", "Titânio"),
    ("Cast Iron", "Ferro fundido"),
    ("ABS Plastic", "Plástico ABS"),
    ("Nylon", "Náilon"),
    ("Polycarbonate", "Policarbonato"),
    ("Oak", "Carvalho"),
    ("Glass", "Vidro"),
];

/// The built-in profile that writes numbers with a decimal comma.
const COMMA_PROFILE: &str = "iso_129_1";

/// Whether `language`, a BCP 47 tag, is Portuguese.
pub fn is(language: &str) -> bool {
    language.split(['-', '_']).next().is_some_and(|tag| tag.eq_ignore_ascii_case("pt"))
}

/// What the sheet numbered `n` of a drawing in `language` is called until it is given a name.
pub fn sheet_name(language: &str, n: usize) -> String {
    if is(language) { format!("Folha {n}") } else { format!("Sheet {n}") }
}

/// What a drawing in `language` calls the material `name`: a built-in one in its words when that is
/// Portuguese, any other as it is named.
pub fn material<'a>(language: &str, name: &'a str) -> &'a str {
    MATERIALS.iter().find(|(english, _)| is(language) && *english == name).map_or(name, |(_, own)| own)
}

/// `number`, written with a decimal point, as `d` writes it: with a comma when it is in Portuguese
/// and its dimensions have one.
pub fn number(d: &Drawing, number: String) -> String {
    if is(&d.language) && d.drafting_profile().number.marker == DecimalMarker::Comma { number.replace('.', ",") } else { number }
}

/// `block` with the built-in labels in `language`, when that is Portuguese.
pub fn title_block(mut block: TitleBlock, language: &str) -> TitleBlock {
    if is(language) {
        for cell in &mut block.cells {
            let Some(label) = cell.label.as_mut() else { continue };
            if let Some((.., own)) = LABELS.iter().find(|(name, english, _)| cell.name == *name && label.text == *english) {
                label.text = (*own).into();
            }
        }
    }
    block
}

/// A drawing just made from a built-in template, in its language when that is Portuguese.
pub fn from_built_in(d: &mut Drawing) {
    if !is(&d.language) {
        return;
    }
    let language = d.language.clone();
    for (at, sheet) in d.sheets.iter_mut().enumerate() {
        let sheet = Arc::make_mut(sheet);
        if sheet.name == format!("Sheet {}", at + 1) {
            sheet.name = sheet_name(&language, at + 1);
        }
        sheet.title_block = sheet.title_block.take().map(|block| title_block(block, &language));
        for text in sheet.title_block_overrides.values_mut() {
            if let Some((_, own)) = TEXTS.iter().find(|(english, _)| text.as_str() == *english) {
                *text = (*own).into();
            }
        }
    }
    if d.drafting_profile.is_none() {
        d.drafting_profile = DraftingProfile::library().into_iter().find(|profile| profile.id == COMMA_PROFILE);
    }
}
