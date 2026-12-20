//! Streaming speech. Both microphone and deterministic replay use the
//! same 16 kHz PCM decoder. Audio stays on the worker, never in the UI queue.
use anyhow::{Context, Result, bail, ensure};

use libloading::os::windows::{
    LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR, LOAD_LIBRARY_SEARCH_SYSTEM32, Library,
};
use std::{
    ffi::{CStr, CString, c_char, c_void},
    path::{Path, PathBuf},
    sync::mpsc,
    time::{Duration, Instant},
};

type Handle = *mut c_void;
type Release = unsafe extern "C" fn(Handle);
type Read = unsafe extern "C" fn(Handle) -> *const c_char;
type Accept = unsafe extern "C" fn(Handle, *const i16, i32) -> i32;

struct Utterance {
    pcm: Vec<i16>,
    words: String,
    started: Instant,
    ended: Instant,
    epoch: u64,
}
pub struct Decoder {
    recognizer: Handle,
    accept: Accept,
    partial: Read,
    result: Read,
    endpoint_samples: usize,
    quiet_samples: usize,
    reset: Release,
    free_rec: Release,
    last: String,
    started: Option<Instant>,
    idle_samples: usize,
    audio: Option<Vec<i16>>,
    pending: Option<mpsc::SyncSender<Utterance>>,
    in_flight: usize,
    epoch: u64,
}

#[derive(Debug)]
pub enum Speech {
    Ready,
    Level(u8),
    Partial(String, Instant),
    Final(String, Instant),
    Skipped(Instant),
    Resumed(bool),
    End(String),
}

pub fn assets() -> Result<PathBuf> {
    let exe = std::env::current_exe()?;
    let dir = exe.parent().context("Missing program folder")?;
    let path = dir.join("speech");
    if path.is_dir() {
        return Ok(path);
    }
    // Cargo build output lives under target/{debug,release}. Only use a
    // sibling asset folder in a checkout, never a DLL in the working directory.
    if let Some(root) = dir.parent().and_then(Path::parent)
        && root.join("Cargo.toml").is_file()
        && root.join("speech").is_dir()
    {
        return Ok(root.join("speech"));
    }
    bail!("Speech pack missing. Run Get-Speech.ps1 or put the speech folder beside opendive.exe.")
}

// A Vosk model is immutable and shareable between recognizers. Retain the
// library and model together for the process lifetime, never a recognizer.
struct Weights {
    dll: Library,
    model: Handle,
    release: Release,
}
// SAFETY: Access is serialized by WEIGHTS. Vosk permits sharing its model
// between threads. Each recognizer stays on its own listening thread.
unsafe impl Send for Weights {}
impl Drop for Weights {
    fn drop(&mut self) {
        unsafe { (self.release)(self.model) }
    }
}
static WEIGHTS: std::sync::Mutex<Option<Weights>> = std::sync::Mutex::new(None);
/// English is the default for new installs. Keep German-only bundles usable.
pub fn language() -> &'static str {
    static LANGUAGE: std::sync::OnceLock<&str> = std::sync::OnceLock::new();
    LANGUAGE.get_or_init(|| match std::env::var("OPENDIVE_LANGUAGE").as_deref() {
        Ok("de") => "de",
        Ok("en") => "en",
        _ if assets().is_ok_and(|d| {
            !d.join("vosk-model-small-en-us-0.15/am/final.mdl").is_file()
                && d.join("vosk-model-small-de-0.15/am/final.mdl").is_file()
        }) =>
        {
            "de"
        }
        _ => "en",
    })
}

