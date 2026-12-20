use crate::model::Action;
use anyhow::{Result, bail, ensure};
use std::mem::size_of;
use windows_sys::Win32::{
    Foundation::{HWND, POINT, RECT},
    Graphics::Dwm::{DWMWA_EXTENDED_FRAME_BOUNDS, DwmGetWindowAttribute},
    UI::{Input::KeyboardAndMouse::*, WindowsAndMessaging::*},
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Bounds {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
}

impl Bounds {
    pub fn read(hwnd: isize) -> Result<Self> {
        let mut r = RECT::default();
        let hr = unsafe {
            DwmGetWindowAttribute(
                hwnd as HWND,
                DWMWA_EXTENDED_FRAME_BOUNDS as u32,
                (&mut r as *mut RECT).cast(),
                size_of::<RECT>() as u32,
            )
        };
        ensure!(
            hr >= 0 && r.right > r.left && r.bottom > r.top,
            "Fenstergröße nicht verfügbar."
        );
        Ok(Self {
            x: r.left,
            y: r.top,
            w: r.right - r.left,
            h: r.bottom - r.top,
        })
    }
    pub fn point(self, (x, y): (u16, u16)) -> (i32, i32) {
        (
            self.x + ((self.w - 1) * x as i32 + 500) / 1000,
            self.y + ((self.h - 1) * y as i32 + 500) / 1000,
        )
    }
    pub(crate) fn contains(self, (x, y): (i32, i32)) -> bool {
        x >= self.x && y >= self.y && x < self.x + self.w && y < self.y + self.h
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Target {
    pub hwnd: isize,
    pub bounds: Bounds,
    pub(crate) pid: u32,
    pub focus: isize,
}

impl Target {
    pub fn owns_process(self, pid: u32) -> bool {
        self.pid != 0 && self.pid == pid
    }
    pub fn same_window(self, other: Self) -> bool {
        self.pid == other.pid && self.hwnd == other.hwnd && self.bounds == other.bounds
    }
    pub fn foreground() -> Result<Self> {
        unsafe {
            let hwnd = GetForegroundWindow();
            let mut pid = 0;
            let tid = GetWindowThreadProcessId(hwnd, &mut pid);
            ensure!(
                tid != 0
                    && pid != std::process::id()
                    && IsIconic(hwnd) == 0
                    && hwnd != GetDesktopWindow()
                    && hwnd != GetShellWindow(),
                "Aktiviere zuerst eine andere App."
            );
            let mut info = GUITHREADINFO {
                cbSize: size_of::<GUITHREADINFO>() as u32,
                ..Default::default()
            };
            ensure!(
                GetGUIThreadInfo(tid, &mut info) != 0,
                "Fokus konnte nicht geprüft werden."
            );
            Ok(Self {
                hwnd: hwnd as isize,
                bounds: Bounds::read(hwnd as isize)?,
                pid,
                focus: info.hwndFocus as isize,
            })
        }
    }

    pub fn check(&self) -> Result<()> {
        ensure!(
            Self::foreground()? == *self,
            "Fenster, Fokus oder Position geändert. Auftrag gestoppt."
        );
        Ok(())
    }

    pub fn scroll_point(&self) -> Result<(i32, i32)> {
        self.check()?;
        let p = cursor()?;
        let top_margin = if crate::web::is_browser(self.hwnd) {
            160
        } else {
            80
        };
        if self.bounds.contains(p) && p.1 >= self.bounds.y + top_margin && self.hit(p).is_ok() {
            return Ok(p);
        }
        for xy in [(500, 690), (380, 700), (620, 700), (500, 350)] {
            let p = self.bounds.point(xy);
            if self.hit(p).is_ok() {
                return Ok(p);
            }
        }
        bail!("Kein freier Bereich zum Scrollen.")
    }
    pub fn hit(&self, p: (i32, i32)) -> Result<()> {
        ensure!(self.bounds.contains(p), "Outside selected window");
        unsafe {
            let hit = WindowFromPoint(POINT { x: p.0, y: p.1 });
            ensure!(
                !hit.is_null() && GetAncestor(hit, GA_ROOT) as isize == self.hwnd,
                "Ziel ist verdeckt oder nicht verfügbar."
            );
        }
        Ok(())
    }

    /// The caller validates the preview and explicitly consumes one approval
    /// before entering this method. No delay or worker queue after final checks.
    pub fn dispatch(&self, a: &Action, point: Option<(i32, i32)>) -> Result<()> {
        self.check()?;
        ensure!(a.executable(), "Read-only action");
        let mut inputs = Vec::<INPUT>::new();
        if let Action::Type { text } = a {
            ensure!(
                self.focus != 0
                    && unsafe { GetAncestor(self.focus as HWND, GA_ROOT) } as isize == self.hwnd,
                "Wähle zuerst ein Eingabefeld aus."
            );
            ensure!(
                text.chars().count() == 1 && !text.chars().any(char::is_control),
                "Invalid text"
            );
            for unit in text.encode_utf16() {
                for flags in [KEYEVENTF_UNICODE, KEYEVENTF_UNICODE | KEYEVENTF_KEYUP] {
                    inputs.push(INPUT {
                        r#type: INPUT_KEYBOARD,
                        Anonymous: INPUT_0 {
                            ki: KEYBDINPUT {
                                wScan: unit,
                                dwFlags: flags,
                                ..Default::default()
                            },
                        },
                    });
                }
            }
        } else {
            let Some(p) = point else {
                bail!("Missing target")
            };
            self.hit(p)?;
            let desktop = unsafe {
                Bounds {
                    x: GetSystemMetrics(SM_XVIRTUALSCREEN),
                    y: GetSystemMetrics(SM_YVIRTUALSCREEN),
                    w: GetSystemMetrics(SM_CXVIRTUALSCREEN),
                    h: GetSystemMetrics(SM_CYVIRTUALSCREEN),
                }
            };
            ensure!(
                desktop.contains(p) && desktop.w <= 65536 && desktop.h <= 65536,
                "Outside visible desktop"
            );
            let mut mouse = |flags, data| {
                inputs.push(INPUT {
                    r#type: INPUT_MOUSE,
                    Anonymous: INPUT_0 {
                        mi: MOUSEINPUT {
                            dx: absolute(p.0 - desktop.x, desktop.w),
                            dy: absolute(p.1 - desktop.y, desktop.h),
                            dwFlags: flags,
                            mouseData: data,
                            ..Default::default()
                        },
                    },
                })
            };
            mouse(
                MOUSEEVENTF_MOVE | MOUSEEVENTF_ABSOLUTE | MOUSEEVENTF_VIRTUALDESK,
                0,
            );
            match a {
                Action::Click { .. } => {
                    mouse(MOUSEEVENTF_LEFTDOWN, 0);
                    mouse(MOUSEEVENTF_LEFTUP, 0);
                }
                Action::Scroll { steps, .. } => {
                    mouse(MOUSEEVENTF_WHEEL, (*steps as i32 * 120) as u32)
                }
                _ => bail!("Unsupported action"),
            }
        }
        self.send(&inputs)
    }

    /// Only fixed browser chords from the local command parser can reach here.
    pub fn tab_shortcut(&self, shortcut: crate::tabs::Shortcut) -> Result<()> {
        use crate::tabs::Shortcut;
        self.check()?;
        ensure!(
            crate::web::is_browser(self.hwnd),
            "Für diesen Tab-Befehl muss ein Browser im Vordergrund sein."
        );
        let keys: &[u16] = match shortcut {
            Shortcut::New => &[VK_CONTROL, VK_T],
            Shortcut::Next => &[VK_CONTROL, VK_TAB],
            Shortcut::Previous => &[VK_CONTROL, VK_SHIFT, VK_TAB],
            Shortcut::Last => &[VK_CONTROL, VK_9],
        };
        self.chord(keys)
    }

    pub(crate) fn show_desktop(&self) -> Result<()> {
        self.chord(&[VK_LWIN, VK_D])
    }

    fn chord(&self, keys: &[u16]) -> Result<()> {
        let mut inputs = Vec::with_capacity(keys.len() * 2);
        for (&key, flags) in keys
            .iter()
            .map(|k| (k, 0))
            .chain(keys.iter().rev().map(|k| (k, KEYEVENTF_KEYUP)))
        {
            inputs.push(INPUT {
                r#type: INPUT_KEYBOARD,
                Anonymous: INPUT_0 {
                    ki: KEYBDINPUT {
                        wVk: key,
                        dwFlags: flags,
                        ..Default::default()
                    },
                },
            });
        }
        self.send(&inputs)
    }

    fn send(&self, inputs: &[INPUT]) -> Result<()> {
        ensure!(!inputs.is_empty(), "No input");
        self.check()?;
        unsafe {
            for vk in [
                VK_SHIFT, VK_CONTROL, VK_MENU, VK_LWIN, VK_RWIN, VK_LBUTTON, VK_RBUTTON,
                VK_MBUTTON, VK_ESCAPE,
            ] {
                ensure!(
                    GetAsyncKeyState(vk as i32) >= 0,
                    "Modifier, button or Escape held. Cancelled."
                );
            }
            ensure!(
                SendInput(
                    inputs.len() as u32,
                    inputs.as_ptr(),
                    size_of::<INPUT>() as i32
                ) as usize
                    == inputs.len(),
                "Windows hat Eingaben blockiert. Bitte Ziel prüfen."
            );
        }
        Ok(())
    }
}

fn absolute(p: i32, len: i32) -> i32 {
    (((2 * p as i64 + 1) * 32768) / len as i64) as i32
}

pub fn cursor() -> Result<(i32, i32)> {
    let mut p = POINT::default();
    ensure!(unsafe { GetCursorPos(&mut p) } != 0, "Cannot track cursor");
    Ok((p.x, p.y))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn negative_origin() {
        let r = Bounds {
            x: -1920,
            y: -250,
            w: 1920,
            h: 1080,
        };
        assert_eq!(r.point((0, 0)), (-1920, -250));
        assert_eq!(r.point((1000, 1000)), (-1, 829));
        assert!(!r.contains((0, 300)));
    }
    #[test]
    fn virtual_pixel_centers() {
        for n in [1920, 3840, 5120, 7680, 16384] {
            for x in 0..n {
                assert_eq!(absolute(x, n) * n / 65536, x);
            }
        }
    }
}
