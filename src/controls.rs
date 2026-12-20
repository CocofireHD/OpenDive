//! Window-scoped, cached accessibility snapshots. No edit fields or raw document values.
use crate::{lookup::Lookup, reading::Label, target::Target};
use anyhow::{Context, Result, ensure};
use windows::Win32::{Foundation::HWND, System::Variant::VARIANT, UI::Accessibility::*};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Control {
    pub name: String,
    role: &'static str,
    pub center: (i32, i32),
    video: Option<String>,
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Selector {
    pub role: &'static str,
    index: usize,
}
pub fn selector(text: &str) -> Option<Selector> {
    let s = text.to_lowercase();
    if s.split_whitespace()
        .any(|w| matches!(w, "nicht" | "kein" | "keine" | "keinen" | "niemals"))
    {
        return None;
    }
    let mut words = s
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty());
    let role = words.clone().find_map(|w| {
        Some(match w {
            "video" | "videotitel" => "video",
            "link" | "hyperlink" => "link",
            "schaltfläche" | "knopf" | "button" => "button",
            "tab" | "registerkarte" | "reiter" => "tab",
            "menüpunkt" | "menüeintrag" => "menu",
            "eintrag" | "element" | "listeneintrag" => "item",
            "treffer" | "ergebnis" | "result" => "result",
            _ => return None,
        })
    })?;
    let index = words.find_map(|w| {
        if let Ok(n) = w.parse::<usize>() {
            return (1..=50).contains(&n).then_some(n.saturating_sub(1));
        }
        let base = w.trim_end_matches(['n', 'r', 's']).trim_end_matches('e');
        [
            "erst", "zweit", "dritt", "viert", "fünft", "sechst", "siebt", "acht", "neunt", "zehnt",
        ]
        .iter()
        .position(|v| *v == base)
    })?;
    Some(Selector { role, index })
}
fn select(list: &[Control], s: Selector) -> Option<&Control> {
    list.iter()
        .filter(|v| match s.role {
            "video" => v.video.is_some(),
            "result" => matches!(v.role, "item" | "link"),
            _ => v.role == s.role,
        })
        .nth(s.index)
}
fn watch(url: &str) -> Option<String> {
    let raw = [
        "https://www.youtube.com/watch?v=",
        "https://youtube.com/watch?v=",
        "https://m.youtube.com/watch?v=",
    ]
    .iter()
    .find_map(|p| url.strip_prefix(p))?;
    let id = raw.split(['&', '#']).next()?;
    (id.len() == 11
        && id
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'-' | b'_')))
    .then(|| id.into())
}
impl Control {
    pub fn playback(&self) -> Option<crate::media::Playback> {
        (self.role == "button")
            .then(|| crate::media::Playback::button(&self.name))
            .flatten()
    }
    pub fn label(&self) -> Label {
        Label {
            text: self.name.clone(),
            center: self.center,
        }
    }
    pub fn still_matches(&self, other: &Self) -> bool {
        if self.video.is_some() {
            self.center == other.center && self.video == other.video && self.role == other.role
        } else {
            self == other
        }
    }
    pub fn video(&self) -> bool {
        self.video.is_some()
    }
}
#[derive(Clone, Copy, PartialEq, Eq)]
enum Scope {
    All,
    Text,
    Videos,
    Buttons,
    Tabs,
}

