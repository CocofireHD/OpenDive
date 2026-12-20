//! Semantic targeting with Windows OCR and a loopback embedding model.
//! Inputs are short strings. No image is transmitted by this route.
use crate::{
    client::Shot,
    reading::{Label, Reader},
};
use anyhow::{Context, Result, ensure};
use serde::Deserialize;
use std::time::{Duration, Instant};

pub const DEFAULT_MODEL: &str = "nomic-embed-text";
pub fn port() -> u16 {
    std::env::var("OPENDIVE_EMBED_PORT")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(11434)
}
pub fn default_model() -> String {
    std::env::var("OPENDIVE_EMBED_MODEL").unwrap_or_else(|_| DEFAULT_MODEL.to_owned())
}
pub fn exact(query: &str, labels: &[Label]) -> Result<Option<usize>> {
    let q = crate::voice::clean(query);
    ensure!(!q.is_empty(), "Use a word or phrase");
    let mut matches = labels
        .iter()
        .enumerate()
        .filter(|(_, l)| crate::voice::clean(&l.text) == q);
    let index = matches.next().map(|(i, _)| i);
    ensure!(
        matches.next().is_none(),
        "Multiple labels match that request"
    );
    Ok(index)
}

pub struct Observation {
    pub shot: Shot,
    pub labels: Vec<Label>,
    pub capture: Duration,
    pub ocr: Duration,
}
pub fn observe(hwnd: isize) -> Result<Observation> {
    let start = Instant::now();
    let shot = Shot::from_window(hwnd)?;
    read_labels(shot, start.elapsed())
}

pub fn observe_again(
    hwnd: isize,
    initial: std::sync::Arc<Observation>,
) -> Result<std::sync::Arc<Observation>> {
    let start = Instant::now();
    let shot = Shot::from_window(hwnd)?;
    if initial.shot.area == shot.area && initial.shot.bgra == shot.bgra {
        return Ok(initial);
    }
    Ok(std::sync::Arc::new(read_labels(shot, start.elapsed())?))
}

fn read_labels(shot: Shot, capture: Duration) -> Result<Observation> {
    let time = Instant::now();
    let labels = Reader::new()?.read(&shot)?;
    let ocr = time.elapsed();
    Ok(Observation {
        shot,
        labels,
        capture,
        ocr,
    })
}

#[derive(Deserialize)]
struct Output {
    embeddings: Vec<Vec<f32>>,
}
#[derive(Debug)]
pub struct Match {
    pub index: usize,
    pub similarity: f32,
    pub margin: f32,
}
fn cosine(a: &[f32], b: &[f32]) -> Result<f32> {
    ensure!(
        !a.is_empty() && a.len() == b.len(),
        "Invalid vector dimensions"
    );
    let (dot, aa, bb) = a.iter().zip(b).fold((0., 0., 0.), |(s, x, y), (i, j)| {
        (s + i * j, x + i * i, y + j * j)
    });
    let similarity = dot / (aa * bb).sqrt();
    ensure!(similarity.is_finite(), "Invalid local model output");
    Ok(similarity)
}
fn rank(v: &[Vec<f32>]) -> Result<Match> {
    ensure!(v.len() >= 2, "Need at least one candidate");
    let mut ranked = v[1..]
        .iter()
        .enumerate()
        .map(|(i, e)| Ok((i, cosine(&v[0], e)?)))
        .collect::<Result<Vec<_>>>()?;
    ranked.sort_by(|a, b| b.1.total_cmp(&a.1));
    let (index, similarity) = ranked[0];
    let margin = similarity - ranked.get(1).map_or(-1., |v| v.1);
    ensure!(margin > 1e-5, "Ambiguous screen labels");
    Ok(Match {
        index,
        similarity,
        margin,
    })
}

pub async fn locate(
    http: &reqwest::Client,
    model: &str,
    query: &str,
    labels: &[Label],
) -> Result<Match> {
    ensure!(
        !query.trim().is_empty() && !model.trim().is_empty(),
        "Enter a request and embedding model ID"
    );
    ensure!(
        !labels.is_empty() && labels.len() <= 64,
        "Use a smaller window with 1 to 64 readable lines"
    );
    let mut input = vec![format!("search_query: {}", query.trim())];
    input.extend(
        labels
            .iter()
            .map(|l| format!("search_document: {}", l.text.trim())),
    );
    rank(&embed(http, model, input).await?)
}

