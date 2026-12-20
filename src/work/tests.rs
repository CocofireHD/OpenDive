use super::*;
use crate::{
    model::{self, Provider},
    research::Mode,
    web::Site,
};

fn sample() -> Page {
    let rows = [
        ("Rust für Anfänger", 1200),
        ("Rust im Alltag", 4500),
        ("Ein Server in Rust", 92000),
        ("Cargo erklärt", 600),
        ("Rust ohne Macros", 3500),
    ];
    Page {
        name: "Videoliste".into(),
        rows: rows
            .into_iter()
            .map(|(name, n)| Row {
                label: name.into(),
                detail: format!("{name} · {n} Aufrufe · vor 2 Tagen"),
                metric: format!("{n} Aufrufe"),
                video: None,
                ctr: None,
            })
            .collect(),
    }
}

fn reading() -> Job {
    Job {
        brief: vec!["Vergleiche die ersten fünf Videos nach Aufrufen.".into()],
        pages: vec![],
        gather: Some(Pending::run(async { Ok(sample()) })),
        thinking: None,
        answer: None,
        model: None,
        status: "Lese".into(),
        save: false,
        saved: None,
        offset: 0,
        requested: Some(5),
        touched: Instant::now(),
    }
}

#[test]
fn commands_and_live_transcripts() {
    use Request::*;
    let input = [
        (
            "suche auf youtube nach rust und vergleiche die ersten fünf videos",
            Start(Source::Search(Site::YouTube, "rust".into())),
        ),
        (
            "Öffne GitHub und suche nach OpenDive und vergleiche die ersten drei Projekte.",
            Start(Source::Search(Site::GitHub, "opendive".into())),
        ),
        (
            "mach daraus eine tabelle mit einem farbigen diagramm",
            Export,
        ),
        ("Fass das in einem Satz zusammen.", Revise),
        ("analysiere diese seite", Start(Source::Current)),
        ("nimm diese seite dazu", Add),
        ("was würdest du als nächstes tun", Revise),
        (
            "gehe zu meinem youtube-kanal und analysiere meine letzten fünf videos",
            Start(Source::Studio),
        ),
        ("zurück zur ersten aufgabe", Select(0)),
        ("was hast du bisher herausgefunden", Recall),
        (
            "vergleiche die ersten fünf videos auf dieser seite",
            Start(Source::Current),
        ),
        ("wie sieht es mit den thumbnails aus", Revise),
        (
            "recherchiere open source und fasse die ersten drei treffer zusammen",
            Start(Source::Research("open source".into())),
        ),
    ];
    assert_eq!(
        request::parse(
            "Suche auf X nach Skydive und fasse die ersten fünf Beiträge zusammen",
            false
        ),
        Some(Start(Source::Search(Site::X, "skydive".into())))
    );
    assert_eq!(
        request::parse(
            "Zur Analyse, entwirf einen Wochenplan mit täglichen Übungen",
            true
        ),
        Some(Revise)
    );
    assert!(!request::export("analysiere diese tabelle"));
    assert!(request::export(
        "vergleiche diese seite und erstelle eine tabelle"
    ));
    for (s, r) in input {
        assert_eq!(request::parse(s, true), Some(r), "{s}");
    }
    for s in [
        "scrolle weiter nach unten",
        "Öffne einen Tab",
        "Öffne YouTube im Hintergrund und scrolle runter",
        "Wechsle zu Chrome",
        "Analysiere beide Bildschirme",
        "schreibe analysiere diese seite",
        "erstelle keine tabelle",
        "Pausiere das Video",
        "zeige mir ein diagramm zum stromkreislauf",
        "klicke auf diese tabelle",
        "stopp",
        "Bestätigen",
    ] {
        assert_eq!(request::parse(s, true), None, "{s}");
    }
    assert_eq!(request::count("die letzten fünf videos"), Some(5));
    assert_eq!(request::count("die ersten 12 repos"), Some(12));
    assert_eq!(request::count("erstelle einen 7 tage plan"), None);
    assert_eq!(request::parse("Mach daraus eine Tabelle", false), None);
}

#[test]
fn metric_is_grounded_and_localized() {
    for (raw, value) in [
        ("1,2 Mio. Aufrufe", Some(1200000.)),
        ("3.4K views · 2 days ago", Some(3400.)),
        ("1.301 Aufrufe", Some(1301.)),
        ("1 301 Aufrufe", Some(1301.)),
        ("78 Tsd. Aufrufe", Some(78000.)),
        ("2.3k Stars", Some(2300.)),
        ("0 Aufrufe", Some(0.)),
        ("2026 · vor 2 Tagen", None),
        ("kein Wert", None),
        ("1.2.3 Aufrufe", None),
        ("2:03 views", None),
    ] {
        assert_eq!(
            report::metric(&Row::plain("12:09".into(), raw.into())).map(|(_, n)| n),
            value,
            "{raw}"
        );
    }
}

#[tokio::test]
async fn steering_and_cancel_are_scoped() {
    let http = model::client().unwrap();
    let mut work = Work {
        jobs: vec![reading(), reading()],
        selected: 0,
    };
    let submit = |w: &mut Work, s: &str| w.submit(s, None, None, &http, Mode::Auto);
    submit(&mut work, "Mach daraus eine Tabelle mit Diagramm");
    assert!(work.jobs[0].save);
    assert!(work.jobs[0].gather.is_some());
    submit(&mut work, "Fass das in einem Satz zusammen");
    assert_eq!(work.jobs[0].brief.len(), 2);
    assert!(submit(&mut work, "scrolle nach unten").is_none());
    submit(&mut work, "Aufgabe zwei");
    assert!(!work.jobs[1].save);
    submit(&mut work, "Aufgabe eins");
    submit(&mut work, "Analyse abbrechen");
    assert!(!work.jobs[0].working() && !work.jobs[0].save && work.jobs[1].working());
    tokio::task::yield_now().await;
    assert!(work.poll(&http).unwrap().contains("Task 2"));
    assert_eq!(work.jobs[1].total(), 5);
    assert!(work.jobs[1].answer.is_some());
    assert!(!work.working());
}

