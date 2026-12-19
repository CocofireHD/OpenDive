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
    match lower.as_str() {
        "scroll down" | "scroll runter" | "scrolle nach unten" | "scroll nach unten" => {
            return Intent::Scroll(-3);
        }
        "scroll up" | "scroll hoch" | "scrolle nach oben" | "scroll nach oben" => {
            return Intent::Scroll(3);
        }
        _ => {}
    }
    for (guide, prefixes) in [
        (
            true,
            &[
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
                let name = if guide {
                    ["das ", "den ", "dem ", "die ", "der ", "hier ", "ich "]
                        .iter()
                        .find_map(|p| name.strip_prefix(p))
                        .unwrap_or(name)
                } else {
                    name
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

// Synonyms and partial matches are used for pointing only.
pub fn hint(query: &str, labels: &[Label]) -> Result<Option<usize>> {
    let query = clean(query);
    ensure!(!query.is_empty(), "Bitte gib einen Suchbegriff ein.");
    let groups: &[&[&str]] = &[
        &[
            "einstellungen",
            "settings",
            "preferences",
            "optionen",
            "options",
        ],
        &["suchen", "suche", "search", "find"],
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
    ensure!(
        !tied,
        "Mehrere Treffer. Gib die vollständige Beschriftung ein."
    );
    Ok(best)
}

#[cfg(test)]
mod tests {
    use super::*;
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
