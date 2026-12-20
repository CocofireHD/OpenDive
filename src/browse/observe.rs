//! Read a selected tab or an isolated search. The only parameter taken from
//! Studio is the validated channel ID. The destination itself is fixed here.
use super::*;
use crate::{
    web::Site,
    work::{Page, Row},
};
use tokio::time::sleep;

const SNAPSHOT: &str = include_str!("page.js");
const STUDIO: &str = "https://studio.youtube.com";

async fn open(url: &str, origin: &str, tab: Option<&Value>) -> Result<Value> {
    let mut args = json!({"url":url,"timeout":6500});
    if let Some(id) = tab {
        args["tab"] = id.clone();
    } else {
        args["group"] = json!(GROUP);
        args["allowedOrigins"] = json!([origin]);
    }
    let reply = mcp::call("navigate", args).await?;
    let id = tab_id(&reply).context("Kein Browse-Tab für die Analyse.")?;
    ensure!(
        tab.is_none_or(|t| t == id)
            && reply["pending"] != true
            && reply["challenge"].is_null()
            && reply["dialog"].is_null()
            && reply["status"].as_u64().is_none_or(|s| s < 400)
            && reply["url"]
                .as_str()
                .and_then(|u| reqwest::Url::parse(u).ok())
                .is_some_and(|url| url.origin().ascii_serialization() == origin),
        "Browse konnte die richtige Seite nicht bestätigen. Prüfe Browser und Anmeldung."
    );
    Ok(id.clone())
}

async fn read(tab: &Value, kind: &str, origin: &str, limit: usize, expected: &str) -> Result<Page> {
    let args = if kind == "uploads" {
        json!({"kind":kind,"limit":limit,"origin":origin,"path":expected})
    } else {
        json!({"kind":kind,"limit":limit,"origin":origin,"title":expected})
    };
    let mut last = None;
    for attempt in 0..8 {
        if attempt > 0 {
            sleep(Duration::from_millis(320)).await;
        }
        let data = evaluate(tab, SNAPSHOT, args.clone()).await?;
        ensure!(
            data["error"] != true,
            "Der ausgewählte Tab hat sich geändert."
        );
        let mut page: Page =
            serde_json::from_value(data).context("Browse liefert keine Seitendaten.")?;
        page.rows.truncate(limit);
        if !page.rows.is_empty() {
            if page.rows.len() == limit
                || kind == "page"
                || (attempt >= 4 && last.as_ref() == Some(&page))
            {
                return Ok(page);
            }
            last = Some(page);
        }
    }
    last.context(
        "Keine passenden Einträge gefunden. Anmeldung, Einwilligungsseite oder Ladezustand prüfen.",
    )
}

pub(crate) async fn search(site: Site, term: &str, limit: usize) -> Result<Page> {
    let url = site.search_url(term)?;
    let origin = url.origin().ascii_serialization();
    connected().await?;
    let tab = open(url.as_str(), &origin, None).await?;
    read(&tab, "search", &origin, limit, "").await
}

