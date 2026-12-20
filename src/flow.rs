//! Only the final user's words can select an application. Text obtained
//! from an app or a model can be displayed or inserted, never re-parsed.
use crate::live::{self, Command};
use anyhow::{Result, bail, ensure};
use std::collections::VecDeque;
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Step {
    Switch(String),
    Browse(crate::browse::Batch),
    Tab(crate::tabs::Shortcut),
    Desktop,
    Rename(crate::desktop::Rename),
    Calculate(crate::calculator::Expression),
    Website(crate::web::Site),
    Search(crate::web::Site, String),
    Task(String),
    Read(String),
    InsertAnswer,
}
const MAX: usize = 10;

pub fn display(s: &str) -> &str {
    match s {
        "notepad" => "Notepad",
        "calculator" => "Calculator",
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
        "chat gpt" | "chat g p t" | "chat g. p. t." => "chatgpt",
        "diskord" | "disk ort" | "dis cord" => "discord",
        "sportifi" | "sportify" | "sportiv i" | "spot if i" | "spotty fi" => "spotify",
        "visual studio code" | "vs code" | "v s code" => "code",
        "datei explorer" | "datei-explorer" | "windows explorer" => "explorer",
        "powerpoint" => "powerpnt",
        "settings" | "windows settings" | "einstellungen" | "windows einstellungen" => {
            "systemsettings"
        }
        "teams" | "microsoft teams" => "ms-teams",
        _ => n,
    }
    .into()
}
fn app_target(s: &str) -> Option<String> {
    let s = s.trim_start_matches("bitte ");
    for prefix in [
        "fokussiere ",
        "fokussier ",
        "fokussiert ",
        "focus ",
        "open ",
        "switch to ",
        "launch ",
        "aktiviere ",
        "hole ",
        "wechselt zu ",
        "wechselt ",
        "wechsle zu ",
        "wechsel zu ",
        "wechsle ",
        "wechsel ",
        "geh zu ",
        "gehe zu ",
        "starte ",
        "startet ",
        "oeffne ",
        "öffnet ",
        "öffne ",
        "öffnen ",
        "mach ",
        "zeige die app ",
    ] {
        if let Some(t) = s.strip_prefix(prefix) {
            let t = if prefix == "mach " {
                t.strip_suffix(" auf")?
            } else if prefix == "hole " {
                t.strip_suffix(" in den vordergrund")?
            } else {
                t
            };
            let t = t
                .strip_prefix("die app ")
                .or_else(|| t.strip_prefix("das programm "))
                .unwrap_or(t);
            let name = app_name(t);
            // "Öffne Hilfe" is a window action, not an executable path.
            if (prefix.starts_with("öff") || matches!(prefix, "open " | "switch to " | "launch "))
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
                && crate::apps::candidates(&name).is_empty()
                && crate::apps::installed(&name).is_none()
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
        "fokussiere ",
        "fokussier ",
        "open ",
        "switch to ",
        "launch ",
        "aktiviere ",
        "hole ",
        "click ",
        "type ",
        "write ",
        "show me ",
        "rechne ",
        "rechnen ",
        "rechnet ",
        "berechne ",
        "kalkuliere ",
        "oeffne ",
        "starte bitte ",
        "markiere ",
        "wo kann ich ",
        "wo finde ich ",
        "wo ist ",
        "wie kann ich ",
        "umkreise ",
        "öffnen ",
        "startet ",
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
        "pausier",
        "spiel weiter",
        "spiele weiter",
        "drück",
        "scroll",
        "runterscroll",
        "hochscroll",
        "benenn",
        "zeige ",
        "zeig ",
        "suche ",
        "such ",
        "fasse ",
        "lies ",
        "füge ",
        "kopiere ",
        "beantworte ",
        "sage ",
        "sag ",
        "erkläre ",
        "mach ",
        "neuer tab",
        "nächster tab",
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
            " and then ",
            " and ",
            " then ",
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
            "Unrecognized app name."
        );
        plan.push_back(Step::Switch(name));
        return Ok(());
    }
    // A destination can follow "schreibe das Ergebnis in den Editor".
    for prefix in [
        "type ",
        "write ",
        "schreibe ",
        "schreib ",
        "tippe ",
        "füge ",
        "kopiere ",
    ] {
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
            ) && plan
                .iter()
                .any(|a| matches!(a, Step::Task(_) | Step::Calculate(_)))
            {
                plan.push_back(Step::InsertAnswer);
            } else {
                ensure!(
                    !matches!(prefix, "füge " | "kopiere "),
                    "Specify a source first."
                );
                ensure!(
                    !value.is_empty() && !value.contains('"'),
                    "Ambiguous dictation."
                );
                plan.push_back(Step::Task(format!("Tippe \"{value}\"")));
            }
            return Ok(());
        }
    }
    let Command::Submit(task) = live::command(sentence) else {
        bail!("Speak control words separately.")
    };
    plan.push_back(Step::Task(task));
    Ok(())
}
fn polite_command(raw: &str) -> Option<String> {
    let trim = |mut s: &str| {
        while let Some(t) = ["bitte ", "doch ", "mir ", "mal ", "kurz ", "einmal "]
            .iter()
            .find_map(|p| s.strip_prefix(p))
        {
            s = t;
        }
        s.trim_end_matches(" bitte").to_owned()
    };
    let s = raw
        .trim_start_matches("kannst du ")
        .trim_start_matches("könntest du ")
        .trim_start_matches("würdest du ");
    let text = trim(s);
    let (verb, name) = if let Some((verb, name)) = text.split_once(' ')
        && matches!(
            verb,
            "klicke"
                | "klick"
                | "drück"
                | "drücke"
                | "öffne"
                | "öffnet"
                | "oeffne"
                | "zeige"
                | "zeig"
        ) {
        (verb, trim(name))
    } else if let Some((name, verb)) = text.rsplit_once(' ')
        && matches!(verb, "klicken" | "drücken" | "öffnen")
        && ![
            "wie ", "wo ", "warum ", "wann ", "schreib", "tippe ", "zeige ", "zeig ", "suche ",
            "such ",
        ]
        .iter()
        .any(|p| name.starts_with(p))
        && (s != raw
            || name.starts_with("auf ")
            || matches!(name, "neuen tab" | "einen tab" | "einen neuen tab")
            || navigation(name))
    {
        (verb, trim(name))
    } else {
        return None;
    };
    if crate::intent::negated(&name) {
        return None;
    }
    match verb {
        "zeige" | "zeig" => Some(format!("zeige mir {name}")),
        "öffne" | "öffnet" | "oeffne" | "öffnen" => Some(format!("öffne {name}")),
        _ => {
            let name = name.trim_start_matches("auf ").trim_end_matches(" an");
            Some(format!("klicke auf {}", trim(name)))
        }
    }
}