pub async fn snapshot(t: Target, videos: bool) -> Result<Vec<Control>> {
    tokio::time::timeout(
        std::time::Duration::from_secs(3),
        tokio::task::spawn_blocking(move || {
            scan(t, if videos { Scope::Videos } else { Scope::All })
        }),
    )
    .await??
}
pub async fn ordinal(t: Target, s: Selector) -> Result<Control> {
    let mut deadline = std::time::Instant::now();
    if s.role == "video" {
        deadline += std::time::Duration::from_secs(5)
    }
    loop {
        let list = snapshot(t, s.role == "video").await?;
        if let Some(item) = select(&list, s) {
            return Ok(item.clone());
        }
        if std::time::Instant::now() >= deadline {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(320)).await;
    }
    anyhow::bail!(if s.role == "video" {
        "Kein passender YouTube-Videolink sichtbar. Prüfe die Seite oder die Cookie-Abfrage."
    } else {
        "Zu wenige passende Elemente sichtbar. Scrolle zur gewünschten Stelle."
    })
}
pub async fn buttons(t: Target) -> Result<Vec<Control>> {
    tokio::time::timeout(
        std::time::Duration::from_millis(650),
        tokio::task::spawn_blocking(move || scan(t, Scope::Buttons)),
    )
    .await??
}
pub async fn tab(t: Target, query: &str) -> Result<Control> {
    let list = tokio::time::timeout(
        std::time::Duration::from_secs(3),
        tokio::task::spawn_blocking(move || scan(t, Scope::Tabs)),
    )
    .await???;
    select_tab(&list, query).cloned()
}

fn select_tab<'a>(list: &'a [Control], query: &str) -> Result<&'a Control> {
    let query = crate::voice::clean(query);
    ensure!(!query.is_empty(), "Tab-Titel fehlt.");
    let mut tabs = list.iter().filter(|c| c.role == "tab");
    if !query.contains(' ') {
        let numbers = [
            "eins", "zwei", "drei", "vier", "fünf", "sechs", "sieben", "acht", "neun", "zehn",
        ];
        if let Some(index) = numbers
            .iter()
            .position(|v| *v == query)
            .or_else(|| selector(&format!("tab {query}")).map(|s| s.index))
        {
            return tabs.nth(index).context("Dieser Tab ist nicht sichtbar.");
        }
        ensure!(
            !query.chars().all(|c| c.is_ascii_digit()),
            "Ungültige Tab-Nummer."
        );
    }
    let names = tabs
        .map(|t| (t, crate::voice::clean(&t.name)))
        .collect::<Vec<_>>();
    let exact = names.iter().any(|(_, name)| name == &query);
    let mut hits = names.iter().filter(|(_, name)| {
        if exact {
            name == &query
        } else {
            query.chars().count() >= 3 && format!(" {name} ").contains(&format!(" {query} "))
        }
    });
    let found = hits
        .next()
        .context("Kein sichtbarer Tab mit diesem Titel.")?;
    ensure!(
        hits.next().is_none(),
        "Mehrere passende Tabs. Nenne die Position oder den genauen Titel."
    );
    Ok(found.0)
}

pub(crate) fn visible_text(t: Target) -> Result<Vec<Control>> {
    scan(t, Scope::Text)
}

