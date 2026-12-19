//! Explicit website commands. No dictated or model-generated text becomes a URL.
use crate::{apps, target::Target};
use anyhow::{Result, ensure};
use std::time::{Duration, Instant};
use windows_sys::Win32::UI::{
    Shell::ShellExecuteW,
    WindowsAndMessaging::{GetWindowTextW, SW_SHOWNORMAL},
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Site {
    YouTube,
    Discord,
    Spotify,
    ChatGpt,
    X,
    GitHub,
    Google,
    Twitch,
}

impl Site {
    pub fn name(self) -> &'static str {
        match self {
            Self::YouTube => "YouTube",
            Self::Discord => "Discord",
            Self::Spotify => "Spotify",
            Self::ChatGpt => "ChatGPT",
            Self::X => "X",
            Self::GitHub => "GitHub",
            Self::Google => "Google",
            Self::Twitch => "Twitch",
        }
    }
    pub fn native(self) -> Option<&'static str> {
        match self {
            Self::Discord => Some("discord"),
            Self::ChatGpt => Some("chatgpt"),
            Self::Spotify => Some("spotify"),
            _ => None,
        }
    }
    fn url(self) -> &'static str {
        match self {
            Self::YouTube => "https://www.youtube.com/",
            Self::Discord => "https://discord.com/app",
            Self::Spotify => "https://open.spotify.com/",
            Self::ChatGpt => "https://chatgpt.com/",
            Self::X => "https://x.com/",
            Self::GitHub => "https://github.com/",
            Self::Google => "https://www.google.com/",
            Self::Twitch => "https://www.twitch.tv/",
        }
    }

    /// The OS owns the user's HTTPS association. A successful handoff does
    /// not imply that a specific tab is ready to receive input.
    pub fn open(self) -> Result<()> {
        navigate(self.url())
    }
    fn search_url(self, query: &str) -> Result<reqwest::Url> {
        let (path, key) = match self {
            Site::YouTube => ("results", "search_query"),
            Site::Google | Site::GitHub => ("search", "q"),
            _ => anyhow::bail!("Diese Website unterstützt noch keine direkte Suche."),
        };
        ensure!(
            !query.trim().is_empty() && query.len() <= 400 && !query.chars().any(char::is_control),
            "Suchbegriff fehlt oder ist zu lang."
        );
        let mut url = reqwest::Url::parse(self.url())?.join(path)?;
        url.query_pairs_mut().append_pair(key, query);
        Ok(url)
    }
    pub fn search(self, query: &str) -> Result<()> {
        navigate(self.search_url(query)?.as_str())
    }
}
pub fn search_command(s: &str, prior: Option<Site>) -> Option<(Site, &str)> {
    let rest = s
        .strip_prefix("suche ")
        .or_else(|| s.strip_prefix("such "))?;
    if let Some(q) = rest.strip_prefix("nach ") {
        for sep in [" auf ", " bei "] {
            if let Some((query, site)) = q.rsplit_once(sep)
                && let Some(dest) = command(&format!("öffne {site}"))
            {
                return Some((dest, query));
            }
        }
        return Some((prior?, q));
    }
    let (site, q) = rest
        .strip_prefix("auf ")
        .or_else(|| rest.strip_prefix("bei "))?
        .split_once(" nach ")?;
    Some((command(&format!("öffne {site}"))?, q))
}
fn navigate(destination: &str) -> Result<()> {
    let url = crate::ui::wide(destination);
    let status = unsafe {
        ShellExecuteW(
            std::ptr::null_mut(),
            windows_sys::core::w!("open"),
            url.as_ptr(),
            std::ptr::null(),
            std::ptr::null(),
            SW_SHOWNORMAL,
        )
    } as isize;
    ensure!(
        status > 32,
        "Windows konnte die Seite nicht öffnen (Fehler {status}). Prüfe den Standardbrowser."
    );
    Ok(())
}

pub fn command(raw: &str) -> Option<Site> {
    let normalized = raw
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase();
    let mut s = normalized.trim_end_matches(['.', '?', '!', ',']);
    while let Some(tail) = [
        "äh ",
        "ähm ",
        "äh, ",
        "ähm, ",
        "bitte ",
        "kannst du ",
        "könntest du ",
    ]
    .iter()
    .find_map(|p| s.strip_prefix(p))
    {
        s = tail;
    }
    s = s.strip_suffix(" und").unwrap_or(s);
    s = s.strip_suffix(" bitte").unwrap_or(s);
    let dest = if let Some(t) = s.strip_prefix("mach ").or_else(|| s.strip_prefix("mache ")) {
        t.strip_suffix(" auf")?
    } else if let Some(t) = s
        .strip_suffix(" öffnen")
        .or_else(|| s.strip_suffix(" eröffnen"))
        .or_else(|| s.strip_suffix(" oeffnen"))
    {
        t
    } else {
        [
            "öffne ",
            "öffnen ",
            "öffnet ",
            "eröffne ",
            "oeffne ",
            "open ",
            "starte ",
            "startet ",
            "gehe auf ",
            "geh auf ",
            "geh zu ",
            "gehe zu ",
            "ruf ",
            "rufe ",
        ]
        .iter()
        .find_map(|p| {
            s.strip_prefix(p).and_then(|t| {
                if matches!(*p, "ruf " | "rufe ") {
                    t.strip_suffix(" auf")
                } else {
                    Some(t)
                }
            })
        })?
    };
    let mut dest = dest.trim_start_matches("bitte ").trim_start_matches("mal ");
    dest = dest.strip_suffix(" im browser").unwrap_or(dest);
    dest = ["die webseite ", "die website ", "die seite "]
        .iter()
        .find_map(|p| dest.strip_prefix(p))
        .unwrap_or(dest);
    match crate::flow::app_name(dest).as_str() {
        "discord" => Some(Site::Discord),
        "spotify" => Some(Site::Spotify),
        "chatgpt" => Some(Site::ChatGpt),
        "twitter" | "x" | "x.com" => Some(Site::X),
        "github" | "git hub" => Some(Site::GitHub),
        "google" => Some(Site::Google),
        "twitch" => Some(Site::Twitch),
        "youtube" | "you tube" | "youtube.com" | "www.youtube.com" | "youtube punkt com"
        | "you tube punkt com" => Some(Site::YouTube),
        _ => None,
    }
}

