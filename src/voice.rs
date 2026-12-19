//! Local, constrained Windows speech. No dictation service or audio files.
//! The recognizer owns the mic. A cancelled UI task disconnects its sender
//! and the MTA thread closes the entire recognizer.
use anyhow::{Context, Result, ensure};
use std::time::{Duration, Instant};
use tokio::sync::mpsc;
use windows::{
    Foundation::{TimeSpan, TypedEventHandler},
    Media::SpeechRecognition::*,
    Win32::System::WinRT::{RO_INIT_MULTITHREADED, RoInitialize, RoUninitialize},
    core::HSTRING,
};
use windows_collections::IIterable;

#[derive(Debug)]
pub enum Heard {
    Ready,
    Partial(String),
    Request(String, Timing),
    Stop,
    Closed(String),
}
#[derive(Debug, Clone, Copy)]
pub struct Timing {
    pub result: Instant,
    pub speech: Option<Duration>,
    pub end_to_result: Option<Duration>,
}

// WinRT supplies UTC timestamps in 100 ns units since 1601. Sample wall
// time once at the callback, then keep the rest on a monotonic clock.
fn timing(result: &SpeechRecognitionResult) -> Timing {
    let received = Instant::now();
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .ok();
    let length = result
        .PhraseDuration()
        .ok()
        .map(|d| d.Duration)
        .filter(|n| (1..=450_000_000).contains(n));
    let speech = length.map(|n| Duration::from_nanos(n as u64 * 100));
    let start = result.PhraseStartTime().ok().map(|t| t.UniversalTime);
    let end_to_result = now.and_then(|now| speech_lag(now, start?, length?));
    Timing {
        result: received,
        speech,
        end_to_result,
    }
}
fn speech_lag(now: Duration, start: i64, length: i64) -> Option<Duration> {
    let end = start
        .checked_sub(116_444_736_000_000_000)?
        .checked_add(length)?;
    let now = i64::try_from(now.as_nanos() / 100).ok()?;
    let ticks = now.checked_sub(end)?;
    (0..=300_000_000)
        .contains(&ticks)
        .then(|| Duration::from_nanos(ticks as u64 * 100))
}
pub fn clean(text: &str) -> String {
    text.split(|c: char| !c.is_alphanumeric())
        .filter(|s| !s.is_empty())
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase()
}
fn commands(labels: &[String], extra: &str) -> Vec<String> {
    let mut list = vec![
        "stop".to_string(),
        "cancel".into(),
        "abbrechen".into(),
        "stopp".into(),
    ];
    for label in labels.iter().take(64) {
        let phrase = clean(label);
        if phrase.is_empty() || phrase.chars().count() > 55 {
            continue;
        }
        list.push(phrase.clone());
        list.push(format!("show {phrase}"));
        list.push(format!("zeige {phrase}"));
    }
    for text in extra.split('|') {
        let phrase = clean(text);
        if !phrase.is_empty() && phrase.chars().count() <= 80 {
            list.push(phrase);
        }
    }
    list.sort();
    list.dedup();
    list
}

fn interpret(text: &str) -> Option<String> {
    let phrase = clean(text);
    let command = phrase
        .strip_prefix("show ")
        .or_else(|| phrase.strip_prefix("zeige "))
        .unwrap_or(&phrase);
    if matches!(command, "stop" | "cancel" | "abbrechen" | "stopp" | "") {
        None
    } else {
        Some(command.to_owned())
    }
}

struct Apartment;
impl Drop for Apartment {
    fn drop(&mut self) {
        unsafe { RoUninitialize() }
    }
}

struct Recognizer(SpeechRecognizer);
impl Drop for Recognizer {
    fn drop(&mut self) {
        let _ = self.0.Close();
    }
}
fn wait_state(r: &SpeechRecognizer, active: bool) -> Result<SpeechRecognizerState> {
    let start = Instant::now();
    loop {
        let state = r.State()?;
        if (state != SpeechRecognizerState::Idle) == active {
            return Ok(state);
        }
        ensure!(
            start.elapsed() < Duration::from_secs(2),
            "Speech state did not change"
        );
        std::thread::sleep(Duration::from_millis(5));
    }
}

fn prepare(labels: &[String], extra: &str) -> Result<Recognizer> {
    let r =
        Recognizer(SpeechRecognizer::new().context("Windows speech recognition is unavailable")?);
    let vocab: IIterable<HSTRING> = commands(labels, extra)
        .into_iter()
        .map(HSTRING::from)
        .collect::<Vec<_>>()
        .into();
    r.0.Constraints()?
        .Append(&SpeechRecognitionListConstraint::Create(&vocab)?)?;
    let status = r.0.CompileConstraintsAsync()?.join()?.Status()?;
    ensure!(
        status == SpeechRecognitionResultStatus::Success,
        "Could not compile voice commands ({status:?})"
    );
    r.0.Timeouts()?.SetEndSilenceTimeout(TimeSpan {
        Duration: 2_000_000,
    })?;
    Ok(r)
}