fn scan(t: Target, scope: Scope) -> Result<Vec<Control>> {
    let videos = scope == Scope::Videos;
    let browser_tabs = scope == Scope::Tabs && crate::web::is_browser(t.hwnd);
    let mut documents = Vec::new();
    t.check()?;
    let lookup = Lookup::new()?;
    let api = &lookup.api;
    let roles = [
        (UIA_HyperlinkControlTypeId, "link"),
        (UIA_ButtonControlTypeId, "button"),
        (UIA_TabItemControlTypeId, "tab"),
        (UIA_ListItemControlTypeId, "item"),
        (UIA_TreeItemControlTypeId, "item"),
        (UIA_MenuItemControlTypeId, "menu"),
        (UIA_CheckBoxControlTypeId, "checkbox"),
        (UIA_RadioButtonControlTypeId, "option"),
    ];
    let mut items = Vec::new();
    unsafe {
        let root = api.ElementFromHandle(HWND(t.hwnd as _))?;
        let condition = |kind: UIA_CONTROLTYPE_ID| {
            api.CreatePropertyCondition(UIA_ControlTypePropertyId, &VARIANT::from(kind.0))
        };
        let mut filter = condition(match scope {
            Scope::Text => UIA_TextControlTypeId,
            Scope::Buttons => UIA_ButtonControlTypeId,
            Scope::Tabs => UIA_TabItemControlTypeId,
            _ => roles[0].0,
        })?;
        if browser_tabs {
            filter = api.CreateOrCondition(&filter, &condition(UIA_DocumentControlTypeId)?)?;
        }
        if scope == Scope::All {
            for (k, _) in &roles[1..] {
                filter = api.CreateOrCondition(&filter, &condition(*k)?)?;
            }
        }
        let visible =
            api.CreatePropertyCondition(UIA_IsOffscreenPropertyId, &VARIANT::from(false))?;
        let cache = api.CreateCacheRequest()?;
        for key in [
            UIA_ControlTypePropertyId,
            UIA_IsEnabledPropertyId,
            UIA_IsPasswordPropertyId,
            UIA_NamePropertyId,
            UIA_BoundingRectanglePropertyId,
        ] {
            cache.AddProperty(key)?;
        }
        if videos {
            cache.AddProperty(UIA_LegacyIAccessibleValuePropertyId)?;
        }
        // A watch URL in the tab strip, toolbar or bookmark bar is not a result.
        let root = if videos {
            let docs = root.FindAll(
                TreeScope_Descendants,
                &api.CreateAndCondition(&condition(UIA_DocumentControlTypeId)?, &visible)?,
            )?;
            if docs.Length()? == 0 {
                return Ok(vec![]);
            }
            docs.GetElement(0)?
        } else {
            root
        };
        let found = root.FindAllBuildCache(
            TreeScope_Descendants,
            &api.CreateAndCondition(&filter, &visible)?,
            &cache,
        )?;
        if scope == Scope::Tabs {
            ensure!(
                found.Length()? <= 500,
                "Zu viele Tabs für eine eindeutige Auswahl."
            );
        }
        for i in 0..found.Length()?.min(500) {
            // A web page can expose its own ARIA tabs. Exclude the document
            // area from browser tab selection, including embedded documents.
            if browser_tabs {
                let el = found.GetElement(i)?;
                if el.CachedControlType()? == UIA_DocumentControlTypeId {
                    documents.push(el.CachedBoundingRectangle()?);
                    continue;
                }
            }
            let read = || -> Result<Control> {
                let e = found.GetElement(i)?;
                ensure!(e.CachedIsEnabled()?.as_bool() && !e.CachedIsPassword()?.as_bool());
                let b = e.CachedBoundingRectangle()?;
                ensure!(b.right > b.left && b.bottom > b.top);
                // Match Lookup::select_tab even for odd-width tabs on monitors
                // to the left of the primary screen (negative coordinates).
                let center = (b.left.midpoint(b.right), b.top.midpoint(b.bottom));
                ensure!(t.bounds.contains(center));
                let kind = e.CachedControlType()?;
                let role = if scope == Scope::Text {
                    "text"
                } else {
                    roles
                        .iter()
                        .find(|r| r.0 == kind)
                        .context("Unknown role")?
                        .1
                };
                let name = e
                    .CachedName()?
                    .to_string()
                    .split_whitespace()
                    .collect::<Vec<_>>()
                    .join(" ");
                ensure!(!name.is_empty() && name.len() <= 1024);
                let video = if videos {
                    let value = e.GetCachedPropertyValue(UIA_LegacyIAccessibleValuePropertyId)?;
                    let mut buffer = [0u16; 2048];
                    windows::Win32::System::Variant::VariantToString(&value, &mut buffer)?;
                    let url = String::from_utf16_lossy(
                        &buffer[..buffer.iter().position(|v| *v == 0).unwrap_or(buffer.len())],
                    );
                    let n = name.to_lowercase();
                    ensure!(
                        !["sponsored", "gesponsert", "anzeige ", "werbung "]
                            .iter()
                            .any(|a| n.starts_with(a))
                    );
                    Some(watch(&url).context("Not a video")?)
                } else {
                    None
                };
                Ok(Control {
                    name,
                    role,
                    center,
                    video,
                })
            };
            if let Ok(c) = read() {
                items.push(c)
            }
        }
    }
    t.check()?;
    items.retain(|c| {
        !documents.iter().any(|b| {
            (b.left..b.right).contains(&c.center.0) && (b.top..b.bottom).contains(&c.center.1)
        })
    });
    items.sort_by_key(|c| (c.center.1, c.center.0));
    // Align adjacent titles of slightly different heights in a visual row.
    let mut start = 0;
    while start < items.len() {
        let end =
            start + items[start..].partition_point(|c| c.center.1 - items[start].center.1 < 18);
        items[start..end].sort_by_key(|c| c.center.0);
        start = end;
    }
    let mut seen = std::collections::HashSet::new();
    items.retain(|v| v.video.as_ref().is_none_or(|id| seen.insert(id.clone())));
    Ok(items)
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn tabs_only_by_title_or_position() {
        let mut list = [
            ("button", "GitHub"),
            ("tab", "GitHub – Issue 42"),
            ("tab", "YouTube"),
            ("tab", "Music | YouTube"),
        ]
        .map(|(role, name)| Control {
            role,
            name: name.into(),
            center: (0, 0),
            video: None,
        });
        assert_eq!(select_tab(&list, "github").unwrap(), &list[1]);
        assert_eq!(select_tab(&list, "issue 42").unwrap(), &list[1]);
        assert_eq!(select_tab(&list, "youtube").unwrap(), &list[2]);
        for w in ["zweiten", "2", "zwei"] {
            assert_eq!(select_tab(&list, w).unwrap(), &list[2]);
        }
        for w in ["0", "4", "50", "51", "git", ""] {
            assert!(select_tab(&list, w).is_err());
        }
        list[2].name = "News | YouTube".into();
        assert!(select_tab(&list, "youtube").is_err());
    }
    #[test]
    fn mixed_roles() {
        let list = ["button", "link", "button", "link", "tab"].map(|role| Control {
            role,
            name: role.into(),
            center: (0, 0),
            video: None,
        });
        for (text, i) in [
            ("zweiten Link", 3),
            ("das erste Ergebnis", 1),
            ("2. Schaltfläche", 2),
            ("erster Reiter", 4),
        ] {
            assert!(std::ptr::eq(
                select(&list, selector(text).unwrap()).unwrap(),
                &list[i]
            ));
        }
        assert!(select(&list, selector("dritten Link").unwrap()).is_none());
        assert_eq!(selector("Wo ist die Hilfe?"), None);
    }
    #[test]
    fn moving_targets_and_tab_titles_are_not_videos() {
        let mut tab = Control {
            name: "Erstes Video".into(),
            role: "tab",
            center: (5, 5),
            video: None,
        };
        let video = Control {
            name: "Erstes Video".into(),
            role: "link",
            center: (200, 90),
            video: Some("abcdefghijk".into()),
        };
        let list = [tab.clone(), video.clone()];
        assert_eq!(
            select(&list, selector("erstes video").unwrap()),
            Some(&video)
        );
        assert!(!video.still_matches(&tab));
        tab = video.clone();
        tab.name.push_str(" · 321 views");
        assert!(video.still_matches(&tab));
        tab.center.0 += 15;
        assert!(!video.still_matches(&tab));
        tab.center = video.center;
        tab.video = Some("11111111111".into());
        assert!(!video.still_matches(&tab));
    }
    #[test]
    fn video_links() {
        assert_eq!(
            watch("https://www.youtube.com/watch?v=abcdefghijk&t=5").as_deref(),
            Some("abcdefghijk")
        );
        for url in [
            "https://evil.com/watch?v=abcdefghijk",
            "https://www.youtube.com/shorts/abcdefghijk",
            "https://www.youtube.com/watch?v=../../",
            "https://www.youtube.com/redirect?url=https://www.youtube.com/watch?v=abcdefghijk",
        ] {
            assert!(watch(url).is_none());
        }
    }
}
