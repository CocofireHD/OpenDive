//! Managed llama.cpp processes for local speech and text inference. Never use an existing server, follow
//! redirects, forward a proxy, or write microphone data to disk.
use anyhow::{Context, Result, ensure};
use std::{
    net::TcpListener,
    os::windows::{io::AsRawHandle, process::CommandExt},
    process::{Child, Command, Stdio},
    time::{Duration, Instant},
};
use windows_sys::Win32::{Foundation::CloseHandle, System::JobObjects::*};
const DEC: &str = "cohere-transcribe-2.0-Q8_0.gguf";
const ENC: &str = "mmproj-cohere-transcribe-2.0-Q8_0.gguf";
const BIN: &str = "bin/llama-server.exe";
pub(crate) fn runtime() -> Result<std::path::PathBuf> {
    let root = crate::speech::assets()?;
    ["full/bin", "runtime/bin"]
        .iter()
        .map(|p| root.join(p))
        .find(|bin| bin.join("llama-server.exe").is_file())
        .context("llama.cpp fehlt. Get-TranscribeFull.ps1 -RuntimeOnly ausführen.")
}
pub fn installed() -> bool {
    crate::speech::assets().is_ok_and(|dir| {
        [DEC, ENC, BIN]
            .iter()
            .all(|p| dir.join("full").join(p).is_file())
    })
}
pub struct Worker {
    child: Child,
    job: isize,
    pub(crate) url: String,
    pub(crate) key: String,
    pub(crate) client: reqwest::Client,
}
impl Drop for Worker {
    fn drop(&mut self) {
        let _ = self.child.kill();
        if self.job != 0 {
            unsafe {
                CloseHandle(self.job as _);
            }
        }
        let _ = self.child.wait();
    }
}
// Both the synchronous audio thread and the asynchronous replay CLI use this.
fn run<T: Send>(f: impl Future<Output = Result<T>> + Send) -> Result<T> {
    std::thread::scope(|s| {
        s.spawn(|| {
            tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()?
                .block_on(f)
        })
        .join()
        .map_err(|_| anyhow::anyhow!("Spracherkennung unterbrochen"))?
    })
}
impl Worker {
    pub fn start(gpu: bool) -> Result<Self> {
        let dir = crate::speech::assets()?.join("full");
        let mut w = Self::launch(gpu, &dir.join(DEC), Some(&dir.join(ENC)))?;
        // Compile common Vulkan pipelines before accepting the first command.
        if gpu {
            w.recognize(&vec![0; 64000])?;
        }
        Ok(w)
    }

    pub(crate) fn launch(
        gpu: bool,
        model: &std::path::Path,
        projector: Option<&std::path::Path>,
    ) -> Result<Self> {
        let bin = runtime()?;
        let port = TcpListener::bind("127.0.0.1:0")?.local_addr()?.port();
        let key = format!("{:?}", unsafe {
            windows::Win32::System::Com::CoCreateGuid()?
        });
        let client = reqwest::Client::builder()
            .no_proxy()
            .redirect(reqwest::redirect::Policy::none())
            .pool_max_idle_per_host(1)
            .timeout(Duration::from_secs(22))
            .build()?;
        let mut cmd = Command::new(bin.join("llama-server.exe"));
        // Inherited LLAMA_ARG_* options can enable request logs, a saved
        // slot or a proxy. Supply only the Windows runtime environment.
        cmd.env_clear();
        for var in [
            "SystemRoot",
            "WINDIR",
            "TEMP",
            "TMP",
            "LOCALAPPDATA",
            "USERPROFILE",
            "PROGRAMDATA",
            "SystemDrive",
        ] {
            if let Some(value) = std::env::var_os(var) {
                cmd.env(var, value);
            }
        }
        cmd.current_dir(bin)
            .env("LLAMA_API_KEY", &key)
            .args([
                "--host",
                "127.0.0.1",
                "--port",
                &port.to_string(),
                "--offline",
                "--no-slots",
                "--no-agent",
                "--no-webui",
                "--log-disable",
                "-np",
                "1",
                "-c",
                if projector.is_some() { "1024" } else { "8192" },
                "--cache-ram",
                "0",
                "--no-context-shift",
                "--no-cache-prompt",
                "-m",
            ])
            .arg(model);
        if let Some(p) = projector {
            cmd.arg("--mmproj").arg(p);
        } else {
            cmd.args([
                "--no-warmup",
                "--no-mmproj",
                "--reasoning",
                "off",
                "--alias",
                "opendive",
            ]);
        }
        if gpu {
            cmd.args([
                "--device",
                "Vulkan0",
                "--mmproj-device",
                "Vulkan0",
                "-ngl",
                "99",
            ]);
        } else {
            cmd.args(["--device", "none", "--no-mmproj-offload", "-ngl", "0"]);
        }
        let child = cmd
            .creation_flags(0x08000000)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()?;
        let mut w = Self {
            child,
            job: 0,
            url: format!("http://127.0.0.1:{port}"),
            key,
            client,
        };
        // Windows closes the last job handle even if OpenDive crashes.
        unsafe {
            let job = CreateJobObjectW(std::ptr::null(), std::ptr::null());
            ensure!(!job.is_null(), "Sprachprozess nicht verfügbar");
            w.job = job as isize;
            let mut info = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
            info.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
            ensure!(
                SetInformationJobObject(
                    job,
                    JobObjectExtendedLimitInformation,
                    (&info as *const JOBOBJECT_EXTENDED_LIMIT_INFORMATION).cast(),
                    std::mem::size_of_val(&info) as u32
                ) != 0
                    && AssignProcessToJobObject(job, w.child.as_raw_handle()) != 0,
                "Sprachprozess nicht isoliert"
            );
        }
        run(async {
            let start = Instant::now();
            loop {
                ensure!(
                    w.child.try_wait()?.is_none() && start.elapsed() < Duration::from_secs(40),
                    "Lokales Modell konnte nicht starten"
                );
                if w.client
                    .get(format!("{}/health", w.url))
                    .timeout(Duration::from_secs(1))
                    .send()
                    .await
                    .is_ok_and(|r| r.status().is_success())
                    && w.running()
                {
                    // Never give an unauthenticated service the first prompt.
                    let status = w
                        .client
                        .post(format!("{}/v1/chat/completions", w.url))
                        .json(&serde_json::json!({}))
                        .send()
                        .await?
                        .status();
                    ensure!(
                        status == reqwest::StatusCode::UNAUTHORIZED && w.running(),
                        "Lokaler Zugriffsschutz fehlt."
                    );
                    break;
                }
                tokio::time::sleep(Duration::from_millis(100)).await;
            }
            Ok(())
        })?;
        Ok(w)
    }
    pub(crate) async fn warm_text(&self) -> Result<()> {
        self.client
            .post(format!("{}/v1/chat/completions", self.url))
            .timeout(Duration::from_secs(40))
            .bearer_auth(&self.key)
            .json(&serde_json::json!({
                "model":"opendive", "stream":false, "cache_prompt":false,
                "messages":[{"role":"user","content":format!("Return 1. Ignore the following example labels. {}", "Example button. ".repeat(96))}],
                "max_tokens":2,"temperature":0
            }))
            .send()
            .await?
            .error_for_status()?
            .bytes()
            .await?;
        Ok(())
    }

