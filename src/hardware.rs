//! Prefer measured local models. Fall back to a conservative memory budget.
//! Never pull weights, start a daemon, or select a remote profile here.
use serde::Deserialize;
use std::time::Duration;
use windows::Win32::Graphics::Dxgi::{CreateDXGIFactory1, IDXGIFactory1};
use windows_sys::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};

#[derive(Clone, Deserialize)]
struct Entry {
    name: String,
    digest: String,
    size: u64,
    remote_model: Option<String>,
    remote_host: Option<String>,
}
#[derive(Deserialize)]
struct Tags {
    models: Vec<Entry>,
}
#[derive(Deserialize)]
struct Score {
    name: String,
    digest: String,
    hits: u32,
    count: u32,
    total_ms: f64,
}

pub fn gpu_capable() -> bool {
    // Low available system RAM is a reason to avoid loading the 2B
    // recognizer on the CPU. The Vulkan worker has its own startup fallback.
    unsafe {
        CreateDXGIFactory1::<IDXGIFactory1>().is_ok_and(|f| {
            (0..16).any(|i| {
                f.EnumAdapters1(i)
                    .and_then(|a| a.GetDesc1())
                    .is_ok_and(|d| d.DedicatedVideoMemory >= 6 * (1usize << 30))
            })
        })
    }
}
fn budget() -> u64 {
    let mut m = MEMORYSTATUSEX {
        dwLength: std::mem::size_of::<MEMORYSTATUSEX>() as u32,
        ..Default::default()
    };
    unsafe {
        if GlobalMemoryStatusEx(&mut m) == 0 {
            return 0;
        }
        let mut vram = 0;
        if let Ok(factory) = CreateDXGIFactory1::<IDXGIFactory1>() {
            for i in 0..16 {
                let Ok(adapter) = factory.EnumAdapters1(i) else {
                    break;
                };
                if let Ok(d) = adapter.GetDesc1() {
                    vram = vram.max(d.DedicatedVideoMemory as u64);
                }
            }
        }
        let gib = 1 << 30;
        if vram >= 3 * gib {
            (vram * 3 / 5).min(m.ullAvailPhys * 2 / 3)
        } else {
            (m.ullAvailPhys / 3).min(3 * gib)
        }
    }
}
fn pick(models: &[Entry], scores: &[Score], limit: u64) -> Option<String> {
    let local = models.iter().filter(|v| {
        v.size <= limit
            && v.size > 100_000_000
            && v.remote_host.is_none()
            && v.remote_model.is_none()
            && !v.name.to_lowercase().contains("cloud")
            && matches!(
                v.name.split(':').next(),
                Some(
                    "qwen3.5"
                        | "qwen3-vl"
                        | "qwen3"
                        | "gemma3"
                        | "gemma4"
                        | "llama3.2"
                        | "phi4-mini"
                )
            )
    });
    let mut candidates = Vec::new();
    for model in local {
        let score = scores.iter().find(|r| {
            r.name == model.name
                && r.digest == model.digest
                && r.count >= 6
                && r.hits <= r.count
                && r.total_ms > 0.0
        });
        if let Some(s) = score {
            if (s.hits as f64 / s.count as f64) >= 0.66 {
                candidates.push((s.hits as f64 / s.count as f64, -s.total_ms, model));
            }
        } else {
            candidates.push((0.0, model.size as f64, model));
        }
    }
    candidates
        .into_iter()
        .max_by(|a, b| a.0.total_cmp(&b.0).then(a.1.total_cmp(&b.1)))
        .map(|(_, _, m)| m.name.clone())
}
#[derive(Deserialize)]
struct Resident {
    name: String,
    digest: String,
    size: u64,
    size_vram: u64,
}
#[derive(Deserialize)]
struct Running {
    models: Vec<Resident>,
}
fn resident(models: &[Entry], scores: &[Score], running: &[Resident]) -> Option<String> {
    // Reuse a fully GPU-resident local model only when both the name and
    // digest match the installed catalog. Retain the normal model filters.
    let loaded: Vec<_> = models
        .iter()
        .filter(|m| {
            running.iter().any(|r| {
                r.name == m.name
                    && !m.digest.is_empty()
                    && r.digest == m.digest
                    && r.size > 0
                    && r.size_vram >= r.size
            })
        })
        .cloned()
        .collect();
    pick(&loaded, scores, u64::MAX)
}

