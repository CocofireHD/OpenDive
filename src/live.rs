//! Only a final utterance can submit a task or authorize a displayed action.
use crate::{session::Task, speech::Listener, target::Target};
use std::time::Instant;

pub struct Live {
    pub listener: Listener,
    pub ready: bool,
    pub typed: bool,
    pub target: Option<Target>,
    pub template: Task,
    pub reviewed: Option<Instant>,
    pub changed_at: Option<Instant>,
    pub prior: Option<String>,
    pub cache: Option<crate::session::Warm>,

    pub pending: std::collections::VecDeque<(String, Instant)>,
    pub requests: usize,
    pub flow: Option<Plan>,
    pub speaking: Option<String>,
}
impl Live {
    pub fn follows_focus(&self) -> bool {
        !self.typed
            && self.ready
            && self.flow.is_none()
            && self.reviewed.is_none()
            && !self.template.preview_only
            && self.speaking.is_none()
            && self.template.model.as_ref().is_none_or(|m| {
                m.provider == crate::model::Provider::Ollama
                    && !m.name.to_lowercase().contains("cloud")
            })
    }
}
pub fn crosses_focus_change(started: Instant, changed: Option<Instant>) -> bool {
    changed.is_some_and(|at| started <= at)
}
type Planner =
    tokio::sync::oneshot::Receiver<anyhow::Result<std::collections::VecDeque<crate::flow::Step>>>;
pub struct Plan {
    pub planner: Option<Planner>,
    pub reading: bool,
    pub queue: std::collections::VecDeque<crate::flow::Step>,
    pub switch: Option<crate::apps::Switch>,
    pub browser: Option<crate::web::Opening>,
    pub calculation: Option<tokio::sync::oneshot::Receiver<anyhow::Result<String>>>,
    pub completed: usize,
    pub answer: Option<String>,
    pub after: Instant,
    pub origin: (i32, i32),
    pub total: usize,
}

#[derive(Debug, PartialEq)]
pub enum Command {
    Stop,
    Cancel,
    Confirm,
    Submit(String),
}

pub fn command(raw: &str) -> Command {
    let s = raw.trim();
    match s {
        // A short standalone "Stopp" can be decoded as "Shop". Prefer
        // terminating the session to accidentally submitting a new task.
        "stopp" | "stop" | "shop" | "stopp bitte" | "beenden" | "mikrofon aus"
        | "sitzung beenden" => return Command::Stop,
        "zeichnung entfernen"
        | "diagramm schließen"
        | "skizze weg"
        | "zeichnung weg"
        | "ausblenden"
        | "markierung entfernen"
        | "markierung weg"
        | "abbrechen"
        | "nein"
        | "verwerfen"
        | "vergiss es" => return Command::Cancel,
        "bestätigen" | "bestätige" | "ausführen" => return Command::Confirm,
        _ => {}
    }
    let s = s.strip_prefix("bitte ").unwrap_or(s);
    for prefix in ["schreibe ", "schreib ", "tippe ", "tipp ", "diktiere "] {
        if let Some(text) = s.strip_prefix(prefix) {
            return Command::Submit(format!("Tippe \"{text}\""));
        }
    }
    let s = s.strip_suffix(" bitte").unwrap_or(s);
    let direction = match s {
        "nach oben" | "hoch scrollen" | "scrollen nach oben" | "scroll nach oben"
        | "scrolle nach oben" | "scrolle hoch" | "nach oben scrollen" => Some("oben"),
        "nach unten"
        | "runter scrollen"
        | "scrollen nach unten"
        | "scroll nach unten"
        | "scrolle nach unten"
        | "scrolle runter"
        | "nach unten scrollen" => Some("unten"),
        _ => None,
    };
    if let Some(d) = direction {
        return Command::Submit(format!("Scrolle nach {d}"));
    }
    for (prefix, normalized) in [
        ("klicke auf ", "Klicke auf "),
        ("klick auf ", "Klicke auf "),
        ("klicke ", "Klicke auf "),
        ("öffne ", "Klicke auf "),
        ("öffnet ", "Klicke auf "),
        ("öffnen ", "Klicke auf "),
        ("open ", "Klicke auf "),
        ("zeige mir ", "Zeige mir "),
        ("zeig mir ", "Zeige mir "),
        ("zeige ", "Zeige mir "),
        ("wo ist ", "Zeige mir "),
        ("wo finde ich ", "Zeige mir "),
    ] {
        if let Some(name) = s.strip_prefix(prefix) {
            let label = ["die ", "das ", "den ", "dem ", "der "]
                .iter()
                .find_map(|p| name.strip_prefix(p))
                .unwrap_or(name);
            return Command::Submit(format!("{normalized}{label}"));
        }
    }
    Command::Submit(s.into())
}
pub fn may_approve(reviewed: Option<Instant>, started: Instant) -> bool {
    reviewed.is_some_and(|shown| started > shown && started.duration_since(shown).as_secs() < 15)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_a_separate_confirmation_counts() {
        let now = Instant::now();
        assert!(!may_approve(None, now));
        assert!(!may_approve(Some(now), now));
        assert!(may_approve(
            Some(now),
            now + std::time::Duration::from_secs(1)
        ));
        assert!(!may_approve(
            Some(now),
            now + std::time::Duration::from_secs(15)
        ));
        assert_eq!(command("bestätigen"), Command::Confirm);
        assert_ne!(command("bitte bestätigen"), Command::Confirm);
        assert_eq!(
            command("schreibe bestätigen"),
            Command::Submit("Tippe \"bestätigen\"".into())
        );
        assert_eq!(command("shop"), Command::Stop);
    }
    #[test]
    fn no_retargeting_in_flight() {
        let now = Instant::now();
        assert!(!crosses_focus_change(now, None));
        assert!(crosses_focus_change(now, Some(now)));
        assert!(crosses_focus_change(
            now,
            Some(now + std::time::Duration::from_secs(1))
        ));
        assert!(!crosses_focus_change(
            now + std::time::Duration::from_secs(1),
            Some(now)
        ));
    }
    #[test]
    fn natural_commands() {
        assert_eq!(
            command("zeige mir den kalender"),
            Command::Submit("Zeige mir kalender".into())
        );
        assert_eq!(
            command("öffne die einstellungen"),
            Command::Submit("Klicke auf einstellungen".into())
        );
        assert_eq!(
            command("wie kann ich den farbton ändern"),
            Command::Submit("wie kann ich den farbton ändern".into())
        );
    }
}
