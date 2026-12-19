//! Directional playback requests. Never toggle or broadcast a global media key.
use crate::target::{Target, cursor};
use anyhow::{Result, ensure};
use windows::{
    Media::Control::{
        GlobalSystemMediaTransportControlsSessionManager as Manager,
        GlobalSystemMediaTransportControlsSessionPlaybackStatus as Status,
    },
    Win32::System::WinRT::{RO_INIT_MULTITHREADED, RoInitialize, RoUninitialize},
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Playback {
    Pause,
    Play,
}
impl Playback {
    pub fn parse(raw: &str) -> Option<Self> {
        let words = crate::voice::clean(raw);
        let mut words = words.as_str();
        while let Some(tail) = [
            "bitte ",
            "jetzt ",
            "kannst du ",
            "könntest du ",
            "würdest du ",
            "mal ",
            "klicke auf ",
            "klick auf ",
            "drücke auf ",
            "drück auf ",
        ]
        .iter()
        .find_map(|p| words.strip_prefix(p))
        {
            words = tail;
        }
        let verb = words
            .split_whitespace()
            .filter(|w| {
                !matches!(
                    *w,
                    "das"
                        | "den"
                        | "die"
                        | "video"
                        | "musik"
                        | "song"
                        | "film"
                        | "wiedergabe"
                        | "player"
                        | "es"
                        | "bitte"
                        | "mal"
                        | "jetzt"
                        | "kurz"
                        | "gerade"
                        | "laufende"
                        | "aktuelle"
                        | "hier"
                        | "wieder"
                        | "the"
                        | "music"
                        | "media"
                        | "youtube"
                )
            })
            .collect::<Vec<_>>()
            .join(" ");
        match verb.as_str() {
            "pause" | "pausetaste" | "pausenbutton" | "pause taste" | "pausiere" | "pausier"
            | "pausieren" | "auf pause" | "mach pause" | "mach auf pause" | "drück auf pause"
            | "drücke auf pause" | "halte an" | "halt an" | "anhalten" | "stoppe" | "stopp"
            | "stop"
                if !matches!(words, "stop" | "stopp") =>
            {
                Some(Self::Pause)
            }
            "abspielen"
            | "fortsetzen"
            | "fortfahren"
            | "spiel weiter"
            | "spiele weiter"
            | "spiel ab"
            | "spiele ab"
            | "weiter abspielen"
            | "weiterlaufen lassen"
            | "weiterspielen"
            | "resume"
            | "play"
            | "setz fort"
            | "setze fort" => Some(Self::Play),
            _ => None,
        }
    }
    pub fn button(label: &str) -> Option<Self> {
        let l = label.trim().to_lowercase();
        let name = [
            " (k)",
            " (leertaste)",
            " (space)",
            " (spacebar)",
            " (strg+p)",
            " (ctrl+p)",
        ]
        .iter()
        .find_map(|p| l.strip_suffix(p))
        .unwrap_or(&l);
        match name {
            "pause"
            | "pausieren"
            | "wiedergabe pausieren"
            | "video pausieren"
            | "pause video"
            | "pause playback"
            | "anhalten" => Some(Self::Pause),
            "play"
            | "wiedergabe"
            | "wiedergeben"
            | "fortsetzen"
            | "abspielen"
            | "wiedergabe fortsetzen"
            | "play video"
            | "resume" => Some(Self::Play),
            _ => None,
        }
    }
    pub fn result(self) -> &'static str {
        match self {
            Self::Pause => "Wiedergabe pausiert.",
            Self::Play => "Wiedergabe läuft.",
        }
    }
}

fn belongs(app: &str, id: &str) -> bool {
    let id = id.to_lowercase();
    let stem = id.strip_suffix(".exe").unwrap_or(&id);
    stem == app
        || matches!(
            (app, stem),
            ("msedge", "microsoftedge")
                | ("msedge", "microsoft edge")
                | ("chrome", "google chrome")
                | ("brave", "brave browser")
        )
        || (app == "spotify" && id.starts_with("spotifyab.spotifymusic_"))
        || (app == "microsoft.media.player" && id.starts_with("microsoft.zunemusic_"))
}
struct Apartment;
impl Drop for Apartment {
    fn drop(&mut self) {
        unsafe { RoUninitialize() }
    }
}
// A timed-out discovery job must not be able to send a late command.
pub async fn change(t: Target, want: Playback) -> Result<Option<&'static str>> {
    let origin = cursor()?;
    let (tx, rx) = tokio::sync::oneshot::channel::<()>();
    let job = tokio::task::spawn_blocking(move || -> Result<_> {
        let cancel = tx;
        t.check()?;
        let Some(app) = crate::apps::process_of(t.hwnd) else {
            return Ok(None);
        };
        unsafe { RoInitialize(RO_INIT_MULTITHREADED)? };
        let _apt = Apartment;
        let mgr = Manager::RequestAsync()?.join()?;
        let mut candidates = mgr.GetSessions()?.into_iter().filter(|s| {
            s.SourceAppUserModelId()
                .is_ok_and(|id| belongs(&app, &id.to_string()))
        });
        let Some(s) = candidates.next() else {
            return Ok(None);
        };
        if candidates.next().is_some() {
            return Ok(None);
        }
        let state = s.GetPlaybackInfo()?.PlaybackStatus()?;
        let intended = if want == Playback::Pause {
            Status::Paused
        } else {
            Status::Playing
        };
        if state == intended {
            return Ok(Some(want.result()));
        }
        if state != Status::Playing && state != Status::Paused {
            return Ok(None);
        }
        t.check()?;
        ensure!(
            cursor()? == origin && !cancel.is_closed(),
            "Auftrag abgebrochen."
        );
        let sent = match want {
            Playback::Pause => s.TryPauseAsync(),
            Playback::Play => s.TryPlayAsync(),
        }?
        .join()?;
        if !sent {
            return Ok(None);
        }
        for _ in 0..15 {
            if s.GetPlaybackInfo()?.PlaybackStatus()? == intended {
                return Ok(Some(want.result()));
            }
            std::thread::sleep(std::time::Duration::from_millis(40));
        }
        anyhow::bail!("Player hat die Änderung nicht bestätigt.")
    });
    let outcome = tokio::time::timeout(std::time::Duration::from_secs(2), job).await;
    drop(rx);
    outcome
        .map_err(|_| anyhow::anyhow!("Player antwortet nicht."))?
        .map_err(|_| anyhow::anyhow!("Player nicht erreichbar."))?
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn directional() {
        for s in [
            "Pause",
            "Pausiere bitte das Video!",
            "Kannst du mal das Video pausieren?",
            "Halt das Video an",
            "Pausier die Musik",
            "Mach mal Pause",
        ] {
            assert_eq!(Playback::parse(s), Some(Playback::Pause), "{s}");
        }
        for s in [
            "Wo kann ich pausieren?",
            "schreibe pause",
            "Pause nicht",
            "Stopp",
            "Öffne das erste Video",
            "zeig mir die Pausetaste",
        ] {
            assert_eq!(Playback::parse(s), None, "{s}");
        }
        assert_eq!(
            Playback::parse("Spiel das Video weiter"),
            Some(Playback::Play)
        );
        assert_ne!(
            Playback::button("Wiedergabe (k)"),
            Playback::button("Pause (k)")
        );
        assert_eq!(Playback::button("Play/Pause"), None);
        assert!(belongs("brave", "Brave.exe"));
        assert!(!belongs("brave", "notbrave.exe"));
    }
}
