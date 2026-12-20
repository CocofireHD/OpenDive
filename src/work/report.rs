use super::{Answer, Page, Row, short};
use anyhow::{Context, Result, ensure};
use rust_xlsxwriter::{Chart, ChartType, Format, FormatAlign, Workbook};
use std::{
    fs,
    io::Write,
    path::{Path, PathBuf},
    ptr::null_mut,
    time::SystemTime,
};
use windows_sys::Win32::UI::Shell::{CSIDL_PERSONAL, SHGetFolderPathW};

// Accept only numbers adjacent to a recognized unit. "2026", "5 days ago"
// and durations in titles must never turn into points on a chart.
pub(super) fn metric(row: &Row) -> Option<(&'static str, f64)> {
    let source = if row.metric.is_empty() {
        &row.detail
    } else {
        &row.metric
    };
    let text = source.to_lowercase().replace(['\u{202f}', '\u{a0}'], " ");
    let mut words = text.split_whitespace().rev();
    let unit = loop {
        match words.next()?.trim_matches(['.', ',', '·']) {
            "views" | "view" | "aufrufe" | "aufruf" => break "Aufrufe",
            "stars" | "sterne" => break "Stars",
            _ => (),
        }
    };
    let mut raw = words.next()?.trim_end_matches('.').to_string();
    let mut factor = 1.;
    for (suffix, scale) in [("mio", 1e6), ("tsd", 1e3), ("k", 1e3), ("m", 1e6)] {
        if let Some(number) = raw.strip_suffix(suffix) {
            raw = if number.is_empty() {
                words.next()?.into()
            } else {
                number.to_owned()
            };
            factor = scale;
            break;
        }
    }
    if factor == 1. && raw.len() == 3 && raw.bytes().all(|v| v.is_ascii_digit()) {
        for prefix in words.take(3) {
            if prefix.len() > 3 || !prefix.bytes().all(|v| v.is_ascii_digit()) {
                break;
            }
            raw.insert_str(0, prefix);
            if prefix.len() != 3 {
                break;
            }
        }
    }
    let raw = if factor > 1. {
        raw.replace(',', ".")
    } else {
        let chunks: Vec<_> = raw.split([',', '.']).collect();
        if chunks.len() > 1
            && (chunks[0].is_empty()
                || chunks[0].len() > 3
                || chunks[1..].iter().any(|c| c.len() != 3))
        {
            return None;
        }
        chunks.concat()
    };
    if !raw.chars().all(|c| c.is_ascii_digit() || c == '.') {
        return None;
    }
    let amount = raw.parse::<f64>().ok()? * factor;
    (amount.is_finite() && (0.0..=1e13).contains(&amount)).then_some((unit, amount.round()))
}

pub(super) fn fallback(pages: &[Page]) -> Answer {
    let rows: Vec<_> = pages.iter().flat_map(|p| &p.rows).collect();
    let values: Vec<_> = rows
        .iter()
        .enumerate()
        .filter_map(|(i, row)| metric(row).map(|(unit, n)| (i, unit, n)))
        .collect();
    if values.len() >= 2 && values.iter().all(|v| v.1 == values[0].1) {
        let (i, unit, n) = *values.iter().max_by(|a, b| a.2.total_cmp(&b.2)).unwrap();
        let min = values.iter().map(|v| v.2).fold(f64::INFINITY, f64::min);
        return Answer {
            kurz: format!(
                "{} · {n:.0} {unit}, höchster Wert von {} messbaren Einträgen.",
                short(&rows[i].label, 68),
                values.len()
            ),
            details: format!(
                "Spanne von {min:.0} bis {n:.0} {unit}. {} Einträge ohne passenden Wert. Keine zusätzliche KI-Auswertung verfügbar.",
                rows.len() - values.len()
            ),
            belege: values.iter().map(|v| v.0 + 1).collect(),
        };
    }
    Answer{
        kurz:format!("{} Einträge. Keine KI-Auswertung. Erster Eintrag · {}",rows.len(),short(&rows[0].label,96)),
        details:"Nur Quelldaten. Für eine inhaltliche Analyse ein lokales Ollama-Modell auswählen und starten.".into(),
        belege:vec![1],
    }
}

