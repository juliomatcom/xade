//! Font definitions and families.

use super::*;

/// The family of titles and headings: SemiBold when the UI font is the bundled one.
pub fn semibold_family() -> FontFamily {
    FontFamily::Name("semibold".into())
}

/// The family of chat messages: the UI font, with a taller row when it is the bundled one.
pub fn chat_family() -> FontFamily {
    FontFamily::Name("chat".into())
}

/// The app's fonts with `family` as the UI font (`None` keeps egui's) and `code` as the
/// monospace one, each bundled or installed. Icons and the extra families are in every result,
/// so a family that cannot be loaded still leaves a usable set, returned with the reason.
pub fn font_definitions(family: Option<&str>, code: &str) -> (FontDefinitions, Option<String>) {
    let mut defs = FontDefinitions::default();
    add_text_font(&mut defs, ICON_FONT, FontData::from_static(ICON_FONT_DATA));
    add_text_font(&mut defs, MONO_FONT, FontData::from_static(MONO_FONT_DATA));
    // The installed fonts, scanned only when a family is not bundled.
    let mut installed = None;
    let mut errors = Vec::new();
    let mut load = |defs: &mut FontDefinitions, key: &str, family: &str| {
        load_family(defs, &mut installed, family)
            .map_err(|e| errors.push(format!("{key}: {e}")))
            .ok()
    };
    let primary = family.and_then(|f| load(&mut defs, "font_family", f));
    let code = load(&mut defs, "code_font_family", code).unwrap_or_else(|| MONO_FONT.to_string());
    let mut egui_family = |family| defs.families.remove(&family).unwrap_or_default();
    let egui_text = egui_family(FontFamily::Proportional);
    let egui_code = egui_family(FontFamily::Monospace);
    let text = chain(primary.as_deref(), &egui_text);
    let (mut semibold, mut chat) = (text.clone(), text.clone());
    if primary.as_deref() == Some(BUNDLED_FONT) {
        add_text_font(
            &mut defs,
            SEMIBOLD_FONT,
            FontData::from_static(INTER_SEMIBOLD_DATA),
        );
        semibold = chain(Some(SEMIBOLD_FONT), &egui_text);
        if let Some(data) = with_row_height(INTER_DATA, CHAT_ROW_EM) {
            add_text_font(&mut defs, CHAT_FONT, FontData::from_owned(data));
            chat = chain(Some(CHAT_FONT), &egui_text);
        }
    }
    defs.families
        .insert(FontFamily::Monospace, chain(Some(&code), &egui_code));
    defs.families.insert(FontFamily::Proportional, text);
    defs.families.insert(semibold_family(), semibold);
    defs.families.insert(chat_family(), chat);
    let error = (!errors.is_empty()).then(|| errors.join("; "));
    (defs, error)
}

/// The name `with_cjk` lists the system CJK font under.
const CJK_FONT: &str = "Xade CJK";
/// Traditional Chinese families, best first: macOS, Windows, then Linux.
const CJK_FAMILIES: &[&str] = &[
    "PingFang TC",
    "Heiti TC",
    "STHeiti",
    "Microsoft JhengHei",
    "PMingLiU",
    "Noto Sans CJK TC",
    "Noto Sans TC",
    "Source Han Sans TC",
    "WenQuanYi Zen Hei",
];

/// An installed Traditional Chinese font, for a locale the bundled fonts cannot draw. Scans the
/// system fonts, so it is slow: call it off the UI thread. `None` when none is installed.
pub fn cjk_font() -> Option<Arc<FontData>> {
    let mut db = fontdb::Database::new();
    db.load_system_fonts();
    let id = CJK_FAMILIES.iter().find_map(|family| {
        db.query(&fontdb::Query {
            families: &[fontdb::Family::Name(family)],
            ..Default::default()
        })
    })?;
    let (bytes, index) = db.with_face_data(id, |data, index| (data.to_vec(), index))?;
    let mut data = FontData::from_owned(bytes);
    data.index = index;
    tracing::info!(face = ?db.face(id).map(|f| &f.post_script_name), "CJK font resolved");
    Some(Arc::new(data))
}

/// `defs` with `cjk` last in every family, so it draws only what the others lack.
pub fn with_cjk(mut defs: FontDefinitions, cjk: Option<&Arc<FontData>>) -> FontDefinitions {
    if let Some(data) = cjk {
        defs.font_data.insert(CJK_FONT.to_string(), data.clone());
        for fonts in defs.families.values_mut() {
            fonts.push(CJK_FONT.to_string());
        }
    }
    defs
}

