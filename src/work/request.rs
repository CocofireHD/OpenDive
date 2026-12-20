use crate::{
    intent, voice,
    web::{self, Site},
};

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Source {
    Current,
    Search(Site, String),
    Studio,
    Research(String),
}
#[derive(Debug, PartialEq, Eq)]
pub(super) enum Request {
    Start(Source),
    Add,
    Revise,
    Export,
    Recall,
    Details,
    File,
    Select(usize),
    Cancel,
}

pub(super) fn count(s: &str) -> Option<usize> {
    let words = [
        "null", "eins", "zwei", "drei", "vier", "fünf", "sechs", "sieben", "acht", "neun", "zehn",
    ];
    let mut prev = "";
    for token in s.split_whitespace() {
        if matches!(
            token,
            "videos"
                | "ergebnisse"
                | "treffer"
                | "einträge"
                | "artikel"
                | "posts"
                | "projekte"
                | "beiträge"
                | "repositories"
                | "repos"
                | "zeilen"
                | "links"
                | "quellen"
                | "produkte"
                | "angebote"
        ) && let Some(n) = words
            .iter()
            .position(|v| *v == prev)
            .or_else(|| prev.parse::<usize>().ok())
        {
            return Some(n);
        }
        prev = token;
    }
    None
}

fn mentions_table(s: &str) -> bool {
    s.split_whitespace().any(|w| {
        matches!(
            w,
            "tabelle"
                | "excel"
                | "exceldatei"
                | "xls"
                | "xlsx"
                | "arbeitsmappe"
                | "diagramm"
                | "diagramme"
                | "balkendiagramm"
                | "säulendiagramm"
                | "chart"
                | "charts"
                | "spreadsheet"
                | "tabellenkalkulation"
        )
    }) || s.contains("als datei")
}
pub(super) fn export(s: &str) -> bool {
    mentions_table(s)
        && ([
            "mach ",
            "mache ",
            "erstell ",
            "erstelle ",
            "speicher ",
            "speichere ",
            "füge ",
            "pack ",
            "packe ",
            "exportier ",
            "exportiere ",
            "lege ",
            "ergänze ",
        ]
        .iter()
        .any(|p| s.starts_with(p) || s.contains(&format!(" {p}")))
            || [
                " als ",
                " in eine ",
                " in einer ",
                " mit einem diagramm",
                " mit diagramm",
                " mit einem chart",
            ]
            .iter()
            .any(|v| s.contains(v)))
}
fn site_search(s: &str) -> Option<(Site, String)> {
    let mut prior = None;
    for part in s.split(" und ") {
        let clause = part.trim_start_matches("dann ");
        if let Some((site, term)) = web::search_command(clause, prior)
            && matches!(site, Site::GitHub | Site::YouTube | Site::X)
        {
            return Some((site, term.to_owned()));
        }
        prior = web::command(clause).or(prior);
    }
    None
}

