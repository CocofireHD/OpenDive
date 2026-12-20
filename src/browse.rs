//! OpenCode Browse. Only explicit background requests create agent tabs.
//! Foreground commands require a matching title and a focused document.
mod mcp;
pub(crate) mod observe;

use crate::{flow::Step, intent::Intent, media::Playback, tabs::Shortcut, target::Target};
use anyhow::{Context, Result, bail, ensure};
use serde_json::{Value, json};
use std::time::Duration;
use tokio::time::timeout;

const GROUP: &str = "OpenDive";
const OFFLINE: &str = "OpenCode Browse ist offline. Öffne den gekoppelten Browser.";

async fn connected() -> Result<()> {
    let status = mcp::call("status", json!({})).await?;
    ensure!(status["connected"] == true, OFFLINE);
    ensure!(
        status["extension"]["browsers"].as_array().is_none_or(|b| b
            .iter()
            .filter(|v| v["connected"] == true)
            .count()
            <= 1),
        "Mehrere Browse-Browser verbunden. Wähle den gewünschten Browser im Vordergrund."
    );
    Ok(())
}

pub fn warm() {
    if mcp::binary().is_some() {
        tokio::spawn(async {
            let _ = mcp::call("status", json!({})).await;
        });
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum Operation {
    Scroll(i8),
    Player(Playback),
    Click(String),
}

impl Operation {
    fn parse(instruction: &str) -> Option<Self> {
        if crate::intent::negated(instruction) {
            return None;
        }
        if let Some(action) = Playback::parse(instruction) {
            return Some(Self::Player(action));
        }
        match crate::intent::parse(instruction) {
            Intent::Scroll(n) => Some(Self::Scroll(n)),
            Intent::Label {
                name,
                explicit: true,
                guide: false,
            } if crate::flow::navigation(name) => Some(Self::Click(name.to_lowercase())),
            _ => None,
        }
    }

    async fn run(&self, tab: &Value) -> Result<&'static str> {
        match self {
            Self::Scroll(n) => {
                let delta = -i32::from(*n) * 120;
                let state = evaluate(tab, SCROLL_AREA, json!(delta)).await?;
                let movement = if let Some(distance) = state["nested"].as_f64() {
                    distance
                } else {
                    let before = state["y"].as_f64().context("Keine Scrollposition.")?;
                    let reply =
                        mcp::call("scroll", json!({"tab":tab,"deltaY":delta,"timeout":1800}))
                            .await?;
                    reply["scrollY"]
                        .as_f64()
                        .context("Keine Scrollposition gemeldet.")?
                        - before
                };
                ensure!(
                    movement * f64::from(delta) > 0.0,
                    "Scrollgrenze erreicht oder keine Bewegung erkannt."
                );
                Ok(if delta > 0 {
                    "Browse · Nach unten gescrollt."
                } else {
                    "Browse · Nach oben gescrollt."
                })
            }
            Self::Player(want) => {
                // Only a single visible player, with a directional action. Never toggle.
                let result = evaluate(tab, PLAYER, json!(*want == Playback::Pause)).await?;
                ensure!(
                    result == true,
                    "Kein eindeutiger Player oder Wiedergabe blockiert."
                );
                Ok(match want {
                    Playback::Play => "Browse · Wiedergabe läuft.",
                    Playback::Pause => "Browse · Wiedergabe pausiert.",
                })
            }
            Self::Click(label) => {
                // Only navigation labels from the local allowlist reach this path.
                let found = evaluate(tab, NAVIGATION, json!(label)).await?;
                let name = found["name"]
                    .as_str()
                    .filter(|n| n.to_lowercase() == *label)
                    .context("Kein eindeutiges Navigationsziel im Tab.")?;
                let role = match found["role"].as_str() {
                    Some("button") => "button",
                    Some("link") => "link",
                    _ => bail!("Kein Navigationsziel."),
                };
                let selector = format!("role={role}[name={}]", serde_json::to_string(name)?);
                let reply = mcp::call(
                    "click",
                    json!({"tab":tab,"selector":selector,"timeout":1600}),
                )
                .await?;
                ensure!(
                    reply["clicked"].as_str().is_some_and(|s| !s.is_empty())
                        || reply["clicked"] == true,
                    "Klick nicht bestätigt."
                );
                Ok("Browse · Angeklickt.")
            }
        }
    }
}

// Only fixed scripts run in the isolated world. A value obtained from a
// page never becomes a script, a URL or a spoken instruction.
const NAVIGATION: &str = r#"(_, label) => {
    const matches = [];
    for (const e of document.querySelectorAll('button,a[href],[role=link],[role=button]')) {
        const name = (e.getAttribute('aria-label') || e.innerText || '').trim();
        if (name.toLowerCase() !== label || !e.getClientRects().length || e.matches(':disabled,[aria-disabled=true]')) continue;
        matches.push({name, role:e.getAttribute('role') || (e.tagName === 'A' ? 'link' : 'button')});
    }
    return matches.length === 1 ? matches[0] : null;
}"#;

