//! Small, deterministic commands that never need an LLM.
use crate::{reading::Label, voice::clean};
use anyhow::{Result, ensure};

pub enum Intent<'a> {
    Type(&'a str),
    Scroll(i8),
    Label {
        name: &'a str,
        guide: bool,
        explicit: bool,
    },
}

pub(crate) fn negated_english(raw: &str) -> bool {
    let words = clean(raw);
    words
        .split_whitespace()
        .any(|w| matches!(w, "not" | "dont" | "never" | "without"))
        || format!(" {words} ").contains(" don t ")
}

pub fn negated(raw: &str) -> bool {
    negated_english(raw)
        || clean(raw).split_whitespace().any(|w| {
            matches!(
                w,
                "nicht"
                    | "nie"
                    | "niemals"
                    | "kein"
                    | "keine"
                    | "keinen"
                    | "keinem"
                    | "keiner"
                    | "ohne"
            )
        })
}

pub fn scroll(raw: &str) -> Option<i8> {
    let s = clean(raw);
    let s = s
        .trim_start_matches("please ")
        .trim_start_matches("can you ")
        .trim_start_matches("bitte ")
        .trim_start_matches("würdest du ")
        .trim_start_matches("kannst du ")
        .trim_start_matches("könntest du ")
        .trim_start_matches("bitte ");
    let mut verb = false;
    let mut misheard = false;
    let mut direction = None;
    let mut n = 3;
    for w in s.split_whitespace() {
        match w {
            "scroll" | "scrolle" | "scrollen" | "scrollt" | "skroll" | "skrolle" | "skrollen" => {
                verb = true
            }
            "runterscrollen" | "herunterscrollen" | "runterscroll" | "runterscrolle"
            | "runterskrollen" | "herunterskrollen"
                if direction.is_none() =>
            {
                verb = true;
                direction = Some(-1);
            }
            "hochscrollen" | "raufscrollen" | "hochscroll" | "hochscrolle" | "hochskrollen"
            | "raufskrollen"
                if direction.is_none() =>
            {
                verb = true;
                direction = Some(1);
            }
            "stroll" | "strolle" | "strollen" => misheard = true,
            "oben" | "hoch" | "rauf" | "up" | "herauf" if direction.is_none() => {
                direction = Some(1)
            }
            "unten" | "runter" | "herunter" | "down" if direction.is_none() => direction = Some(-1),
            "leicht" | "bisschen" | "wenig" | "kurz" | "etwas" => n = 1,
            "weit" | "stark" | "ganz" | "viel" | "schnell" => n = 8,
            "für" | "mich" | "mir" | "dann" | "nach" | "mal" | "bitte" | "hier" | "dort" | "da"
            | "ein" | "eine" | "die" | "der" | "den" | "seite" | "auf" | "dem" | "meinem"
            | "bildschirm" | "im" | "fenster" | "weiter" | "wieder" | "zurück" | "nochmal"
            | "nochmals" | "eben" | "doch" | "einmal" | "langsam" | "noch" | "jetzt" | "stück"
            | "please" | "page" | "the" => {}
            _ => return None,
        }
    }
    if verb || (misheard && direction.is_some()) {
        // The conventional default for "scroll" / "scroll weiter" is down.
        Some(direction.unwrap_or(-1) * n)
    } else {
        None
    }
}

pub fn parse(input: &str) -> Intent<'_> {
    let input = input.trim().trim_end_matches(['!', '.', '?']);
    let lower = input.to_ascii_lowercase();
    for prefix in ["tippe ", "schreibe ", "type "] {
        if lower.starts_with(prefix) {
            let value = input[prefix.len()..].trim();
            for (open, close) in [('"', '"'), ('„', '“'), ('“', '”')] {
                if let Some(text) = value.strip_prefix(open).and_then(|v| v.strip_suffix(close))
                    && !text.contains([open, close])
                {
                    return Intent::Type(text);
                }
            }
        }
    }
    if let Some(steps) = scroll(&lower) {
        return Intent::Scroll(steps);
    }
    for (guide, prefixes) in [
        (
            true,
            &[
                "wie öffne ich ",
                "wie öffnet man ",
                "wo kann ich ",
                "wie kann ich ",
                "wo lässt sich ",
                "wie lässt sich ",
                "wo geht ",
                "wo genau ist ",
                "wie finde ich ",
                "welcher knopf ",
                "welcher button ",
                "wo passe ich ",
                "markiere ",
                "umkreise ",
                "where can i ",
                "highlight ",
                "zeige mir ",
                "zeig mir ",
                "zeige ",
                "zeig ",
                "wo ist ",
                "wo finde ich ",
                "finde ",
                "show me ",
                "show ",
                "find ",
                "where is ",
            ][..],
        ),
        (
            false,
            &[
                "klicke auf ",
                "klick auf ",
                "klicke ",
                "klick ",
                "drücke auf ",
                "drück auf ",
                "drücke ",
                "drück ",
                "wähle ",
                "clicke auf ",
                "click on ",
                "click ",
            ][..],
        ),
    ] {
        for prefix in prefixes {
            if lower.starts_with(prefix) {
                let name = input[prefix.len()..]
                    .trim_end_matches('?')
                    .trim()
                    .trim_matches('"');
                let name = if !guide {
                    [
                        "button ",
                        "schaltfläche ",
                        "knopf ",
                        "link ",
                        "symbol ",
                        "taste ",
                        "den button ",
                        "die schaltfläche ",
                        "den knopf ",
                        "den link ",
                        "das symbol ",
                        "den reiter ",
                        "den tab ",
                        "die taste ",
                        "den ",
                        "die ",
                        "das ",
                    ]
                    .iter()
                    .find_map(|p| name.strip_prefix(p))
                    .unwrap_or(name)
                } else {
                    ["das ", "den ", "dem ", "die ", "der ", "hier ", "ich "]
                        .iter()
                        .find_map(|p| name.strip_prefix(p))
                        .unwrap_or(name)
                };
                if !name.is_empty() {
                    return Intent::Label {
                        name,
                        guide,
                        explicit: true,
                    };
                }
            }
        }
    }
    Intent::Label {
        name: input,
        guide: false,
        explicit: false,
    }
}