/// Observe a stable foreground browser for follow-up commands. Never activate
/// an arbitrary window just because its title contains the name of a site.
pub struct Opening {
    pub site: Site,
    previous: Option<Target>,
    pub query: Option<String>,
    until: Instant,
}
impl Opening {
    pub fn new(site: Site) -> Self {
        Self {
            site,
            previous: None,
            query: None,
            until: Instant::now() + Duration::from_secs(6),
        }
    }
    pub fn poll(&mut self) -> Result<Option<Target>> {
        ensure!(
            Instant::now() < self.until,
            "{} an den Browser übergeben. Aktiven Tab konnte ich nicht prüfen.",
            self.site.name()
        );
        let target = self.site.active().filter(|t| {
            self.query.as_ref().is_none_or(|q| {
                let mut title = [0u16; 512];
                let n =
                    unsafe { GetWindowTextW(t.hwnd as _, title.as_mut_ptr(), title.len() as i32) };
                String::from_utf16_lossy(&title[..n as usize])
                    .to_lowercase()
                    .contains(&q.to_lowercase())
            })
        });
        let stable = self.previous == target;
        self.previous = target;
        Ok(target.filter(|_| stable))
    }
}
impl Site {
    pub fn active(self) -> Option<Target> {
        Target::foreground().ok().filter(|t| {
            let mut title = [0u16; 260];
            let n = unsafe { GetWindowTextW(t.hwnd as _, title.as_mut_ptr(), title.len() as i32) };
            let title = String::from_utf16_lossy(&title[..n as usize]);
            matches_title(self, &title)
                && matches!(
                    apps::process_of(t.hwnd).as_deref(),
                    Some(
                        "brave"
                            | "chrome"
                            | "msedge"
                            | "firefox"
                            | "vivaldi"
                            | "opera"
                            | "floorp"
                            | "zen"
                            | "librewolf"
                    )
                )
        })
    }
}
fn matches_title(site: Site, title: &str) -> bool {
    let mut s = title.trim();
    if let Some((count, rest)) = s.split_once(") ")
        && count
            .strip_prefix('(')
            .is_some_and(|n| n.parse::<u32>().is_ok())
    {
        s = rest;
    }
    if site == Site::Google
        && [" - Google Search", " - Google Suche"]
            .iter()
            .any(|label| s.contains(label))
    {
        return true;
    }
    if let Some((page, browser)) = s.rsplit_once(" - ")
        && [
            "Brave",
            "Google Chrome",
            "Microsoft Edge",
            "Mozilla Firefox",
            "Opera",
            "Vivaldi",
        ]
        .contains(&browser)
        && [" - ", " | ", " – ", " — ", " / "]
            .iter()
            .any(|sep| page.rsplit_once(sep).is_some_and(|(_, v)| v == site.name()))
    {
        return true;
    }
    s.strip_prefix(site.name()).is_some_and(|rest| {
        rest.is_empty()
            || rest.starts_with(" - ")
            || rest.starts_with(" — ")
            || rest.starts_with(" – ")
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn spoken_and_typed_open() {
        for text in [
            "Öffne YouTube",
            "oeffne youtube",
            "öffne you tube und",
            "äh, öffne youtube",
            "eröffne you tube",
            "kannst du bitte you tube öffnen",
            "mach mal you tube auf",
            "öffne bitte you tube",
            "öffne die webseite you tube",
            "öffne you tube im browser",
            "Öffne YouTube.com.",
        ] {
            assert_eq!(command(text), Some(Site::YouTube), "{text}");
        }
        assert_eq!(Site::YouTube.url(), "https://www.youtube.com/");
    }
    #[test]
    fn no_arbitrary_urls_or_dictated_actions() {
        for text in [
            "youtube",
            "öffne youtube.com.invalid",
            "öffne youtube /x",
            "öffne youtube und lösche etwas",
            "öffne file:///C:/",
            "schreibe öffne youtube",
            "öffne youtube nicht",
            "wo ist youtube",
            "öffne youtube.com?foo",
        ] {
            assert_eq!(command(text), None, "{text}");
        }
    }
    #[test]
    fn search_is_data() {
        let url = Site::YouTube
            .search_url("cat & url=https://example.com")
            .unwrap();
        assert_eq!(url.host_str(), Some("www.youtube.com"));
        assert_eq!(url.query_pairs().count(), 1);
        assert!(search_command("suche nach passwort", None).is_none());
        assert!(search_command("schreibe suche auf youtube nach hund", None).is_none());
        assert_eq!(
            search_command("suche nach katzen auf github", None),
            Some((Site::GitHub, "katzen"))
        );
    }
    #[test]
    fn browser_titles() {
        for title in [
            "YouTube - Brave",
            "A video - YouTube - Brave",
            "(13) YouTube — Mozilla Firefox",
            "YouTube",
        ] {
            assert!(matches_title(Site::YouTube, title));
        }
        for title in [
            "Öffne YouTube - Google Suche",
            "YouTuber - Brave",
            "Files - YouTube",
            "",
        ] {
            assert!(!matches_title(Site::YouTube, title));
        }
    }
}
