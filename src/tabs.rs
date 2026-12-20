//! Tab commands must be resolved before generic app switching or label search.
//! Model responses and text read from the desktop never become keyboard shortcuts.
use crate::{flow::Step, voice::clean};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Shortcut {
    New,
    Next,
    Previous,
    Last,
}

impl Shortcut {
    pub fn status(self) -> &'static str {
        match self {
            Self::New => "New tab · Ctrl + T sent.",
            Self::Next => "Next tab · Ctrl + Tab sent.",
            Self::Previous => "Previous tab · Ctrl + Shift + Tab sent.",
            Self::Last => "Last tab · Ctrl + 9 sent.",
        }
    }
}

fn filler(mut text: &str) -> &str {
    while let Some(tail) = [
        "bitte ", "mal ", "mir ", "doch ", "kurz ", "einmal ", "jetzt ",
    ]
    .iter()
    .find_map(|p| text.strip_prefix(p))
    {
        text = tail;
    }
    text.trim_end_matches(" bitte")
}

/// Return a fixed chord or a role-qualified label for the local UIA resolver.
/// Only the opening forms may create a tab from an indefinite noun.
pub fn command(raw: &str) -> Option<Step> {
    let words = clean(raw);
    if crate::intent::negated(&words)
        || !words
            .split_whitespace()
            .any(|w| matches!(w, "tab" | "reiter" | "registerkarte"))
    {
        return None;
    }
    let text = filler(&words).trim_start_matches("please ");
    match text {
        "next tab" | "switch to the next tab" | "switch to next tab" => {
            return Some(Step::Tab(Shortcut::Next));
        }
        "previous tab" | "switch to the previous tab" | "switch to previous tab" => {
            return Some(Step::Tab(Shortcut::Previous));
        }
        "last tab" | "switch to the last tab" | "switch to last tab" => {
            return Some(Step::Tab(Shortcut::Last));
        }
        _ => {}
    }
    if [
        "schreib",
        "tippe ",
        "tipp ",
        "diktiere ",
        "sag ",
        "wie ",
        "wo ",
        "warum ",
        "erklär",
        "suche ",
        "such ",
    ]
    .iter()
    .any(|prefix| text.starts_with(prefix))
    {
        return None;
    }
    let text = ["kannst du ", "könntest du ", "würdest du "]
        .iter()
        .find_map(|p| text.strip_prefix(p))
        .map(filler)
        .unwrap_or(text);
    let (verb, subject) = if let Some((verb, tail)) = text.split_once(' ')
        && matches!(
            verb,
            "öffne"
                | "öffnen"
                | "öffnet"
                | "eröffne"
                | "oeffne"
                | "open"
                | "erstelle"
                | "mach"
                | "mache"
                | "wechsle"
                | "wechsel"
                | "wechselt"
                | "geh"
                | "gehe"
                | "aktiviere"
                | "wähle"
                | "klicke"
                | "klick"
                | "zeige"
                | "zeig"
                | "markiere"
        ) {
        (verb, filler(tail))
    } else if let Some((body, verb)) = text.rsplit_once(' ')
        && matches!(
            verb,
            "öffnen" | "oeffnen" | "aufmachen" | "wechseln" | "klicken" | "aktivieren"
        )
    {
        (verb, filler(body))
    } else if matches!(
        text,
        "neuer tab" | "neuen tab" | "new tab" | "nächster tab" | "vorheriger tab" | "letzter tab"
    ) {
        ("", text)
    } else {
        return None;
    };
    let guide = matches!(verb, "zeige" | "zeig" | "markiere");
    let opening = matches!(
        verb,
        "" | "öffne"
            | "öffnen"
            | "öffnet"
            | "eröffne"
            | "oeffne"
            | "open"
            | "erstelle"
            | "mach"
            | "mache"
            | "aufmachen"
    );
    let subject = if matches!(verb, "mach" | "mache") {
        subject.strip_suffix(" auf")?
    } else {
        subject.trim_end_matches(" an")
    };
    let subject = subject
        .trim_end_matches(" im browser")
        .trim_start_matches("im browser ");
    let subject = ["zu ", "zum ", "zur ", "auf ", "in "]
        .iter()
        .find_map(|p| subject.strip_prefix(p))
        .map(filler)
        .unwrap_or(subject);
    let subject = subject.trim_start_matches("noch ");
    if !guide && matches!(verb, "geh" | "gehe" | "wechsel" | "wechsle") {
        match subject {
            "einen tab zurück" | "ein tab zurück" | "tab zurück" => {
                return Some(Step::Tab(Shortcut::Previous));
            }
            "einen tab weiter" | "ein tab weiter" | "tab weiter" => {
                return Some(Step::Tab(Shortcut::Next));
            }
            _ => {}
        }
    }
    let definite =
        subject.starts_with("den ") || subject.starts_with("die ") || subject.starts_with("das ");
    let noun = [
        "den ", "die ", "das ", "dem ", "einen ", "eine ", "ein ", "nen ", "the ", "a ",
    ]
    .iter()
    .find_map(|p| subject.strip_prefix(p))
    .unwrap_or(subject);
    let label = ["tab", "reiter", "registerkarte"].iter().find_map(|role| {
        if noun == *role {
            Some("")
        } else {
            noun.strip_suffix(role)
                .and_then(|v| v.strip_suffix(' '))
                .or_else(|| noun.strip_prefix(role).and_then(|v| v.strip_prefix(' ')))
        }
    })?;
    let label = if label == "browser" { "" } else { label };
    let label = label
        .trim_start_matches("mit dem namen ")
        .trim_start_matches("namens ")
        .trim_start_matches("nummer ")
        .trim_start_matches("browser ");
    match label {
        "" if opening && !definite => Some(Step::Tab(Shortcut::New)),
        "" => None,
        "neu" | "neuen" | "neuer" | "neues" | "neue" | "new" => {
            if guide {
                Some(Step::Task("Zeige mir neuer tab".into()))
            } else {
                Some(Step::Tab(Shortcut::New))
            }
        }
        "nächsten" | "nächster" | "nächste" | "next" if !guide => {
            Some(Step::Tab(Shortcut::Next))
        }
        "vorigen" | "vorherigen" | "vorheriger" | "vorherige" | "vorige" | "previous" if !guide => {
            Some(Step::Tab(Shortcut::Previous))
        }
        "letzten" | "letzter" | "letzte" | "last" if !guide => Some(Step::Tab(Shortcut::Last)),
        _ => {
            let action = if guide { "Zeige mir" } else { "Klicke auf" };
            Some(Step::Task(format!("{action} tab {label}")))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::flow::{compile, needs_planning};
    #[test]
    fn spoken_tab_actions() {
        for words in [
            "Öffne einen Tab",
            "Öffne einen neuen Tab.",
            "Mach mal bitte einen neuen Tab auf",
            "Kannst du mir bitte einen neuen Tab öffnen?",
            "Tab öffnen",
            "Öffne bitte einen neuen Tab im Browser",
            "Öffne ein neuer Tab",
            "Neuer Tab",
            "Öffne einen Browser-Tab",
        ] {
            assert_eq!(
                compile(words).unwrap(),
                [Step::Tab(Shortcut::New)],
                "{words}"
            );
        }
        for (words, key) in [
            ("Wechsle zum nächsten Tab", Shortcut::Next),
            ("Gehe einen Tab zurück", Shortcut::Previous),
            ("Wechsel zum letzten Tab", Shortcut::Last),
        ] {
            assert_eq!(compile(words).unwrap(), [Step::Tab(key)], "{words}");
        }
        for (words, label) in [
            ("Öffne den ersten Tab", "ersten"),
            ("Klick auf den dritten Tab", "dritten"),
            ("Wechsel zum zweiten Tab", "zweiten"),
            ("Öffne den YouTube-Tab", "youtube"),
            ("Klicke auf den Tab mit dem Namen GitHub", "github"),
            ("Kannst du bitte auf den zweiten Tab klicken?", "zweiten"),
            ("Wechsle zum ChatGPT-Tab", "chatgpt"),
            ("Öffne Tab Nummer 3", "3"),
        ] {
            let plan = compile(words).unwrap();
            assert_eq!(
                plan,
                [Step::Task(format!("Klicke auf tab {label}"))],
                "{words}"
            );
            assert!(!needs_planning(&words.to_lowercase(), &plan));
        }
    }

    #[test]
    fn guidance_does_not_open_a_tab() {
        for raw in [
            "Wo ist der neue Tab?",
            "Zeig mir den zweiten Tab",
            "Wie öffne ich einen Tab?",
            "Schreibe öffne einen neuen Tab",
            "Erkläre mir Tabs",
        ] {
            assert!(
                matches!(compile(raw).unwrap().front(),Some(Step::Task(s)) if !s.starts_with("Klicke")),
                "{raw}"
            );
        }
        assert!(compile("Öffne keinen neuen Tab").is_err());
        assert_eq!(
            compile("Öffne einen neuen Tab und wechsle zum ersten Tab").unwrap(),
            [
                Step::Tab(Shortcut::New),
                Step::Task("Klicke auf tab ersten".into())
            ]
        );
    }
}
