//! Explicit one-shot, read-only display analysis. Never used to derive action coordinates.
use crate::{
    client::Shot,
    frame::{Codec, Sampler},
    model::{Model, Provider},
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
            "nicht"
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
            "linken" | "links" | "linker" => return Some(Scope::Left),
            "rechten" | "rechts" | "rechter" => return Some(Scope::Right),
            "ersten" | "eins" | "erster" => return Some(Scope::Index(1)),
            "zweiten" | "zwei" | "zweiter" => return Some(Scope::Index(2)),
            "dritten" | "drei" | "dritter" => return Some(Scope::Index(3)),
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
        "Monitorliste nicht verfügbar."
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
        "Monitor nicht gefunden. Nummerierung von links nach rechts."
    );
    Ok(chosen)
}
fn capture(scope: Scope, vision: bool) -> Result<(Vec<String>, Vec<String>)> {
    let displays = areas(scope)?;
    let limit = (3700 / displays.len()).min(2800);
    let reader = Reader::new().ok();
    let mut rows = vec![];
    let mut pictures = vec![];
    for (number, area) in displays {
        let shot = Shot::display(area).context("Bildschirmaufnahme nicht verfügbar.")?;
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
        let text = lines
            .iter()
            .map(|l| l.text.as_str())
            .collect::<Vec<_>>()
            .join(" | ");
        let text = if text.is_empty() {
            "Kein lesbarer Text".to_owned()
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
    let local = model
        .filter(|m| m.provider == Provider::Ollama && !m.name.to_lowercase().contains("cloud"));
    let vision = images && local.is_some();
    let (rows, pictures) = tokio::task::spawn_blocking(move || capture(scope, vision)).await??;
    if let Some(m) = local
        && let Ok(a) = m.describe_displays(http, q, &rows, pictures).await
    {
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
