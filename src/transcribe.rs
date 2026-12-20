//! Local second pass over one utterance. Nano uses ONNX, full uses Q8 GGUF.
use anyhow::{Context, Result, ensure};
use ort::{session::Session, value::Tensor};
use std::{path::PathBuf, sync::Mutex};

fn preference() -> Result<PathBuf> {
    Ok(
        PathBuf::from(std::env::var_os("LOCALAPPDATA").context("Missing LocalAppData")?)
            .join("OpenDive")
            .join("asr.txt"),
    )
}
pub fn installed() -> bool {
    crate::speech::assets().is_ok_and(|dir| {
        ["nano.onnx", "onnxruntime.dll"]
            .iter()
            .all(|f| dir.join("cohere").join(f).is_file())
    })
}
pub use crate::full_asr::installed as full_installed;
use std::sync::{
    OnceLock,
    atomic::{AtomicUsize, Ordering},
};
fn selection() -> &'static AtomicUsize {
    static ACTIVE: OnceLock<AtomicUsize> = OnceLock::new();
    ACTIVE.get_or_init(|| {
        let pref = preference()
            .ok()
            .and_then(|p| std::fs::read_to_string(p).ok())
            .unwrap_or_default();
        AtomicUsize::new(match pref.trim() {
            "vosk" => 0,
            "nano" if installed() => 1,
            "cpu" if full_installed() => 3,
            "gpu" if full_installed() => 2,
            _ if full_installed() && crate::hardware::gpu_capable() => 2,
            _ if full_installed() => 3,
            _ => usize::from(installed()),
        })
    })
}
pub fn mode() -> usize {
    selection().load(Ordering::Acquire)
}
pub fn enabled() -> bool {
    mode() != 0
}
pub fn save(i: usize) -> Result<()> {
    let value = ["vosk", "nano", "gpu", "cpu"]
        .get(i)
        .context("Unknown model")?;
    selection().store(i, Ordering::Release);
    if let Ok(mut cache) = ENGINE.try_lock() {
        *cache = None;
    }
    let path = preference()?;
    std::fs::create_dir_all(path.parent().context("No profile")?)?;
    std::fs::write(path, value)?;
    Ok(())
}
struct Cohere {
    session: Session,
    vocab: Vec<String>,
    prompt: Vec<i64>,
}
// Reuse weights across microphone toggles. No audio or transcript is cached.
enum Engine {
    Nano(Box<Cohere>),
    Full(crate::full_asr::Worker, usize),
}
static ENGINE: Mutex<Option<Engine>> = Mutex::new(None);
/// A private microphone session takes sole ownership of a prepared engine.
/// It never publishes an engine that has processed microphone input.
#[derive(Default)]
pub(crate) struct FinalPass(Option<Engine>);

impl FinalPass {
    pub(crate) fn decode(&mut self, pcm: &[i16]) -> Result<String> {
        if !crate::privacy::active() {
            prepare()?;
            return recognize(pcm);
        }
        if self.0.is_none() {
            prepare()?;
            self.0 = ENGINE
                .lock()
                .map_err(|_| anyhow::anyhow!("Speech recognition unavailable"))?
                .take();
        }
        recognize_with(&mut self.0, pcm)
    }
}

