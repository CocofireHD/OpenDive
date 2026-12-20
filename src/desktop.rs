//! Windows desktop navigation and explicit, single-item desktop renames.
use crate::target::Target;
use anyhow::{Context, Result, bail, ensure};
use std::{
    fs,
    os::windows::{ffi::OsStrExt, fs::MetadataExt},
    path::{Path, PathBuf},
    ptr::{null, null_mut},
};
use windows_sys::Win32::{
    Storage::FileSystem::{
        FILE_ATTRIBUTE_HIDDEN, FILE_ATTRIBUTE_REPARSE_POINT, FILE_ATTRIBUTE_SYSTEM, MoveFileW,
    },
    UI::{Shell::*, WindowsAndMessaging::*},
};

pub fn requested(raw: &str) -> bool {
    let words = crate::voice::clean(raw);
    let s = words
        .trim_start_matches("kannst du ")
        .trim_start_matches("bitte ");
    let s = s.trim_end_matches(" bitte").trim_end_matches(" und");
    matches!(
        s,
        "show desktop"
            | "show the desktop"
            | "go to the desktop"
            | "go to desktop"
            | "geh auf den desktop"
            | "gehe auf den desktop"
            | "geh zum desktop"
            | "gehe zum desktop"
            | "wechsel zum desktop"
            | "wechsle zum desktop"
            | "wechsel auf den desktop"
            | "wechsle auf den desktop"
            | "öffne den desktop"
            | "desktop anzeigen"
            | "zeige den desktop"
            | "zeig den desktop"
            | "zeig mir den desktop"
            | "zeige mir den desktop"
            | "zum desktop wechseln"
    )
}

pub fn active() -> bool {
    unsafe {
        let hwnd = GetForegroundWindow();
        if hwnd.is_null() {
            return false;
        }
        if hwnd == GetShellWindow() {
            return true;
        }
        let mut name = [0; 64];
        let len = GetClassNameW(hwnd, name.as_mut_ptr(), name.len() as i32);
        matches!(
            String::from_utf16_lossy(&name[..len as usize]).as_str(),
            "WorkerW" | "Progman"
        ) && crate::apps::process_of(hwnd as isize).as_deref() == Some("explorer")
    }
}