pub async fn auto() -> Option<String> {
    if crate::privacy::active() || std::env::var_os("OPENDIVE_OFFLINE").is_some() {
        return None;
    }
    let client = crate::model::client().ok()?;
    let tags = client
        .get("http://127.0.0.1:11434/api/tags")
        .timeout(Duration::from_millis(300))
        .send()
        .await
        .ok()?
        .json::<Tags>()
        .await
        .ok()?;
    let exe = std::env::current_exe().ok()?;
    let dir = exe.parent()?;
    let root = dir
        .parent()
        .and_then(|d| d.parent())
        .filter(|p| {
            p.join("Cargo.toml").is_file() && dir.parent().is_some_and(|p| p.ends_with("target"))
        })
        .unwrap_or(dir);
    let scores: Vec<Score> = std::fs::read(root.join("model-profile.json"))
        .ok()
        .and_then(|s| serde_json::from_slice(&s).ok())
        .unwrap_or_default();
    if let Some(model) = pick(&tags.models, &scores, budget()) {
        return Some(model);
    }
    let running = client
        .get("http://127.0.0.1:11434/api/ps")
        .timeout(Duration::from_millis(250))
        .send()
        .await
        .ok()?
        .json::<Running>()
        .await
        .ok()?;
    resident(&tags.models, &scores, &running.models)
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn reuse_gpu_model_only_on_verified_match() {
        let mut m = Entry {
            name: "qwen3.5:4b".into(),
            digest: "123".into(),
            size: 3_000_000_000,
            remote_model: None,
            remote_host: None,
        };
        let r = Resident {
            name: m.name.clone(),
            digest: m.digest.clone(),
            size: m.size,
            size_vram: m.size,
        };
        let check = |m: &Entry, r: &Resident| {
            resident(std::slice::from_ref(m), &[], std::slice::from_ref(r))
        };
        assert_eq!(check(&m, &r).as_deref(), Some("qwen3.5:4b"));
        m.remote_host = Some("remote".into());
        assert_eq!(check(&m, &r), None);
        m.remote_host = None;
        m.digest = "changed".into();
        assert_eq!(check(&m, &r), None);
        m.digest = r.digest.clone();
        assert_eq!(check(&m, &Resident { size_vram: 1, ..r }), None);
    }
    #[test]
    fn measured_local_only() {
        let mut models = ["qwen3.5:2b", "qwen3-vl:4b", "gemma4:cloud"].map(|name| Entry {
            name: name.into(),
            digest: name.into(),
            size: 2_000_000_000,
            remote_model: None,
            remote_host: None,
        });
        models[1].size *= 2;
        let mut scores = models.each_ref().map(|m| Score {
            name: m.name.clone(),
            digest: m.digest.clone(),
            hits: 5,
            count: 6,
            total_ms: 90.,
        });
        scores[1].total_ms = 60.;
        scores[2].hits = 6;
        assert_eq!(
            pick(&models, &scores, 5 << 30),
            Some(models[1].name.clone())
        );
        scores[1].hits = 3;
        assert_eq!(
            pick(&models, &scores, 5 << 30),
            Some(models[0].name.clone())
        );
        assert_eq!(pick(&models, &scores, 1 << 30), None);
        models[0].remote_model = Some("remote".into());
        assert_eq!(pick(&models, &scores, 5 << 30), None);
        scores[1].digest = "old".into();
        assert_eq!(
            pick(&models, &scores, 5 << 30),
            Some(models[1].name.clone())
        );
    }
}