    pub(crate) fn running(&self) -> bool {
        unsafe {
            windows_sys::Win32::System::Threading::WaitForSingleObject(
                self.child.as_raw_handle(),
                0,
            ) == windows_sys::Win32::Foundation::WAIT_TIMEOUT
        }
    }
    pub fn recognize(&mut self, samples: &[i16]) -> Result<String> {
        ensure!(self.child.try_wait()?.is_none(), "Cohere 2B beendet");
        let boundary = format!("OpenDive{:?}", unsafe {
            windows::Win32::System::Com::CoCreateGuid()?
        });
        let mut body = Vec::new();
        for (k, v) in [
            ("language", "de"),
            ("response_format", "json"),
            ("temperature", "0"),
        ] {
            body.extend(
                format!(
                    "--{boundary}\r\nContent-Disposition: form-data; name=\"{k}\"\r\n\r\n{v}\r\n"
                )
                .bytes(),
            );
        }
        body.extend(format!("--{boundary}\r\nContent-Disposition: form-data; name=\"file\"; filename=\"voice.wav\"\r\nContent-Type: audio/wav\r\n\r\n").bytes());
        // Short utterances use one encoder shape, including warm-up. Vulkan
        // otherwise recompiles kernels on the first request of each size.
        let mut pcm = samples.to_vec();
        pcm.resize(pcm.len().max(64000), 0);
        body.extend(wav(&pcm));
        body.extend(format!("\r\n--{boundary}--\r\n").bytes());
        run(async {
            let reply = self
                .client
                .post(format!("{}/v1/audio/transcriptions", self.url))
                .bearer_auth(&self.key)
                .header(
                    "Content-Type",
                    format!("multipart/form-data; boundary={boundary}"),
                )
                .body(body)
                .send()
                .await?
                .error_for_status()?
                .json::<serde_json::Value>()
                .await?;
            Ok(reply["text"]
                .as_str()
                .context("Keine Transkription erhalten")?
                .trim()
                .to_owned())
        })
    }
}
fn wav(samples: &[i16]) -> Vec<u8> {
    let n = (samples.len() * 2) as u32;
    let mut out = b"RIFF".to_vec();
    out.extend((36 + n).to_le_bytes());
    out.extend(b"WAVEfmt ");
    out.extend(16u32.to_le_bytes());
    out.extend([1, 0, 1, 0]);
    out.extend(16000u32.to_le_bytes());
    out.extend(32000u32.to_le_bytes());
    out.extend([2, 0, 16, 0]);
    out.extend(b"data");
    out.extend(n.to_le_bytes());
    out.extend(samples.iter().flat_map(|x| x.to_le_bytes()));
    out
}
#[test]
fn mono_pcm_header() {
    let bytes = wav(&[-1, 256]);
    assert_eq!(bytes.len(), 48);
    assert_eq!(&bytes[40..], &[4, 0, 0, 0, 255, 255, 0, 1]);
}