/// The fonts of a family: `first` (else the first of `base`), whose metrics make the rows, then
/// the icons, JetBrains Mono for the symbols a font lacks, and the rest of `base`.
pub(super) fn chain(first: Option<&str>, base: &[String]) -> Vec<String> {
    let mut rest = base.iter().map(String::as_str);
    let first = first.or_else(|| rest.next());
    let mut out: Vec<String> = Vec::new();
    for name in first.into_iter().chain([ICON_FONT, MONO_FONT]).chain(rest) {
        if !out.iter().any(|have| have == name) {
            out.push(name.to_string());
        }
    }
    out
}

pub(super) fn add_font(defs: &mut FontDefinitions, name: &str, data: FontData) {
    defs.font_data
        .insert(name.to_string(), std::sync::Arc::new(data));
}

/// Adds a text font with horizontal + vertical pixel-grid hinting so stems stay crisp.
pub(super) fn add_text_font(defs: &mut FontDefinitions, name: &str, mut data: FontData) {
    use egui::epaint::text::{HintingTarget, SmoothHinting};
    data.tweak.hinting_target = HintingTarget::Smooth(SmoothHinting {
        light: false,
        symmetric_rendering: false,
        preserve_linear_metrics: false,
    });
    add_font(defs, name, data);
}

/// Adds `family`'s data to `defs` and returns the name it is listed under.
pub(super) fn load_family(
    defs: &mut FontDefinitions,
    installed: &mut Option<fontdb::Database>,
    family: &str,
) -> Result<String, String> {
    if family.eq_ignore_ascii_case(BUNDLED_FONT) {
        add_text_font(defs, BUNDLED_FONT, FontData::from_static(INTER_DATA));
        return Ok(BUNDLED_FONT.to_string());
    }
    if family.eq_ignore_ascii_case(MONO_FONT) {
        return Ok(MONO_FONT.to_string());
    }
    let db = installed.get_or_insert_with(|| {
        let mut db = fontdb::Database::new();
        db.load_system_fonts();
        db
    });
    let name = canonical_family(db, family).unwrap_or_else(|| family.to_string());
    let query = fontdb::Query {
        families: &[fontdb::Family::Name(&name)],
        ..Default::default()
    };
    let id = db
        .query(&query)
        .ok_or_else(|| format!("font \"{family}\" is not installed"))?;
    let (bytes, index) = db
        .with_face_data(id, |data, index| (data.to_vec(), index))
        .ok_or_else(|| format!("font \"{family}\" could not be read"))?;
    let mut data = FontData::from_owned(bytes);
    data.index = index;
    tracing::info!(family, "font resolved");
    add_text_font(defs, family, data);
    Ok(family.to_string())
}

/// A copy of the TrueType font `data` whose line gap makes a row `ems` tall: egui takes the row
/// height from the font alone. `None` when the tables are not where a font keeps them.
pub(super) fn with_row_height(data: &[u8], ems: f32) -> Option<Vec<u8>> {
    let word = |at: usize| Some(u16::from_be_bytes(data.get(at..at + 2)?.try_into().ok()?));
    let signed = |at: usize| word(at).map(|v| i32::from(v as i16));
    let table = |tag: &[u8]| {
        (0..usize::from(word(4)?)).find_map(|i| {
            let record = data.get(12 + 16 * i..28 + 16 * i)?;
            let offset = u32::from_be_bytes(record.get(8..12)?.try_into().ok()?);
            (record.get(..4)? == tag).then_some(offset as usize)
        })
    };
    let row = (f32::from(word(table(b"head")? + 18)?) * ems).round() as i32;
    let mut out = data.to_vec();
    // `hhea`, then the typographic metrics of `OS/2`: (table, ascender, descender, line gap).
    for (tag, ascender, descender, gap) in [(b"hhea", 4, 6, 8), (b"OS/2", 68, 70, 72)] {
        let at = table(tag)?;
        let line_gap = row - (signed(at + ascender)? - signed(at + descender)?);
        let bytes = i16::try_from(line_gap.max(0)).ok()?.to_be_bytes();
        out.get_mut(at + gap..at + gap + 2)?.copy_from_slice(&bytes);
    }
    Some(out)
}

/// The database's spelling of `family`, matched ignoring case.
pub(super) fn canonical_family(db: &fontdb::Database, family: &str) -> Option<String> {
    db.faces()
        .flat_map(|f| f.families.iter())
        .find(|(name, _)| name.eq_ignore_ascii_case(family))
        .map(|(name, _)| name.clone())
}