pub(super) fn parse(text: &str, ongoing: bool) -> Option<Request> {
    let normalized = voice::clean(text)
        .replace("you tube", "youtube")
        .replace("git hub", "github");
    let s = normalized
        .trim_start_matches("please ")
        .trim_start_matches("can you ")
        .trim_start_matches("bitte ")
        .trim_start_matches("kannst du ")
        .trim_start_matches("könntest du ")
        .trim_start_matches("bitte ")
        .trim_start_matches("und ")
        .trim_start_matches("dann ")
        .trim_end_matches(" bitte");
    if s.is_empty()
        || intent::negated(s)
        || [
            "type ",
            "write ",
            "click ",
            "schreib ",
            "schreibe ",
            "tipp ",
            "tippe ",
            "diktiere ",
            "klicke ",
            "klick ",
            "markiere ",
            "zeige mir wo ",
        ]
        .iter()
        .any(|p| s.starts_with(p))
    {
        return None;
    }
    if ongoing {
        match s {
            "export to excel" | "save as an excel workbook" => return Some(Request::Export),
            "task one"
            | "task 1"
            | "zurück zur ersten aufgabe"
            | "zurück zum ersten auftrag"
            | "aufgabe eins"
            | "aufgabe 1" => return Some(Request::Select(0)),
            "task two"
            | "task 2"
            | "zurück zur zweiten aufgabe"
            | "zurück zum zweiten auftrag"
            | "aufgabe zwei"
            | "aufgabe 2" => return Some(Request::Select(1)),
            "cancel analysis" | "analyse abbrechen" | "aufgabe abbrechen"
            | "stoppe die analyse" => {
                return Some(Request::Cancel);
            }
            "more details"
            | "mehr details"
            | "zeig mir die details"
            | "lies weiter"
            | "weiter im bericht"
            | "nächster abschnitt" => return Some(Request::Details),
            "where is the file" | "wo ist die tabelle" | "wo ist die datei" => {
                return Some(Request::File);
            }
            "what did you find"
            | "show the result"
            | "wie weit bist du"
            | "was hast du bisher"
            | "was hast du bisher gemacht"
            | "was hast du gemacht"
            | "was hast du herausgefunden"
            | "was hast du bisher herausgefunden"
            | "zeig mir das ergebnis"
            | "zeige mir das ergebnis"
            | "was ist das ergebnis" => return Some(Request::Recall),
            _ => (),
        }
        if [
            "add this window",
            "include this page",
            "add this page",
            "nimm diese seite dazu",
            "nimm dieses fenster dazu",
            "nimm diesen tab dazu",
            "beziehe diese seite ein",
            "vergleiche das mit dieser seite",
            "füge diese seite hinzu",
            "vergleiche damit dieses fenster",
            "nimm das hier dazu",
            "berücksichtige auch diese seite",
            "beziehe auch diese seite ein",
        ]
        .iter()
        .any(|v| s.starts_with(v))
        {
            return Some(Request::Add);
        }
    }
    let analysis = [
        "analyze ",
        "analyse ",
        "summarize ",
        "compare ",
        "describe ",
        "analysiere ",
        "analysier ",
        "vergleicht ",
        "vergleiche ",
        "vergleich ",
        "werte ",
        "untersuche ",
        "fasse ",
        "fass ",
        "bewerte ",
        "erstelle eine analyse ",
        "erstelle einen vergleich ",
    ]
    .iter()
    .any(|x| {
        s.starts_with(x) || s.contains(&format!("und {x}")) || s.contains(&format!("und dann {x}"))
    }) || s.contains(" analysieren")
        || s.contains(" vergleichen")
        || s.contains(" zusammenfassen");
    let s1 = s.replace(" im hintergrund", "");
    let current = [
        "this window",
        "the active window",
        "this page",
        "this tab",
        "this document",
        "this table",
        "diese seite",
        "dieser seite",
        "die seite",
        "diesen tab",
        "diesem tab",
        "aktiven tab",
        "aktuellen tab",
        "dieses fenster",
        "diesem fenster",
        "aktuelle fenster",
        "dieses dokument",
        "diesem dokument",
        "den artikel",
        "diesen artikel",
        "das hier",
        "diese tabelle",
        "auf der seite",
        "auf dieser website",
        "diesen text",
    ];
    let here = current.iter().any(|v| s.contains(v));
    if ongoing && (s.starts_with("zur analyse ") || s.starts_with("zur auswertung ")) {
        return Some(if export(s) {
            Request::Export
        } else {
            Request::Revise
        });
    }
    if analysis || mentions_table(s) {
        if (s.contains("youtube studio")
            || s.contains("youtube kanal")
            || s.contains("youtube channel")
            || s.contains("youtube videos"))
            && (s.contains("mein") || s.contains("youtube studio"))
            && s.contains("video")
            && !here
        {
            return Some(Request::Start(Source::Studio));
        }
        if (analysis || export(s))
            && let Some((site, term)) = site_search(&s1)
        {
            return Some(Request::Start(Source::Search(site, term)));
        }
        if let Some(q) = s1
            .strip_prefix("recherchiere ")
            .or_else(|| s1.strip_prefix("suche im web nach "))
            && let Some((term, _)) = q.split_once(" und ")
            && !term.is_empty()
        {
            return Some(Request::Start(Source::Research(term.into())));
        }
        let direct = [
            "erstelle ",
            "mach ",
            "mache ",
            "erstell ",
            "erstelle mir ",
            "speichere ",
            "pack ",
            "packe ",
            "exportiere ",
            "exportier ",
            "speicher ",
        ]
        .iter()
        .any(|p| s.starts_with(p));
        if (analysis || direct)
            && (here
                || (analysis
                    && count(s).is_some()
                    && !s.contains(" auf youtube")
                    && !s.contains(" auf github")))
        {
            return Some(Request::Start(Source::Current));
        }
        if ongoing
            && mentions_table(s)
            && (direct
                || s.starts_with("als ")
                || s.starts_with("mit ")
                || s.starts_with("eine ")
                || s.starts_with("noch ")
                || s.starts_with("füge ")
                || s.starts_with("jetzt ")
                || s.starts_with("bitte ")
                || s.starts_with("ergänze ")
                || s.starts_with("das als ")
                || s.starts_with("bitte als "))
        {
            return Some(Request::Export);
        }
    }
    if ongoing
        && (matches!(
            s,
            "kürzer"
                | "noch kürzer"
                | "genauer"
                | "ausführlicher"
                | "in einem satz"
                | "was nun"
                | "was jetzt"
                | "warum"
                | "was empfiehlst du"
        ) || [
            "zur aufgabe ",
            "zu den ergebnissen ",
            "warum ist ",
            "woran liegt ",
            "wie könnte ich ",
            "leite daraus ",
            "formuliere daraus ",
            "gib mir einen plan ",
            "schlage mir ",
            "berücksichtige ",
            "achte dabei ",
            "ergänze ",
            "ändere die analyse ",
            "konzentriere dich ",
            "fokussiere dich ",
            "wie sieht es mit ",
            "wie sieht s mit ",
            "was ist mit ",
            "was wäre ",
            "was soll ich als ",
            "was sollte ich ",
            "was würdest du ",
            "was empfiehlst du ",
            "welches davon ",
            "welcher davon ",
            "welche davon ",
            "welches video ",
            "welches ist ",
            "welcher ist ",
            "fass das ",
            "fasse das ",
            "mach daraus ",
            "mache daraus ",
            "erstelle daraus ",
            "entwickle daraus ",
            "gib mir dazu ",
            "gib mir daraus ",
            "gib mir eine empfehlung",
            "was fällt dir ",
            "erkläre das ",
            "was bedeutet das ",
            "und zwar ",
            "was kann ich daraus ",
            "nutze dafür ",
            "stell das ",
            "vergleiche die beiden",
        ]
        .iter()
        .any(|p| s.starts_with(p)))
    {
        return Some(Request::Revise);
    }
    None
}