/// Session-local text vectors only. Labels are looked up again after every
/// capture. Never cache coordinates, screenshots, queries or predictions.
pub struct Index {
    model: String,
    vectors: std::collections::HashMap<String, Vec<f32>>,
}
impl Index {
    pub async fn prepare(http: &reqwest::Client, model: &str, labels: &[Label]) -> Result<Self> {
        ensure!(
            !model.is_empty() && (1..=64).contains(&labels.len()),
            "Unsupported candidate count"
        );
        let names = labels
            .iter()
            .map(|l| l.text.trim().to_owned())
            .collect::<Vec<_>>();
        let input = names
            .iter()
            .map(|s| format!("search_document: {s}"))
            .collect();
        let values = embed(http, model, input).await?;
        Ok(Self {
            model: model.to_owned(),
            vectors: names.into_iter().zip(values).collect(),
        })
    }

    fn ordered(&self, labels: &[Label]) -> Option<Vec<Vec<f32>>> {
        labels
            .iter()
            .map(|l| self.vectors.get(l.text.trim()).cloned())
            .collect()
    }

    pub async fn locate(
        &self,
        http: &reqwest::Client,
        query: &str,
        labels: &[Label],
    ) -> Result<Match> {
        ensure!(
            (1..=64).contains(&labels.len()) && !query.trim().is_empty(),
            "Use 1 to 64 readable lines and a request"
        );
        let Some(mut rows) = self.ordered(labels) else {
            return locate(http, &self.model, query, labels).await;
        };
        let mut v = embed(
            http,
            &self.model,
            vec![format!("search_query: {}", query.trim())],
        )
        .await?;
        v.append(&mut rows);
        rank(&v)
    }
}

async fn embed(http: &reqwest::Client, model: &str, input: Vec<String>) -> Result<Vec<Vec<f32>>> {
    crate::privacy::require_connected()?;
    let body = serde_json::json!({"model":model,"input":input,"keep_alive":"10m",
        "options":{"num_gpu":0,"num_thread":6}});
    let mut response = http
        .post(format!("http://127.0.0.1:{}/api/embed", port()))
        .json(&body)
        .send()
        .await
        .context("Cannot reach local Ollama. Start the server or choose Find control.")?;
    ensure!(
        response.status().is_success(),
        "Ollama returned {}. Check the embedding model ID.",
        response.status()
    );
    let mut bytes = Vec::new();
    while let Some(chunk) = response.chunk().await? {
        ensure!(
            bytes.len() + chunk.len() <= 8 * 1024 * 1024,
            "Embedding response too large"
        );
        bytes.extend_from_slice(&chunk);
    }
    let output: Output = serde_json::from_slice(&bytes)?;
    ensure!(
        output.embeddings.len() == input.len(),
        "Missing candidate embeddings"
    );
    Ok(output.embeddings)
}

pub fn recheck(hwnd: isize, observation: &Observation, p: (i32, i32)) -> Result<()> {
    let next = Shot::from_window(hwnd)?;
    let r = observation.shot.area;
    ensure!(r == next.area, "Window moved");
    let (x, y) = (p.0 - r.x, p.1 - r.y);
    ensure!(
        (0..r.w).contains(&x) && (0..r.h).contains(&y),
        "Invalid point"
    );
    for row in (y - 16).max(0)..(y + 17).min(r.h) {
        let range = ((row * r.w + (x - 36).max(0)) * 4) as usize
            ..((row * r.w + (x + 37).min(r.w)) * 4) as usize;
        ensure!(
            next.bgra[range.clone()] == observation.shot.bgra[range],
            "Label changed during inference"
        );
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn vector_cache_tracks_text_and_forgets_placement() {
        let idx = Index {
            model: String::new(),
            vectors: [("A".into(), vec![1.]), ("B".into(), vec![2.])].into(),
        };
        let row = |s: &str| Label {
            text: s.to_owned(),
            center: (0, 0),
        };
        assert_eq!(
            idx.ordered(&[row("B"), row("A")]).unwrap(),
            vec![vec![2.], vec![1.]]
        );
        assert!(idx.ordered(&[row("B"), row("C")]).is_none());
    }
    #[test]
    fn exact_matches_must_be_unique() {
        let l = Label {
            text: "Settings!".into(),
            center: (3, 4),
        };
        assert_eq!(
            exact("SETTINGS", std::slice::from_ref(&l)).unwrap(),
            Some(0)
        );
        assert_eq!(
            exact("change preferences", std::slice::from_ref(&l)).unwrap(),
            None
        );
        assert!(exact("settings", &[l.clone(), l]).is_err());
    }
    #[test]
    fn scores_are_normalized() {
        let m = rank(&[vec![1., 0.], vec![100., 100.], vec![0.1, 0.]]).unwrap();
        assert_eq!(m.index, 1);
        assert!((m.similarity - 1.).abs() < 1e-6);
    }
    #[test]
    fn invalid_vectors_and_ties_fail_closed() {
        for v in [
            vec![vec![1.], vec![0.]],
            vec![vec![1.], vec![1., 1.]],
            vec![vec![1.], vec![1.], vec![1.]],
            vec![vec![1.], vec![f32::NAN]],
        ] {
            assert!(rank(&v).is_err());
        }
    }
}