// Single-page apps often have a fixed viewport and scroll an inner pane.
// Only move the central pane when the page itself cannot scroll.
const SCROLL_AREA: &str = r#"(_, delta) => {
    const page = document.scrollingElement;
    if (page && page.scrollHeight > page.clientHeight + 1) return {y:window.scrollY};
    for (let e = document.elementFromPoint(innerWidth / 2, innerHeight * 0.6); e && e !== page; e = e.parentElement) {
        if (e.scrollHeight <= e.clientHeight + 1 || !/^(auto|scroll|overlay)$/.test(getComputedStyle(e).overflowY)) continue;
        const before = e.scrollTop;
        e.scrollBy({top:delta,behavior:'instant'});
        return {nested:e.scrollTop - before};
    }
    return {y:window.scrollY};
}"#;

const PLAYER: &str = r#"async (_, pause) => {
    const players = [...document.querySelectorAll('video,audio')].filter(e => e.getClientRects().length);
    if (players.length !== 1) return false;
    const p = players[0];
    if (pause) p.pause(); else await p.play();
    return p.paused === pause;
}"#;

async fn evaluate(tab: &Value, expression: &'static str, arg: Value) -> Result<Value> {
    let mut reply = mcp::call(
        "eval",
        json!({
            "tab":tab, "selector":"html", "expression":expression, "arg":arg, "timeout":1000
        }),
    )
    .await?;
    Ok(reply["value"].take())
}

fn tab_id(tab: &Value) -> Option<&Value> {
    tab.get("tab")
        .filter(|v| v.is_u64() || v.as_str().is_some_and(|s| !s.is_empty()))
}

fn matches_window(title: &str, window: &str) -> bool {
    !title.is_empty()
        && window.strip_prefix(title).is_some_and(|rest| {
            rest.is_empty()
                || rest.starts_with(" - ")
                || rest.starts_with(" — ")
                || rest.starts_with(" – ")
        })
}

fn matching_tab<'a>(list: &'a Value, window: &str) -> Option<&'a Value> {
    let mut matches = list["tabs"].as_array()?.iter().filter(|t| {
        (t["lent"] == true || t["group"] == GROUP)
            && t["busy"] != true
            && t["handoff"].is_null()
            && t["crashed"] != true
            && t["readOnly"] != true
            && t["options"]["readOnly"] != true
            && t["title"]
                .as_str()
                .is_some_and(|title| matches_window(title, window))
    });
    let tab = matches.next()?;
    (matches.next().is_none() && tab_id(tab).is_some()).then_some(tab)
}

fn window_title(target: Target) -> String {
    let mut title = [0; 1024];
    let n = unsafe {
        windows_sys::Win32::UI::WindowsAndMessaging::GetWindowTextW(
            target.hwnd as _,
            title.as_mut_ptr(),
            title.len() as i32,
        )
    };
    String::from_utf16_lossy(&title[..n as usize])
}

fn same_browser(process: &str, id: &str) -> bool {
    let browser = match process {
        "msedge" => "edge",
        other => other,
    };
    id.split('-').next().is_some_and(|name| {
        name.eq_ignore_ascii_case(browser) || name.eq_ignore_ascii_case(process)
    })
}

async fn focused_tab(window: &str, process: &str) -> Option<Value> {
    let tabs = mcp::call("tabs", json!({"action":"list"})).await.ok()?;
    let tab = matching_tab(&tabs, window)?;
    if !same_browser(process, tab["browser"].as_str()?) {
        return None;
    }
    let id = tab_id(tab)?;
    let active = evaluate(id,
        "(_, title) => document.visibilityState === 'visible' && document.hasFocus() && document.title === title",
        tab["title"].clone()).await.ok()?;
    (active == true).then(|| id.clone())
}