#[tokio::test]
async fn collapse_duplicates_keep_previous_evidence_and_respect_offline() {
    let http = model::client().unwrap();
    let mut work = Work {
        jobs: vec![reading()],
        selected: 0,
    };
    let denied = work
        .submit(
            "Recherchiere Rust und vergleiche die ersten drei Quellen",
            None,
            None,
            &http,
            Mode::Off,
        )
        .unwrap();
    assert!(denied.contains("is off"));
    assert_eq!(work.jobs.len(), 1);
    tokio::task::yield_now().await;
    work.poll(&http);
    work.jobs[0].gather = Some(Pending::run(async { Ok(sample()) }));
    tokio::task::yield_now().await;
    assert!(work.poll(&http).unwrap().contains("already captured"));
    assert_eq!(work.jobs[0].pages.len(), 1);
    let mut second = sample();
    second.name = "Neue Quelle".into();
    work.jobs[0].gather = Some(Pending::run(async { Ok(second) }));
    tokio::task::yield_now().await;
    work.poll(&http);
    assert_eq!(work.jobs[0].total(), 10);
    work.jobs[0].touched = Instant::now() - Duration::from_secs(601);
    work.poll(&http);
    assert!(work.jobs.is_empty());
}

#[test]
fn workbook_uses_only_comparable_metrics() {
    let mut page = sample();
    let a = report::fallback(std::slice::from_ref(&page));
    let (book, chart) = report::workbook(&[], std::slice::from_ref(&page), &a).unwrap();
    assert!(book.starts_with(b"PK") && chart);
    page.rows[0].metric = "100 Stars".into();
    assert!(
        !report::workbook(&[], std::slice::from_ref(&page), &a)
            .unwrap()
            .1
    );
    page.rows = vec![Row::plain("=3+3".into(), "21.05.2024".into())];
    assert!(!report::workbook(&[], &[page], &a).unwrap().1);
    assert!(parse_reply(r#"{"kurz":"fake","details":"x","belege":[8]}"#, 5).is_err());
}

#[tokio::test]
#[ignore = "Uses a local Ollama model and saves a synthetic workbook under target/"]
async fn local_ollama_and_spreadsheet() -> Result<()> {
    let http = model::client()?;
    let mut job = reading();
    job.model = Some(Model::new(Provider::Ollama, "qwen3.5:4b".into())?);
    let mut work = Work {
        jobs: vec![job],
        selected: 0,
    };
    work.submit(
        "Berücksichtige vor allem welches Video die meisten Aufrufe hat und nenne dessen Titel",
        None,
        None,
        &http,
        Mode::Auto,
    );
    while work.working() {
        if let Some(msg) = work.poll(&http) {
            println!("{msg}");
        }
        tokio::time::sleep(Duration::from_millis(40)).await;
    }
    let job = &mut work.jobs[0];
    let answer = job.answer.as_ref().unwrap();
    println!("{answer:?}");
    assert!(
        answer.kurz.contains("Server")
            && answer.belege.contains(&3)
            && !answer.details.contains("No model analysis")
    );
    job.pages[0].rows[1].label = "=1+2".into();
    job.pages[0].rows[2].ctr = Some(4.3);
    let (bytes, chart) = report::workbook(&job.brief, &job.pages, answer)?;
    assert!(chart);
    let file = report::write_new(std::path::Path::new("target/check084"), &bytes)?;
    println!("{}", file.display());
    Ok(())
}

#[tokio::test]
async fn result_recall_and_editor_are_scoped_to_the_selected_job() {
    let http = model::client().unwrap();
    let mut work = Work {
        jobs: vec![reading()],
        selected: 0,
    };
    let cmd = "Schreib das Ergebnis in den Editor";
    assert!(work.for_editor(cmd).unwrap().is_err());
    tokio::task::yield_now().await;
    work.poll(&http);
    let first = work.for_editor(cmd).unwrap().unwrap();
    assert!(first.contains("Ein Server in Rust") && first.contains("92000"));
    assert!(
        work.for_editor("Schreib das Ergebnis in den Chat")
            .is_none()
    );
    let details = work
        .submit("Mehr Details", None, None, &http, Mode::Auto)
        .unwrap();
    assert!(details.contains("Range"));
    assert!(
        work.submit("Zeig mir das Ergebnis", None, None, &http, Mode::Auto)
            .unwrap()
            .contains(&first)
    );
}

#[test]
fn english_analysis_followups() {
    assert_eq!(
        request::parse("Analyze this window", false),
        Some(Request::Start(Source::Current))
    );
    assert_eq!(request::parse("Add this page", true), Some(Request::Add));
    assert_eq!(
        request::parse("What did you find?", true),
        Some(Request::Recall)
    );
    assert_eq!(
        request::parse("Export to Excel", true),
        Some(Request::Export)
    );
    assert_eq!(request::parse("Do not analyze this window", false), None);
    assert_eq!(request::parse("Type analyze this window", false), None);
}