pub fn compile(text: &str) -> Result<VecDeque<Step>> {
    let raw = text
        .trim()
        .trim_end_matches(['.', '?', '!', ','])
        .to_lowercase();
    let mut normalized = raw.as_str();
    while let Some(tail) = ["please ", "ähm, ", "äh, ", "ähm ", "äh ", "bitte "]
        .iter()
        .find_map(|p| normalized.strip_prefix(p))
    {
        normalized = tail;
    }
    if let Some(tail) = normalized.strip_prefix("und ")
        && action_start(tail.trim_start_matches("dann "))
    {
        normalized = tail.trim_start_matches("dann ");
    }
    let normalized = normalized
        .replace("zeig mir, ", "zeig mir ")
        .replace("zeige mir, ", "zeige mir ");
    ensure!(
        !normalized.is_empty() && normalized.len() <= 2048,
        "Empty or oversized request."
    );
    let mut plan = VecDeque::new();
    let parts = clauses(&normalized);
    let mut background = false;
    for (index, clause) in parts.iter().enumerate() {
        let mut clause = clause
            .trim_start_matches("bitte ")
            .trim_start_matches("please ");
        if !clause.starts_with("type ") && !clause.starts_with("write ") {
            ensure!(
                !crate::intent::negated_english(clause),
                "Negated command. No action taken."
            );
        }
        if index == 0
            && let Some(request) = [
                " im hintergrund",
                " mit browse",
                " mit opencode browse",
                " mit open code browse",
            ]
            .iter()
            .find_map(|suffix| clause.strip_suffix(suffix))
            && [
                "öffne ",
                "öffnen ",
                "mach ",
                "mache ",
                "gehe auf ",
                "geh auf ",
                "suche ",
                "such ",
            ]
            .iter()
            .any(|p| request.starts_with(p))
        {
            background = true;
            clause = request;
        }
        let polite = polite_command(clause);
        let clause = polite.as_deref().unwrap_or(clause);
        if crate::intent::negated(clause)
            && (action_start(clause)
                || clause.contains(" tab ")
                || clause.contains("scroll")
                || clause.contains("pausier"))
            && ![
                "schreibe ",
                "schreib ",
                "tippe ",
                "suche ",
                "such ",
                "erkläre ",
                "fasse ",
                "lies ",
            ]
            .iter()
            .any(|p| clause.starts_with(p))
        {
            bail!("Negated command. No action taken.");
        }
        if crate::desktop::requested(clause) {
            plan.push_back(Step::Desktop);
            ensure!(plan.len() <= MAX, "Up to ten steps per command.");
            continue;
        }
        if let Some(rename) = crate::desktop::Rename::parse(clause, text)? {
            plan.push_back(Step::Rename(rename));
            ensure!(plan.len() <= MAX, "Up to ten steps per command.");
            continue;
        }
        if let Some(step) = crate::tabs::command(clause) {
            plan.push_back(step);
            ensure!(plan.len() <= MAX, "Up to ten steps per command.");
            continue;
        }
        if let Some(expr) = crate::calculator::parse(clause) {
            if !matches!(plan.back(),Some(Step::Switch(name)) if name=="calculator") {
                plan.push_back(Step::Switch("calculator".into()));
            }
            plan.push_back(Step::Calculate(expr));
            ensure!(plan.len() <= MAX, "Up to ten steps per command.");
            continue;
        }
        let utterance = clause;
        let prior = match plan.back() {
            Some(Step::Website(site)) => Some(*site),
            _ => None,
        };
        if let Some((site, query)) = crate::web::search_command(utterance, prior) {
            if prior == Some(site) {
                plan.pop_back();
            }
            plan.push_back(Step::Search(site, query.to_owned()));
            ensure!(plan.len() <= MAX, "Up to ten steps per command.");
            continue;
        }
        if crate::controls::selector(utterance).is_some_and(|s| s.role == "video")
            && [
                "öffne ",
                "öffnet ",
                "starte ",
                "spiele ",
                "spiel ",
                "klicke ",
                "klick ",
                "zeige ",
                "zeig ",
                "markiere ",
            ]
            .iter()
            .any(|p| utterance.starts_with(p))
            && !utterance.contains("nicht ")
            && (utterance.contains("auf youtube")
                || utterance.contains("auf you tube")
                || utterance.contains("bei youtube"))
        {
            if !matches!(
                plan.back(),
                Some(
                    Step::Website(crate::web::Site::YouTube)
                        | Step::Search(crate::web::Site::YouTube, _)
                )
            ) {
                plan.push_back(Step::Website(crate::web::Site::YouTube));
            }
            let verb = if utterance.starts_with("zeig") || utterance.starts_with("markiere") {
                "Zeige mir"
            } else {
                "Klicke auf"
            };
            let subject = utterance
                .split_once(' ')
                .map_or(utterance, |(_, subject)| subject);
            plan.push_back(Step::Task(format!("{verb} {subject}")));
            ensure!(plan.len() <= MAX, "Up to ten steps per command.");
            continue;
        }
        if let Some(site) = crate::web::command(clause) {
            ensure!(plan.len() < MAX, "Up to ten steps per command.");
            plan.push_back(Step::Website(site));
            continue;
        }
        // Do not guess a destination if a conjunction or application name was lost.
        if (clause.starts_with("öffne ") || clause.starts_with("öffnet "))
            && clause.contains(" und ")
            && app_target(clause).is_none()
        {
            bail!("Unclear switch. Repeat the app name.")
        }
        append(&mut plan, clause)?;
        ensure!(plan.len() <= MAX, "Up to ten steps per command.");
    }
    if background {
        return Ok([Step::Browse(crate::browse::Batch::parse(plan)?)].into());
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
            plan.iter()
                .any(|s| matches!(s, Step::Read(_) | Step::Calculate(_))),
            "No readable source named."
        );
    }
    Ok(plan)
}
pub fn insert(answer: &str) -> Result<String> {
    ensure!(
        !answer.is_empty()
            && answer.encode_utf16().count() <= 160
            && !answer.chars().any(|c| c.is_control()),
        "No short answer to insert."
    );
    // Embedded quotes must not terminate the local literal.
    Ok(format!("Tippe \"{}\"", answer.replace('"', "”")))
}
/// Routine navigation labels that can be independently rechecked in the foreground app.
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
            | "downloads"
            | "benachrichtigungen"
            | "notifications"
            | "profil"
            | "profile"
            | "konto"
            | "account"
            | "kontakte"
            | "contacts"
            | "dokumente"
            | "documents"
            | "bilder"
            | "pictures"
            | "videos"
            | "musik"
            | "music"
            | "aktualisieren"
            | "neu laden"
            | "reload"
            | "refresh"
            | "vollbild"
            | "fullscreen"
            | "abbrechen"
            | "cancel"
    )
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn playback_scroll_click_chain() {
        let q =
            compile("Pausiere das Video und klicke auf Einstellungen und scroll wieder nach oben")
                .unwrap();
        assert_eq!(q.len(), 3);
        assert!(
            matches!(&q[0],Step::Task(t) if crate::media::Playback::parse(t)==Some(crate::media::Playback::Pause))
        );
        assert!(
            matches!(&q[1],Step::Task(t) if matches!(crate::intent::parse(t),crate::intent::Intent::Label{guide:false,explicit:true,..}))
        );
        assert!(matches!(&q[2],Step::Task(t) if crate::intent::scroll(t)==Some(3)));
    }
    #[test]
    fn search_and_select() {
        let steps =
            compile("Öffne YouTube und suche nach Katzen und öffne das zweite Video").unwrap();
        assert_eq!(
            steps[0],
            Step::Search(crate::web::Site::YouTube, "katzen".into())
        );
        assert!(matches!(steps[1],Step::Task(ref s) if s=="Klicke auf zweite video"));
        assert_eq!(steps.len(), 2);
    }
    #[test]
    fn video_and_guide() {
        for verb in ["öffne", "zeige mir"] {
            let v = compile(&format!(
                "{verb} das erste Video, das du auf YouTube findest"
            ))
            .unwrap();
            assert!(matches!(v[0], Step::Website(crate::web::Site::YouTube)));
            let Step::Task(ref s) = v[1] else { panic!() };
            assert_eq!(s.starts_with("Zeige"), verb == "zeige mir");
        }
        assert!(matches!(
            crate::intent::parse("Wo kann ich das exportieren?"),
            crate::intent::Intent::Label {
                guide: true,
                name: "exportieren",
                ..
            }
        ));
    }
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
    fn websites_route_before_window_search() {
        let open = Step::Website(crate::web::Site::YouTube);
        for words in [
            "öffne youtube",
            "öffne you tube und",
            "eröffne you tube",
            "oeffne youtube",
        ] {
            let plan = compile(words).unwrap();
            assert!(!needs_planning(words, &plan));
            assert_eq!(plan.len(), 1);
            assert_eq!(plan[0], open);
        }
        assert_eq!(
            compile("öffne you tube und scrolle nach unten").unwrap(),
            [open, Step::Task("Scrolle nach unten".into())]
        );
        assert!(matches!(
            compile("schreibe öffne youtube").unwrap()[0],
            Step::Task(_)
        ));
        assert!(matches!(compile("öffne hilfe").unwrap()[0], Step::Task(_)));
    }
    #[test]
    fn calculation_in_context() {
        for t in [
            "öffne den rechner und rechne 3 plus 4 aus",
            "öffne den taschenrechner und berechne drei plus vier",
            "was ist 3+4",
        ] {
            let q = compile(t).unwrap();
            assert!(
                matches!(q.as_slices().0,[Step::Switch(id),Step::Calculate(e)] if id=="calculator" && e.label()=="3 + 4")
            );
        }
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
    fn calculation_transfer() {
        let steps =
            compile("rechne neun mal vier und schreibe das ergebnis in den editor").unwrap();
        assert!(matches!(steps[1], Step::Calculate(_)));
        assert_eq!(steps[2], Step::Switch("notepad".into()));
        assert_eq!(steps[3], Step::InsertAnswer);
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
    fn uncertain_actions_are_not_automatic() {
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
pub const SYSTEM: &str = r#"Convert the user goal into a short Windows plan. Only use app IDs from allowed_apps, never infer other apps. Return exactly one JSON object. No commentary. For reading info from the currently selected app into the Windows editor use {"steps":[{"read":"Summarize the visible text in one sentence"},{"focus":"notepad"},{"insert":true}]}. If the source was named, focus it first. Operations: {"focus":"firefox"} for an explicitly named app, {"read":"short instruction for reading current window only"} to get a short answer, {"insert":true} to put the last answer in notepad only if explicitly requested, {"click":"visible navigation label"}, {"scroll":"up"} or {"scroll":"down"}, {"dictate":"literal words from the user"}. Do not start shells, run commands, submit, send, purchase, delete, change permissions or handle secrets. If impossible or ambiguous return {"steps":[]}. 6 operations maximum."#;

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
    if steps.len() == 1
        && (crate::media::Playback::parse(text).is_some() || crate::intent::scroll(text).is_some())
    {
        return false;
    }
    let ids = allowed(text);
    if ids.is_empty()
        || steps
            .iter()
            .any(|s| matches!(s, Step::Website(_) | Step::Search(..) | Step::Tab(_) | Step::Desktop | Step::Rename(_) | Step::Browse(_))
                || matches!(s, Step::Task(t) if t.starts_with("Klicke auf tab ") || t.starts_with("Zeige mir tab ")))
    {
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
        .map_err(|_| anyhow::anyhow!("The provider returned an invalid plan."))?;
    ensure!(
        (1..=6).contains(&steps.len()),
        "Specify the source and destination."
    );
    let names = allowed(text);
    let mut output = VecDeque::new();
    let mut selected = String::new();
    let mut read = false;
    for op in steps {
        let step = match op {
            Op::Focus(id) => {
                ensure!(
                    names.contains(&id),
                    "This app was not named in your request."
                );
                selected.clone_from(&id);
                Step::Switch(id)
            }
            Op::Read(t) => {
                ensure!(
                    !t.trim().is_empty() && t.len() <= 512 && !t.chars().any(char::is_control),
                    "Invalid reading request."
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
            _ => bail!("The plan contains an ambiguous action. Please be more specific."),
        };
        output.push_back(step);
    }
    ensure!(
        names.iter().all(|id| output
            .iter()
            .any(|s| matches!(s,Step::Switch(name) if id==name))),
        "The plan left out an app you named."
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
    fn english_voice_commands() {
        let q = compile("Please open Notepad and type hello world").unwrap();
        assert_eq!(q[0], Step::Switch("notepad".into()));
        assert_eq!(q[1], Step::Task("Tippe \"hello world\"".into()));
        assert!(compile("do not open calculator").is_err());
        assert!(compile("please don't open a new tab").is_err());
        assert!(matches!(
            compile("open a new tab").unwrap()[0],
            Step::Tab(crate::tabs::Shortcut::New)
        ));
        assert!(matches!(
            compile("next tab").unwrap()[0],
            Step::Tab(crate::tabs::Shortcut::Next)
        ));
        assert_eq!(
            compile("switch to calculator").unwrap()[0],
            Step::Switch("calculator".into())
        );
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
