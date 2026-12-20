//! One local stdio connection. Never retry a tool call on transport failure.
use anyhow::{Context, Result, bail, ensure};
use serde_json::{Value, json};
use std::{path::PathBuf, process::Stdio, time::Duration};
use tokio::{
    io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader},
    process::{Child, ChildStdout, Command},
    sync::Mutex,
    time::timeout,
};

pub(super) fn binary() -> Option<PathBuf> {
    if crate::privacy::active() {
        return None;
    }
    let exe = match std::env::var_os("OPENDIVE_BROWSE") {
        Some(path) => PathBuf::from(path),
        None => PathBuf::from(std::env::var_os("USERPROFILE")?).join(".local/bin/browse.exe"),
    };
    (exe.is_absolute() && exe.is_file()).then_some(exe)
}

struct Client {
    child: Child,
    output: BufReader<ChildStdout>,
    id: u64,
}

impl Client {
    async fn connect() -> Result<Self> {
        let exe = binary().context("OpenCode Browse fehlt.")?;
        let mut child = Command::new(exe)
            .args(["mcp", "--tools", "plain"])
            .creation_flags(0x08000000) // CREATE_NO_WINDOW
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .kill_on_drop(true)
            .spawn()?;
        let output = BufReader::new(child.stdout.take().context("Browse stdout")?);
        let mut client = Self {
            child,
            output,
            id: 0,
        };
        let hello = client
            .request(
                "initialize",
                json!({
                    "protocolVersion":"2025-06-18", "capabilities":{},
                    "clientInfo":{"name":"opendive","version":env!("CARGO_PKG_VERSION")}
                }),
            )
            .await?;
        ensure!(
            hello["serverInfo"]["name"] == "browse",
            "Falscher MCP-Dienst."
        );
        client
            .send(json!({"jsonrpc":"2.0","method":"notifications/initialized"}))
            .await?;
        Ok(client)
    }

    async fn send(&mut self, message: Value) -> Result<()> {
        let mut bytes = serde_json::to_vec(&message)?;
        bytes.push(b'\n');
        self.child
            .stdin
            .as_mut()
            .context("Browse stdin")?
            .write_all(&bytes)
            .await?;
        Ok(())
    }

    async fn request(&mut self, method: &str, params: Value) -> Result<Value> {
        self.id += 1;
        self.send(json!({"jsonrpc":"2.0","method":method,"params":params,"id":self.id}))
            .await?;
        loop {
            let mut line = Vec::new();
            (&mut self.output)
                .take(1024 * 1024)
                .read_until(b'\n', &mut line)
                .await?;
            ensure!(line.last() == Some(&b'\n'), "Ungültige Browse-Antwort.");
            let mut response: Value = serde_json::from_slice(&line)?;
            if response.get("id").is_none() {
                continue; // progress notification
            }
            ensure!(
                response["id"] == self.id && response.get("result").is_some(),
                "Browse-Protokollfehler."
            );
            return Ok(response["result"].take());
        }
    }
}

fn decode(mut response: Value) -> Result<Value> {
    // Keep tool errors, URLs and page text out of the voice and model paths.
    if response["isError"] == true {
        if response["content"][0]["text"]
            .as_str()
            .is_some_and(|s| s.contains("relay did not start"))
        {
            bail!("OpenCode Browse konnte den lokalen Dienst nicht starten. Prüfe browse status.");
        }
        bail!("OpenCode Browse konnte den Auftrag nicht ausführen.");
    }
    if response["structuredContent"].is_object() {
        return Ok(response["structuredContent"].take());
    }
    let text = response["content"][0]["text"]
        .as_str()
        .context("Browse-Antwort fehlt.")?;
    Ok(serde_json::from_str(text)?)
}

static CONNECTION: Mutex<Option<Client>> = Mutex::const_new(None);

pub(super) fn cold() -> bool {
    CONNECTION.try_lock().is_ok_and(|slot| slot.is_none())
}

#[cfg(test)]
tokio::task_local! {
    pub(super) static SIMULATE: fn(&str, &Value) -> Result<Value>;
}

pub(super) async fn call(name: &'static str, arguments: Value) -> Result<Value> {
    #[cfg(test)]
    if let Ok(result) = SIMULATE.try_with(|f| f(name, &arguments)) {
        return result;
    }
    crate::privacy::require_connected()?;
    let mut slot = CONNECTION.lock().await;
    // Taking ownership ensures cancellation drops a half-read connection.
    let mut client = match slot.take() {
        Some(c) => c,
        None => timeout(Duration::from_secs(8), Client::connect()).await??,
    };
    let response = timeout(
        Duration::from_secs(if name == "status" { 20 } else { 10 }),
        client.request("tools/call", json!({"name":name,"arguments":arguments})),
    )
    .await
    .context("OpenCode Browse antwortet nicht.")??;
    *slot = Some(client);
    decode(response)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn structured_or_text_never_execute_a_tool_error() {
        let text = json!({"content":[{"type":"text","text":"{\"tab\":7}"}]});
        assert_eq!(decode(text).unwrap()["tab"], 7);
        let mut result = json!({"structuredContent":{"tab":9}});
        assert_eq!(decode(result.clone()).unwrap()["tab"], 9);
        result["isError"] = json!(true);
        assert!(decode(result).is_err());
    }
}
