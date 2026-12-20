//! The desktop process installs its policy once, before creating any workers.
//! Diagnostic tools are separate programs and can explicitly test other providers.
use anyhow::{Context, Result, ensure};
use std::{
    path::{Path, PathBuf},
    sync::OnceLock,
};

static PRIVATE: OnceLock<bool> = OnceLock::new();

pub fn initialize(args: impl Iterator<Item = String>) {
    PRIVATE
        .set(is_private(args))
        .expect("desktop policy already set");
}

fn is_private(args: impl Iterator<Item = String>) -> bool {
    let mut connected = false;
    for arg in args {
        match arg.as_str() {
            "--connected" => connected = true,
            "--private" => {
                connected = false;
                break;
            }
            _ => {}
        }
    }
    !connected
}

pub fn active() -> bool {
    PRIVATE.get().copied().unwrap_or(false)
}

pub fn require_connected() -> Result<()> {
    ensure!(
        !active(),
        "Im Privatmodus gesperrt. Für externe Dienste mit --connected starten."
    );
    Ok(())
}

// Read the local blob reference directly. No requests to the Ollama daemon,
// downloads, remote tags, or paths taken verbatim from a manifest.
fn installed_model(root: &Path) -> Option<PathBuf> {
    let path = root.join("manifests/registry.ollama.ai/library/qwen3.5/2b");
    let manifest: serde_json::Value = serde_json::from_slice(&std::fs::read(path).ok()?).ok()?;
    let layer = manifest["layers"]
        .as_array()?
        .iter()
        .find(|l| l["mediaType"] == "application/vnd.ollama.image.model")?;
    let id = layer["digest"].as_str()?.strip_prefix("sha256:")?;
    if id.len() != 64 || !id.bytes().all(|c| c.is_ascii_hexdigit()) {
        return None;
    }
    let path = root.join("blobs").join(format!("sha256-{id}"));
    (path.is_file() && path.metadata().ok()?.len() == layer["size"].as_u64()?).then_some(path)
}

pub(crate) fn local_path(path: &Path) -> bool {
    use std::path::{Component, Prefix};
    path.is_absolute()
        && matches!(path.components().next(),Some(Component::Prefix(p)) if matches!(p.kind(),Prefix::Disk(_) | Prefix::VerbatimDisk(_)))
}

pub fn weights() -> Result<Option<PathBuf>> {
    let file = match std::env::var_os("OPENDIVE_GGUF") {
        Some(v) if v == "off" => return Ok(None),
        Some(v) => {
            let path = PathBuf::from(v);
            ensure!(
                local_path(&path) && path.is_file(),
                "OPENDIVE_GGUF muss eine vorhandene lokale Datei sein."
            );
            Some(path)
        }
        None => {
            let root = std::env::var_os("OLLAMA_MODELS")
                .map(PathBuf::from)
                .or_else(|| {
                    std::env::var_os("USERPROFILE")
                        .map(|home| PathBuf::from(home).join(".ollama/models"))
                });
            root.filter(|p| local_path(p))
                .and_then(|p| installed_model(&p))
        }
    };
    if file.is_some()
        && let Err(e) = crate::full_asr::runtime()
    {
        if std::env::var_os("OPENDIVE_GGUF").is_some() {
            return Err(e);
        }
        return Ok(None);
    }
    Ok(file)
}

use crate::full_asr::Worker;
use std::sync::Arc;
use tokio::sync::{Mutex, OnceCell};

/// A preloaded worker can be consumed once. No process which has received
/// user input is ever put back in standby, including on request cancellation.
#[derive(Clone)]
pub(crate) struct Standby {
    path: PathBuf,
    idle: Arc<Mutex<Option<Worker>>>,
}

impl Standby {
    pub(crate) fn new(path: PathBuf) -> Self {
        Self {
            path,
            idle: Default::default(),
        }
    }

    async fn start(path: PathBuf) -> Result<Worker> {
        tokio::task::spawn_blocking(move || {
            let device = std::env::var("OPENDIVE_DEVICE").unwrap_or_else(|_| "auto".into());
            let gpu = match device.as_str() {
                "auto" => crate::hardware::gpu_capable(),
                "cpu" => false,
                "gpu" => true,
                _ => anyhow::bail!("OPENDIVE_DEVICE: auto, cpu, gpu"),
            };
            match crate::full_asr::Worker::launch(gpu, &path, None) {
                Err(_) if gpu && device == "auto" => {
                    crate::full_asr::Worker::launch(false, &path, None)
                }
                result => result,
            }
        })
        .await
        .context("Modellstart abgebrochen")?
    }

    pub(crate) fn preload(&self) {
        if !crate::settings::get().preload {
            return;
        }
        let Ok(mut slot) = self.idle.clone().try_lock_owned() else {
            return;
        };
        if slot.is_some() {
            return;
        }
        let path = self.path.clone();
        tokio::spawn(async move {
            if let Ok(worker) = Self::start(path).await {
                // Vulkan may compile kernels on the first *actual* prompt.
                // Use constant synthetic text before any task owns this worker.
                let _ = worker.warm_text().await;
                *slot = Some(worker);
            }
        });
    }

    async fn take(&self) -> Result<Worker> {
        if let Some(worker) = self.idle.lock().await.take().filter(Worker::running) {
            return Ok(worker);
        }
        Self::start(self.path.clone()).await
    }
}

pub(crate) struct Inference {
    source: Standby,
    worker: OnceCell<Worker>,
}

impl Inference {
    pub(crate) fn new(source: Standby) -> Self {
        Self {
            source,
            worker: Default::default(),
        }
    }

    pub(crate) async fn worker(&self) -> Result<&Worker> {
        let w = self.worker.get_or_try_init(|| self.source.take()).await?;
        ensure!(w.running(), "Lokaler Modellprozess beendet.");
        Ok(w)
    }
}

#[test]
fn private_is_default_and_wins_conflicts() {
    for flags in [
        vec![],
        vec!["--typo"],
        vec!["--connected", "--private"],
        vec!["--private", "--connected"],
    ] {
        assert!(is_private(flags.into_iter().map(String::from)));
    }
    assert!(!is_private(["--connected".to_owned()].into_iter()));
}

#[test]
fn excludes_unc_and_relative_model_paths() {
    assert!(local_path(Path::new(r"D:\AI\chat.gguf")));
    assert!(!local_path(Path::new(r"\\server\share\chat.gguf")));
    assert!(!local_path(Path::new("model.gguf")));
}