pub fn show(expected: Option<Target>) -> Result<()> {
    if active() {
        return Ok(());
    }
    let current = Target::foreground()?;
    ensure!(
        expected.is_some_and(|t| t.same_window(current)),
        "Window changed before switching to desktop."
    );
    current.show_desktop()
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Rename {
    folder: bool,
    source: String,
    destination: Option<String>,
}

fn valid_name(s: &str) -> bool {
    !s.is_empty()
        && s.encode_utf16().count() <= 200
        && !s.starts_with('.')
        && !s.ends_with(['.', ' '])
        && !s.contains(['/', '\\', ':', '*', '?', '"', '<', '>', '|'])
        && !s.chars().any(char::is_control)
}

pub fn rename_request(raw: &str) -> bool {
    raw.to_lowercase()
        .split_whitespace()
        .any(|w| matches!(w, "benenne" | "benenn" | "benennen"))
}

impl Rename {
    pub fn parse(clause: &str, original: &str) -> Result<Option<Self>> {
        let Some(body) = ["benenne ", "benenn ", "benennen "]
            .iter()
            .find_map(|p| clause.strip_prefix(p))
        else {
            return Ok(None);
        };
        let body = body.trim_start_matches("bitte ").trim_end_matches(" bitte");
        ensure!(
            !crate::intent::negated(body),
            "Negated request. Nothing renamed."
        );
        let (source, destination) = if let Some((from, to)) = body.split_once(" um in ") {
            (from, Some(to))
        } else {
            let body = body
                .strip_suffix(" um")
                .context("Incomplete rename request.")?;
            match body.split_once(" in ") {
                Some((from, to)) => (from, Some(to)),
                None => (body, None),
            }
        };
        let source = source
            .trim_start_matches("den ")
            .trim_start_matches("die ")
            .trim_start_matches("das ");
        let (folder, source) = if let Some(name) = source
            .strip_prefix("ordner ")
            .or_else(|| source.strip_prefix("folder "))
        {
            (true, name)
        } else if let Some(name) = [" ordner", "-ordner", " folder", "-folder"]
            .iter()
            .find_map(|p| source.strip_suffix(p))
        {
            (true, name)
        } else if let Some(name) = source
            .strip_prefix("datei ")
            .or_else(|| source.strip_prefix("file "))
        {
            (false, name)
        } else {
            bail!("Name exactly one desktop folder or file.")
        };
        let source = source.trim_matches(['"', '„', '“', '”']);
        ensure!(valid_name(source), "Ambiguous desktop name.");
        let destination = destination
            .map(|name| -> Result<_> {
                // Recover capitalization from the original final transcript.
                let name = name.trim_matches(['"', '„', '“', '”']);
                ensure!(
                    valid_name(name) && !name.contains(" und "),
                    "Invalid new name."
                );
                let text = original.to_lowercase();
                let start = text.rfind(name).context("Missing new name.")?;
                let value = original
                    .get(start..start + name.len())
                    .filter(|s| s.to_lowercase() == name)
                    .context("New name unclear.")?;
                Ok(value.to_string())
            })
            .transpose()?;
        Ok(Some(Self {
            folder,
            source: source.into(),
            destination,
        }))
    }

    fn find(&self, root: &Path) -> Result<PathBuf> {
        let mut found = None;
        for entry in fs::read_dir(root)? {
            let path = entry?.path();
            let matches =
                |s: &std::ffi::OsStr| s.to_str().is_some_and(|n| n.to_lowercase() == self.source);
            if !path.file_name().is_some_and(matches)
                && (self.folder || !path.file_stem().is_some_and(matches))
            {
                continue;
            }
            let meta = fs::symlink_metadata(&path)?;
            if self.folder != meta.is_dir() {
                continue;
            }
            ensure!(
                meta.file_attributes()
                    & (FILE_ATTRIBUTE_HIDDEN
                        | FILE_ATTRIBUTE_REPARSE_POINT
                        | FILE_ATTRIBUTE_SYSTEM)
                    == 0,
                "Protected items and links remain unchanged."
            );
            ensure!(found.is_none(), "Multiple matching files on the desktop.");
            found = Some(path);
        }
        found.with_context(|| format!("„{}“ auf dem Desktop nicht gefunden.", self.source))
    }

    fn rename(&self, path: &Path, name: &str) -> Result<String> {
        ensure!(valid_name(name), "Invalid new name.");
        let mut dest = path.with_file_name(name);
        if !self.folder {
            if let Some(ext) = path.extension()
                && dest.extension().is_none()
            {
                dest.set_extension(ext);
            }
            ensure!(
                dest.extension() == path.extension(),
                "File extension cannot change."
            );
        }
        // MoveFileW never replaces an existing destination, even if it is
        // created after the lookup. Both names are in the same directory.
        ensure!(
            unsafe { MoveFileW(wide(path).as_ptr(), wide(&dest).as_ptr()) } != 0,
            "Umbenennen fehlgeschlagen. {}",
            std::io::Error::last_os_error()
        );
        Ok(format!(
            "Umbenannt in „{}“.",
            dest.file_name().unwrap_or_default().to_string_lossy()
        ))
    }

    pub fn run(&self) -> Result<String> {
        ensure!(active(), "Focus the desktop to rename a file.");
        let mut buf = [0; 260];
        ensure!(
            unsafe {
                SHGetFolderPathW(
                    null_mut(),
                    CSIDL_DESKTOPDIRECTORY as i32,
                    null_mut(),
                    0,
                    buf.as_mut_ptr(),
                )
            } == 0,
            "Desktop not found."
        );
        let root = PathBuf::from(String::from_utf16(
            &buf[..buf
                .iter()
                .position(|v| *v == 0)
                .context("Invalid desktop path")?],
        )?);
        let path = self.find(&root)?;
        ensure!(active(), "Desktop no longer active.");
        if let Some(name) = &self.destination {
            return self.rename(&path, name);
        }
        // No new name was dictated. Begin inline editing of this exact item.
        unsafe {
            use windows::Win32::System::Com::{
                COINIT_APARTMENTTHREADED, CoInitializeEx, CoUninitialize,
            };
            CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok()?;
            let item = ILCreateFromPathW(wide(&path).as_ptr());
            let status = if item.is_null() {
                -1
            } else {
                let status =
                    SHOpenFolderAndSelectItems(item, 0, null(), OFASI_EDIT | OFASI_OPENDESKTOP);
                ILFree(item);
                status
            };
            CoUninitialize();
            ensure!(status >= 0, "Windows could not start renaming.");
        }
        Ok("Renaming started. Enter a new name and press Enter.".into())
    }
}
fn wide(path: &Path) -> Vec<u16> {
    path.as_os_str().encode_wide().chain([0]).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    fn request(s: &str) -> Rename {
        Rename::parse(&s.to_lowercase(), s).unwrap().unwrap()
    }

    #[test]
    fn natural_commands() {
        for cmd in [
            "Benenne den Videos-Folder um",
            "benenne den Ordner Videos um",
            "benenn den Videos Ordner um",
        ] {
            let item = request(cmd);
            assert!(item.folder);
            assert_eq!(item.source, "videos");
            assert!(item.destination.is_none());
        }
        for cmd in [
            "Benenne den Videos-Ordner in Meine Videos um",
            "Benenne den Ordner Videos um in Meine Videos",
        ] {
            assert_eq!(request(cmd).destination.as_deref(), Some("Meine Videos"));
        }
        for cmd in [
            "benenne die datei ../x in y um",
            "benenne den ordner x in .. um",
            "benenne den ordner x in a:b um",
            "benenne die datei x in a/b um",
            "benenne den ordner nicht um",
            "benenne den ordner x in y",
        ] {
            assert!(Rename::parse(cmd, cmd).is_err(), "{cmd}");
        }
    }

    #[test]
    fn renames_only_unique_items_without_overwriting() -> Result<()> {
        let root = std::env::temp_dir().join(format!("OpenDive-rename-{}", std::process::id()));
        fs::create_dir(&root)?;
        fs::create_dir(root.join("Videos"))?;
        let item = request("Benenne den Videos-Folder in Urlaub um");
        let from = item.find(&root)?;
        item.rename(&from, item.destination.as_deref().unwrap())?;
        assert!(root.join("Urlaub").is_dir());
        fs::write(root.join("Notizen.txt"), "hello")?;
        fs::write(root.join("Notizen.md"), "x")?;
        fs::write(root.join("Ideen.txt"), "original")?;
        let item = request("Benenne die Datei Notizen in Ideen um");
        assert!(item.find(&root).is_err());
        fs::remove_file(root.join("Notizen.md"))?;
        let from = item.find(&root)?;
        assert!(item.rename(&from, "Ideen").is_err());
        assert!(item.rename(&from, "Ideen.exe").is_err());
        assert_eq!(fs::read_to_string(root.join("Ideen.txt"))?, "original");
        item.rename(&from, "Vorhaben")?;
        assert_eq!(fs::read_to_string(root.join("Vorhaben.txt"))?, "hello");
        fs::remove_dir_all(&root)?;
        Ok(())
    }
}