pub(super) fn workbook(
    brief: &[String],
    pages: &[Page],
    answer: &Answer,
) -> Result<(Vec<u8>, bool)> {
    let mut book = Workbook::new();
    let header = Format::new()
        .set_bold()
        .set_font_color("#FFFFFF")
        .set_background_color("#123558")
        .set_align(FormatAlign::VerticalCenter);
    let title = Format::new()
        .set_bold()
        .set_font_size(15)
        .set_font_color("#FFFFFF")
        .set_background_color("#153F55")
        .set_align(FormatAlign::VerticalCenter);
    let text = Format::new()
        .set_text_wrap()
        .set_align(FormatAlign::VerticalCenter);
    let even = text.clone().set_background_color("#EAF3FA");
    let num = Format::new()
        .set_num_format("#,##0")
        .set_bold()
        .set_font_color("#075F58")
        .set_align(FormatAlign::VerticalCenter);
    let sheet = book.add_worksheet();
    sheet
        .set_name("Analyse")?
        .set_column_width(0, 7)?
        .set_column_width(1, 38)?
        .set_column_width(2, 17)?
        .set_column_width(3, 14)?
        .set_column_width(4, 62)?
        .set_column_width(5, 35)?;
    let has_ctr = pages
        .iter()
        .flat_map(|p| &p.rows)
        .any(|row| row.ctr.is_some());
    let percent = num.clone().set_num_format("0.00%");
    if has_ctr {
        sheet
            .set_column_width(6, 16)?
            .write_string_with_format(0, 6, "Klickrate", &header)?;
    }
    sheet.set_freeze_panes(1, 1)?.set_row_height(0, 29)?;
    for (index, name) in [
        "Nr.",
        "Eintrag",
        "Messwert",
        "Einheit",
        "Quelldaten",
        "Quelle",
    ]
    .iter()
    .enumerate()
    {
        sheet.write_string_with_format(0, index as u16, *name, &header)?;
    }
    let mut r = 0u32;
    let mut units = Vec::new();
    for page in pages {
        for row in &page.rows {
            r += 1;
            let style = if r.is_multiple_of(2) { &even } else { &text };
            sheet.set_row_height(r, 67)?;
            sheet.write_number_with_format(r, 0, r, &num)?;
            // Always write untrusted strings as literal text, including "=...", URLs and "+...".
            sheet.write_string_with_format(r, 1, &row.label, style)?;
            if let Some((unit, value)) = metric(row) {
                sheet.write_number_with_format(r, 2, value, &num)?;
                sheet.write_string_with_format(r, 3, unit, style)?;
                units.push(unit);
            }
            sheet.write_string_with_format(
                r,
                4,
                format!("{} {}", row.detail, row.metric).trim(),
                style,
            )?;
            sheet.write_string_with_format(r, 5, &page.name, style)?;
            if let Some(ctr) = row.ctr {
                sheet.write_number_with_format(r, 6, ctr / 100., &percent)?;
            }
        }
    }
    sheet.autofilter(0, 0, r, if has_ctr { 6 } else { 5 })?;
    let charted = units.len() >= 2 && units.iter().all(|v| *v == units[0]);
    let summary = book.add_worksheet();
    summary
        .set_name("Fazit")?
        .set_column_width(0, 20)?
        .set_column_width(1, 97)?;
    summary
        .merge_range(0, 0, 0, 1, "OpenDive    /    Auswertung", &title)?
        .set_row_height(0, 38)?;
    let refs = answer
        .belege
        .iter()
        .map(usize::to_string)
        .collect::<Vec<_>>()
        .join(", ");
    for (i, (name, value, height)) in [
        ("Auftrag", short(&brief.join(" · "), 430), 90.),
        ("Kurzfassung", answer.kurz.clone(), 54.),
        ("Auswertung", answer.details.clone(), 186.),
        (
            "Belege",
            format!("Einträge {refs} auf dem Blatt Analyse"),
            32.,
        ),
        (
            "Messwerte",
            if charted {
                "Gerundete Quellenwerte können ungenau sein. Leere Felder sind unbekannt."
            } else {
                "Kein Diagramm. Mindestens zwei Messwerte derselben Einheit erforderlich."
            }
            .into(),
            42.,
        ),
    ]
    .into_iter()
    .enumerate()
    {
        let n = i as u32 + 1;
        summary
            .set_row_height(n, height)?
            .write_string_with_format(n, 0, name, &header)?
            .write_string_with_format(n, 1, value, &text)?;
    }
    if charted {
        let mut chart = Chart::new(ChartType::Bar);
        let colors = ["#147D80", "#3168A4", "#CA733A", "#835DB1", "#448342"];
        let points = colors
            .into_iter()
            .cycle()
            .take(r as usize)
            .collect::<Vec<_>>();
        chart.title().set_name(units[0]);
        chart
            .set_width(810)
            .set_height((r * 42 + 90).clamp(280, 860));
        chart
            .add_series()
            .set_categories(("Analyse", 1, 1, r, 1))
            .set_values(("Analyse", 1, 2, r, 2))
            .set_point_colors(&points);
        chart.legend().set_hidden();
        summary.insert_chart(7, 0, &chart)?;
    }
    summary.set_active(true);
    Ok((book.save_to_buffer()?, charted))
}

fn documents() -> Result<PathBuf> {
    let mut buf = [0u16; 260];
    ensure!(
        unsafe {
            SHGetFolderPathW(
                null_mut(),
                CSIDL_PERSONAL as i32,
                null_mut(),
                0,
                buf.as_mut_ptr(),
            )
        } == 0,
        "Dokumente nicht gefunden."
    );
    let end = buf
        .iter()
        .position(|v| *v == 0)
        .context("Ungültiger Dokumentpfad.")?;
    Ok(PathBuf::from(String::from_utf16(&buf[..end])?).join("OpenDive"))
}

pub(super) fn write_new(dir: &Path, bytes: &[u8]) -> Result<PathBuf> {
    fs::create_dir_all(dir)?;
    let stamp = SystemTime::now()
        .duration_since(SystemTime::UNIX_EPOCH)?
        .as_millis();
    let path = dir.join(format!("Analyse-{stamp}.xlsx"));
    let mut file = fs::File::create_new(&path)?;
    if let Err(e) = file.write_all(bytes).and_then(|_| file.sync_all()) {
        drop(file);
        let _ = fs::remove_file(&path);
        return Err(e.into());
    }
    Ok(path)
}

pub(super) fn save(brief: &[String], pages: &[Page], a: &Answer) -> Result<String> {
    crate::privacy::require_connected()?;
    let (bytes, charted) = workbook(brief, pages, a)?;
    let path = write_new(&documents()?, &bytes)?;
    let note = if charted {
        "Tabelle mit Diagramm"
    } else {
        "Tabelle ohne Diagramm · keine vergleichbaren Zahlen"
    };
    Ok(format!("{note} · {}", path.display()))
}
