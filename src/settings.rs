//! Optional, read-only user preferences. There are deliberately no commands,
//! URLs, credentials or profile switches in this file.
use anyhow::{Context, Result, ensure};
use serde::Deserialize;
use std::{collections::BTreeMap, path::PathBuf, sync::OnceLock};

#[derive(Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Settings {
    pub preload: bool,
    pub answer_seconds: u32,
    pub voice_idle_seconds: u64,
    guide_labels: BTreeMap<String, String>,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            preload: true,
            answer_seconds: 30,
            voice_idle_seconds: 600,
            guide_labels: BTreeMap::new(),
        }
    }
}

impl Settings {
    fn parse(bytes: &[u8]) -> Result<Self> {
        let mut settings: Self =
            serde_json::from_slice(bytes.strip_prefix(&[0xef, 0xbb, 0xbf]).unwrap_or(bytes))
                .context("Ungültige JSON-Einstellungen")?;
        ensure!(
            (5..=60).contains(&settings.answer_seconds),
            "answer_seconds: 5–60"
        );
        ensure!(
            (30..=600).contains(&settings.voice_idle_seconds),
            "voice_idle_seconds: 30–600"
        );
        ensure!(
            settings.guide_labels.len() <= 128,
            "Maximal 128 Beschriftungen"
        );
        for (alias, label) in std::mem::take(&mut settings.guide_labels) {
            let key = crate::voice::clean(&alias);
            ensure!(
                !key.is_empty()
                    && !label.trim().is_empty()
                    && alias.len() <= 120
                    && label.len() <= 180
                    && !label.chars().any(char::is_control),
                "Ungültige Beschriftung"
            );
            ensure!(
                settings
                    .guide_labels
                    .insert(key, label.trim().to_owned())
                    .is_none(),
                "Doppelte Beschriftung"
            );
        }
        Ok(settings)
    }

    pub(crate) fn label(&self, query: &str, guide: bool) -> Option<&str> {
        if !guide || self.guide_labels.is_empty() {
            return None;
        }
        self.guide_labels
            .get(&crate::voice::clean(query))
            .map(String::as_str)
    }
}

static SETTINGS: OnceLock<Settings> = OnceLock::new();

pub fn load() -> Result<()> {
    if let Some(file) = std::env::var_os("OPENDIVE_CONFIG") {
        let path = PathBuf::from(file);
        ensure!(
            crate::privacy::local_path(&path) && path.is_file() && path.metadata()?.len() <= 65536,
            "OPENDIVE_CONFIG muss eine lokale JSON-Datei bis 64 KiB sein."
        );
        let settings = Settings::parse(&std::fs::read(path)?)?;
        ensure!(
            SETTINGS.set(settings).is_ok(),
            "Einstellungen bereits geladen"
        );
    }
    Ok(())
}

pub fn get() -> &'static Settings {
    SETTINGS.get_or_init(Settings::default)
}

#[test]
fn labels_only_affect_guidance() {
    let settings = Settings::parse(br#"{"guide_labels":{"Mein Kalender":"Calendar"}}"#).unwrap();
    assert_eq!(settings.label("mein Kalender?", true), Some("Calendar"));
    assert_eq!(settings.label("mein Kalender", false), None);
    assert_eq!(settings.label("Kalender", true), None);
    assert_eq!(settings.answer_seconds, 30);
}

#[test]
fn no_policy_override_or_ambiguous_names() {
    for s in [
        r#"{"connected":true}"#,
        r#"{"answer_seconds":0}"#,
        r#"{"voice_idle_seconds":700}"#,
        r#"{"guide_labels":{"A":"x","a!":"y"}}"#,
        r#"{"guide_labels":{"name":"bad\nlabel"}}"#,
    ] {
        assert!(Settings::parse(s.as_bytes()).is_err());
    }
}
