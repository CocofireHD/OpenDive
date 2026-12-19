//! Foreground client capture and separate, explicit read-only monitor snapshots.
use crate::target::Bounds;
use anyhow::{Context, Result, ensure};
use std::ptr::null_mut;
use windows_sys::Win32::Storage::Xps::{PW_CLIENTONLY, PrintWindow};
use windows_sys::Win32::{Foundation::*, Graphics::Gdi::*, UI::WindowsAndMessaging::*};

pub struct Shot {
    pub area: Bounds,
    pub bgra: Vec<u8>,
}
impl Shot {
    pub fn from_window(hwnd: isize) -> Result<Self> {
        ensure!(hwnd != 0, "Missing client window");
        let h = hwnd as HWND;
        // The benchmark owns its fixture. Outside it the foreground and
        // geometry are checked on both sides of the transfer.
        let (pid, area) = inspect(h)?;
        let bgra = Self::transfer(h, area, |_, dest, pixels, size| unsafe {
            // Ask the selected app to render its client directly. Pixel copies
            // of a visible DC may include unrelated overlapping windows.

            // First request normal GDI rendering. Some hardware-accelerated
            // windows only render with FULLCONTENT. Retry a blank surface
            // in the same client, never a changed label or a rejected call.
            let mut ok = PrintWindow(h, dest, PW_CLIENTONLY) != 0 && GdiFlush() != 0;
            if ok
                && blank(std::slice::from_raw_parts(pixels.cast::<u8>(), size))
                && inspect(h).is_ok_and(|v| v == (pid, area))
            {
                const PW_RENDERFULLCONTENT: u32 = 2;
                ok = PrintWindow(h, dest, PW_CLIENTONLY | PW_RENDERFULLCONTENT) != 0
                    && GdiFlush() != 0;
            }
            ok
        })?;
        ensure!(inspect(h)? == (pid, area), "Window changed during capture");
        ensure!(!blank(&bgra), "Window returned a blank frame");
        Ok(Self { area, bgra })
    }
    pub(crate) fn display(area: Bounds) -> Result<Self> {
        let bgra = Self::transfer(null_mut(), area, |src, dest, _, _| unsafe {
            BitBlt(dest, 0, 0, area.w, area.h, src, area.x, area.y, SRCCOPY) != 0 && GdiFlush() != 0
        })?;
        Ok(Self { area, bgra })
    }
    fn transfer(
        h: HWND,
        area: Bounds,
        copy: impl FnOnce(HDC, HDC, *mut core::ffi::c_void, usize) -> bool,
    ) -> Result<Vec<u8>> {
        ensure!(
            area.w > 0 && area.h > 0 && area.w as i64 * area.h as i64 <= 16_777_216,
            "Unsupported window size"
        );
        let size = (area.w * area.h * 4) as usize;
        let mut pixels = null_mut();
        let bmi = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: area.w,
                biHeight: -area.h,
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB,
                ..Default::default()
            },
            ..Default::default()
        };
        // The destination DIB is owned here. Flush GDI before reading it
        // and release the selected bitmap before destroying either DC.
        let bgra = unsafe {
            let src = GetDC(h);
            ensure!(!src.is_null(), "Window capture unavailable");
            let dest = CreateCompatibleDC(src);
            if dest.is_null() {
                ReleaseDC(h, src);
                anyhow::bail!("Cannot allocate capture DC");
            }
            let bmp = CreateDIBSection(dest, &bmi, DIB_RGB_COLORS, &mut pixels, null_mut(), 0);
            let result = (|| -> Result<Vec<u8>> {
                ensure!(
                    !bmp.is_null() && !pixels.is_null(),
                    "Cannot allocate capture surface"
                );
                let old = SelectObject(dest, bmp);
                ensure!(!old.is_null(), "Cannot select capture bitmap");
                let ok = copy(src, dest, pixels, size);
                let err = std::io::Error::last_os_error();
                SelectObject(dest, old);
                if !ok {
                    return Err(err).context("Windows refused client capture");
                }
                Ok(std::slice::from_raw_parts(pixels.cast::<u8>(), size).to_vec())
            })();
            if !bmp.is_null() {
                DeleteObject(bmp);
            }
            DeleteDC(dest);
            ReleaseDC(h, src);
            result?
        };
        Ok(bgra)
    }
}
fn blank(bgra: &[u8]) -> bool {
    bgra.as_chunks::<4>().0.iter().all(|p| p[..3] == bgra[..3])
}
fn inspect(h: HWND) -> Result<(u32, Bounds)> {
    let mut r = RECT::default();
    let mut p = POINT::default();
    let mut pid = 0;
    unsafe {
        ensure!(
            GetWindowThreadProcessId(h, &mut pid) != 0
                && h != GetDesktopWindow()
                && h != GetShellWindow()
                && IsWindowVisible(h) != 0
                && IsIconic(h) == 0
                && (pid == std::process::id() || GetForegroundWindow() == h),
            "Choose a visible foreground app"
        );
        ensure!(
            GetClientRect(h, &mut r) != 0 && ClientToScreen(h, &mut p) != 0,
            "Cannot read client geometry"
        );
    }
    Ok((
        pid,
        Bounds {
            x: p.x,
            y: p.y,
            w: r.right,
            h: r.bottom,
        },
    ))
}
