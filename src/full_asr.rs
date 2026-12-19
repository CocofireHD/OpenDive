//! Optional local Cohere 2B worker. Never use an existing server, follow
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
    url: String,
    key: String,
    client: reqwest::Client,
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
        let port = TcpListener::bind("127.0.0.1:0")?.local_addr()?.port();
        let key = format!("{:?}", unsafe {
            windows::Win32::System::Com::CoCreateGuid()?
        });
        let client = reqwest::Client::builder()
            .no_proxy()
            .redirect(reqwest::redirect::Policy::none())
            .pool_max_idle_per_host(0)
            .timeout(Duration::from_secs(22))
            .build()?;
        let mut cmd = Command::new(dir.join(BIN));
        cmd.current_dir(dir.join("bin"))
            .env("LLAMA_API_KEY", &key)
            .args([
                "--host",
                "127.0.0.1",
                "--port",
                &port.to_string(),
                "--no-webui",
                "--log-disable",
                "-np",
                "1",
                "-c",
                "1024",
                "--cache-ram",
                "0",
                "--no-context-shift",
                "--no-cache-prompt",
                "-m",
            ])
            .arg(dir.join(DEC))
            .arg("--mmproj")
            .arg(dir.join(ENC));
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
                    "Cohere 2B konnte nicht starten"
                );
                if w.client
                    .get(format!("{}/health", w.url))
                    .timeout(Duration::from_secs(1))
                    .send()
                    .await
                    .is_ok_and(|r| r.status().is_success())
                {
                    break;
                }
                tokio::time::sleep(Duration::from_millis(100)).await;
            }
            Ok(())
        })?;
        // Compile common Vulkan pipelines before accepting the first command.
        if gpu {
            w.recognize(&vec![0; 64000])?;
        }
        Ok(w)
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