/// Missing integration or unshared page: use the normal Windows path. Once
/// input was dispatched, never repeat it with a second backend.
pub(crate) async fn foreground(
    target: Target,
    instruction: &str,
    origin: (i32, i32),
) -> Result<Option<&'static str>> {
    let Some(op) = Operation::parse(instruction) else {
        return Ok(None);
    };
    if !crate::web::is_browser(target.hwnd) || mcp::binary().is_none() {
        return Ok(None);
    }
    if mcp::cold() {
        // A restart takes longer than the foreground deadline. Start it
        // independently so this request still gets native input on time.
        warm();
        return Ok(None);
    }
    let Some(process) = crate::apps::process_of(target.hwnd) else {
        return Ok(None);
    };
    let title = window_title(target);
    let Ok(Some(tab)) = timeout(Duration::from_millis(380), focused_tab(&title, &process)).await
    else {
        return Ok(None);
    };
    target.check()?;
    ensure!(
        crate::target::cursor()? == origin && window_title(target) == title,
        "Browserziel geändert."
    );
    op.run(&tab).await.map(Some)
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Batch {
    url: String,
    actions: Vec<Operation>,
}

impl Batch {
    pub(crate) fn parse(mut steps: std::collections::VecDeque<Step>) -> Result<Self> {
        let url = match steps.pop_front() {
            Some(Step::Tab(Shortcut::New)) => "about:blank".to_owned(),
            Some(Step::Website(site)) => site.url().to_owned(),
            Some(Step::Search(site, query)) => site.search_url(&query)?.into(),
            _ => bail!("Nenne zuerst eine Website oder einen neuen Tab für Browse."),
        };
        let mut actions = Vec::new();
        for step in steps {
            let Step::Task(text) = step else {
                bail!("Ungültiger Folgeschritt für den Hintergrund-Tab.")
            };
            actions.push(
                Operation::parse(&text)
                    .context("Dieser Schritt ist im Hintergrund nicht verfügbar.")?,
            );
        }
        Ok(Self { url, actions })
    }

