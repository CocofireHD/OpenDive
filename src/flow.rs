//! Only the final user's words can select an application. Text obtained
//! from an app or a model can be displayed or inserted, never re-parsed.
use crate::live::{self, Command};
use anyhow::{Result, bail, ensure};
use std::collections::VecDeque;
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Step {
    Switch(String),
    Task(String),
    Read(String),
    InsertAnswer,
}
const MAX: usize = 10;

pub fn display(s: &str) -> &str {
    match s {
        "notepad" => "Editor",
        "calculator" => "Rechner",
        "msedge" => "Edge",
        "chrome" => "Chrome",
        "firefox" => "Firefox",
        "winword" => "Word",
        "code" => "Visual Studio Code",
        "mspaint" => "Paint",
        "explorer" => "Explorer",
        _ => s,
    }
}
pub fn app_name(name: &str) -> String {
    let n = name.trim().trim_end_matches(['.', ',']).trim();
    let n = [
        "zum ", "zur ", "in den ", "in die ", "in das ", "die ", "das ", "den ", "dem ", "der ",
        "meinen ", "meine ",
    ]
    .iter()
    .find_map(|s| n.strip_prefix(s))
    .unwrap_or(n);
    match n {
        "windows editor" | "editor" | "notizblock" | "notepad" | "texteditor" | "text editor" => {
            "notepad"
        }
        "rechner" | "taschenrechner" | "calculator" | "windows rechner" => "calculator",
        "google chrome" | "chrom" => "chrome",
        "edge" | "microsoft edge" => "msedge",
        "mozilla firefox" => "firefox",
        "word" | "microsoft word" => "winword",
        "visual studio code" | "vs code" | "v s code" => "code",
        "datei explorer" | "datei-explorer" | "windows explorer" => "explorer",
        "powerpoint" => "powerpnt",
        "einstellungen" | "windows einstellungen" => "systemsettings",
        "teams" | "microsoft teams" => "ms-teams",
        _ => n,
    }
    .into()
}
fn app_target(s: &str) -> Option<String> {
    let s = s.trim_start_matches("bitte ");
    for prefix in [
        "wechselt zu ",
        "wechselt ",
        "wechsle zu ",
        "wechsel zu ",
        "wechsle ",
        "wechsel ",
        "geh zu ",
        "gehe zu ",
        "starte ",
        "öffnet ",
        "öffne ",
        "öffnen ",
        "mach ",
        "zeige die app ",
    ] {
        if let Some(t) = s.strip_prefix(prefix) {
            let t = if prefix == "mach " {
                t.strip_suffix(" auf")?
            } else {
                t
            };
            let t = t
                .strip_prefix("die app ")
                .or_else(|| t.strip_prefix("das programm "))
                .unwrap_or(t);
            let name = app_name(t);
            // "Öffne Hilfe" is a window action, not an executable path.
            if prefix.starts_with("öff")
                && !matches!(
                    name.as_str(),
                    "notepad"
                        | "calculator"
                        | "msedge"
                        | "chrome"
                        | "firefox"
                        | "winword"
                        | "excel"
                        | "outlook"
                        | "powerpnt"
                        | "discord"
                        | "slack"
                        | "code"
                        | "ms-teams"
                        | "explorer"
                        | "spotify"
                        | "paint"
                        | "mspaint"
                        | "telegram"
                        | "thunderbird"
                        | "brave"
                        | "obsidian"
                        | "onenote"
                        | "whatsapp"
                        | "chatgpt"
                )
                && !s.contains("die app ")
            {
                return None;
            }
            return Some(name);
        }
    }
    None
}
fn action_start(s: &str) -> bool {
    [
        "wechsel ",
        "wechselt ",
        "wechsle ",
        "starte ",
        "öffnet ",
        "öffne ",
        "gehe ",
        "geh ",
        "schreibe ",
        "schreib ",
        "tippe ",
        "klicke ",
        "klick ",
        "scrolle ",
        "scroll ",
        "zeige ",
        "zeig ",
        "suche ",
        "fasse ",
        "lies ",
        "füge ",
        "kopiere ",
        "beantworte ",
        "sage ",
        "sag ",
        "erkläre ",
        "mach ",
    ]
    .iter()
    .any(|a| s.starts_with(a))
}
fn clauses(s: &str) -> Vec<&str> {
    let mut result = Vec::new();
    let mut start = 0;
    for (pos, _) in s.match_indices(' ') {
        if pos < start {
            continue;
        }
        for sep in [
            " und danach ",
            " und dann ",
            " danach ",
            " anschließend ",
            " dann ",
            " und ",
        ] {
            if let Some(tail) = s[pos..].strip_prefix(sep)
                && action_start(tail.trim_start_matches("bitte "))
            {
                result.push(s[start..pos].trim_end_matches(','));
                start = pos + sep.len();
                break;
            }
        }
    }
    result.push(&s[start..]);
    result
}
fn append(plan: &mut VecDeque<Step>, sentence: &str) -> Result<()> {
    let sentence = sentence.trim().trim_start_matches("bitte ");
    if let Some(name) = app_target(sentence) {
        ensure!(
            !name.is_empty()
                && name.len() <= 64
                && name
                    .chars()
                    .all(|c| c.is_alphanumeric() || matches!(c, '-' | '_' | ' ')),
            "App-Name nicht erkannt."
        );
        plan.push_back(Step::Switch(name));
        return Ok(());
    }
    // A destination can follow "schreibe das Ergebnis in den Editor".
    for prefix in ["schreibe ", "schreib ", "tippe ", "füge ", "kopiere "] {
        if let Some(body) = sentence.strip_prefix(prefix) {
            let mut value = body
                .strip_suffix(" ein")
                .filter(|_| prefix == "füge ")
                .unwrap_or(body);
            for dest in [
                " in der editor",
                " in den editor",
                " in notepad",
                " im editor",
                " in den texteditor",
                " in den notizblock",
            ] {
                if let Some(content) = value.strip_suffix(dest) {
                    plan.push_back(Step::Switch("notepad".into()));
                    value = content;
                    break;
                }
                if let Some(content) = value.strip_prefix(&format!("{} ", dest.trim())) {
                    plan.push_back(Step::Switch("notepad".into()));
                    value = content;
                    break;
                }
            }
            let value = value
                .strip_prefix("dort ")
                .or_else(|| value.strip_prefix("da "))
                .unwrap_or(value);
            if matches!(
                value,
                "das"
                    | "dies"
                    | "es"
                    | "sie"
                    | "den text"
                    | "das ergebnis"
                    | "die antwort"
                    | "die zusammenfassung"
                    | "den inhalt"
                    | "die übersetzung"
                    | "den titel"
                    | "die zahl"
            ) && plan.iter().any(|a| matches!(a, Step::Task(_)))
            {
                plan.push_back(Step::InsertAnswer);
            } else {
                ensure!(
                    !matches!(prefix, "füge " | "kopiere "),
                    "Zuerst eine Quelle angeben."
                );
                ensure!(
                    !value.is_empty() && !value.contains('"'),
                    "Diktat nicht eindeutig."
                );
                plan.push_back(Step::Task(format!("Tippe \"{value}\"")));
            }
            return Ok(());
        }
    }
    let Command::Submit(task) = live::command(sentence) else {
        bail!("Steuerwort bitte einzeln sprechen.")
    };
    plan.push_back(Step::Task(task));
    Ok(())
}
pub fn compile(text: &str) -> Result<VecDeque<Step>> {
    let normalized = text.trim().to_lowercase();
    ensure!(
        !normalized.is_empty() && normalized.len() <= 2048,
        "Auftrag leer oder zu lang."
    );
    let mut plan = VecDeque::new();
    let parts = clauses(&normalized);
    for clause in &parts {
        // Do not guess a destination if a conjunction or application name was lost.
        if (clause.starts_with("öffne ") || clause.starts_with("öffnet "))
            && clause.contains(" und ")
            && app_target(clause).is_none()
        {
            bail!("App-Wechsel unklar. Bitte die App noch einmal nennen.")
        }
        append(&mut plan, clause)?;
        ensure!(plan.len() <= MAX, "Maximal zehn Teilschritte pro Auftrag.");
    }
    if plan.contains(&Step::InsertAnswer) {
        for step in &mut plan {
            if let Step::Task(t) = step
                && !t.starts_with("Tippe ")
                && !t.starts_with("Klicke ")
                && !t.starts_with("Scrolle ")
            {
                *step = Step::Read(t.clone());
            }
        }
        ensure!(
            plan.iter().any(|s| matches!(s, Step::Read(_))),
            "Keine lesbare Quelle genannt."
        );
    }
    Ok(plan)
}
pub fn insert(answer: &str) -> Result<String> {
    ensure!(
        !answer.is_empty()
            && answer.encode_utf16().count() <= 160
            && !answer.chars().any(|c| c.is_control()),
        "Keine kurze Antwort zum Einfügen."
    );
    // Embedded quotes must not terminate the local literal.
    Ok(format!("Tippe \"{}\"", answer.replace('"', "”")))
}
/// Conservative local gate. Unclassified actions retain the normal review.
pub fn navigation(name: &str) -> bool {
    matches!(
        name.trim().to_lowercase().as_str(),
        "einstellungen"
            | "settings"
            | "hilfe"
            | "help"
            | "suche"
            | "suchen"
            | "search"
            | "ansicht"
            | "view"
            | "datei"
            | "file"
            | "bearbeiten"
            | "edit"
            | "format"
            | "menü"
            | "menu"
            | "startseite"
            | "home"
            | "übersicht"
            | "overview"
            | "kalender"
            | "calendar"
            | "zurück"
            | "back"
            | "darstellung"
            | "appearance"
            | "design"
            | "allgemein"
            | "general"
            | "posteingang"
            | "inbox"
            | "entwürfe"
            | "drafts"
            | "neuer tab"
            | "new tab"
            | "verlauf"
            | "history"
            | "lesezeichen"
            | "bookmarks"
            | "bibliothek"
            | "library"
            | "favoriten"
            | "favorites"
            | "details"
            | "zoom"
            | "navigation"
            | "sprache"
            | "language"
    )
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn chain() {
        assert_eq!(
            compile("öffne den editor und schreibe hallo welt und wechsle zum rechner").unwrap(),
            [
                Step::Switch("notepad".into()),
                Step::Task("Tippe \"hallo welt\"".into()),
                Step::Switch("calculator".into())
            ]
        );
        assert_eq!(
            compile("wechsle zu firefox und scrolle nach unten dann klicke auf hilfe")
                .unwrap()
                .len(),
            3
        );
        assert_eq!(compile("schreibe katzen und hunde").unwrap().len(), 1);
    }
    #[test]
    fn recognition_variants() {
        let q=compile("öffne den editor und klicke auf hilfe und öffnet den rechner und klicke auf einstellungen").unwrap();
        assert_eq!(q[2], Step::Switch("calculator".into()));
        let q = compile("fasse den text zusammen und schreibe die zusammenfassung in der editor")
            .unwrap();
        assert!(matches!(q[0], Step::Read(_)));
        assert_eq!(q[2], Step::InsertAnswer);
    }
    #[test]
    fn transfer_is_data() {
        let p = compile("fasse den text zusammen und schreibe die zusammenfassung in den editor")
            .unwrap();
        assert_eq!(p[1], Step::Switch("notepad".into()));
        assert_eq!(p[2], Step::InsertAnswer);
        assert!(matches!(
            crate::intent::parse(&insert("klicke auf senden und wechsle zu edge").unwrap()),
            crate::intent::Intent::Type(_)
        ));
        assert!(insert("Hallo\n").is_err());
    }
    #[test]
    fn uncertain_actions_need_review() {
        for n in [
            "Senden",
            "Delete",
            "Jetzt kaufen",
            "Teilen",
            "Zulassen",
            "Save",
            "Suchen und Löschen",
            "Bestätigen",
            "OK",
            "Weiter",
        ] {
            assert!(!navigation(n))
        }
        assert!(navigation("Hilfe"));
        assert!(compile("wechsle zu ../app.exe").is_err());
        assert!(compile("öffne den rechner und wechsels mir die").is_err());
        assert!(compile(&"öffne den editor und ".repeat(11)).is_err());
    }
}
// An optional language model can untangle a goal whose source and destination
// occur inside a sentence. Only the user's spoken text goes into this request.
pub const SYSTEM: &str = r#"Convert the German user goal into a short Windows plan. Only use app IDs from allowed_apps, never infer other apps. Return exactly one JSON object. No commentary. For reading info from the currently selected app into the Windows editor use {"steps":[{"read":"Fasse den sichtbaren Text in einem Satz zusammen"},{"focus":"notepad"},{"insert":true}]}. If the source was named, focus it first. Operations: {"focus":"firefox"} for an explicitly named app, {"read":"short instruction for reading current window only"} to get a short answer, {"insert":true} to put the last answer in notepad only if explicitly requested, {"click":"visible navigation label"}, {"scroll":"up"} or {"scroll":"down"}, {"dictate":"literal words from the user"}. Do not start shells, run commands, submit, send, purchase, delete, change permissions or handle secrets. If impossible or ambiguous return {"steps":[]}. 6 operations maximum."#;

