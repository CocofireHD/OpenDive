//! Session-local referents. No coordinates, raw audio, screenshots or persisted history.
use crate::{calculator, model::Action, target::Target, web::Site};
use std::{
    collections::VecDeque,
    time::{Duration, Instant},
};
#[derive(Default)]
pub struct Conversation {
    last: Option<Instant>,
    site: Option<Site>,
    source: Option<Target>,
    value: Option<String>,
    windows: std::collections::HashMap<String, crate::apps::Window>,
    turns: VecDeque<(String, String)>,
}
impl Conversation {
    pub fn clear(&mut self) {
        *self = Self::default();
    }
    pub fn focus(&mut self, t: Option<Target>) {
        if !matches!((self.source,t),(Some(a),Some(b)) if a.same_window(b)) {
            self.site = None;
            self.turns.clear();
        }
        self.source = t;
    }
    pub fn visited(&mut self, site: Site, t: Target) {
        self.focus(Some(t));
        self.site = Some(site);
        self.last = Some(Instant::now());
    }
    pub fn switched(&mut self, name: &str, t: Target) {
        self.focus(Some(t));
        self.windows.insert(
            name.into(),
            crate::apps::Window {
                hwnd: t.hwnd,
                pid: t.pid,
            },
        );
        self.last = Some(Instant::now());
    }
    pub fn switch(&self, name: String) -> crate::apps::Switch {
        let prefer = self.windows.get(&name).copied();
        crate::apps::Switch::new(name).prefer(prefer)
    }
    pub fn number(&mut self, v: &str) {
        self.value = compact_number(v);
        self.last = Some(Instant::now());
    }
    pub fn remember(&mut self, task: &str, answer: &str) {
        if task.starts_with("Tippe ") || answer.is_empty() {
            return;
        }
        self.turns.push_back((
            task.chars().take(180).collect(),
            answer.chars().take(160).collect(),
        ));
        if self.turns.len() > 12 {
            self.turns.pop_front();
        }
        self.last = Some(Instant::now());
    }
    pub fn recall(&self, text: &str) -> Option<String> {
        if self
            .last
            .is_none_or(|t| t.elapsed() > Duration::from_secs(600))
        {
            return None;
        }
        let s = text.trim().trim_end_matches(['.', '!', '?']).to_lowercase();
        match s.as_str() {
            "what was the last result"
            | "what was the result"
            | "repeat the result"
            | "was war das ergebnis"
            | "was war das letzte ergebnis"
            | "wie war das ergebnis"
            | "was war das ergebnis nochmal"
            | "wie viel war das nochmal"
            | "wiederhole das ergebnis" => self
                .value
                .as_ref()
                .map(|n| format!("The last result was {n}.")),
            "repeat your answer"
            | "say that again"
            | "what did you say"
            | "wiederhole deine antwort"
            | "sag das nochmal"
            | "was hast du gesagt"
            | "wiederhole die letzte antwort" => self.turns.back().map(|(_, a)| a.clone()),
            _ => None,
        }
    }
    pub fn history(&self, task: &str) -> Vec<Action> {
        let words = task.to_lowercase();
        let follow = words.split_whitespace().any(|w| {
            matches!(
                w,
                "it" | "that"
                    | "previous"
                    | "again"
                    | "shorter"
                    | "longer"
                    | "why"
                    | "davon"
                    | "dazu"
                    | "dort"
                    | "darüber"
                    | "das"
                    | "diesen"
                    | "diese"
                    | "vorher"
                    | "letzte"
                    | "nochmal"
                    | "damit"
                    | "weiter"
                    | "dann"
                    | "jetzt"
                    | "warum"
                    | "genauer"
                    | "darauf"
                    | "kürzer"
                    | "länger"
                    | "ersten"
                    | "zweiten"
                    | "vorhin"
                    | "sie"
                    | "ihn"
                    | "es"
                    | "und"
            )
        });
        if !follow {
            return vec![];
        }
        self.turns
            .iter()
            .map(|(q, a)| Action::Answer {
                text: format!("Question: {q}\nAnswer: {a}"),
            })
            .collect()
    }
    pub fn resolve(&mut self, raw: &str, t: Option<Target>) -> String {
        if self
            .last
            .is_some_and(|at| at.elapsed() > Duration::from_secs(600))
        {
            self.clear();
        }
        self.focus(t);
        let active = self.site.filter(|site| {
            site.active()
                .is_some_and(|a| t.is_some_and(|b| a.same_window(b)))
        });
        if crate::desktop::rename_request(raw) {
            return raw.trim().trim_end_matches(['.', '!', '?', ',']).to_owned();
        }
        self.expand(raw, active)
    }
    fn expand(&self, raw: &str, site: Option<Site>) -> String {
        let normalized = raw.trim().to_lowercase();
        let mut s = normalized.trim_end_matches(['.', '!', '?', ',']);
        while let Some(tail) = [
            "äh, ",
            "ähm, ",
            "äh ",
            "ähm ",
            "bitte ",
            "und jetzt ",
            "und dann ",
            "jetzt ",
            "dann ",
            "als nächstes ",
        ]
        .iter()
        .find_map(|p| s.strip_prefix(p))
        {
            s = tail;
        }
        if let Some(value) = &self.value {
            if let Some(expr) = math(s, value) {
                return expr;
            }
            if matches!(
                s,
                "schreibe das ergebnis in den editor"
                    | "schreib das in den editor"
                    | "schreibe das in den editor"
                    | "kopiere das ergebnis in den editor"
            ) {
                return format!("öffne den editor und schreibe {value}");
            }
        }
        if let Some(site) = site {
            for prefix in [
                "such dort nach ",
                "suche dort nach ",
                "suche nach ",
                "such nach ",
                "such da nach ",
            ] {
                if let Some(query) = s.strip_prefix(prefix)
                    && !query.contains(" auf ")
                    && !query.contains(" bei ")
                    && crate::research::explicit(s).is_none()
                {
                    return format!("suche auf {} nach {query}", site.name().to_lowercase());
                }
            }
        }
        if site == Some(Site::YouTube) && !s.contains("nicht") {
            let extended = format!("{s} video");
            if crate::controls::selector(&extended).is_some_and(|sel| sel.role == "video")
                && !s.contains(" auf ")
                && !s.contains(" bei ")
                && !s.contains(" und ")
            {
                let guide = s.starts_with("zeig") || s.starts_with("markier");
                let verb = if guide { "zeige mir" } else { "öffne" };
                let mut subject = s;
                for prefix in [
                    "öffne ",
                    "öffnet ",
                    "öffnen ",
                    "starte ",
                    "spiel ",
                    "spiele ",
                    "zeig mir ",
                    "zeige mir ",
                    "markiere ",
                    "nimm ",
                ] {
                    if let Some(rest) = s.strip_prefix(prefix) {
                        subject = rest;
                        break;
                    }
                }
                let subject = subject.trim_end_matches(" ab");
                let noun = subject
                    .strip_suffix(" video")
                    .or_else(|| subject.strip_suffix(" ergebnis"))
                    .unwrap_or(subject);
                let ord = noun.trim_start_matches("das ").trim_start_matches("den ");
                if !ord.contains(' ')
                    && crate::controls::selector(&format!("{ord} video")).is_some()
                {
                    return format!("{verb} das {ord} video");
                }
            }
        }
        s.into()
    }
}
fn compact_number(v: &str) -> Option<String> {
    let s = v.trim();
    (!s.is_empty() && s.len() <= 8 && s.bytes().all(|b| b.is_ascii_digit())).then(|| s.to_string())
}
fn math(s: &str, v: &str) -> Option<String> {
    let tail = s.trim_start_matches("rechne ");
    let expr = if let Some((_, op, rest)) = [
        ("teile das ergebnis durch ", "geteilt durch"),
        ("teile das durch ", "geteilt durch"),
        ("dividiere das durch ", "geteilt durch"),
        ("multipliziere das mit ", "mal"),
        ("multipliziere das ergebnis mit ", "mal"),
        ("mal ", "mal"),
        ("plus ", "plus"),
        ("minus ", "minus"),
        ("geteilt durch ", "geteilt durch"),
    ]
    .iter()
    .find_map(|(p, op)| tail.strip_prefix(p).map(|r| (p, op, r)))
    {
        format!("{v} {op} {rest}")
    } else {
        let rest = tail
            .strip_prefix("das ergebnis ")
            .or_else(|| tail.strip_prefix("das "))?;
        format!("{v} {rest}")
    };
    calculator::parse(&expr).map(|_| expr)
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn separated_video_turns() {
        let c = Conversation::default();
        for input in [
            "Öffne das erste Video.",
            "öffnet das erste video",
            "und jetzt das erste",
            "spiel das erste video ab",
        ] {
            let s = c.expand(input, Some(Site::YouTube));
            assert_eq!(s, "öffne das erste video");
            assert!(
                matches!(&crate::flow::compile(&s).unwrap()[0],crate::flow::Step::Task(t) if t=="Klicke auf erste video")
            );
        }
        assert_eq!(
            c.expand("such dort nach katzen", Some(Site::YouTube)),
            "suche auf youtube nach katzen"
        );
        assert_eq!(
            c.expand("suche nach katzen im web", Some(Site::YouTube)),
            "suche nach katzen im web"
        );
        assert_ne!(c.expand("das erste", None), "öffne das erste video");
        assert_eq!(
            c.expand("öffne das erste video nicht", Some(Site::YouTube)),
            "öffne das erste video nicht"
        );
    }
    #[test]
    fn long_session_and_value_reuse() {
        let mut c = Conversation::default();
        for n in 0..30 {
            c.remember(&format!("frage {n}"), "antwort");
        }
        assert_eq!(c.history("mehr dazu").len(), 12);
        assert!(c.history("neues thema").is_empty());
        c.number("108");
        assert_eq!(
            c.recall("Was war das letzte Ergebnis?").as_deref(),
            Some("The last result was 108.")
        );
        assert_eq!(c.recall("Sag das nochmal").as_deref(), Some("antwort"));
        assert!(c.recall("schreibe das ergebnis").is_none());
        assert_eq!(
            c.expand("teile das Ergebnis durch sechs", None),
            "108 geteilt durch sechs"
        );
        c.number("18");
        assert_eq!(c.expand("multipliziere das mit fünf", None), "18 mal fünf");
        c.number("90");
        assert_eq!(c.expand("und jetzt plus drei", None), "90 plus drei");
        c.number("4 und sende etwas");
        assert_eq!(c.expand("plus drei", None), "plus drei");
        c.clear();
        assert!(c.history("mehr dazu").is_empty());
    }
}