// This only ranks candidates. Execution requires independent proof and review.
pub fn hint(query: &str, labels: &[Label]) -> Result<Option<usize>> {
    let query = clean(query);
    ensure!(!query.is_empty(), "Enter a search term.");
    let groups: &[&[&str]] = &[
        &[
            "einstellungen",
            "settings",
            "preferences",
            "optionen",
            "options",
        ],
        &["suchen", "suche", "search", "find"],
        &[
            "neuer tab",
            "new tab",
            "neuen tab öffnen",
            "neuer tab strg t",
            "new tab ctrl t",
        ],
        &["speichern", "save"],
        &["export", "exportieren", "exportieren als", "export as"],
        &["teilen", "share", "freigeben"],
        &["import", "importieren"],
        &["herunterladen", "download"],
        &["hochladen", "upload"],
        &["einfügen", "paste"],
        &["kopieren", "copy"],
        &["bearbeiten", "edit"],
        &["wiederholen", "redo"],
        &["rückgängig", "undo"],
        &["abbrechen", "cancel"],
        &["öffnen", "open"],
        &["hilfe", "help"],
        &["downloads", "heruntergeladene dateien"],
        &["zurück", "back"],
        &["weiter", "next"],
        &["dunkler modus", "dark mode", "dunkelmodus"],
        &["kalender", "calendar"],
        &["datei", "file"],
        &["drucken", "print"],
        &["pause", "pausetaste", "pausieren", "wiedergabe pausieren"],
        &["abspielen", "play", "wiedergabe", "fortsetzen"],
    ];
    let group = groups.iter().find(|g| g.contains(&query.as_str()));
    let mut best = None;
    let mut score = 0;
    let mut tied = false;
    for (i, label) in labels.iter().enumerate() {
        let text = clean(&label.text);
        let rank = if text == query {
            3
        } else if group.is_some_and(|g| g.contains(&text.as_str())) {
            2
        } else if query.chars().count() >= 3 && format!(" {text} ").contains(&format!(" {query} "))
        {
            1
        } else {
            continue;
        };
        if rank > score {
            score = rank;
            best = Some(i);
            tied = false;
        } else if rank == score {
            tied = true;
        }
    }
    ensure!(!tied, "Multiple matches. Enter the full label.");
    Ok(best)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn scroll_requests() {
        for raw in [
            "Scroll mal bitte runter",
            "Scrolle auf meinem Bildschirm nach unten",
            "Kannst du die Seite nach unten scrollen?",
            "runter scrollen",
            "Runterscrollen!",
            "Würdest du bitte runterscrollen?",
            "Scroll weiter",
            "Scrollen",
            "Scroll mal für mich nach unten",
            "Scrolle mal hier runter",
        ] {
            assert_eq!(scroll(raw), Some(-3), "{raw}");
        }
        assert_eq!(scroll("Scroll etwas hoch"), Some(1));
        assert_eq!(scroll("Hochscrollen"), Some(3));
        assert_eq!(
            scroll("Kannst du bitte ein bisschen runterscrollen?"),
            Some(-1)
        );
        assert_eq!(scroll("Scrolle dann wieder hoch"), Some(3));
        assert_eq!(scroll("Scroll wieder nach oben"), Some(3));
        assert_eq!(scroll("Scroll doch bitte noch einmal nach unten"), Some(-3));
        for raw in [
            "nicht scrollen",
            "wo kann ich nach unten scrollen",
            "schreibe scroll runter",
            "scroll hoch und runter",
        ] {
            assert_eq!(scroll(raw), None);
        }
    }
    #[test]
    fn commands_are_explicit() {
        assert!(matches!(parse("Tippe „Hallo“"), Intent::Type("Hallo")));
        assert!(matches!(
            parse("Zeig mir Einstellungen?"),
            Intent::Label {
                name: "Einstellungen",
                guide: true,
                ..
            }
        ));
        assert!(matches!(
            parse("klicke auf Power"),
            Intent::Label {
                name: "Power",
                guide: false,
                explicit: true
            }
        ));
        assert!(matches!(parse("Tippe \"Coco\""), Intent::Type("Coco")));
        assert!(matches!(
            parse("Tippe \"a\" und \"b\""),
            Intent::Label { .. }
        ));
        assert!(matches!(parse("scroll down"), Intent::Scroll(-3)));
    }
    #[test]
    fn aliases_and_unique_whole_words_only() {
        let rows = ["Settings", "File manager", "File explorer"].map(|s| Label {
            text: s.into(),
            center: (0, 0),
        });
        assert_eq!(hint("Einstellungen", &rows).unwrap(), Some(0));
        assert_eq!(hint("manager", &rows).unwrap(), Some(1));
        assert_eq!(hint("manage", &rows).unwrap(), None);
        assert!(hint("file", &rows).is_err());
    }
}