pub fn prepare_streaming() -> Result<()> {
    let mut slot = WEIGHTS
        .lock()
        .map_err(|_| anyhow::anyhow!("Speech model unavailable"))?;
    if slot.is_some() {
        return Ok(());
    }
    let dir = assets()?;
    let path = dir.join(if language() == "de" {
        "vosk-model-small-de-0.15"
    } else {
        "vosk-model-small-en-us-0.15"
    });
    ensure!(
        path.join("am/final.mdl").is_file(),
        "Missing speech model. Run Get-Speech.ps1 for the selected language."
    );
    let name = CString::new(path.to_string_lossy().as_bytes())?;
    // Load the bundled x64 ABI and its private dependencies by absolute
    // path. Keep the DLL loaded for as long as any recognizer can use it.
    unsafe {
        let dll = Library::load_with_flags(
            dir.join("libvosk.dll"),
            LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR | LOAD_LIBRARY_SEARCH_SYSTEM32,
        )
        .context("Vosk could not load")?;
        let set_log = *dll.get::<unsafe extern "C" fn(i32)>(b"vosk_set_log_level\0")?;
        let create =
            *dll.get::<unsafe extern "C" fn(*const c_char) -> Handle>(b"vosk_model_new\0")?;
        let release = *dll.get::<Release>(b"vosk_model_free\0")?;
        set_log(-1);
        let model = create(name.as_ptr());
        ensure!(!model.is_null(), "Could not open speech model.");
        *slot = Some(Weights {
            model,
            release,
            dll,
        });
    }
    Ok(())
}