pub(crate) async fn studio(limit: usize, reach: bool) -> Result<Page> {
    connected().await?;
    let tab = open(STUDIO, STUDIO, None).await?;
    let mut data = Value::Null;
    for attempt in 0..6 {
        if attempt > 0 {
            sleep(Duration::from_millis(330)).await;
        }
        data = evaluate(&tab, SNAPSHOT, json!({"kind":"channel","origin":STUDIO})).await?;
        if data["error"] == true || data["channel"].is_string() {
            break;
        }
    }
    let id = data["channel"]
        .as_str()
        .filter(|s| {
            s.starts_with("UC")
                && s.len() == 24
                && s.bytes()
                    .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-'))
        })
        .context("Kein aktiver YouTube-Kanal. Öffne YouTube Studio im gekoppelten Browser.")?;
    let url = format!("{STUDIO}/channel/{id}/videos/upload");
    open(&url, STUDIO, Some(&tab)).await?;
    let mut page = read(
        &tab,
        "uploads",
        STUDIO,
        limit,
        &format!("/channel/{id}/videos/upload"),
    )
    .await?;
    if reach {
        // Search results and borrowed tabs never enter this loop. Each read is
        // scoped to a verified Studio video and the tab created for this job.
        for row in page.rows.iter_mut().take(5) {
            let Some(v) = row.video.as_deref().filter(|v| {
                v.len() == 11
                    && v.bytes()
                        .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-'))
            }) else {
                continue;
            };
            let path = format!("/video/{v}/analytics/tab-reach_viewers/period-default");
            let url = format!("{STUDIO}{path}");
            open(&url, STUDIO, Some(&tab)).await?;
            let args = json!({"kind":"reach","origin":STUDIO,"path":path});
            for i in 0..6 {
                if i > 0 {
                    sleep(Duration::from_millis(330)).await;
                }
                let data = evaluate(&tab, SNAPSHOT, args.clone()).await?;
                ensure!(
                    data["error"] != true,
                    "Studio hat das Video oder den Zeitraum gewechselt."
                );
                if let Some(value) = data["ctr"].as_f64().filter(|n| (0.0..=100.0).contains(n)) {
                    row.ctr = Some(value);
                    break;
                }
            }
        }
    }
    Ok(page)
}

async fn shared(target: Target, limit: usize, video: bool) -> Result<Option<Page>> {
    if !crate::web::is_browser(target.hwnd) || mcp::binary().is_none() || mcp::cold() {
        return Ok(None);
    }
    let Some(process) = crate::apps::process_of(target.hwnd) else {
        return Ok(None);
    };
    let title = window_title(target);
    let Ok(Some(tab)) = timeout(Duration::from_millis(600), focused_tab(&title, &process)).await
    else {
        return Ok(None);
    };
    target.check()?;
    let tabs = mcp::call("tabs", json!({"action":"list"})).await?;
    let verified = matching_tab(&tabs, &title)
        .filter(|v| tab_id(v) == Some(&tab))
        .context("Browse-Tab hat sich geändert.")?;
    let name = verified["title"].as_str().context("Kein Tab-Titel.")?;
    let page = read(&tab, if video { "videos" } else { "page" }, "", limit, name).await?;
    target.check()?;
    ensure!(window_title(target) == title, "Tab hat sich geändert.");
    Ok(Some(page))
}