    pub async fn run(self) -> Result<String> {
        connected().await?;
        let result = mcp::call(
            "navigate",
            json!({
                "url": self.url, "group":GROUP, "timeout":6500
            }),
        )
        .await?;
        let tab = tab_id(&result).context("Kein Browse-Tab zurückgegeben.")?;
        ensure!(
            result["pending"] != true
                && result["challenge"].is_null()
                && result["dialog"].is_null()
                && result["status"].as_u64().is_none_or(|s| s < 400),
            "Hintergrund-Tab nicht bereit. Keine weiteren Schritte."
        );
        let mut last = "Browse · Tab geöffnet.";
        for op in self.actions {
            last = op.run(tab).await?;
        }
        Ok(format!("Hintergrund · {last}"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::flow::{compile, needs_planning};

    #[test]
    fn background_actions_stay_in_one_tab() {
        let text = "Öffne YouTube im Hintergrund und scrolle runter und pausiere das Video";
        let plan = compile(text).unwrap();
        assert!(!needs_planning(text, &plan));
        assert_eq!(
            plan,
            [Step::Browse(Batch {
                url: "https://www.youtube.com/".into(),
                actions: vec![Operation::Scroll(-3), Operation::Player(Playback::Pause)],
            })]
        );
        assert_eq!(
            compile("Öffne einen Tab mit OpenCode Browse").unwrap(),
            [Step::Browse(Batch {
                url: "about:blank".into(),
                actions: vec![]
            })]
        );
        assert_eq!(
            compile("Öffne einen Tab").unwrap(),
            [Step::Tab(Shortcut::New)]
        );
        assert!(compile("Öffne YouTube im Hintergrund und geh auf den Desktop").is_err());
        assert!(compile("Öffne YouTube im Hintergrund und klicke auf Kaufen").is_err());
        assert!(compile("Öffne YouTube im Hintergrund und scrolle nicht runter").is_err());
        assert!(compile("Öffne YouTube im Hintergrund und tippe Test").is_err());
        assert!(matches!(
            compile("Tippe öffne einen Tab im Hintergrund").unwrap()[0],
            Step::Task(_)
        ));
    }

    #[test]
    fn exact_tab_scope_and_no_ambiguous_titles() {
        assert!(same_browser("msedge", "edge-this-computer"));
        assert!(same_browser("brave", "brave-this-computer"));
        assert!(!same_browser("chrome", "brave-this-computer"));
        let window = "Probe - Brave";
        let tab = json!({"tab":22,"title":"Probe","lent":true});
        let mut list = json!({"tabs":[tab]});
        assert_eq!(matching_tab(&list, window).unwrap()["tab"], 22);
        assert!(matching_tab(&list, "Probezeit - Brave").is_none());
        for field in ["busy", "handoff", "readOnly", "crashed"] {
            let mut denied = list.clone();
            denied["tabs"][0][field] = json!(true);
            assert!(matching_tab(&denied, window).is_none());
        }
        list["tabs"][0]["lent"] = json!(false);
        assert!(matching_tab(&list, window).is_none());
        list["tabs"][0]["group"] = json!(GROUP);
        assert!(matching_tab(&list, window).is_some());
        list["tabs"]
            .as_array_mut()
            .unwrap()
            .push(json!({"tab":44,"title":"Probe","lent":true}));
        assert!(matching_tab(&list, window).is_none());
    }

    #[test]
    fn explicit_page_actions_only() {
        assert_eq!(
            Operation::parse("Runterscrollen"),
            Some(Operation::Scroll(-3))
        );
        assert_eq!(
            Operation::parse("Klicke auf Einstellungen"),
            Some(Operation::Click("einstellungen".into()))
        );
        for s in [
            "Zeige mir Einstellungen",
            "Klicke auf Kaufen",
            "Nicht scrollen",
            "Klicke auf Tab zwei",
            "Löschen",
            "Tippe \"scroll runter\"",
        ] {
            assert_eq!(Operation::parse(s), None, "{s}");
        }
    }

    #[tokio::test]
    async fn routed_tab_scroll_click_and_pause() {
        fn simulate(tool: &str, args: &Value) -> Result<Value> {
            if !matches!(tool, "status" | "navigate") {
                assert_eq!(args["tab"], 82);
            }
            Ok(match tool {
                "status" => json!({"connected":true}),
                "navigate" => {
                    assert_eq!(args["url"], "https://www.youtube.com/");
                    assert_eq!(args["group"], GROUP);
                    json!({"tab":82,"status":200})
                }
                "eval" if args["expression"] == SCROLL_AREA => json!({"value":{"y":15}}),
                "scroll" => {
                    assert_eq!(args["deltaY"], 360);
                    json!({"scrollY":375})
                }
                "eval" if args["expression"] == NAVIGATION => {
                    json!({"value":{"role":"button","name":"Einstellungen"}})
                }
                "click" => {
                    assert_eq!(args["selector"], r#"role=button[name="Einstellungen"]"#);
                    json!({"clicked":"button Einstellungen"})
                }
                "eval" if args["expression"] == PLAYER => {
                    assert_eq!(args["arg"], true);
                    json!({"value":true})
                }
                _ => panic!("unexpected tool {tool}"),
            })
        }
        let mut steps = compile("Öffne YouTube im Hintergrund und scrolle runter und klicke auf Einstellungen und pausiere das Video").unwrap();
        let Some(Step::Browse(batch)) = steps.pop_front() else {
            panic!()
        };
        assert!(
            mcp::SIMULATE
                .scope(simulate, batch.run())
                .await
                .unwrap()
                .contains("pausiert")
        );
    }

    #[tokio::test]
    async fn no_followup_if_scroll_did_not_move() {
        let batch = Batch {
            url: "about:blank".into(),
            actions: vec![Operation::Scroll(3), Operation::Player(Playback::Pause)],
        };
        let result = mcp::SIMULATE
            .scope(
                |tool, args| {
                    Ok(match tool {
                        "status" => json!({"connected":true}),
                        "navigate" => json!({"tab":12}),
                        "eval" if args["expression"] == SCROLL_AREA => json!({"value":{"y":0}}),
                        "scroll" => {
                            assert_eq!(args["deltaY"], -360);
                            json!({"scrollY":0})
                        }
                        _ => panic!("must stop at scroll boundary"),
                    })
                },
                batch.run(),
            )
            .await;
        assert!(result.is_err());
    }

    #[tokio::test]
    #[ignore = "Requires a local OpenCode Browse installation"]
    async fn local_mcp_handshake_and_tab_list() {
        let status = mcp::call("status", json!({})).await.unwrap();
        assert!(status["connected"].is_boolean());
        let list = mcp::call("tabs", json!({"action":"list"})).await.unwrap();
        assert!(list["tabs"].is_array());
    }
}
