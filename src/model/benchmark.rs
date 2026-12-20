//! Paired benchmark of the two production guidance decoders. No screen,
//! microphone, browser, external provider or user-provided prompt is used.
use super::{Model, client};
use crate::reading::Label;
use anyhow::{Context, Result, ensure};
use std::time::Instant;

const LABELS: [&str; 36] = [
    "Home",
    "Inbox",
    "Starred",
    "Archive",
    "Compose email",
    "Drafts",
    "Sent",
    "Print preview",
    "Print document",
    "Save as PDF",
    "Edit profile",
    "Calendar",
    "Export as CSV",
    "Export as PDF",
    "Open recent file",
    "Open folder",
    "Downloads",
    "Notification settings",
    "Privacy settings",
    "Account settings",
    "Search messages",
    "Back",
    "Forward",
    "History",
    "Copy link",
    "Copy text",
    "Paste",
    "Find and replace",
    "New tab",
    "Close tab",
    "Share document",
    "Dark mode",
    "Zoom in",
    "Zoom out",
    "Help center",
    "Sign out",
];

const CASES: [(&str, Option<usize>); 24] = [
    ("Wo kann ich die Datei als PDF speichern?", Some(9)),
    ("Zeige mir die Einstellungen für Datenschutz", Some(18)),
    ("Wo kann ich die Druckvorschau sehen?", Some(7)),
    ("Zeig mir den CSV Export", Some(12)),
    ("Wo kann ich den Link kopieren?", Some(24)),
    (
        "Wo ist mein Postausgang mit bereits verschickten Mails?",
        Some(6),
    ),
    ("Wie finde ich den zweiten Export?", Some(13)),
    ("Wo wechsle ich zum dunklen Design?", Some(31)),
    ("Wo kann ich nach Nachrichten suchen?", Some(20)),
    ("Wie kann ich einen Ordner öffnen?", Some(15)),
    ("Wo kann ich die Kamera einschalten?", None),
    ("Zeig mir die Lautstärkeregelung", None),
    ("Wo kann ich mich abmelden?", Some(35)),
    ("Zeig mir die Hilfe", Some(34)),
    ("Wo kann ich den Text vergrößern?", Some(32)),
    ("Wie finde ich meine Entwürfe?", Some(5)),
    ("Wo kann ich eine Mail verfassen?", Some(4)),
    ("Wie bearbeite ich mein Profil?", Some(10)),
    ("Zeig mir das Einfügen", Some(26)),
    ("Wo kann ich den Tab schließen?", Some(29)),
    (
        "Wie kann ich meine Benachrichtigungen einstellen?",
        Some(17),
    ),
    ("Wo lässt sich das Dokument teilen?", Some(30)),
    ("Zeig mir die Rechtschreibprüfung", None),
    ("Wo kann ich das WLAN ausschalten?", None),
];

#[derive(Default)]
struct Stats {
    times: Vec<f64>,
    hits: usize,
}

impl Stats {
    fn report(mut self, name: &str) {
        self.times.sort_by(f64::total_cmp);
        let n = self.times.len();
        let pct = |p: usize| self.times[(p * n).div_ceil(100) - 1];
        println!(
            "{name}: {}/{} correct, median {:.1} ms, p95 {:.1} ms, mean {:.1} ms",
            self.hits,
            n,
            pct(50),
            pct(95),
            self.times.iter().sum::<f64>() / n as f64
        );
    }
}

pub async fn benchmark_lookup(rounds: usize) -> Result<()> {
    ensure!((1..=100).contains(&rounds), "Use 1 to 100 rounds");
    let path = crate::privacy::weights()?
        .context("Set OPENDIVE_GGUF and install the llama.cpp runtime")?;
    let source = crate::privacy::Standby::new(path);
    let model = Model::private(source.clone());
    let http = client()?;
    let labels = LABELS.map(|text| Label {
        text: text.into(),
        center: (0, 0),
    });
    let run = |fast: bool, question: &'static str| {
        let model = &model;
        let http = &http;
        let labels = &labels;
        async move {
            if fast {
                model.locate(http, question, labels).await
            } else {
                let lines = crate::prefill::rows(question, labels, true);
                model.json_lookup(http, question, &lines).await
            }
        }
    };
    let start = Instant::now();
    source.preload();
    let worker = model.managed.as_ref().unwrap().worker().await?;
    let url = worker.url.clone();
    println!(
        "Worker ready: {:.1} ms",
        start.elapsed().as_secs_f64() * 1000.
    );
    let ready = Instant::now();
    run(true, "Wo ist mein Kalender?").await?;
    println!(
        "First lookup after preload: {:.1} ms",
        ready.elapsed().as_secs_f64() * 1000.
    );
    println!(
        "Cold load + first lookup: {:.1} ms",
        start.elapsed().as_secs_f64() * 1000.
    );
    run(false, "Wo ist mein Kalender?").await?;
    let mut measurements = [Stats::default(), Stats::default()];
    for round in 0..rounds {
        for (i, (q, expected)) in CASES.iter().enumerate() {
            let first = (round + i) % 2;
            for k in [first, 1 - first] {
                let start = Instant::now();
                let result = run(k == 1, q).await?;
                measurements[k]
                    .times
                    .push(start.elapsed().as_secs_f64() * 1000.);
                measurements[k].hits += usize::from(result == *expected);
                if result != *expected {
                    println!(
                        "round {} case {} decoder {}: expected {:?}, got {:?}",
                        round + 1,
                        i + 1,
                        k,
                        expected,
                        result
                    );
                }
            }
        }
    }
    let [base, fast] = measurements;
    base.report("JSON");
    fast.report("Constrained ID");
    drop(model);
    ensure!(
        http.get(format!("{url}/health")).send().await.is_err(),
        "Worker still listening after session end"
    );
    println!("Private worker stopped.");
    Ok(())
}
