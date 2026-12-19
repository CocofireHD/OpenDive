//! Translate NDJSON and server-sent events back into a *completed* wire
//! response. No partial field or incomplete tool call can reach dispatch.
use super::*;
use std::time::Instant;

#[derive(Default)]
struct Stream {
    text: String,
    complete: bool,
    last: Option<Value>,
    blocks: usize,
    stopped: bool,
}
impl Stream {
    fn line(&mut self, provider: Provider, line: &str) -> Result<()> {
        let line = line.trim();
        if line.is_empty()
            || line.starts_with([':', '\u{feff}'])
            || line.starts_with("event:")
            || line.starts_with("id:")
        {
            return Ok(());
        }
        let data = line.strip_prefix("data:").unwrap_or(line).trim();
        if data == "[DONE]" {
            ensure!(self.complete, "Stream vorzeitig beendet.");
            return Ok(());
        }
        let v: Value = serde_json::from_str(data).context("Ungültiger Stream")?;
        ensure!(
            v["error"].is_null() && v["type"] != "error",
            "API-Stream meldet einen Fehler."
        );
        let delta = match provider {
            Provider::Ollama => {
                ensure!(
                    !self.complete && v["message"]["tool_calls"].is_null(),
                    "Unerwartete Ollama-Antwort"
                );
                if v["done"] == true {
                    ensure!(v["done_reason"] != "length", "Ollama-Ausgabe gekürzt");
                    self.complete = true;
                }
                &v["message"]["content"]
            }
            Provider::OpenAi => match v["type"].as_str() {
                Some("response.output_text.delta") => {
                    ensure!(!self.complete, "Doppeltes Ergebnis");
                    &v["delta"]
                }
                Some("response.completed") => {
                    ensure!(!self.complete, "Doppeltes Ergebnis");
                    let raw = provider.raw(&v["response"])?;
                    ensure!(
                        self.text.is_empty() || self.text.trim() == raw,
                        "Widersprüchliche Antwort"
                    );
                    self.last = Some(v["response"].clone());
                    self.complete = true;
                    return Ok(());
                }
                Some("response.failed" | "response.incomplete" | "response.refusal.delta") => {
                    bail!("Antwort nicht abgeschlossen.")
                }
                _ => return Ok(()),
            },
            Provider::Claude => {
                ensure!(!self.complete, "Doppelte Claude-Antwort");
                match v["type"].as_str() {
                    Some("content_block_start") => {
                        let kind = v["content_block"]["type"].as_str();
                        if matches!(kind, Some("thinking" | "redacted_thinking")) {
                            return Ok(());
                        }
                        self.blocks += 1;
                        ensure!(
                            kind == Some("text") && self.blocks == 1,
                            "Ungültiger Claude-Block"
                        );
                        &v["content_block"]["text"]
                    }
                    Some("content_block_delta") if v["delta"]["type"] == "text_delta" => {
                        ensure!(self.blocks == 1 && !self.stopped, "Unerwarteter Text");
                        &v["delta"]["text"]
                    }
                    Some("message_delta") => {
                        ensure!(
                            v["delta"]["stop_reason"] == "end_turn",
                            "Claude-Ausgabe unvollständig."
                        );
                        self.stopped = true;
                        return Ok(());
                    }
                    Some("message_stop") => {
                        ensure!(self.stopped, "Antwort abgebrochen");
                        self.complete = true;
                        return Ok(());
                    }
                    _ => return Ok(()),
                }
            }
            _ => {
                let choices = v["choices"].as_array().context("Kein Chat-Stream")?;
                if choices.is_empty() && !v["usage"].is_null() {
                    return Ok(());
                }
                ensure!(choices.len() == 1 && !self.complete, "Mehrdeutige Antwort.");
                let c = &choices[0];
                ensure!(
                    (c["index"].is_null() || c["index"] == 0)
                        && c["delta"]["tool_calls"].is_null()
                        && c["delta"]["function_call"].is_null()
                        && c["delta"]["refusal"].is_null(),
                    "Unzulässige Modellaktion"
                );
                if !c["finish_reason"].is_null() {
                    ensure!(c["finish_reason"] == "stop", "Modellantwort abgebrochen.");
                    self.complete = true;
                }
                &c["delta"]["content"]
            }
        };
        if let Some(t) = delta.as_str() {
            self.text.push_str(t);
        }
        ensure!(self.text.len() <= 8192, "Streamantwort zu groß.");
        Ok(())
    }
    fn finish(self, p: Provider) -> Result<Value> {
        ensure!(
            self.complete,
            "Verbindung vor vollständiger Antwort beendet."
        );
        Ok(match p {
            Provider::OpenAi => self.last.context("Kein Ergebnis")?,
            Provider::Claude => {
                json!({"stop_reason":"end_turn","content":[{"type":"text","text":self.text}]})
            }
            Provider::Ollama => json!({"done":true,"message":{"content":self.text}}),
            _ => json!({"choices":[{"finish_reason":"stop","message":{"content":self.text}}]}),
        })
    }
    fn preview(&self) -> Option<String> {
        // Expose only answer text, never raw internal JSON or partial actions.
        let s = self
            .text
            .trim_start()
            .strip_prefix('{')?
            .trim_start()
            .strip_prefix("\"action\"")?
            .trim_start()
            .strip_prefix(':')?
            .trim_start()
            .strip_prefix("\"answer\"")?
            .trim_start()
            .strip_prefix(',')?
            .trim_start()
            .strip_prefix("\"text\"")?
            .trim_start()
            .strip_prefix(':')?
            .trim_start()
            .strip_prefix('"')?;
        let t = s.split(['"', '\\']).next()?.trim();
        (!t.is_empty() && !t.chars().any(char::is_control)).then(|| t.chars().take(160).collect())
    }
}