pub fn listen(labels: Vec<String>, extra: String) -> Result<mpsc::UnboundedReceiver<Heard>> {
    let (tx, rx) = mpsc::unbounded_channel();
    std::thread::Builder::new()
        .name("opendive-mic".into())
        .spawn(move || {
            if let Err(e) = stream(&labels, &extra, &tx) {
                let _ = tx.send(Heard::Closed(format!("Voice stopped. {e:#}")));
            }
        })?;
    Ok(rx)
}

fn stream(labels: &[String], extra: &str, tx: &mpsc::UnboundedSender<Heard>) -> Result<()> {
    unsafe {
        RoInitialize(RO_INIT_MULTITHREADED)?;
    }
    let _apt = Apartment;
    let r = prepare(labels, extra)?;
    let session = r.0.ContinuousRecognitionSession()?;
    let partial = tx.clone();
    let partial_id = r.0.HypothesisGenerated(&TypedEventHandler::<
        SpeechRecognizer,
        SpeechRecognitionHypothesisGeneratedEventArgs,
    >::new(move |_, args| {
        if let Some(args) = args.as_ref() {
            let _ = partial.send(Heard::Partial(args.Hypothesis()?.Text()?.to_string()));
        }
        Ok(())
    }))?;
    let output = tx.clone();
    let result_id = session.ResultGenerated(&TypedEventHandler::<
        SpeechContinuousRecognitionSession,
        SpeechContinuousRecognitionResultGeneratedEventArgs,
    >::new(move |_, args| {
        if let Some(args) = args.as_ref() {
            let result = args.Result()?;
            if result.Status()? == SpeechRecognitionResultStatus::Success
                && result.Confidence()? != SpeechRecognitionConfidence::Rejected
            {
                let evt = match interpret(&result.Text()?.to_string()) {
                    Some(text) => Heard::Request(text, timing(&result)),
                    None => Heard::Stop,
                };
                let _ = output.send(evt);
            }
        }
        Ok(())
    }))?;
    let ended = tx.clone();
    let close_id = session.Completed(&TypedEventHandler::new(move |_, _| {
        let _ = ended.send(Heard::Closed("Microphone session ended".into()));
        Ok(())
    }))?;
    if tx.is_closed() {
        return Ok(());
    }
    session
        .StartAsync()?
        .join()
        .context("Check Windows microphone permission and speech language")?;
    wait_state(&r.0, true)?;
    let _ = tx.send(Heard::Ready);
    let start = Instant::now();
    while !tx.is_closed() && start.elapsed() < Duration::from_secs(45) {
        std::thread::sleep(Duration::from_millis(10));
    }
    let _ = session.RemoveCompleted(close_id);
    let _ = session.RemoveResultGenerated(result_id);
    let _ = r.0.RemoveHypothesisGenerated(partial_id);
    let _ = session.CancelAsync().and_then(|op| op.join());
    Ok(())
}

/// Microphone start/cancel only. The diagnostic never reads transcripts.
pub fn device_check() -> Result<()> {
    unsafe {
        RoInitialize(RO_INIT_MULTITHREADED)?;
    }
    let _apt = Apartment;
    let start = Instant::now();
    let r = prepare(&["Settings".into(), "Calendar".into()], "find my schedule")?;
    let prepared = start.elapsed();
    let session = r.0.ContinuousRecognitionSession()?;
    session.StartAsync()?.join()?;
    let active = wait_state(&r.0, true)?;
    let ready = start.elapsed();
    let stop = Instant::now();
    session.CancelAsync()?.join()?;
    let stopped = wait_state(&r.0, false)?;
    println!(
        "Voice grammar {prepared:?}, through mic start {ready:?}, state {}, cancellation {:?}, final state {}",
        active.0,
        stop.elapsed(),
        stopped.0
    );
    ensure!(
        active != SpeechRecognizerState::Idle && stopped == SpeechRecognizerState::Idle,
        "Voice session did not transition"
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn utterance_clock_rejects_bad_timestamps() {
        let epoch = 116_444_736_000_000_000;
        let now = Duration::from_millis(1250);
        assert_eq!(
            speech_lag(now, epoch, 10_000_000),
            Some(Duration::from_millis(250))
        );
        assert!(speech_lag(now, epoch, 15_000_000).is_none());
        assert!(speech_lag(now, 0, 10_000_000).is_none());
    }
    #[test]
    fn speech_commands() {
        assert_eq!(interpret("Show Settings!").as_deref(), Some("settings"));
        assert_eq!(interpret("Zeige Größe").as_deref(), Some("größe"));
        for stop in ["Stop", "cancel", "Abbrechen", "Stopp!"] {
            assert!(interpret(stop).is_none());
        }
    }
    #[test]
    fn vocabulary_is_deduplicated() {
        let words = commands(&["Help!".into(), "help".into()], "Find a file | Hilfe");
        assert_eq!(words.iter().filter(|w| w.as_str() == "help").count(), 1);
        assert!(words.contains(&"find a file".to_string()));
    }
}
