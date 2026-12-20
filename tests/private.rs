//! Run in a separate process because the desktop policy is immutable.
use opendive::{
    hardware, local,
    model::{self, Model, PROVIDERS},
    privacy, research, web,
    work::Work,
};

#[tokio::test]
async fn default_desktop_denies_external_sinks_even_if_called_directly() {
    privacy::initialize(std::iter::empty());
    assert!(privacy::active());
    assert_eq!(research::Mode::load(), research::Mode::Off);
    assert!(hardware::auto().await.is_none());
    for provider in PROVIDERS {
        assert!(Model::configured(provider, "test".into(), "https://example.com", "").is_err());
    }
    let http = model::client().unwrap();
    let err = research::answer(&http, None, "fixture").await.unwrap_err();
    assert!(err.to_string().contains("ausgeschaltet"));
    assert!(
        web::Site::GitHub
            .search("fixture")
            .unwrap_err()
            .to_string()
            .contains("Privatmodus")
    );
    let label = opendive::reading::Label {
        text: "fixture".into(),
        center: (0, 0),
    };
    assert!(
        local::locate(&http, "test", "test", &[label])
            .await
            .unwrap_err()
            .to_string()
            .contains("Privatmodus")
    );
    for command in [
        "suche auf youtube nach rust und vergleiche die ersten fünf videos",
        "recherchiere open source und fasse die ersten drei treffer zusammen",
        "gehe zu meinem youtube-kanal und analysiere meine letzten fünf videos",
        "vergleiche diese seite und erstelle eine tabelle",
    ] {
        let mut work = Work::default();
        let reply = work
            .submit(command, None, None, &http, research::Mode::Auto)
            .unwrap();
        assert!(reply.contains("Privatmodus"), "{command} returned {reply}");
        assert!(!work.working());
    }
}
