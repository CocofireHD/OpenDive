//! Explicit one-shot, read-only display analysis. Never used to derive action coordinates.
use crate::{
    client::Shot,
    frame::{Codec, Sampler},
    model::Model,
    reading::Reader,
    target::Bounds,
};
use anyhow::{Context, Result, ensure};
use windows_sys::Win32::{
    Foundation::{LPARAM, RECT},
    Graphics::Gdi::*,
    UI::WindowsAndMessaging::GetForegroundWindow,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Scope {
    All,
    Active,
    Index(usize),
    Left,
    Right,
}

pub fn requested(raw: &str) -> Option<Scope> {
    if crate::intent::negated_english(raw) {
        return None;
    }
    let s = crate::voice::clean(raw);
    let s = s
        .trim_start_matches("bitte ")
        .trim_start_matches("kannst du ")
        .trim_start_matches("könntest du ");
    if ![
        "was siehst",
        "was ist",
        "was sehe",
        "was steht",
        "was passiert",
        "was läuft",
        "welche",
        "was wird",
        "wie viele",
        "analysier",
        "beschreib",
        "erklär",
        "lies ",
        "fasse ",
        "sag mir was",
        "zeige mir was",
        "siehst du",
        "vergleiche ",
        "was befindet",
        "was habe",
        "describe ",
        "what is",
        "read ",
        "analyze ",
    ]
    .iter()
    .any(|p| s.starts_with(p))
        && !["analysieren", "beschreiben", "vorlesen", "zusammenfassen"]
            .iter()
            .any(|p| s.ends_with(p) && s.starts_with("meine"))
    {
        return None;
    }
    let words: Vec<_> = s.split_whitespace().collect();
    if words.iter().any(|w| {
        matches!(
            *w,
            "password"
                | "passwords"
                | "secret"
                | "secrets"
                | "type"
                | "click"
                | "open"
                | "nicht"
                | "niemals"
                | "ohne"
                | "kein"
                | "keine"
                | "passwort"
                | "kennwort"
                | "token"
                | "pin"
                | "schreibe"
                | "klicke"
                | "öffne"
        )
    }) {
        return None;
    }
    // A definition such as “Was ist ein Monitor?” is not capture consent.
    if [
        "was ist ein ",
        "was ist der unterschied",
        "welche monitore gibt",
        "welcher monitor ist besser",
        "was ist ein guter",
        "what is a ",
    ]
    .iter()
    .any(|p| s.starts_with(p))
    {
        return None;
    }
    if words.iter().any(|w| {
        matches!(
            *w,
            "bildschirme" | "bildschirmen" | "monitore" | "monitoren" | "screens" | "displays"
        )
    }) {
        return Some(Scope::All);
    }
    let i = words.iter().position(|w| {
        matches!(
            *w,
            "bildschirm" | "monitor" | "screen" | "display" | "desktop"
        )
    })?;
    let before = if i > 0 { words[i - 1] } else { "" };
    let after = words.get(i + 1).copied().unwrap_or("");
    for w in [before, after] {
        match w {
            "left" | "linken" | "links" | "linker" => return Some(Scope::Left),
            "right" | "rechten" | "rechts" | "rechter" => return Some(Scope::Right),
            "first" | "ersten" | "eins" | "erster" => return Some(Scope::Index(1)),
            "second" | "zweiten" | "zwei" | "zweiter" => return Some(Scope::Index(2)),
            "third" | "dritten" | "drei" | "dritter" => return Some(Scope::Index(3)),
            _ => {
                if let Ok(n) = w.parse::<usize>() {
                    return Some(Scope::Index(n));
                }
            }
        }
    }
    Some(Scope::Active)
}

fn areas(scope: Scope) -> Result<Vec<(usize, Bounds)>> {
    unsafe extern "system" fn collect(h: HMONITOR, _: HDC, r: *mut RECT, p: LPARAM) -> i32 {
        let list = unsafe { &mut *(p as *mut Vec<(isize, Bounds)>) };
        let r = unsafe { *r };
        list.push((
            h as isize,
            Bounds {
                x: r.left,
                y: r.top,
                w: r.right - r.left,
                h: r.bottom - r.top,
            },
        ));
        1
    }
    let mut list = Vec::<(isize, Bounds)>::new();
    let active = unsafe { MonitorFromWindow(GetForegroundWindow(), MONITOR_DEFAULTTOPRIMARY) };
    ensure!(
        unsafe {
            EnumDisplayMonitors(
                std::ptr::null_mut(),
                std::ptr::null(),
                Some(collect),
                (&mut list as *mut Vec<(isize, Bounds)>) as isize,
            )
        } != 0,
        "Monitor list unavailable."
    );
    list.sort_by_key(|(_, r)| (r.x, r.y));
    let n = list.len();
    let chosen: Vec<_> = list
        .into_iter()
        .enumerate()
        .filter(|(i, (h, _))| match scope {
            Scope::All => true,
            Scope::Index(k) => k == i + 1,
            Scope::Active => *h == active as isize,
            Scope::Left => *i == 0,
            Scope::Right => i + 1 == n,
        })
        .map(|(i, (_, r))| (i + 1, r))
        .collect();
    ensure!(
        !chosen.is_empty(),
        "Monitor not found. Numbered from left to right."
    );
    Ok(chosen)
}
fn relevant(lines: &[crate::reading::Label], question: &str, limit: usize) -> String {
    let q = crate::voice::clean(question);
    let terms: std::collections::HashSet<_> = q
        .split_whitespace()
        .filter(|w| {
            w.len() >= 4
                && !matches!(
                    *w,
                    "meinen"
                        | "meinem"
                        | "meine"
                        | "mein"
                        | "bildschirm"
                        | "bildschirmen"
                        | "monitor"
                        | "monitoren"
                        | "screen"
                        | "steht"
                        | "neben"
                        | "welcher"
                        | "welche"
                        | "welches"
                        | "welchen"
                        | "bitte"
                        | "nenne"
                        | "siehst"
                        | "beschreibe"
                        | "lies"
                        | "dort"
                        | "sichtbar"
                        | "zeige"
                        | "deinem"
                        | "analysiere"
                        | "diesem"
                        | "gerade"
                        | "jetzt"
                        | "kannst"
                        | "erkennen"
                )
        })
        .collect();
    // Preserve reading order within each excerpt. Include adjacent lines
    // when OCR split the label and its value into different boxes.
    let mut ranked: Vec<_> = lines
        .iter()
        .enumerate()
        .filter_map(|(i, l)| {
            let text = crate::voice::clean(&l.text);
            let tokens: std::collections::HashSet<_> = text.split_whitespace().collect();
            let hits = terms.intersection(&tokens).count();
            (hits > 0).then_some((std::cmp::Reverse(hits), i))
        })
        .collect();
    ranked.sort();
    let mut selected = vec![false; lines.len()];
    let mut text = String::new();
    let mut remaining = limit;
    for i in ranked
        .iter()
        .take(5)
        .flat_map(|(_, i)| i.saturating_sub(1)..=(*i + 1).min(lines.len() - 1))
        .chain(0..lines.len())
    {
        if selected[i] {
            continue;
        }
        selected[i] = true;
        if !text.is_empty() {
            text.push_str(" | ");
        }
        text.extend(lines[i].text.chars().take(remaining));
        remaining = remaining.saturating_sub(3 + lines[i].text.chars().count());
        if remaining == 0 {
            break;
        }
    }
    text
}

fn grounded_numbers(answer: &str, rows: &[String]) -> bool {
    let evidence = rows.join(" ").replace(',', ".");
    let a = answer.replace(',', ".");
    a.split(|c: char| !c.is_ascii_digit() && c != '.')
        .map(|s| s.trim_matches('.'))
        .filter(|n| !n.is_empty())
        .all(|n| {
            evidence
                .split(|c: char| !c.is_ascii_digit() && c != '.')
                .any(|v| v.trim_matches('.') == n)
        })
}

fn capture(scope: Scope, vision: bool, question: &str) -> Result<(Vec<String>, Vec<String>)> {
    let displays = areas(scope)?;
    let limit = (3700 / displays.len()).min(2800);
    let reader = Reader::new().ok();
    let mut rows = vec![];
    let mut pictures = vec![];
    for (number, area) in displays {
        let shot = Shot::display(area).context("Screen capture unavailable.")?;
        let mut sample = None;
        if vision || area.w.max(area.h) > 3800 {
            let frame = Sampler::new(
                area.w as usize,
                area.h as usize,
                if vision { 1024 } else { 3000 },
            )?
            .sample(
                &shot.bgra,
                area.w as usize * 4,
                std::time::Instant::now(),
                0,
            )?;
            if vision {
                pictures.push(frame.encode(Codec::Fast)?);
            }
            if area.w.max(area.h) > 3800 {
                sample = Some(Shot {
                    area: Bounds {
                        x: 0,
                        y: 0,
                        w: frame.w as i32,
                        h: frame.h as i32,
                    },
                    bgra: frame
                        .rgb
                        .as_chunks::<3>()
                        .0
                        .iter()
                        .flat_map(|p| [p[2], p[1], p[0], 255])
                        .collect(),
                });
            }
        }
        let lines = reader
            .as_ref()
            .and_then(|r| r.lines(sample.as_ref().unwrap_or(&shot), 400).ok())
            .unwrap_or_default();
        let text = relevant(&lines, question, limit);
        let text = if text.is_empty() {
            "No readable text".to_owned()
        } else {
            text.chars().take(limit).collect()
        };
        rows.push(format!("Monitor {number} · {text}"));
    }
    Ok((rows, pictures))
}
pub async fn answer(
    scope: Scope,
    http: &reqwest::Client,
    model: Option<&Model>,
    q: &str,
    images: bool,
) -> Result<String> {
    let local = model.filter(|m| m.local_context());
    let vision = images && local.is_some();
    let question = q.to_owned();
    let (rows, pictures) =
        tokio::task::spawn_blocking(move || capture(scope, vision, &question)).await??;
    if let Some(m) = local
        && let Ok(a) = m.describe_displays(http, q, &rows, pictures).await
    {
        if !vision && !grounded_numbers(&a, &rows) {
            return Ok("Could not verify that number on screen. Zoom in and try again.".into());
        }
        return Ok(a);
    }
    let max = 195 / rows.len();
    Ok(rows
        .iter()
        .map(|s| s.chars().take(max).collect::<String>())
        .collect::<Vec<_>>()
        .join("\n"))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn rank_and_verify() {
        let labels = [
            "Unrelated content ".repeat(100),
            "Release".into(),
            "Build ID".into(),
            "Atlas 938".into(),
        ]
        .map(|text| crate::reading::Label {
            text,
            center: (0, 0),
        });
        let text = relevant(&labels, "Welche Build ID steht auf meinem Bildschirm?", 100);
        assert!(text.contains("Atlas 938"));
        let rows = [text];
        assert!(!grounded_numbers("Version 38", &rows));
        assert!(grounded_numbers("Atlas 938.", &rows));
        assert!(!grounded_numbers("Version 312.56", &rows));
        assert!(relevant(&[], "Welche Angaben?", 75).is_empty());
    }
    #[test]
    fn scope_only_on_explicit_read() {
        for s in [
            "Was steht auf meinen Bildschirmen?",
            "Analysiere beide Monitore",
            "Was siehst du auf meinen Screens?",
        ] {
            assert_eq!(requested(s), Some(Scope::All));
        }
        assert_eq!(
            requested("Was steht auf dem zweiten Bildschirm?"),
            Some(Scope::Index(2))
        );
        assert_eq!(
            requested("Beschreibe meinen rechten Monitor"),
            Some(Scope::Right)
        );
        assert_eq!(
            requested("Was ist auf meinem Bildschirm?"),
            Some(Scope::Active)
        );
        for s in [
            "Schreibe was ist auf meinem Bildschirm",
            "Was ist ein Monitor?",
            "Öffne Monitor 1",
            "Scrolle auf meinem Bildschirm runter",
            "Analysiere nicht meine Bildschirme",
            "Klicke auf Pause",
        ] {
            assert_eq!(requested(s), None, "{s}");
        }
    }
}
