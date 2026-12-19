//! Use OS-registered keys only. Never intercept keystrokes or alter Windows policy.
use windows_sys::Win32::{
    Foundation::{ERROR_ACCESS_DENIED, ERROR_HOTKEY_ALREADY_REGISTERED, HWND},
    UI::Input::KeyboardAndMouse::*,
};
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Binding {
    Primary,
    Alternate,
    Busy,
    Denied,
    Unavailable(u32),
}
pub const BASE: u32 = MOD_CONTROL | MOD_ALT;
pub const ALT: u32 = BASE | MOD_SHIFT;
impl Binding {
    pub fn available(self) -> bool {
        matches!(self, Self::Primary | Self::Alternate)
    }
    pub fn caption(self, letter: char) -> String {
        match self {
            Self::Primary => format!("Strg + Alt + {letter}"),
            Self::Alternate => format!("Strg + Alt + Umschalt + {letter}"),
            Self::Busy => "Tasten belegt".into(),
            Self::Denied => "Nur im App-Fenster".into(),
            Self::Unavailable(n) => format!("Windows-Fehler {n}"),
        }
    }
}
fn attempt(mut bind: impl FnMut(u32) -> Result<(), u32>) -> Binding {
    for mods in [BASE, ALT] {
        match bind(mods) {
            Ok(()) => {
                return if mods == BASE {
                    Binding::Primary
                } else {
                    Binding::Alternate
                };
            }
            Err(ERROR_HOTKEY_ALREADY_REGISTERED) => continue,
            Err(ERROR_ACCESS_DENIED) => return Binding::Denied,
            Err(e) => return Binding::Unavailable(e),
        }
    }
    Binding::Busy
}
pub fn register(hwnd: isize, id: i32, key: u8) -> Binding {
    attempt(|mods| {
        if unsafe { RegisterHotKey(hwnd as HWND, id, mods | MOD_NOREPEAT, key as u32) } != 0 {
            Ok(())
        } else {
            Err(unsafe { windows_sys::Win32::Foundation::GetLastError() })
        }
    })
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn already_registered_falls_back() {
        let mut count = 0;
        assert_eq!(
            attempt(|mods| {
                count += 1;
                if mods == BASE { Err(1409) } else { Ok(()) }
            }),
            Binding::Alternate
        );
        assert_eq!(count, 2);
        assert_eq!(attempt(|_| Err(1409)), Binding::Busy);
        assert_eq!(attempt(|_| Ok(())), Binding::Primary);
    }
    #[test]
    fn denied_does_not_retry() {
        let mut n = 0;
        assert_eq!(
            attempt(|_| {
                n += 1;
                Err(5)
            }),
            Binding::Denied
        );
        assert_eq!(n, 1);
        assert_eq!(attempt(|_| Err(23)), Binding::Unavailable(23));
    }
}
