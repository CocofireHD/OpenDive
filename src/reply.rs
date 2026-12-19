//! Windows speech synthesis in plain-text mode. The listener closes its device while
//! speaking, so output cannot authorize a subsequent UI action.
use anyhow::{Context, Result, ensure};
use std::{
    path::PathBuf,
    time::{Duration, Instant},
};
use windows::{
    Media::SpeechSynthesis::SpeechSynthesizer,
    Storage::Streams::DataReader,
    Win32::System::WinRT::{RO_INIT_MULTITHREADED, RoInitialize, RoUninitialize},
    core::HSTRING,
};
fn path() -> Result<PathBuf> {
    Ok(
        PathBuf::from(std::env::var_os("LOCALAPPDATA").context("LocalAppData fehlt")?)
            .join("OpenDive")
            .join("voice-replies.txt"),
    )
}
pub fn enabled() -> bool {
    path().is_ok_and(|p| enabled_at(&p))
}
fn enabled_at(p: &std::path::Path) -> bool {
    std::fs::read_to_string(p).is_ok_and(|s| s.trim() == "on")
}
pub fn save(on: bool) -> Result<()> {
    save_at(&path()?, on)
}
fn save_at(file: &std::path::Path, on: bool) -> Result<()> {
    std::fs::create_dir_all(file.parent().context("Kein Profil")?)?;
    std::fs::write(file, if on { "on" } else { "off" })?;
    Ok(())
}
struct Apartment;
impl Drop for Apartment {
    fn drop(&mut self) {
        unsafe { RoUninitialize() }
    }
}

pub fn synthesize(text: &str) -> Result<Vec<u8>> {
    ensure!(
        !text.is_empty() && text.len() <= 2048,
        "Ungültige Sprachausgabe."
    );
    unsafe {
        RoInitialize(RO_INIT_MULTITHREADED)?;
    }
    let _guard = Apartment;
    let engine = SpeechSynthesizer::new()?;
    for voice in SpeechSynthesizer::AllVoices()? {
        if voice.Language()?.to_string().starts_with("de-") {
            engine.SetVoice(&voice)?;
            break;
        }
    }
    let audio = engine
        .SynthesizeTextToStreamAsync(&HSTRING::from(text))?
        .join()?;
    let size = audio.Size()?;
    ensure!((44..=8_000_000).contains(&size), "Kein Audiosignal");
    let r = DataReader::CreateDataReader(&audio.GetInputStreamAt(0)?)?;
    ensure!(
        r.LoadAsync(size as u32)?.join()? == size as u32,
        "Audio unvollständig"
    );
    let mut bytes = vec![0; size as usize];
    r.ReadBytes(&mut bytes)?;
    ensure!(
        bytes.starts_with(b"RIFF") && &bytes[8..12] == b"WAVE",
        "WAV erwartet"
    );
    Ok(bytes)
}
pub fn playback() -> Result<()> {
    use std::io::Read;
    use windows_sys::Win32::Media::Audio::{PlaySoundW, SND_MEMORY, SND_NODEFAULT, SND_SYNC};
    let mut text = String::new();
    std::io::stdin().take(2049).read_to_string(&mut text)?;
    let audio = synthesize(&text)?;
    ensure!(
        unsafe {
            PlaySoundW(
                audio.as_ptr().cast(),
                std::ptr::null_mut(),
                SND_MEMORY | SND_NODEFAULT | SND_SYNC,
            )
        } != 0,
        "Kein Audiogerät"
    );
    Ok(())
}
/// Keep platform audio drivers out of the UI process and make playback cancellable.
/// Plain text goes only through a private pipe, never a command or a filename.
pub fn speak(text: &str, cancel: impl Fn() -> bool) -> Result<()> {
    use std::{
        io::Write,
        os::windows::process::CommandExt,
        process::{Command, Stdio},
    };
    let mut child = Command::new(std::env::current_exe()?)
        .arg("--read-aloud")
        .creation_flags(0x08000000)
        .stdin(Stdio::piped())
        .spawn()?;
    let start = Instant::now();
    if let Some(mut pipe) = child.stdin.take() {
        let _ = pipe.write_all(text.as_bytes());
    }
    loop {
        if let Some(status) = child.try_wait()? {
            ensure!(status.success(), "Sprachausgabe nicht verfügbar");
            return Ok(());
        }
        if cancel() || start.elapsed() > Duration::from_secs(30) {
            let _ = child.kill();
            let _ = child.wait();
            return Ok(());
        }
        std::thread::sleep(Duration::from_millis(25));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn text_until_explicit_opt_in() -> Result<()> {
        let file = std::env::temp_dir().join(format!(
            "opendive-reply-{}-{}.txt",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)?
                .as_nanos()
        ));
        assert!(!enabled_at(&file));
        save_at(&file, true)?;
        assert!(enabled_at(&file));
        save_at(&file, false)?;
        assert!(!enabled_at(&file));
        std::fs::write(&file, "broken")?;
        assert!(!enabled_at(&file));
        std::fs::remove_file(file)?;
        Ok(())
    }
}
