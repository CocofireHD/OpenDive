//! Match only top-level app processes requested by the user. No desktop
//! screenshots or list of windows are sent to providers.
use crate::target::Target;
use anyhow::{Result, bail, ensure};
use std::time::{Duration, Instant};
use windows_sys::Win32::{
    Foundation::{CloseHandle, HWND},
    System::{SystemInformation::GetSystemDirectoryW, Threading::*},
    UI::WindowsAndMessaging::*,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Window {
    pub hwnd: isize,
    pub pid: u32,
}
fn process(pid: u32) -> Option<String> {
    unsafe {
        let h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        if h.is_null() {
            return None;
        }
        let mut buffer = [0u16; 1024];
        let mut n = buffer.len() as u32;
        let ok = QueryFullProcessImageNameW(h, 0, buffer.as_mut_ptr(), &mut n);
        CloseHandle(h);
        if ok == 0 {
            return None;
        }
        let path = String::from_utf16_lossy(&buffer[..n as usize]);
        Some(
            std::path::Path::new(&path)
                .file_stem()?
                .to_str()?
                .to_lowercase(),
        )
    }
}
pub fn process_of(hwnd: isize) -> Option<String> {
    let mut pid = 0;
    unsafe {
        GetWindowThreadProcessId(hwnd as _, &mut pid);
    }
    process(pid)
}
pub fn candidates(name: &str) -> Vec<Window> {
    unsafe extern "system" fn collect(h: HWND, param: isize) -> i32 {
        unsafe {
            if IsWindowVisible(h) == 0
                || GetWindowLongPtrW(h, GWL_EXSTYLE) & WS_EX_TOOLWINDOW as isize != 0
                || !GetWindow(h, GW_OWNER).is_null()
                || GetWindowTextLengthW(h) == 0
                || h == GetShellWindow()
            {
                return 1;
            }
            // Suspended UWP hosts and windows on other desktops can be
            // WS_VISIBLE while actually cloaked by the compositor.
            use windows_sys::Win32::Graphics::Dwm::{DWMWA_CLOAKED, DwmGetWindowAttribute};
            let mut cloaked = 0u32;
            if DwmGetWindowAttribute(
                h,
                DWMWA_CLOAKED as u32,
                (&mut cloaked as *mut u32).cast(),
                4,
            ) >= 0
                && cloaked != 0
            {
                return 1;
            }
            let mut pid = 0;
            GetWindowThreadProcessId(h, &mut pid);
            if pid != std::process::id() && pid != 0 {
                (*(param as *mut Vec<Window>)).push(Window {
                    hwnd: h as isize,
                    pid,
                });
            }
            1
        }
    }
    let mut list = Vec::<Window>::new();
    unsafe {
        EnumWindows(Some(collect), (&mut list as *mut Vec<Window>) as isize);
    }
    list.retain(|w| {
        let Some(exe) = process(w.pid) else {
            return false;
        };
        if exe == "applicationframehost" {
            if !matches!(name, "calculator" | "systemsettings") {
                return false;
            }
            let mut title = [0u16; 100];
            let n = unsafe { GetWindowTextW(w.hwnd as _, title.as_mut_ptr(), 100) };
            return crate::flow::app_name(
                &String::from_utf16_lossy(&title[..n as usize]).to_lowercase(),
            ) == name;
        }
        let exe = match exe.as_str() {
            "calculatorapp" => "calculator",
            "paint" => "mspaint",
            _ => &exe,
        };
        exe == name || (name == "paint" && exe == "mspaint")
    });
    list
}
// Look up a single explicit app in Windows App Paths. Only start a direct
// match inside Program Files, never shell commands, links or arguments.
pub fn installed(name: &str) -> Option<std::path::PathBuf> {
    use windows_sys::Win32::System::Registry::*;
    if name.is_empty()
        || name.len() > 64
        || !name
            .chars()
            .all(|c| c.is_alphanumeric() || matches!(c, '-' | '_' | ' '))
    {
        return None;
    }
    let key = crate::ui::wide(&format!(
        r"SOFTWARE\Microsoft\Windows\CurrentVersion\App Paths\{name}.exe"
    ));
    let mut buffer = [0u16; 1024];
    let mut bytes = std::mem::size_of_val(&buffer) as u32;
    if unsafe {
        RegGetValueW(
            HKEY_LOCAL_MACHINE,
            key.as_ptr(),
            std::ptr::null(),
            RRF_RT_REG_SZ,
            std::ptr::null_mut(),
            buffer.as_mut_ptr().cast(),
            &mut bytes,
        )
    } != 0
    {
        return None;
    }
    let path = String::from_utf16(&buffer[..buffer.iter().position(|v| *v == 0)?]).ok()?;
    let path = std::path::Path::new(path.trim_matches('"'));
    if !matches!(path.components().next(),Some(std::path::Component::Prefix(p)) if matches!(p.kind(),std::path::Prefix::Disk(_)))
        || !path.is_absolute()
    {
        return None;
    }
    let file = path.canonicalize().ok()?;
    if !file
        .file_name()?
        .to_str()?
        .eq_ignore_ascii_case(&format!("{name}.exe"))
        || !file.is_file()
    {
        return None;
    }
    if ["ProgramFiles", "ProgramFiles(x86)"]
        .iter()
        .filter_map(std::env::var_os)
        .filter_map(|dir| std::path::Path::new(&dir).canonicalize().ok())
        .any(|root| file.starts_with(root))
    {
        Some(file)
    } else {
        None
    }
}
fn launch(name: &str) -> Result<()> {
    let program = match name {
        "notepad" => "notepad.exe",
        "calculator" => "calc.exe",
        "mspaint" | "paint" => "mspaint.exe",
        _ => {
            if let Some(exe) = installed(name) {
                std::process::Command::new(exe).spawn()?;
                return Ok(());
            }
            bail!("Öffne {name} zuerst. Kein eindeutiges App-Fenster gefunden.")
        }
    };
    let mut dir = [0u16; 1024];
    let len = unsafe { GetSystemDirectoryW(dir.as_mut_ptr(), dir.len() as u32) } as usize;
    ensure!(
        len > 0 && len < dir.len(),
        "Windows-Systemordner unbekannt."
    );
    let dir = std::path::PathBuf::from(String::from_utf16(&dir[..len])?);
    std::process::Command::new(dir.join(program)).spawn()?;
    Ok(())
}
pub struct Switch {
    pub name: String,
    next: Instant,
    until: Instant,
    requested: Option<Window>,
    preferred: Option<Window>,
    before_launch: Vec<Window>,
    launched: bool,
    stable: Option<Target>,
    attempts: u8,
    restoring: bool,
    pub needs_focus: bool,
}
impl Switch {
    pub fn new(name: String) -> Self {
        Self {
            name,
            next: Instant::now(),
            until: Instant::now() + Duration::from_secs(8),
            requested: None,
            preferred: None,
            before_launch: Vec::new(),
            launched: false,
            stable: None,
            attempts: 0,
            restoring: false,
            needs_focus: false,
        }
    }
    pub fn prefer(mut self, w: Option<Window>) -> Self {
        self.preferred = w;
        self
    }
    pub fn poll(&mut self, old: Option<Target>) -> Result<Option<Target>> {
        let now = Instant::now();
        ensure!(
            now < self.until,
            "Fensterwechsel abgebrochen. Aktiviere {} und versuche es erneut.",
            self.name
        );
        if now < self.next {
            return Ok(None);
        }
        self.next = now + Duration::from_millis(100);
        let mut windows = candidates(&self.name);
        windows.retain(|w| !self.before_launch.contains(w));
        let current = Target::foreground().ok();
        // An explicitly active instance is unambiguous even if other windows exist.
        let active = windows
            .iter()
            .find(|w| current.is_some_and(|t| t.hwnd == w.hwnd && t.pid == w.pid));
        let candidates = if self.requested.is_none()
            && let Some(w) = active.or_else(|| windows.iter().find(|w| Some(**w) == self.preferred))
        {
            std::slice::from_ref(w)
        } else {
            &windows
        };
        if candidates.len() > 1 && self.requested.is_none() {
            if self.name == "calculator" && !self.launched {
                // A fresh Calculator avoids clearing someone else's work.
                if let Some(source) = old {
                    source.check()?;
                }
                launch(&self.name)?;
                self.before_launch = windows;
                self.launched = true;
            } else {
                self.needs_focus = true;
            }
            return Ok(None);
        }
        let selected = if let Some(prev) = self.requested
            && windows.contains(&prev)
        {
            Some(prev)
        } else {
            select(candidates, self.requested, &self.name)?
        };
        if let Some(w) = selected {
            if let Some(t) = current
                && t.hwnd == w.hwnd
                && t.pid == w.pid
            {
                self.needs_focus = false;
                self.requested = Some(w);
                if self.stable == Some(t) {
                    return Ok(Some(t));
                }
                self.stable = Some(t);
                return Ok(None);
            }
            ensure!(
                self.stable.is_none(),
                "Fokus beim Wechsel verloren. Gestoppt."
            );
            ensure!(
                old.is_none()
                    || current.is_none_or(|t| old.is_some_and(|prev| t.same_window(prev))),
                "Anderes Fenster aktiv. Angehalten."
            );
            self.requested = Some(w);
            if unsafe { IsIconic(w.hwnd as _) } != 0 {
                if !self.restoring {
                    unsafe {
                        ShowWindowAsync(w.hwnd as _, SW_RESTORE);
                    }
                    self.restoring = true;
                }
                return Ok(None);
            }
            // Normal Windows activation only. Allow time for restoration and
            // an asynchronous foreground change, with one bounded retry.
            if self.attempts < 2 {
                unsafe {
                    SetForegroundWindow(w.hwnd as _);
                }
                self.attempts += 1;
                self.next = now + Duration::from_millis(240);
            } else {
                self.needs_focus = true;
            }
        } else if !self.launched && self.requested.is_none() {
            if let Some(source) = old {
                source.check()?;
            }
            launch(&self.name)?;
            self.launched = true;
        }
        Ok(None)
    }
}

fn select(windows: &[Window], previous: Option<Window>, name: &str) -> Result<Option<Window>> {
    ensure!(
        windows.len() <= 1,
        "Mehrere Fenster von {name}. Bitte nur eines offen lassen."
    );
    let chosen = windows.first().copied();
    ensure!(
        previous.is_none() || chosen == previous,
        "Zielfenster hat gewechselt."
    );
    Ok(chosen)
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn rejects_paths_and_command_lines() {
        for name in [
            r"..\file",
            "test.exe",
            "cmd /c echo",
            "foo:thing",
            "x&y",
            "",
        ] {
            assert!(installed(name).is_none());
        }
    }
    #[test]
    fn ambiguous_and_recycled_windows_stop() {
        let w = Window { hwnd: 10, pid: 100 };
        let recycled = Window { pid: 101, ..w };
        assert_eq!(select(&[w], None, "x").unwrap(), Some(w));
        assert!(select(&[w, recycled], None, "x").is_err());
        assert!(select(&[recycled], Some(w), "x").is_err());
        assert!(select(&[], Some(w), "x").is_err());
        assert_eq!(select(&[w], Some(w), "x").unwrap(), Some(w));
    }
}