impl Decoder {
    pub fn new() -> Result<Self> {
        Self::with_nano(crate::transcribe::enabled())
    }
    fn with_nano(nano: bool) -> Result<Self> {
        if nano {
            crate::transcribe::prepare()
                .context("Cohere is unavailable. Choose Vosk in Settings.")?;
        }
        Self::streaming(nano)
    }
    fn streaming(nano: bool) -> Result<Self> {
        prepare_streaming()?;
        let slot = WEIGHTS
            .lock()
            .map_err(|_| anyhow::anyhow!("Speech model unavailable"))?;
        let weights = slot.as_ref().context("Missing speech model")?;
        let dll = &weights.dll;
        unsafe {
            let open =
                *dll.get::<unsafe extern "C" fn(Handle, f32) -> Handle>(b"vosk_recognizer_new\0")?;
            let reset = *dll.get::<Release>(b"vosk_recognizer_reset\0")?;
            let free_rec = *dll.get::<Release>(b"vosk_recognizer_free\0")?;
            let accept = *dll.get::<Accept>(b"vosk_recognizer_accept_waveform_s\0")?;
            let partial = *dll.get::<Read>(b"vosk_recognizer_partial_result\0")?;
            let result = *dll.get::<Read>(b"vosk_recognizer_result\0")?;
            let recognizer = open(weights.model, 16000.);
            ensure!(!recognizer.is_null(), "Speech recognition unavailable.");
            Ok(Self {
                recognizer,
                reset,
                free_rec,
                accept,
                partial,
                result,
                endpoint_samples: 0,
                quiet_samples: 0,
                last: String::new(),
                started: None,
                idle_samples: 0,
                audio: nano.then(Vec::new),
                pending: None,
                in_flight: 0,
                epoch: 0,
            })
        }
    }
    pub fn reset(&mut self) {
        unsafe { (self.reset)(self.recognizer) };
        self.epoch += 1;
        self.in_flight = 0;
        self.endpoint_samples = 0;
        self.quiet_samples = 0;
        self.idle_samples = 0;
        self.started = None;
        self.last.clear();
        if let Some(buf) = &mut self.audio {
            buf.clear();
        }
    }
    pub fn push(&mut self, pcm: &[i16], captured: Instant) -> Result<Option<Speech>> {
        ensure!(!pcm.is_empty() && pcm.len() <= 16000, "Invalid audio block");
        let loud = pcm.iter().any(|v| v.unsigned_abs() > 720);
        // Vosk can emit its silence timeout a few frames INTO the next
        // command. Restart an idle recognizer before that timer can split
        // speech, retaining the PCM pre-roll for the full model.
        if loud || !self.last.is_empty() {
            self.idle_samples = 0;
        } else {
            self.idle_samples += pcm.len();
            if self.idle_samples >= 32000 {
                unsafe { (self.reset)(self.recognizer) };
                self.started = None;
                self.idle_samples = 0;
            }
        }
        if let Some(buf) = &mut self.audio {
            // Keep a short pre-roll without transcribing minutes of silence.
            if self.last.is_empty() && buf.len() > 64000 {
                // Noise may cross the level threshold without becoming speech.
                // Keep up to four seconds while waiting for the first partial.
                buf.drain(..buf.len() - 64000);
            }
            if self.started.is_none() && !loud && buf.len() > 6400 {
                buf.drain(..buf.len() - 6400);
            }
            ensure!(
                buf.len() + pcm.len() <= 560000,
                "Please speak in shorter sentences (35 seconds maximum)."
            );
            buf.extend_from_slice(pcm);
        }
        if loud {
            self.started.get_or_insert(captured);
        }
        let status = unsafe { (self.accept)(self.recognizer, pcm.as_ptr(), pcm.len() as i32) };
        ensure!(status >= 0, "Speech recognition failed");
        // A partial like "Pausiere das Video" can still acquire a negation.
        // Leave the decoder open across a short pause. Bound the extra wait
        // independently of the level meter so background noise cannot stall it.
        self.quiet_samples = if loud {
            0
        } else {
            self.quiet_samples.saturating_add(pcm.len())
        };
        self.endpoint_samples = if status > 0 {
            self.endpoint_samples.saturating_add(pcm.len())
        } else {
            0
        };
        let done = status > 0
            && (self.audio.is_none()
                || endpoint_ready(self.quiet_samples, self.endpoint_samples, &self.last));
        let read = if done { self.result } else { self.partial };
        let raw = unsafe { read(self.recognizer) };
        ensure!(!raw.is_null(), "Empty transcript");
        let v: serde_json::Value =
            serde_json::from_slice(unsafe { CStr::from_ptr(raw) }.to_bytes())?;
        let text = v[if done { "text" } else { "partial" }]
            .as_str()
            .unwrap_or("")
            .trim();
        if done {
            self.endpoint_samples = 0;
            self.quiet_samples = 0;
            self.idle_samples = 0;
            // Do not finalize a fragment while speech is still arriving
            // when the streaming pass has not identified a word.
            if text.is_empty()
                && self.audio.as_ref().is_some_and(|buf| {
                    buf.iter()
                        .rev()
                        .take(2560)
                        .filter(|v| v.unsigned_abs() > 720)
                        .count()
                        >= 96
                })
            {
                return Ok(None);
            }
            let speech = !self.last.is_empty() || !text.is_empty();
            self.last.clear();
            let start = self.started.take().unwrap_or(captured);
            let final_text = if let Some(buf) = &mut self.audio {
                // A short proper name may have no Vosk hypothesis at the endpoint.
                // Require sustained voice energy, not a single microphone pop.
                let voiced = buf
                    .chunks(320)
                    .filter(|chunk| chunk.iter().filter(|x| x.unsigned_abs() > 720).count() >= 24)
                    .take(9)
                    .count()
                    >= 9;
                let recognized = if (speech || voiced) && buf.len() >= 320 {
                    if let Some(queue) = &self.pending {
                        if matches!(
                            crate::live::command(text),
                            crate::live::Command::Stop | crate::live::Command::Cancel
                        ) {
                            self.epoch += 1;
                            self.in_flight = 0;
                            buf.clear();
                            return Ok(Some(Speech::Final(text.to_owned(), start)));
                        }
                        queue
                            .try_send(Utterance {
                                pcm: std::mem::take(buf),
                                words: text.to_owned(),
                                started: start,
                                ended: captured,
                                epoch: self.epoch,
                            })
                            .map_err(|_| {
                                anyhow::anyhow!(
                                    "Speech recognition fell behind. Restart listening."
                                )
                            })?;
                        self.in_flight += 1;
                        return Ok(None);
                    }
                    crate::transcribe::recognize(buf)?
                } else {
                    String::new()
                };
                buf.clear();
                resolve_transcript(text, &recognized)
            } else {
                text.to_owned()
            };
            if !final_text.is_empty() {
                return Ok(Some(Speech::Final(final_text, start)));
            }
        } else if !text.is_empty() && self.last != text {
            let started = *self.started.get_or_insert(captured);
            self.last = text.into();
            // Later utterances cannot overtake an earlier final result.
            if self.in_flight == 0 {
                return Ok(Some(Speech::Partial(self.last.clone(), started)));
            }
        }
        Ok(None)
    }
}
fn endpoint_ready(quiet: usize, endpoint: usize, words: &str) -> bool {
    // At 16 kHz, aim for 800 ms of silence, adding at most 320 ms to
    // Vosk's endpoint. Stop and cancellation keep their fast path.
    quiet >= 12_800
        || endpoint >= 5_120
        || matches!(
            crate::live::command(words),
            crate::live::Command::Stop | crate::live::Command::Cancel
        )
}

