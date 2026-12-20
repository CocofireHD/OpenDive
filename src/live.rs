//! Only a stable, bounded navigation prefix may run before the final utterance.
use crate::{flow::Step, session::Task, speech::Listener, target::Target};
use std::collections::VecDeque;
use std::time::Instant;

pub struct Live {
    pub listener: Listener,
    pub ready: bool,
    pub typed: bool,
    pub target: Option<Target>,
    pub template: Task,
    pub changed_at: Option<Instant>,
    pub prior: Option<String>,
    pub cache: Option<crate::session::Warm>,

    pub pending: std::collections::VecDeque<(String, Instant)>,
    pub requests: usize,
    pub flow: Option<Plan>,
    pub early: Option<Early>,
    pub speaking: Option<String>,
}
impl Live {
    pub fn follows_focus(&self) -> bool {
        !self.typed
            && self.ready
            && self.flow.is_none()
            && !self.template.preview_only
            && self.speaking.is_none()
            && self
                .template
                .model
                .as_ref()
                .is_none_or(|m| m.local_context())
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
    pub desktop_until: Option<Instant>,
    pub queue: std::collections::VecDeque<crate::flow::Step>,
    pub switch: Option<crate::apps::Switch>,
    pub browser: Option<crate::web::Opening>,
    pub browse: Option<tokio::sync::oneshot::Receiver<anyhow::Result<String>>>,
    pub calculation: Option<tokio::sync::oneshot::Receiver<anyhow::Result<String>>>,
    pub completed: usize,
    pub answer: Option<String>,
    pub after: Instant,
    pub origin: (i32, i32),
    pub total: usize,
}

impl Plan {
    pub fn new(queue: VecDeque<Step>, origin: (i32, i32)) -> Self {
        Self {
            total: queue.len(),
            queue,
            origin,
            planner: None,
            reading: false,
            desktop_until: None,
            switch: None,
            browser: None,
            browse: None,
            calculation: None,
            completed: 0,
            after: Instant::now(),
            answer: None,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Phase {
    Waiting,
    Running,
    Done,
    Failed,
}

pub struct Early {
    pub started: Instant,
    pub step: Step,
    pub phase: Phase,
    pub since: Instant,
}

impl Early {
    // Whitelist only complete, reversible navigation clauses. A target name,
    // a file operation, free text or a model response can never dispatch here.
    fn prefix(text: &str) -> Option<Step> {
        let cleaned = crate::voice::clean(text);
        if crate::intent::negated(&cleaned) {
            return None;
        }
        let (first, _) = cleaned
            .split_once(" und ")
            .or_else(|| cleaned.strip_suffix(" und").map(|s| (s, "")))?;
        if crate::desktop::requested(first) {
            return Some(Step::Desktop);
        }
        // Only common local apps with a single, explicit name. Do not
        // run website searches, free-form plans or dictated text early.
        if let Some((verb, name)) = first.split_once(' ')
            && matches!(verb, "öffne" | "öffnen" | "starte" | "wechsle" | "wechsel")
        {
            let id =
                crate::flow::app_name(name.trim_start_matches("bitte ").trim_start_matches("zu "));
            if matches!(
                id.as_str(),
                "calculator" | "notepad" | "explorer" | "chrome" | "msedge" | "firefox" | "brave"
            ) {
                return Some(Step::Switch(id));
            }
        }
        if let Some(Step::Tab(shortcut)) = crate::tabs::command(first) {
            return Some(Step::Tab(shortcut));
        }
        if crate::intent::scroll(first).is_some()
            && first.split_whitespace().any(|w| {
                ["runter", "hoch", "rauf", "unten", "oben", "down", "up"]
                    .iter()
                    .any(|d| w.contains(d))
            })
        {
            return Some(Step::Task(first.to_owned()));
        }
        None
    }

    pub fn update(slot: &mut Option<Self>, text: &str, started: Instant) {
        if slot.as_ref().is_some_and(|e| e.phase != Phase::Waiting) {
            return;
        }
        let Some(step) = Self::prefix(text) else {
            *slot = None;
            return;
        };
        if !slot
            .as_ref()
            .is_some_and(|e| e.started == started && e.step == step)
        {
            *slot = Some(Self {
                step,
                started,
                phase: Phase::Waiting,
                since: Instant::now(),
            });
        }
    }

    pub fn reconcile(self, plan: &mut VecDeque<Step>) -> anyhow::Result<()> {
        if self.phase == Phase::Waiting {
            return Ok(());
        }
        let same = match (&self.step, plan.front()) {
            (Step::Task(a), Some(Step::Task(b))) => {
                crate::intent::scroll(a).is_some_and(|n| Some(n) == crate::intent::scroll(b))
            }
            (a, Some(b)) => a == b,
            _ => false,
        };
        anyhow::ensure!(
            self.phase == Phase::Done && same,
            "First step changed or failed. Stopped."
        );
        plan.pop_front();
        Ok(())
    }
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
        "stop listening" | "end session" | "stopp" | "stop" | "shop" | "stopp bitte"
        | "beenden" | "mikrofon aus" | "sitzung beenden" => return Command::Stop,
        "cancel"
        | "hide diagram"
        | "clear drawing"
        | "dismiss"
        | "zeichnung entfernen"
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
        "confirm" | "bestätigen" | "bestätige" | "ausführen" => return Command::Confirm,
        _ => {}
    }
    let s = s.strip_prefix("bitte ").unwrap_or(s);
    for prefix in [
        "write ",
        "type ",
        "schreibe ",
        "schreib ",
        "tippe ",
        "tipp ",
        "diktiere ",
    ] {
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
    fn streaming_prefix_is_bounded_and_consumed_once() {
        for (partial, final_text) in [
            (
                "öffne den editor und",
                "Öffne den Editor und schreibe Hallo",
            ),
            (
                "geh auf den desktop und",
                "Gehe auf den Desktop und benenne den Videos-Folder um",
            ),
            (
                "öffne ein neuer tab und",
                "Öffne einen neuen Tab und wechsle zum zweiten Tab",
            ),
            (
                "scrolle runter und",
                "Scroll nach unten und scrolle dann wieder hoch",
            ),
        ] {
            let mut slot = None;
            let now = Instant::now();
            Early::update(&mut slot, partial, now);
            let mut early = slot.unwrap();
            let mut plan = crate::flow::compile(final_text).unwrap();
            assert_eq!(plan.len(), 2, "{final_text}");
            early.phase = Phase::Done;
            early.reconcile(&mut plan).unwrap();
            assert_eq!(plan.len(), 1);
        }
        for s in [
            "geh auf den desktop",
            "öffne einen tab",
            "schreibe geh auf den desktop und",
            "nicht scrollen und",
            "scrolle nicht runter und",
            "benenne die datei x in y um und",
            "zeig mir den zweiten tab und",
            "klicke auf senden und",
            "scrolle und",
        ] {
            assert!(Early::prefix(s).is_none(), "{s}");
        }
        let mut slot = None;
        let now = Instant::now();
        Early::update(&mut slot, "scrolle runter und", now);
        Early::update(&mut slot, "scrolle runter und nicht", now);
        assert!(slot.is_none());
        Early::update(&mut slot, "scrolle runter und", now);
        let mut early = slot.unwrap();
        early.phase = Phase::Done;
        assert!(
            early
                .reconcile(&mut crate::flow::compile("Scroll hoch und klicke auf Hilfe").unwrap())
                .is_err()
        );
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