pub(super) async fn receive(
    mut response: reqwest::Response,
    provider: Provider,
    mut update: impl FnMut(&str),
) -> Result<Value> {
    let content = response
        .headers()
        .get("content-type")
        .and_then(|v| v.to_str().ok())
        .unwrap_or("");
    let mut streamed = content.contains("event-stream") || content.contains("ndjson");
    let mut pending = Vec::new();
    let mut state = Stream::default();
    let mut size = 0;
    let mut last = Instant::now() - Duration::from_secs(1);
    let mut previous = String::new();
    while let Some(bytes) = response.chunk().await? {
        size += bytes.len();
        ensure!(size <= 256 * 1024, "Antwort zu groß.");
        pending.extend_from_slice(&bytes);
        streamed |= pending.starts_with(b"data:") || pending.starts_with(b"event:");
        if !streamed {
            continue;
        }
        let end = pending
            .iter()
            .rposition(|b| *b == b'\n')
            .map_or(0, |i| i + 1);
        for line in pending[..end].split(|b| *b == b'\n') {
            state.line(provider, std::str::from_utf8(line)?)?;
        }
        pending.drain(..end);
        if last.elapsed() >= Duration::from_millis(32)
            && let Some(s) = state.preview()
            && previous != s
        {
            update(&s);
            previous = s;
            last = Instant::now();
        }
    }
    if !streamed {
        return Ok(serde_json::from_slice(&pending)?);
    }
    if !pending.is_empty() {
        state.line(provider, std::str::from_utf8(&pending)?)?;
    }
    state.finish(provider)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn incomplete_and_ambiguous_never_execute() {
        for p in PROVIDERS {
            assert!(
                Stream {
                    text: r#"{"action":"click","x":1,"y":1}"#.into(),
                    ..Default::default()
                }
                .finish(p)
                .is_err()
            );
        }
        for line in [
            r#"data: {"choices":[{"delta":{"tool_calls":[{}]}}]}"#,
            r#"data: {"choices":[{"finish_reason":"length"}]}"#,
            "data: [DONE]",
        ] {
            assert!(Stream::default().line(Provider::Custom, line).is_err());
        }
    }
    #[test]
    fn streaming_text_is_not_an_action() {
        let mut s = Stream::default();
        for part in ["{\"action\":\"answer\",", "\"text\":\"Grüße", "!\"}"] {
            s.line(
                Provider::Local,
                &json!({"choices":[{"delta":{"content":part}}]}).to_string(),
            )
            .unwrap();
        }
        assert_eq!(s.preview().unwrap(), "Grüße!");
        assert!(!s.complete);
        s.line(
            Provider::Local,
            r#"data: {"choices":[{"finish_reason":"stop"}]}"#,
        )
        .unwrap();
        assert!(
            Provider::Local
                .decode(&s.finish(Provider::Local).unwrap())
                .is_ok()
        );
    }
}