fn resolve_transcript(stream: &str, final_text: &str) -> String {
    use crate::live::{Command, command};
    let normalized = final_text
        .trim()
        .trim_end_matches(['.', '!', '?', ','])
        .trim()
        .to_lowercase();
    let first = command(stream);
    let last = command(&normalized);
    if matches!(first, Command::Stop) || matches!(last, Command::Stop) {
        return "stopp".into();
    }
    if matches!(first, Command::Cancel) || matches!(last, Command::Cancel) {
        return "abbrechen".into();
    }
    // A second pass must never turn a different utterance into authorization.
    if matches!(last, Command::Confirm) != matches!(first, Command::Confirm) {
        return String::new();
    }
    // A filled pause can sound like "wir". Require an independently
    // recognized imperative naming the same site, never just a mention.
    if let Some(tail) = normalized.strip_prefix("wir ")
        && let Some(site) = crate::web::command(tail)
        && crate::web::command(stream) == Some(site)
    {
        return tail.to_owned();
    }
    if normalized == "schrullen" && matches!(stream, "scroll" | "scrolle" | "scrollen") {
        return "scrollen".into();
    }
    if crate::desktop::rename_request(&normalized) {
        return final_text
            .trim()
            .trim_end_matches(['.', '!', '?', ','])
            .trim()
            .to_owned();
    }
    normalized
}
impl Drop for Decoder {
    fn drop(&mut self) {
        unsafe {
            (self.free_rec)(self.recognizer);
        }
    }
}

use std::mem::size_of;
use windows_sys::Win32::Media::Audio::*;

const BLOCK: usize = 640;
const N: u32 = size_of::<WAVEHDR>() as u32;

#[repr(C, align(8))]
struct Packet {
    header: WAVEHDR,
    data: [i16; BLOCK],
}
struct Mic {
    handle: HWAVEIN,
    buffers: Box<[Packet; 24]>,
    prepared: usize,
    next: usize,
}
fn ok(status: u32) -> Result<()> {
    ensure!(
        status == 0,
        "Windows audio error {status}. Check the default microphone and privacy settings."
    );
    Ok(())
}
impl Mic {
    fn open() -> Result<Self> {
        let mut mic = Self {
            handle: std::ptr::null_mut(),
            buffers: Box::new(std::array::from_fn(|_| Packet {
                header: WAVEHDR::default(),
                data: [0; BLOCK],
            })),
            prepared: 0,
            next: 0,
        };
        let format = WAVEFORMATEX {
            wFormatTag: 1,
            nChannels: 1,
            nSamplesPerSec: 16000,
            nAvgBytesPerSec: 32000,
            nBlockAlign: 2,
            wBitsPerSample: 16,
            cbSize: 0,
        };
        // WinMM owns queued headers and samples until WHDR_DONE or reset.
        // Both live in one fixed allocation, including during early returns.
        unsafe {
            ok(waveInOpen(&mut mic.handle, WAVE_MAPPER, &format, 0, 0, 0))?;
            for packet in mic.buffers.iter_mut() {
                packet.header.lpData = packet.data.as_mut_ptr().cast();
                packet.header.dwBufferLength = BLOCK as u32 * 2;
                ok(waveInPrepareHeader(mic.handle, &mut packet.header, N))?;
                mic.prepared += 1;
                ok(waveInAddBuffer(mic.handle, &mut packet.header, N))?;
            }
            ok(waveInStart(mic.handle))?;
        }
        Ok(mic)
    }
    fn read(&mut self) -> Result<Option<[i16; BLOCK]>> {
        let len = self.buffers.len();
        unsafe {
            let p = self.buffers.as_mut_ptr().add(self.next);
            // Packet alignment plus the offset of dwFlags guarantee u32 alignment.
            if std::ptr::addr_of!((*p).header.dwFlags).read_volatile() & WHDR_DONE == 0 {
                return Ok(None);
            }
            let last = self.buffers.as_ptr().add((self.next + len - 1) % len);
            ensure!(
                std::ptr::addr_of!((*last).header.dwFlags).read_volatile() & WHDR_DONE == 0,
                "Audio expired. Session stopped."
            );
            ensure!(
                (*p).header.dwBytesRecorded as usize == BLOCK * 2,
                "Incomplete audio block."
            );
            let data = (*p).data;
            ok(waveInAddBuffer(
                self.handle,
                std::ptr::addr_of_mut!((*p).header),
                N,
            ))?;
            self.next = (self.next + 1) % len;
            Ok(Some(data))
        }
    }
}
impl Drop for Mic {
    fn drop(&mut self) {
        if self.handle.is_null() {
            return;
        }
        unsafe {
            waveInReset(self.handle);
            let mut failed = false;
            for i in 0..self.prepared {
                let p = self.buffers.as_mut_ptr().add(i);
                failed |=
                    waveInUnprepareHeader(self.handle, std::ptr::addr_of_mut!((*p).header), N) != 0;
            }
            waveInClose(self.handle);
            if failed {
                // Never free a buffer that may still belong to a failing driver.
                let empty = Box::new(std::array::from_fn(|_| Packet {
                    header: WAVEHDR::default(),
                    data: [0; BLOCK],
                }));
                std::mem::forget(std::mem::replace(&mut self.buffers, empty));
            }
        }
    }
}