pub fn prepare() -> Result<()> {
    let mut slot = ENGINE
        .lock()
        .map_err(|_| anyhow::anyhow!("Speech recognition unavailable"))?;
    let mode = mode();
    if slot.as_ref().is_none_or(|m| match m {
        Engine::Nano(_) => mode != 1,
        Engine::Full(_, i) => mode != *i,
    }) {
        *slot = None;
        if mode == 0 {
            return Ok(());
        }
        if mode >= 2 {
            let backend = crate::full_asr::Worker::start(mode == 2);
            let (worker, active) = match backend {
                Err(_) if mode == 2 => {
                    let cpu = crate::full_asr::Worker::start(false)?;
                    let _ = selection().compare_exchange(2, 3, Ordering::AcqRel, Ordering::Acquire);
                    (cpu, 3)
                }
                other => (other?, mode),
            };
            if active == self::mode() {
                *slot = Some(Engine::Full(worker, active));
            }
            return Ok(());
        }
        let dir = crate::speech::assets()?.join("cohere");
        ort::init_from(dir.join("onnxruntime.dll"))
            .map_err(|e| anyhow::anyhow!("{e}"))?
            .commit();
        let mut builder = Session::builder()?
            .with_intra_threads(
                std::thread::available_parallelism().map_or(2, |n| (n.get() / 2).clamp(1, 4)),
            )
            .map_err(|e| anyhow::anyhow!("{e}"))?;
        let session = builder.commit_from_file(dir.join("nano.onnx"))?;
        let tokenizer = session
            .metadata()?
            .custom("tokenizer")
            .context("Missing Cohere tokenizer")?;
        let json: serde_json::Value = serde_json::from_str(&tokenizer)?;
        let map = json["model"]["vocab"]
            .as_object()
            .context("Missing vocabulary")?;
        ensure!(
            !map.is_empty() && map.len() <= 200_000,
            "Invalid vocabulary"
        );
        let mut vocab = vec![String::new(); map.len()];
        for (piece, id) in map {
            let id = id.as_u64().context("Invalid token ID")? as usize;
            *vocab.get_mut(id).context("Wrong token ID")? = piece.clone();
        }
        let prompt = [
            "▁",
            "<|startofcontext|>",
            "<|startoftranscript|>",
            "<|pnc|>",
            "<|clean|>",
            if crate::speech::language() == "de" {
                "<|de|>"
            } else {
                "<|en|>"
            },
        ]
        .iter()
        .map(|k| {
            map.get(*k)
                .and_then(|v| v.as_i64())
                .context("Missing language token")
        })
        .collect::<Result<Vec<_>>>()?;
        *slot = Some(Engine::Nano(Box::new(Cohere {
            session,
            vocab,
            prompt,
        })));
    }
    Ok(())
}

pub fn recognize(samples: &[i16]) -> Result<String> {
    let mut slot = ENGINE
        .lock()
        .map_err(|_| anyhow::anyhow!("Speech recognition unavailable"))?;
    recognize_with(&mut slot, samples)
}

fn recognize_with(slot: &mut Option<Engine>, samples: &[i16]) -> Result<String> {
    ensure!(
        (320..=560000).contains(&samples.len()),
        "Shorten your command to 35 seconds or less."
    );
    let nano = match slot.as_mut().context("Speech model not ready")? {
        Engine::Full(worker, _) => {
            let result = worker.recognize(samples);
            if result.is_err() {
                *slot = None;
            }
            return result;
        }
        Engine::Nano(n) => n.as_mut(),
    };
    let Cohere {
        session,
        vocab,
        prompt,
    } = nano;
    let data: Vec<_> = samples.iter().map(|s| f32::from(*s) / 32768.).collect();
    let audio = Tensor::from_array(([1usize, data.len()], data))?;
    let prefix = Tensor::from_array(([1usize, prompt.len()], prompt.clone()))?;
    let output = session.run(ort::inputs!["audio"=>audio, "prompt"=>prefix])?;
    let (_, ids) = output["token_ids"].try_extract_tensor::<i64>()?;
    decode(vocab, ids)
}

// This export uses SentencePiece spaces and <0xNN> UTF-8 byte fallback.
fn decode(vocab: &[String], ids: &[i64]) -> Result<String> {
    let mut bytes = Vec::new();
    for &id in ids {
        let token = vocab.get(id as usize).context("Unbekanntes Sprach-Token")?;
        match token.as_str() {
            "<|endoftext|>" => break,
            "<|nospeech|>" => return Ok(String::new()),
            "<pad>" => continue,
            t if t.starts_with("<|") || t == "<unk>" => {
                anyhow::bail!("Speech unclear. Please repeat.")
            }
            t if t.len() == 6 && t.starts_with("<0x") && t.ends_with('>') => bytes.push(
                u8::from_str_radix(t.get(3..5).context("Invalid byte")?, 16)?,
            ),
            t => bytes.extend(t.replace('▁', " ").as_bytes()),
        }
    }
    Ok(String::from_utf8(bytes)?.trim().to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn bpe_and_utf8() {
        let v = [
            "▁",
            "<0xC3>",
            "<0x96>",
            "ffne",
            "▁YouTube",
            "<|endoftext|>",
            "<|nospeech|>",
        ]
        .map(str::to_owned);
        assert_eq!(decode(&v, &[0, 1, 2, 3, 4, 5, 4]).unwrap(), "Öffne YouTube");
        assert!(decode(&v, &[6]).unwrap().is_empty());
        assert!(decode(&v, &[-1]).is_err());
        assert!(decode(&v, &[1]).is_err());
    }
}