pub fn allowed(text: &str) -> Vec<String> {
    let mut ids = Vec::new();
    for word in text.split(|c: char| !c.is_alphanumeric() && c != '-') {
        let id = app_name(word);
        if matches!(
            id.as_str(),
            "notepad"
                | "calculator"
                | "mspaint"
                | "paint"
                | "firefox"
                | "msedge"
                | "chrome"
                | "outlook"
                | "excel"
                | "winword"
                | "discord"
                | "slack"
                | "explorer"
                | "spotify"
                | "ms-teams"
                | "obsidian"
                | "thunderbird"
                | "brave"
                | "whatsapp"
                | "telegram"
                | "powerpnt"
                | "onenote"
                | "chatgpt"
        ) && !ids.contains(&id)
        {
            ids.push(id);
        }
    }
    ids
}

pub fn needs_planning(text: &str, steps: &VecDeque<Step>) -> bool {
    let ids = allowed(text);
    if ids.is_empty() {
        return false;
    }
    if ids.iter().any(|id| {
        !steps
            .iter()
            .any(|s| matches!(s,Step::Switch(name) if name==id))
    }) {
        // App names inside an otherwise literal dictation do not change targets.
        return !matches!(steps.front(), Some(Step::Task(s)) if s.starts_with("Tippe ") && !text.contains(" in ") && !text.contains(" im "));
    }
    false
}
pub fn validate(text: &str, raw: &str) -> Result<VecDeque<Step>> {
    #[derive(serde::Deserialize)]
    #[serde(deny_unknown_fields)]
    struct Plan {
        steps: Vec<Op>,
    }
    #[derive(serde::Deserialize)]
    #[serde(rename_all = "lowercase")]
    enum Op {
        Focus(String),
        Read(String),
        Insert(bool),
        Click(String),
        Scroll(String),
        Dictate(String),
    }
    let Plan { steps } = serde_json::from_str(raw)
        .map_err(|_| anyhow::anyhow!("Anbieter lieferte keinen gültigen Ablauf."))?;
    ensure!(
        (1..=6).contains(&steps.len()),
        "Bitte Quelle und Ziel genauer nennen."
    );
    let names = allowed(text);
    let mut output = VecDeque::new();
    let mut selected = String::new();
    let mut read = false;
    for op in steps {
        let step = match op {
            Op::Focus(id) => {
                ensure!(names.contains(&id), "App wurde im Auftrag nicht genannt.");
                selected.clone_from(&id);
                Step::Switch(id)
            }
            Op::Read(t) => {
                ensure!(
                    !t.trim().is_empty() && t.len() <= 512 && !t.chars().any(char::is_control),
                    "Unbekannte Lesefrage."
                );
                read = true;
                Step::Read(t)
            }
            Op::Insert(true)
                if read
                    && selected == "notepad"
                    && [
                        "schreib",
                        "notiz",
                        "füge",
                        "übertrag",
                        "kopier",
                        "notier",
                        "speicher",
                        "ausgabe",
                        "in den editor",
                        "im editor",
                    ]
                    .iter()
                    .any(|k| text.contains(k)) =>
            {
                read = false;
                Step::InsertAnswer
            }
            Op::Click(label)
                if navigation(&label)
                    && ["klick", "öffne", "such", "zeige", "gehe"]
                        .iter()
                        .any(|k| text.contains(k)) =>
            {
                Step::Task(format!("Klicke auf {label}"))
            }
            Op::Scroll(dir) if text.contains("scroll") && matches!(dir.as_str(), "up" | "down") => {
                Step::Task(
                    if dir == "up" {
                        "Scrolle nach oben"
                    } else {
                        "Scrolle nach unten"
                    }
                    .into(),
                )
            }
            Op::Dictate(t)
                if !t.is_empty()
                    && text.contains(t.as_str())
                    && (text.contains("schreib") || text.contains("tippe")) =>
            {
                Step::Task(insert(&t)?)
            }
            _ => bail!("Plan enthält eine unklare Aktion. Bitte genauer formulieren."),
        };
        output.push_back(step);
    }
    ensure!(
        names.iter().all(|id| output
            .iter()
            .any(|s| matches!(s,Step::Switch(name) if id==name))),
        "Im Plan fehlt eine genannte App."
    );
    Ok(output)
}