pub struct Listener {
    pub events: mpsc::Receiver<Speech>,
    cancel: mpsc::Sender<()>,
    replies: mpsc::SyncSender<String>,
}
impl Drop for Listener {
    fn drop(&mut self) {
        let _ = self.cancel.send(());
    }
}
impl Listener {
    pub fn typed(input: String) -> Self {
        let (send, events) = mpsc::channel();
        let _ = send.send(Speech::Ready);
        let _ = send.send(Speech::Final(input, Instant::now()));
        let (cancel, _) = mpsc::channel();
        let (replies, _) = mpsc::sync_channel(1);
        Self {
            events,
            cancel,
            replies,
        }
    }
    pub fn reply(&self, text: &str) -> bool {
        self.replies.try_send(text.into()).is_ok()
    }
    #[cfg(feature = "desktop-test")]
    pub fn replay_test() -> Result<Self> {
        let (replies, _) = mpsc::sync_channel(1);
        let (tx, events) = mpsc::channel();
        let (cancel, stop) = mpsc::channel();
        std::thread::spawn(move || {
            let test = || -> Result<()> {
                let mut decoder = Decoder::new()?;
                tx.send(Speech::Ready)?;
                let pcm = include_bytes!("../tests/voice/order.pcm");
                for part in pcm.chunks(1280) {
                    if stop.recv_timeout(Duration::from_millis(40)).is_ok() {
                        return Ok(());
                    }
                    let block: Vec<_> = part
                        .as_chunks::<2>()
                        .0
                        .iter()
                        .map(|b| i16::from_le_bytes(*b))
                        .collect();
                    if let Some(event) = decoder.push(&block, Instant::now())? {
                        if let Speech::Final(ref s, _) = event {
                            ensure!(
                                s == "öffne den editor und schreibe hallo welt und öffne den rechner",
                                "Test audio was not recognized."
                            );
                        }
                        tx.send(event)?;
                    }
                }
                let _ = stop.recv_timeout(Duration::from_secs(60));
                Ok(())
            };
            let _ = tx.send(Speech::End(
                test()
                    .err()
                    .map(|e| e.to_string())
                    .unwrap_or("Test complete.".into()),
            ));
        });
        Ok(Self {
            events,
            cancel,
            replies,
        })
    }
    pub fn start() -> Result<Self> {
        Self::start_with(crate::transcribe::enabled())
    }
    pub fn start_with(nano: bool) -> Result<Self> {
        let (replies, receive) = mpsc::sync_channel(1);
        let (tx, events) = mpsc::channel();
        let (cancel, stop) = mpsc::channel();
        std::thread::Builder::new()
            .name("opendive-live-asr".into())
            .spawn(move || {
                let result = listen(&tx, stop, receive, nano);
                let message = match result {
                    Err(e) => format!("Mic stopped. {e:#}"),
                    Ok(()) => "Voice session ended.".into(),
                };
                let _ = tx.send(Speech::End(message));
            })?;
        Ok(Self {
            events,
            cancel,
            replies,
        })
    }
}
// A slow first GPU load can outlive the intended window. Discard only
// the affected utterance, leaving capture and later results intact.
fn final_event(started: Instant, age: Duration, result: Result<String>) -> Result<Speech> {
    if age >= Duration::from_secs(12) {
        return Ok(Speech::Skipped(started));
    }
    let text = result?;
    Ok(if text.is_empty() {
        Speech::Skipped(started)
    } else {
        Speech::Final(text, started)
    })
}