pub(crate) async fn current(target: Target, limit: usize, video: bool) -> Result<Page> {
    target.check()?;
    let name = window_title(target);
    if let Some(page) = shared(target, limit, video).await? {
        return Ok(page);
    }
    let rows = if video {
        let controls = crate::controls::snapshot(target, true).await?;
        controls
            .into_iter()
            .take(limit)
            .map(|c| Row::plain(c.name, String::new()))
            .collect()
    } else {
        tokio::task::spawn_blocking(move || -> Result<Vec<Row>> {
            target.check()?;
            if let Ok(items) = crate::controls::visible_text(target)
                && items.len() >= 3
            {
                return Ok(items
                    .into_iter()
                    .take(limit)
                    .map(|item| Row::plain(item.name, String::new()))
                    .collect());
            }
            target.check()?;
            let shot = crate::client::Shot::from_window(target.hwnd)?;
            target.check()?;
            let lines = crate::reading::Reader::new()?.lines(&shot, 360)?;
            Ok(lines
                .into_iter()
                .take(limit)
                .map(|l| Row::plain(l.text, String::new()))
                .collect())
        })
        .await??
    };
    target.check()?;
    ensure!(window_title(target) == name, "Fensterinhalt gewechselt.");
    ensure!(
        !rows.is_empty(),
        "Keine lesbaren Einträge. Öffne die Seite und teile den Tab in Browse."
    );
    Ok(Page {
        name: format!("Windows · {name}"),
        rows,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[tokio::test]
    async fn studio_follows_channel_in_one_tab_only() {
        let page=mcp::SIMULATE.scope(|tool,args|Ok(match tool {
            "status"=>json!({"connected":true}),
            "navigate"=>{
                if args["tab"].is_null(){
                    assert_eq!(args["url"],STUDIO);
                    assert_eq!(args["allowedOrigins"],json!([STUDIO]));
                }else {
                    assert_eq!(args["tab"],31);
                    assert!(matches!(args["url"].as_str(),Some(
                        "https://studio.youtube.com/channel/UC1234567890123456789012/videos/upload" |
                        "https://studio.youtube.com/video/A1234567890/analytics/tab-reach_viewers/period-default" |
                        "https://studio.youtube.com/video/B1234567890/analytics/tab-reach_viewers/period-default"
                    )));
                }
                json!({"tab":31,"url":args["url"],"status":200})
            }
            "eval"=>{
                assert_eq!(args["selector"],"html");
                assert_eq!(args["tab"],31);
                assert_eq!(args["expression"],SNAPSHOT);
                match args["arg"]["kind"].as_str().unwrap() {
                    "channel"=>json!({"value":{"channel":"UC1234567890123456789012"}}),
                    "uploads"=>json!({"value":{"name":"Uploads","rows":[
                        {"label":"A","detail":"1.024 Aufrufe","video":"A1234567890"},
                        {"label":"B","detail":"2.230 Aufrufe","video":"B1234567890"}
                    ]}}),
                    "reach"=>json!({"value":{"ctr":if args["arg"]["path"].as_str().unwrap().starts_with("/video/A"){2.5}else{4.3}}}),
                    _=>panic!()
                }
            },
            _=>panic!("unexpected tool {tool}")
        }),studio(2,true)).await.unwrap();
        assert_eq!(page.rows.len(), 2);
        assert_eq!(page.rows[0].ctr, Some(2.5));
        assert_eq!(page.rows[1].ctr, Some(4.3));
    }
    #[tokio::test]
    async fn stop_if_wrong_site_or_account() {
        let result = mcp::SIMULATE
            .scope(
                |tool, _| {
                    Ok(match tool {
                        "status" => json!({"connected":true}),
                        "navigate" => {
                            json!({"tab":31,"url":"https://accounts.google.com/","status":200})
                        }
                        _ => panic!("must not read or act on login pages"),
                    })
                },
                studio(5, false),
            )
            .await;
        assert!(result.is_err());
        let result = mcp::SIMULATE
            .scope(
                |tool, args| {
                    Ok(match tool {
                        "status" => json!({"connected":true}),
                        "navigate" if args["tab"].is_null() => {
                            json!({"tab":31,"url":STUDIO,"status":200})
                        }
                        "eval" => json!({"value":{"channel":"UC../../not-a-channel"}}),
                        _ => panic!("untrusted ID used for navigation"),
                    })
                },
                studio(5, false),
            )
            .await;
        assert!(result.is_err());
    }
    #[tokio::test]
    #[ignore = "Uses a dedicated OpenCode Browse test browser and a loopback fixture"]
    async fn local_browse_fixture() -> Result<()> {
        use std::{
            io::{Read, Write},
            net::TcpListener,
        };
        let listener = TcpListener::bind("127.0.0.1:0")?;
        let url = format!("http://{}", listener.local_addr()?);
        std::thread::spawn(move || {
            for socket in listener.incoming().take(3) {
                let Ok(mut socket) = socket else { break };
                let mut buf = [0; 2000];
                let _ = socket.read(&mut buf);
                let body = "<title>OpenDive test</title><main><article><h2>Alpha</h2>1.200 Aufrufe</article><article><h2>Bravo</h2>4.500 Aufrufe</article><div style='height:4000px'></div></main>";
                let _ = write!(
                    socket,
                    "HTTP/1.1 200 OK\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                    body.len(),
                    body
                );
            }
        });
        connected().await?;
        let tab = open(&url, &url, None).await?;
        let page = read(&tab, "page", &url, 2, "").await?;
        assert_eq!(page.rows[1].label, "Bravo");
        assert!(page.rows[1].detail.contains("4.500"));
        println!("Page verified {:?}", page.rows);
        println!("{}", Operation::Scroll(-3).run(&tab).await?);
        println!("{}", Operation::Scroll(3).run(&tab).await?);
        Ok(())
    }
}