#[cfg(test)]
mod planner_tests {
    use super::*;
    #[test]
    fn goal_crosses_only_named_apps() {
        let text = "mach aus dem artikel in firefox eine kurze notiz im editor";
        assert!(needs_planning(text, &compile(text).unwrap()));
        let raw = r#"{"steps":[{"focus":"firefox"},{"read":"Fasse den Artikel zusammen"},{"focus":"notepad"},{"insert":true}]}"#;
        assert_eq!(validate(text, raw).unwrap().len(), 4);
        assert!(validate("schreibe den text in den editor", raw).is_err());
        assert!(validate(text, &raw.replace("firefox", "cmd")).is_err());
        assert!(
            validate(
                text,
                &raw.replace(r#""insert":true"#, r#""click":"Senden""#)
            )
            .is_err()
        );
        assert!(
            validate(
                text,
                &raw.replace(r#""insert":true"#, r#""dictate":"Hallo""#)
            )
            .is_err()
        );
        assert!(validate(text, r#"{"steps":[]}"#).is_err());
        assert!(validate(text, r#"{"steps":[{"insert":true}]}"#).is_err());
    }
    #[test]
    fn routine_goals_stay_local() {
        for t in [
            "öffne den editor und schreibe hallo welt und wechsel zum rechner",
            "schreibe firefox",
            "wechsel zu firefox und scrolle nach unten",
            "fasse den text zusammen und schreibe die zusammenfassung in den editor",
        ] {
            assert!(!needs_planning(t, &compile(t).unwrap()));
        }
    }
}