fn listen(
    tx: &mpsc::Sender<Speech>,
    stop: mpsc::Receiver<()>,
    replies: mpsc::Receiver<String>,
    nano: bool,
) -> Result<()> {
    // Never hold the microphone startup behind the GPU warm-up mutex.
    let mut decoder = Decoder::streaming(nano)?;
    if stop.try_recv().is_ok() {
        return Ok(());
    }
    // WinMM only has 960 ms of hardware buffers. Never block its polling
    // loop on a GPU kernel or a long final transcript. One worker preserves
    // turn order. Reset, cancellation and playback invalidate pending audio.
    let (results, ready) = mpsc::channel();
    if nano {
        let (submit, queue) = mpsc::sync_channel::<Utterance>(2);
        decoder.pending = Some(submit);
        std::thread::Builder::new()
            .name("opendive-final-asr".into())
            .spawn(move || {
                let mut pass = crate::transcribe::FinalPass::default();
                for u in queue {
                    // Every actionable utterance goes through the selected
                    // final model, including short playback and scroll commands.
                    let decoded = pass
                        .decode(&u.pcm)
                        .map(|s| resolve_transcript(&u.words, &s));
                    if results
                        .send((u.epoch, u.started, u.ended, decoded))
                        .is_err()
                    {
                        break;
                    }
                }
                drop(pass);
                if crate::privacy::active() && crate::settings::get().preload {
                    let _ = crate::transcribe::prepare();
                }
            })?;
    }
    let mut mic = Mic::open()?;
    tx.send(Speech::Ready)?;
    let start = Instant::now();
    let mut last = Instant::now();
    let mut captured = start - Duration::from_millis(40);
    let mut activity = start;
    while activity.elapsed() < Duration::from_secs(crate::settings::get().voice_idle_seconds)
        && stop.try_recv().is_err()
    {
        if let Ok(phrase) = replies.try_recv() {
            drop(mic);
            let stopped = std::cell::Cell::new(false);
            let result = crate::reply::speak(&phrase, || {
                if stop.try_recv().is_ok() {
                    stopped.set(true);
                }
                stopped.get()
            });
            if stopped.get() || stop.recv_timeout(Duration::from_millis(350)).is_ok() {
                return Ok(());
            }
            decoder.reset();
            mic = Mic::open()?;
            last = Instant::now();
            captured = last - Duration::from_millis(40);
            tx.send(Speech::Resumed(result.is_ok()))?;
            continue;
        }
        while let Ok((epoch, started, ended, result)) = ready.try_recv() {
            if decoder.epoch != epoch {
                continue;
            }
            decoder.in_flight = decoder.in_flight.saturating_sub(1);
            let event = final_event(started, ended.elapsed(), result)?;
            if matches!(event, Speech::Final(..)) {
                activity = Instant::now();
            }
            tx.send(event)?;
        }
        let Some(block) = mic.read()? else {
            ensure!(
                last.elapsed() < Duration::from_secs(3),
                "No microphone signal."
            );
            std::thread::sleep(Duration::from_millis(5));
            continue;
        };
        last = Instant::now();
        let level = block.iter().map(|v| v.unsigned_abs()).max().unwrap_or(0);
        tx.send(Speech::Level((level / 100).min(100) as u8))?;
        if let Some(e) = decoder.push(&block, captured)? {
            if matches!(e, Speech::Final(..)) {
                activity = Instant::now();
            }
            tx.send(e)?;
        }
        // A delayed batch must never make early speech appear to follow a preview.
        captured = (captured + Duration::from_millis(40)).min(last);
    }
    Ok(())
}

