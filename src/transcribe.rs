//! Optional second pass over one utterance. The pinned Nano INT8 export
//! provides its own log-mel frontend, decoder loop and BPE vocabulary.
use anyhow::{Context, Result, ensure};
use ort::{session::Session, value::Tensor};
use std::{path::PathBuf, sync::Mutex};

fn preference() -> Result<PathBuf> {
    Ok(
        PathBuf::from(std::env::var_os("LOCALAPPDATA").context("LocalAppData fehlt")?)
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
pub fn enabled() -> bool {
    installed()
        && !preference()
            .is_ok_and(|file| std::fs::read_to_string(file).is_ok_and(|v| v.trim() == "vosk"))
}
pub fn save(nano: bool) -> Result<()> {
    let path = preference()?;
    std::fs::create_dir_all(path.parent().context("Kein Profil")?)?;
    std::fs::write(path, if nano { "nano" } else { "vosk" })?;
    if !nano && let Ok(mut cache) = ENGINE.try_lock() {
        *cache = None;
    }
    Ok(())
}

struct Nano {
    session: Session,
    vocab: Vec<String>,
    prompt: Vec<i64>,
}
// Reuse weights across microphone toggles. No audio or transcript is cached.
static ENGINE: Mutex<Option<Nano>> = Mutex::new(None);
pub fn prepare() -> Result<()> {
    let mut slot = ENGINE
        .lock()
        .map_err(|_| anyhow::anyhow!("ASR nicht verfügbar"))?;
    if slot.is_none() {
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
            .context("Nano-Tokenizer fehlt")?;
        let json: serde_json::Value = serde_json::from_str(&tokenizer)?;
        let map = json["model"]["vocab"]
            .as_object()
            .context("Wortliste fehlt")?;
        ensure!(
            !map.is_empty() && map.len() <= 200_000,
            "Ungültige Wortliste"
        );
        let mut vocab = vec![String::new(); map.len()];
        for (piece, id) in map {
            let id = id.as_u64().context("Ungültige Token-ID")? as usize;
            *vocab.get_mut(id).context("Falsche Token-ID")? = piece.clone();
        }
        let prompt = [
            "▁",
            "<|startofcontext|>",
            "<|startoftranscript|>",
            "<|pnc|>",
            "<|clean|>",
            "<|de|>",
        ]
        .iter()
        .map(|k| {
            map.get(*k)
                .and_then(|v| v.as_i64())
                .context("Sprach-Token fehlt")
        })
        .collect::<Result<Vec<_>>>()?;
        *slot = Some(Nano {
            session,
            vocab,
            prompt,
        });
    }
    Ok(())
}

pub fn recognize(samples: &[i16]) -> Result<String> {
    ensure!(
        (320..=560000).contains(&samples.len()),
        "Bitte kürzer sprechen (max. 35 Sekunden)."
    );
    let mut slot = ENGINE
        .lock()
        .map_err(|_| anyhow::anyhow!("ASR nicht verfügbar"))?;
    let Nano {
        session,
        vocab,
        prompt,
    } = slot.as_mut().context("Sprachmodell nicht bereit")?;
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
                anyhow::bail!("Sprache unklar. Bitte wiederholen.")
            }
            t if t.len() == 6 && t.starts_with("<0x") && t.ends_with('>') => bytes.push(
                u8::from_str_radix(t.get(3..5).context("Ungültiges Byte")?, 16)?,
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
