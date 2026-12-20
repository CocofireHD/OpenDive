//! Bound the control lookup prompt without renumbering screen evidence.
use crate::reading::Label;
pub fn rows<'a>(task: &str, labels: &'a [Label], lookup: bool) -> Vec<(usize, &'a str)> {
    select(task, labels, lookup, false)
}

// For read-only guidance reduce irrelevant prefill when there is lexical
// evidence. Keep all matches up to the existing cap. Do not prune an ordinal,
// a semantic-only search, or an actionable request using this shorter limit.
pub fn guidance<'a>(task: &str, labels: &'a [Label]) -> Vec<(usize, &'a str)> {
    select(task, labels, true, true)
}

fn keywords(s: &str) -> Vec<&str> {
    let mut terms = Vec::new();
    for term in s.split(|c: char| !c.is_alphanumeric()).filter(|w| {
        w.chars().count() > 2
            && !matches!(
                *w,
                "klick"
                    | "klicke"
                    | "auf"
                    | "den"
                    | "der"
                    | "die"
                    | "das"
                    | "ich"
                    | "mir"
                    | "wie"
                    | "kann"
                    | "bitte"
                    | "finde"
                    | "zeige"
                    | "zeig"
                    | "öffne"
                    | "ist"
                    | "einen"
                    | "eine"
            )
    }) {
        terms.push(term);
        for (de, en) in [
            ("export", "export"),
            ("speicher", "save"),
            ("einstellung", "settings"),
            ("verlauf", "history"),
            ("druck", "print"),
            ("kopier", "copy"),
            ("teil", "share"),
            ("datei", "file"),
            ("such", "search"),
            ("herunterlad", "download"),
            ("schließ", "close"),
            ("zurück", "back"),
            ("bearbeit", "edit"),
            ("öffn", "open"),
            ("einfügen", "paste"),
            ("ansicht", "view"),
        ] {
            if term.starts_with(de) || term == en {
                terms.extend([de, en]);
            }
        }
    }
    terms.sort_unstable();
    terms.dedup();
    terms
}

fn select<'a>(
    task: &str,
    labels: &'a [Label],
    lookup: bool,
    compact: bool,
) -> Vec<(usize, &'a str)> {
    let s = task.to_lowercase();
    let positional = crate::controls::selector(&s).is_some()
        || [
            "erste",
            "zweite",
            "letzte",
            "dritte",
            "vierte",
            "fünfte",
            "sechste",
            "siebte",
            "achte",
            "neunte",
            "zehnte",
            "first",
            "second",
            "third",
            "last",
            "von links",
            "von rechts",
            "unterste",
            "oberste",
        ]
        .iter()
        .any(|k| s.contains(k));
    let locate = lookup
        || matches!(
            crate::intent::parse(task),
            crate::intent::Intent::Label { explicit: true, .. }
        );
    let terms = keywords(&s);
    let mut list = labels
        .iter()
        .enumerate()
        .filter(|(_, l)| !l.text.trim().is_empty())
        .map(|(i, l)| {
            let text = l.text.trim();
            let lower = text.to_lowercase();
            let score = terms
                .iter()
                .map(|t| {
                    if lower == *t {
                        6
                    } else if lower.contains(t) {
                        2
                    } else {
                        0
                    }
                })
                .sum::<usize>();
            (i, text, score)
        })
        .collect::<Vec<_>>();
    // Preserve full reading context and ordinal order. If no lexical signal
    // exists, keep the full candidate set for semantic matching.
    if locate && !positional && list.len() > 24 && list.iter().any(|x| x.2 > 0) {
        list.sort_by_key(|x| std::cmp::Reverse(x.2));
        let n = if compact {
            list.iter().take_while(|r| r.2 > 0).count().clamp(8, 24)
        } else {
            24
        };
        list.truncate(n);
        list.sort_by_key(|x| x.0);
    } else {
        list.truncate(80);
    }
    list.into_iter().map(|(i, t, _)| (i, t)).collect()
}
#[test]
fn keeps_original_ids_and_reading_order() {
    let mut labels = (0..80)
        .map(|i| Label {
            text: format!("Item {i}"),
            center: (i, 0),
        })
        .collect::<Vec<_>>();
    labels[72].text = "Export PDF".into();
    labels[67].text = "Settings".into();
    let subset = rows("Wo kann ich das exportieren?", &labels, true);
    assert_eq!(subset.len(), 24);
    let compact = guidance("Wo kann ich das exportieren?", &labels);
    assert_eq!(compact.len(), 8);
    assert!(compact.contains(&(72, "Export PDF")));
    assert_eq!(guidance("zweiter Export", &labels).len(), 80);
    assert_eq!(guidance("unbekannt", &labels).len(), 80);
    assert!(subset.contains(&(72, "Export PDF")));
    assert!(rows("Zeige mir die Einstellungen", &labels, true).contains(&(67, "Settings")));
    assert_eq!(rows("fasse alles zusammen", &labels, false).len(), 80);
    assert_eq!(rows("erster Link zum Export", &labels, true).len(), 80);
    assert_eq!(rows("unbekannt", &labels, true).len(), 80);
}