pub fn check_mic() -> Result<()> {
    let start = Instant::now();
    let listener = Listener::start()?;
    let mut blocks = 0;
    let mut ready = None;
    while blocks < 10 {
        match listener.events.recv_timeout(Duration::from_secs(10))? {
            Speech::Ready => ready = Some(Instant::now()),
            Speech::Level(_) => blocks += 1,
            Speech::End(reason) => bail!("{reason}"),
            Speech::Partial(..) | Speech::Final(..) | Speech::Skipped(_) | Speech::Resumed(_) => (),
        }
    }
    let ready = ready.context("Microphone was not ready")?;
    println!(
        "Live decoder ready in {:?}. Microphone: 10 x 40 ms PCM at 16 kHz in {:?}. No audio saved.",
        ready.duration_since(start),
        ready.elapsed()
    );
    let _ = listener.cancel.send(());
    while !matches!(
        listener.events.recv_timeout(Duration::from_secs(3))?,
        Speech::End(_)
    ) {}
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn slow_start_discards_only_stale_commands() {
        let start = Instant::now();
        let event = |age| final_event(start, age, Ok("scroll runter".to_owned())).unwrap();
        assert!(matches!(event(Duration::from_secs(12)), Speech::Skipped(t) if t == start));
        assert!(
            matches!(event(Duration::from_millis(150)), Speech::Final(s, _) if s == "scroll runter")
        );
        assert!(matches!(
            final_event(start, Duration::ZERO, Ok(String::new())).unwrap(),
            Speech::Skipped(_)
        ));
    }

    #[test]
    fn wait_for_the_end_of_commands() {
        for t in [
            "pausiere das video",
            "scroll nach unten",
            "öffne einen tab",
            "",
        ] {
            assert!(!endpoint_ready(7680, 640, t));
            assert!(endpoint_ready(12800, 640, t));
            assert!(endpoint_ready(0, 5120, t));
        }
        assert!(endpoint_ready(0, 640, "stopp"));
        assert!(endpoint_ready(0, 640, "abbrechen"));
        assert_eq!(
            resolve_transcript("scroll nach unten", "Scroll nach oben."),
            "scroll nach oben"
        );
        assert_eq!(
            resolve_transcript("pausiere das video", "Pausiere das Video nicht."),
            "pausiere das video nicht"
        );
    }
    #[test]
    fn normalize_commands_and_keep_stops() {
        assert_eq!(
            resolve_transcript("öffne you tube", "Öffne YouTube."),
            "öffne youtube"
        );
        assert_eq!(
            resolve_transcript("eröffne you tube", "Wir öffnen YouTube."),
            "öffnen youtube"
        );
        assert_eq!(
            resolve_transcript("wir öffnen you tube", "Wir öffnen YouTube."),
            "wir öffnen youtube"
        );
        assert_eq!(resolve_transcript("stopp", "Öffne YouTube."), "stopp");
        assert_eq!(resolve_transcript("shop", "Stopp!"), "stopp");
        assert_eq!(resolve_transcript("scroll", "Schrullen."), "scrollen");
        assert_eq!(resolve_transcript("irgendwas", "Schrullen."), "schrullen");
        assert_eq!(
            resolve_transcript("benenne", "Benenne den Ordner Videos in Urlaub um."),
            "Benenne den Ordner Videos in Urlaub um"
        );
        assert_eq!(resolve_transcript("öffne", "Bestätigen."), "");
        assert_eq!(resolve_transcript("bestätigen", "Ausführen!"), "ausführen");
        assert_eq!(resolve_transcript("abbrechen", "Ausführen!"), "abbrechen");
    }
}
