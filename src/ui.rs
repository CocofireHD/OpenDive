//! Native Win32 UI. Messages about work are posted to the outer loop, so
//! synchronous notifications from child controls never re-enter session state.
#[path = "sketch.rs"]
mod sketch;
use crate::hotkeys::Binding;
use crate::model::PROVIDERS;
use anyhow::{Result, ensure};
use std::{
    ptr::{null, null_mut},
    sync::OnceLock,
};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{ReleaseCapture, SetFocus};
use windows_sys::{
    Win32::{
        Foundation::*,
        Graphics::{Dwm::*, Gdi::*},
        System::LibraryLoader::GetModuleHandleW,
        UI::{Controls::*, HiDpi::*, WindowsAndMessaging::*},
    },
    core::w,
};

pub const FORGET: usize = 72;
pub const CONTROL: u32 = WM_APP + 1;
pub const ARM: usize = 202;
pub const FOLLOW: usize = 203;
pub const PICK: u32 = WM_APP + 3;
pub const EDIT: usize = 101;
const MODEL: usize = 102;
const STATUS: usize = 103;
const SECRET: usize = 104;
const URL: usize = 105;
pub const PROVIDER: usize = 204;
pub const FORMAT: usize = 205;
pub const GUIDE: usize = 210;
pub const ACT: usize = 211;
pub const VOICE: usize = 212;
const TARGET: usize = 215;
const KEY_HINT: usize = 219;
const MINIMIZE: usize = 213;
const CLOSE: usize = 214;
pub const SETTINGS: usize = 216;
pub const REPLIES: usize = 217;
pub const ASR: usize = 220;
pub const ENGINE: usize = 221;
pub const SEARCH: usize = 222;
pub const LOAD_GGUF: usize = 223;
pub const AUTO: usize = 218;
const W: i32 = 552;
const H: i32 = 188;
const COMPACT: i32 = 60;
const LIVE_W: i32 = 444;
const BG: u32 = 0x201610;
const FIELD: u32 = 0x32251c;
const INK: u32 = 0xfff9f4;
const MUTE: u32 = 0xd3c0ae;
const MINT: u32 = 0xffde71;
const DIM: u32 = 0x4c3a2a;
const ACCENT: u32 = 0xffd26b;
const MID: u32 = DT_SINGLELINE | DT_VCENTER | DT_END_ELLIPSIS;

fn choose_file(owner: HWND) -> Result<Option<std::path::PathBuf>> {
    use std::os::windows::ffi::OsStringExt;
    use windows_sys::Win32::UI::Controls::Dialogs::*;
    crate::full_asr::runtime()?;
    let mut file = vec![0u16; 32768];
    let filter = wide("Local GGUF models\0*.gguf\0");
    let mut dialog = OPENFILENAMEW {
        lStructSize: std::mem::size_of::<OPENFILENAMEW>() as u32,
        hwndOwner: owner,
        lpstrFilter: filter.as_ptr(),
        lpstrTitle: w!("Load a local text model for this session"),
        lpstrFile: file.as_mut_ptr(),
        nMaxFile: file.len() as u32,
        Flags: OFN_EXPLORER
            | OFN_FILEMUSTEXIST
            | OFN_PATHMUSTEXIST
            | OFN_NOCHANGEDIR
            | OFN_HIDEREADONLY
            | OFN_DONTADDTORECENT
            | OFN_NONETWORKBUTTON,
        ..Default::default()
    };
    // SAFETY: all pointers are backed by live UTF-16 buffers during the modal call.
    if unsafe { GetOpenFileNameW(&mut dialog) } == 0 {
        let code = unsafe { CommDlgExtendedError() };
        ensure!(code == 0, "File picker failed ({code}).");
        return Ok(None);
    }
    let len = file.iter().position(|&x| x == 0).unwrap_or(file.len());
    let path = std::ffi::OsString::from_wide(&file[..len]);
    crate::privacy::selected_file(std::path::Path::new(&path)).map(Some)
}

fn has_key(choice: usize) -> bool {
    choice > 0 && (PROVIDERS[choice - 1].key().is_some() || choice == PROVIDERS.len())
}
fn extra(choice: usize, expanded: bool) -> i32 {
    if !expanded {
        0
    } else if choice == 0 {
        173
    } else if choice == PROVIDERS.len() {
        271
    } else {
        204
    }
}
fn px(n: i32) -> i32 {
    #[cfg(test)]
    if std::env::var("OPENDIVE_LAYOUT_SCALE").as_deref() == Ok("2") {
        return n * 2;
    }
    static DPI: OnceLock<i32> = OnceLock::new();
    let dpi = *DPI.get_or_init(|| unsafe { GetDpiForSystem() as i32 });
    (n * dpi + 48) / 96
}
pub fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain([0]).collect()
}
fn rect(x: i32, y: i32, w: i32, h: i32) -> RECT {
    RECT {
        left: px(x),
        top: px(y),
        right: px(x + w),
        bottom: px(y + h),
    }
}
fn text(hwnd: HWND) -> String {
    unsafe {
        let mut buf = vec![0; GetWindowTextLengthW(hwnd).clamp(0, 4096) as usize + 1];
        let n = GetWindowTextW(hwnd, buf.as_mut_ptr(), buf.len() as i32) as usize;
        String::from_utf16_lossy(&buf[..n])
    }
}
fn font(height: i32, weight: i32) -> HFONT {
    unsafe {
        CreateFontW(
            -px(height),
            0,
            0,
            0,
            weight,
            0,
            0,
            0,
            1,
            0,
            0,
            5,
            0,
            w!("Segoe UI"),
        )
    }
}
fn fill(dc: HDC, r: RECT, c: u32, round: i32) {
    unsafe {
        let old = SelectObject(dc, GetStockObject(DC_BRUSH));
        let pen = SelectObject(dc, GetStockObject(NULL_PEN));
        SetDCBrushColor(dc, c);
        RoundRect(
            dc,
            r.left,
            r.top,
            r.right + 1,
            r.bottom + 1,
            px(round),
            px(round),
        );
        SelectObject(dc, old);
        SelectObject(dc, pen);
    }
}
fn label(dc: HDC, mut r: RECT, s: &str, style: (i32, i32, u32), flags: u32) {
    unsafe {
        let f = font(style.0, style.1);
        let old = SelectObject(dc, f);
        SetBkMode(dc, TRANSPARENT as i32);
        SetTextColor(dc, style.2);
        DrawTextW(dc, wide(s).as_ptr(), -1, &mut r, flags | DT_NOPREFIX);
        SelectObject(dc, old);
        DeleteObject(f);
    }
}
fn icon(dc: HDC, r: RECT, glyph: &str, size: i32, color: u32) {
    unsafe {
        let font = CreateFontW(
            -px(size),
            0,
            0,
            0,
            400,
            0,
            0,
            0,
            1,
            0,
            0,
            5,
            0,
            w!("Segoe Fluent Icons"),
        );
        let old = SelectObject(dc, font);
        SetBkMode(dc, TRANSPARENT as i32);
        SetTextColor(dc, color);
        let mut r = r;
        DrawTextW(
            dc,
            wide(glyph).as_ptr(),
            -1,
            &mut r,
            DT_CENTER | DT_SINGLELINE | DT_VCENTER,
        );
        SelectObject(dc, old);
        DeleteObject(font);
    }
}
fn waves(dc: HDC, x: i32, y: i32, level: u8, live: bool) {
    for (i, h) in [7, 15, 22, 12, 18, 9].into_iter().enumerate() {
        let n = if live {
            h * (8 + level as i32) / 48 + 4
        } else {
            h
        };
        let n = n.min(39);
        fill(
            dc,
            rect(x + i as i32 * 5, y - n / 2, 3, n),
            if i < 3 { ACCENT } else { 0xff985b },
            3,
        );
    }
}
fn draw_panel(h: HWND, dc: HDC) {
    let state = unsafe { GetWindowLongPtrW(h, GWLP_USERDATA) } as usize;
    let choice = state & 255;
    let expanded = state & 512 != 0;
    let offset = extra(choice, expanded);
    let muted = (13, 400, MUTE);
    fill(dc, rect(0, 0, W, H + offset), BG, 0);
    if !expanded {
        fill(dc, rect(0, 0, W, COMPACT), FIELD, COMPACT);
        return;
    }
    // The window class owns the process-lifetime icon. Fall back on the waveform.
    let mark = unsafe { GetClassLongPtrW(h, GCLP_HICON) } as HICON;
    if mark.is_null() {
        waves(dc, 21, 26, 0, false);
    } else {
        unsafe {
            DrawIconEx(
                dc,
                px(16),
                px(6),
                mark,
                px(40),
                px(40),
                0,
                null_mut(),
                DI_NORMAL,
            );
        }
    }
    label(dc, rect(59, 8, 105, 34), "OpenDive", (19, 650, INK), MID);
    if state & (8192 | 65536) != 0 && state & 1024 == 0 {
        label(
            dc,
            rect(174, 11, 220, 29),
            if state & 65536 != 0 {
                "Voice    F8"
            } else if state & 16384 != 0 {
                "Voice   Ctrl + Alt + Shift + M"
            } else {
                "Voice   Ctrl + Alt + M"
            },
            muted,
            MID,
        );
    } else if state & 4096 != 0 && state & 1024 == 0 {
        label(
            dc,
            rect(174, 11, 205, 29),
            if state & 32768 != 0 {
                "Ctrl + Alt + Shift + D"
            } else {
                "Ctrl + Alt + D"
            },
            muted,
            MID,
        );
    }
    let focus = unsafe { windows_sys::Win32::UI::Input::KeyboardAndMouse::GetFocus() };
    let field = |id, x, y, w, height| {
        fill(
            dc,
            rect(x, y, w, height),
            if focus == unsafe { GetDlgItem(h, id as i32) } {
                ACCENT
            } else {
                DIM
            },
            18,
        );
        fill(dc, rect(x + 1, y + 1, w - 2, height - 2), FIELD, 16);
    };
    field(EDIT, 14, 52, W - 28, 62);
    if expanded {
        fill(dc, rect(20, 163, W - 40, 1), DIM, 0);
        if choice > 0 {
            let key = has_key(choice);
            let custom = choice == PROVIDERS.len();
            if custom {
                label(
                    dc,
                    rect(22, 213, 480, 22),
                    "Chat Completions base URL",
                    muted,
                    MID,
                );
                field(URL, 18, 240, 516, 37);
            }
            let y = if custom { 280 } else { 213 };
            label(dc, rect(22, y, 210, 22), "Model ID", muted, MID);
            field(MODEL, 18, y + 27, if key { 250 } else { 516 }, 37);
            if key {
                let configured = PROVIDERS[choice - 1]
                    .key()
                    .is_some_and(|k| std::env::var(k).is_ok_and(|s| !s.trim().is_empty()));
                label(
                    dc,
                    rect(287, y, 247, 22),
                    if configured {
                        "API key from environment"
                    } else if custom {
                        "API key (optional)"
                    } else {
                        "API key for this session"
                    },
                    muted,
                    MID,
                );
                field(SECRET, 282, y + 27, 252, 37);
            }
        } else {
            label(
                dc,
                rect(22, 172, 510, 24),
                "Try saying “Draw a circuit” and then “Open the switch”",
                (15, 600, ACCENT),
                MID,
            );
            if crate::privacy::active() {
                label(
                    dc,
                    rect(22, 203, 330, 38),
                    "Local text model   ·   llama.cpp",
                    (14, 500, MUTE),
                    MID,
                );
            } else {
                label(
                    dc,
                    rect(22, 200, 510, 21),
                    "Auto acts on clear commands. Guide only highlights targets.",
                    muted,
                    MID,
                );
                label(
                    dc,
                    rect(22, 223, 510, 21),
                    "Press Esc to stop and clear your session.",
                    muted,
                    MID,
                );
            }
        }
    }
}

fn draw_button(d: &DRAWITEMSTRUCT, state: usize) {
    let dc = d.hDC;
    let id = d.CtlID as usize;
    let mut r = d.rcItem;
    let control = matches!(id, ARM | VOICE | SEARCH);
    let top = matches!(id, SETTINGS | CLOSE | MINIMIZE);
    let base = if control || state & 512 == 0 {
        FIELD
    } else {
        BG
    };
    fill(dc, r, base, 0);
    let down = d.itemState & ODS_SELECTED != 0;
    let focused = d.itemState & ODS_FOCUS != 0;
    let bg = if down {
        DIM
    } else if id == VOICE && state & 512 == 0 {
        FIELD
    } else if id == VOICE {
        MINT
    } else if id == ARM {
        0x64452b
    } else if id == SETTINGS && state & 512 != 0 {
        FIELD
    } else if top || matches!(id, PROVIDER | ACT | ENGINE) {
        base
    } else {
        FIELD
    };
    let fg = if bg == MINT {
        BG
    } else if control || matches!(id, PROVIDER | ACT | ENGINE) {
        INK
    } else {
        MUTE
    };
    let round = if control { 40 } else { 12 };
    if focused {
        fill(dc, r, ACCENT, round);
        unsafe {
            InflateRect(&mut r, -px(2), -px(2));
        }
    }
    fill(dc, r, bg, round);
    if id == LOAD_GGUF {
        label(dc, r, "Load GGUF file…", (14, 600, ACCENT), MID | DT_CENTER);
    } else if top || control {
        let glyph = match id {
            MINIMIZE => "\u{e921}",
            CLOSE => "\u{e8bb}",
            SETTINGS => "\u{e713}",
            SEARCH => "\u{e721}",
            VOICE => "\u{e720}",
            _ => "\u{e74a}",
        };
        icon(
            dc,
            r,
            glyph,
            if control {
                19
            } else if id == SETTINGS {
                17
            } else {
                13
            },
            fg,
        );
    } else {
        let name = text(d.hwndItem);
        if matches!(id, PROVIDER | ACT | ENGINE) {
            icon(
                dc,
                rect(2, 0, 22, 34),
                if id == ENGINE {
                    "\u{e12b}"
                } else if id == PROVIDER {
                    if state & 255 <= 2 {
                        "\u{e7f8}"
                    } else {
                        "\u{e753}"
                    }
                } else if state & 256 != 0 {
                    "\u{e7c9}"
                } else {
                    "\u{e721}"
                },
                15,
                MUTE,
            );
            r.left += px(29);
        } else {
            r.left += px(12);
        }
        icon(
            dc,
            RECT {
                left: r.right - px(26),
                ..r
            },
            "\u{e70d}",
            10,
            MUTE,
        );
        r.right -= px(24);
        label(dc, r, &name, (14, 500, fg), MID);
    }
}

unsafe extern "system" fn input_proc(
    h: HWND,
    msg: u32,
    wp: usize,
    lp: isize,
    _id: usize,
    _data: usize,
) -> isize {
    unsafe {
        let result = windows_sys::Win32::UI::Shell::DefSubclassProc(h, msg, wp, lp);
        if matches!(msg, WM_PAINT | WM_PRINTCLIENT) && GetWindowTextLengthW(h) == 0 {
            let own = msg == WM_PAINT && wp == 0;
            let dc = if own { GetDC(h) } else { wp as HDC };
            if !dc.is_null() {
                let mut r = RECT::default();
                GetClientRect(h, &mut r);
                r.left += px(3);
                label(
                    dc,
                    r,
                    if crate::privacy::active() {
                        "Ask OpenDive   ·   Private"
                    } else {
                        "Ask OpenDive   ·   Connected"
                    },
                    (17, 400, MUTE),
                    MID,
                );
                if own {
                    ReleaseDC(h, dc);
                }
            }
        }
        result
    }
}
unsafe extern "system" fn panel_proc(h: HWND, msg: u32, wp: usize, lp: isize) -> isize {
    unsafe {
        match msg {
            WM_PAINT => {
                let mut ps = PAINTSTRUCT::default();
                let dc = BeginPaint(h, &mut ps);
                draw_panel(h, dc);
                EndPaint(h, &ps);
                0
            }
            WM_ERASEBKGND => 1,
            WM_PRINTCLIENT => {
                draw_panel(h, wp as HDC);
                0
            }
            WM_LBUTTONDOWN if ((lp >> 16) as i16 as i32) < px(57) => {
                ReleaseCapture();
                SendMessageW(h, WM_NCLBUTTONDOWN, HTCAPTION as usize, 0)
            }
            WM_COMMAND => {
                let id = wp & 65535;
                let code = wp >> 16;
                if code == 0 {
                    match id {
                        CLOSE => {
                            PostMessageW(h, WM_CLOSE, 0, 0);
                        }
                        MINIMIZE => {
                            if crate::privacy::active() {
                                PostMessageW(h, WM_TIMER, FORGET, 0);
                            }
                            ShowWindow(h, SW_MINIMIZE);
                        }
                        _ => {
                            PostMessageW(h, CONTROL, id, 0);
                        }
                    }
                } else if matches!(id, EDIT | SECRET | MODEL | URL) {
                    if code == EN_SETFOCUS as usize || code == EN_KILLFOCUS as usize {
                        InvalidateRect(h, null(), 0);
                    }
                    if id == EDIT && code == EN_CHANGE as usize {
                        if crate::privacy::active() && GetWindowTextLengthW(lp as HWND) > 0 {
                            // Do not keep extending the previous answer while typing.
                            SetWindowTextW(GetDlgItem(h, STATUS as i32), w!(""));
                            SetTimer(h, FORGET, 60_000, None);
                        }
                        InvalidateRect(lp as HWND, null(), 1);
                    }
                    if id == URL && code == EN_CHANGE as usize {
                        SetWindowTextW(GetDlgItem(h, SECRET as i32), w!(""));
                    }
                }
                0
            }
            WM_CTLCOLORSTATIC | WM_CTLCOLOREDIT => {
                let dc = wp as HDC;
                let status = [STATUS as i32, TARGET as i32, KEY_HINT as i32]
                    .contains(&GetDlgCtrlID(lp as HWND));
                let bg = if status { BG } else { FIELD };
                SetTextColor(dc, if status { MUTE } else { INK });
                SetBkColor(dc, bg);
                SetDCBrushColor(dc, bg);
                GetStockObject(DC_BRUSH) as isize
            }
            WM_DRAWITEM => {
                let d = &*(lp as *const DRAWITEMSTRUCT);
                let state = GetWindowLongPtrW(h, GWLP_USERDATA) as usize;
                draw_button(d, state);
                1
            }
            WM_DESTROY => {
                PostQuitMessage(0);
                0
            }
            _ => DefWindowProcW(h, msg, wp, lp),
        }
    }
}

unsafe extern "system" fn overlay_proc(h: HWND, msg: u32, wp: usize, lp: isize) -> isize {
    unsafe {
        match msg {
            WM_TIMER if wp == 71 => {
                KillTimer(h, 71);
                ShowWindow(h, SW_HIDE);
                0
            }
            WM_MOUSEACTIVATE => MA_NOACTIVATE as isize,
            WM_NCHITTEST if GetWindowLongPtrW(h, GWLP_USERDATA) != 0 => HTCLIENT as isize,
            WM_NCHITTEST => HTTRANSPARENT as isize,
            WM_LBUTTONUP if GetWindowLongPtrW(h, GWLP_USERDATA) != 0 => {
                let x = lp as i16 as i32;
                let y = (lp >> 16) as i16 as i32;
                let mut client = RECT::default();
                GetClientRect(h, &mut client);
                if client.right == px(LIVE_W) {
                    if (px(7)..px(51)).contains(&y) && (px(350)..px(437)).contains(&x) {
                        PostMessageW(
                            GetWindowLongPtrW(h, GWLP_USERDATA) as HWND,
                            PICK,
                            if x < px(394) { 2 } else { 0 },
                            0,
                        );
                    }
                    return 0;
                }
                if (px(47)..px(88)).contains(&y)
                    && ((px(16)..px(426)).contains(&x) || (px(440)..px(584)).contains(&x))
                {
                    PostMessageW(
                        GetWindowLongPtrW(h, GWLP_USERDATA) as HWND,
                        PICK,
                        usize::from(x < px(426)),
                        0,
                    );
                }
                0
            }
            WM_PAINT | WM_PRINTCLIENT => {
                let mut ps = PAINTSTRUCT::default();
                let dc = if msg == WM_PAINT {
                    BeginPaint(h, &mut ps)
                } else {
                    wp as HDC
                };
                let mut r = RECT::default();
                GetClientRect(h, &mut r);
                fill(dc, r, 0, 0);
                if r.right == px(512)
                    && let Ok(mut drawing) =
                        serde_json::from_str::<crate::diagram::Diagram>(&text(h))
                {
                    drawing.circuit = match GetPropW(h, w!("Circuit")) as usize {
                        1 => Some(false),
                        2 => Some(true),
                        _ => None,
                    };
                    sketch::paint(dc, r, &drawing);
                } else if r.right == px(LIVE_W) {
                    let s = text(h);
                    let (head, body) = s.split_once('\n').unwrap_or((&s, ""));
                    let level = (GetPropW(h, w!("Level")) as usize).saturating_sub(1) as u8;
                    fill(dc, r, DIM, 54);
                    InflateRect(&mut r, -px(1), -px(1));
                    fill(dc, r, FIELD, 52);
                    waves(dc, 16, 29, level, true);
                    let height = r.bottom * 96 / GetDpiForSystem() as i32;
                    if height < 65 {
                        label(dc, rect(56, 7, 288, 44), body, (16, 450, INK), MID);
                    } else {
                        label(dc, rect(56, 9, 288, 20), head, (13, 500, MUTE), MID);
                        label(
                            dc,
                            rect(56, 32, 288, height - 37),
                            body,
                            (16, 450, INK),
                            DT_WORDBREAK | DT_END_ELLIPSIS | DT_EDITCONTROL,
                        );
                    }
                    icon(dc, rect(350, 9, 40, 40), "\u{e765}", 19, INK);
                    fill(dc, rect(396, 10, 38, 38), INK, 38);
                    fill(dc, rect(409, 23, 12, 12), BG, 4);
                } else if r.right == px(314) {
                    fill(dc, r, 0xf5f5f5, 28);
                    label(
                        dc,
                        rect(15, 10, 284, 50),
                        &text(h),
                        (17, 500, 0x151515),
                        DT_WORDBREAK | DT_END_ELLIPSIS | DT_EDITCONTROL,
                    );
                } else if r.right == px(104) {
                    for (inset, c) in [(1, BG), (3, ACCENT), (6, BG), (7, 0)] {
                        fill(
                            dc,
                            rect(inset, inset, 104 - 2 * inset, 54 - 2 * inset),
                            c,
                            44,
                        );
                    }
                    for i in 0..12 {
                        for x in [52 - i, 52 + i] {
                            fill(dc, rect(x - 2, 49 + i, 5, 5), BG, 5);
                        }
                    }
                    for i in 0..12 {
                        for x in [52 - i, 52 + i] {
                            fill(dc, rect(x - 1, 50 + i, 3, 3), ACCENT, 3);
                        }
                    }
                    fill(dc, rect(49, 52, 7, 23), BG, 7);
                    fill(dc, rect(51, 52, 3, 21), ACCENT, 3);
                } else {
                    fill(dc, r, BG, 28);
                    let s = text(h);
                    let (top, detail) = s.split_once('\n').unwrap_or((&s, ""));
                    label(
                        dc,
                        rect(18, 12, 564, 24),
                        top,
                        (15, 600, MINT),
                        MID | DT_CENTER,
                    );
                    if GetWindowLongPtrW(h, GWLP_USERDATA) != 0 {
                        for (x, w, t, bg, fg) in [
                            (16, 410, "Use this window", MINT, BG),
                            (440, 144, "Cancel", FIELD, INK),
                        ] {
                            let b = rect(x, 47, w, 41);
                            fill(dc, b, bg, 12);
                            label(
                                dc,
                                b,
                                t,
                                (16, 600, fg),
                                DT_CENTER | DT_VCENTER | DT_SINGLELINE,
                            );
                        }
                    } else {
                        label(
                            dc,
                            rect(16, 40, 568, 75),
                            detail,
                            (16, 500, INK),
                            DT_CENTER | DT_WORDBREAK | DT_EDITCONTROL | DT_END_ELLIPSIS,
                        );
                    }
                }
                if msg == WM_PAINT {
                    EndPaint(h, &ps);
                }
                0
            }
            _ => DefWindowProcW(h, msg, wp, lp),
        }
    }
}

pub struct Panel {
    pub main: HWND,
    bar: HWND,
    picker: HWND,
    drawing: HWND,
    ring: HWND,
    edit_font: HFONT,
    small_font: HFONT,
    pub choice: usize,
    pub follow: bool,
    pub speak: bool,
    pub nano: bool,
    pub mode: usize,
    pub text_only: bool,
    pub expanded: bool,
    pub shortcut: Binding,
    pub one_key: bool,
    pub research: crate::research::Mode,
    pub mic_shortcut: Binding,
    pub quick: Option<crate::target::Target>,
    pub embed: bool,
    private_weights: Option<std::path::PathBuf>,
    standby: Option<crate::privacy::Standby>,
    models: Vec<String>,
    keys: Vec<String>,
}
impl Panel {
    pub fn create() -> Result<Self> {
        Self::open(true)
    }
    pub fn overlay_only() -> Result<Self> {
        Self::open(false)
    }
    fn open(visible: bool) -> Result<Self> {
        unsafe {
            SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
            let module = GetModuleHandleW(null());
            let mut wc = WNDCLASSW {
                lpfnWndProc: Some(panel_proc),
                hInstance: module,
                hIcon: {
                    let bytes = include_bytes!("../site/opendive.png");
                    CreateIconFromResourceEx(
                        bytes.as_ptr(),
                        bytes.len() as u32,
                        1,
                        0x30000,
                        px(40),
                        px(40),
                        LR_DEFAULTCOLOR,
                    )
                },
                hCursor: LoadCursorW(null_mut(), IDC_ARROW),
                lpszClassName: w!("OpendivePanel"),
                ..Default::default()
            };
            ensure!(RegisterClassW(&wc) != 0, "Cannot register app");
            wc.lpfnWndProc = Some(overlay_proc);
            wc.lpszClassName = w!("OpendiveOverlay");
            ensure!(RegisterClassW(&wc) != 0, "Cannot register overlay");
            let style = WS_POPUP | WS_SYSMENU | WS_MINIMIZEBOX | WS_CLIPCHILDREN;
            let r = rect(0, 0, W, H);
            let main = CreateWindowExW(
                0,
                w!("OpendivePanel"),
                w!("OpenDive"),
                style,
                (GetSystemMetrics(SM_CXSCREEN) - px(W)) / 2,
                px(24),
                r.right - r.left,
                r.bottom - r.top,
                null_mut(),
                null_mut(),
                module,
                null(),
            );
            ensure!(!main.is_null(), "Cannot open Opendive");
            let dark = 1i32;
            DwmSetWindowAttribute(
                main,
                DWMWA_USE_IMMERSIVE_DARK_MODE as u32,
                (&dark as *const i32).cast(),
                4,
            );
            let corner = 2i32;
            DwmSetWindowAttribute(
                main,
                DWMWA_WINDOW_CORNER_PREFERENCE as u32,
                (&corner as *const i32).cast(),
                4,
            );
            let edit_font = font(18, 400);
            let small_font = font(14, 400);
            let child = |class, name: &str, id: usize, style: u32, r: RECT| {
                CreateWindowExW(
                    0,
                    class,
                    wide(name).as_ptr(),
                    WS_CHILD | WS_VISIBLE | style,
                    r.left,
                    r.top,
                    r.right - r.left,
                    r.bottom - r.top,
                    main,
                    id as _,
                    module,
                    null(),
                )
            };
            let button = |id, name: &str, r| {
                child(w!("BUTTON"), name, id, WS_TABSTOP | BS_OWNERDRAW as u32, r)
            };
            button(SETTINGS, "Settings", rect(416, 8, 36, 36));
            button(MINIMIZE, "Minimize", rect(458, 8, 36, 36));
            button(CLOSE, "Close", rect(500, 8, 36, 36));
            let edit = child(
                w!("EDIT"),
                "",
                EDIT,
                WS_TABSTOP | ES_AUTOHSCROLL as u32,
                rect(31, 71, 390, 26),
            );
            SendMessageW(edit, WM_SETFONT, edit_font as usize, 0);
            SendMessageW(edit, EM_SETLIMITTEXT, 500, 0);
            windows_sys::Win32::UI::Shell::SetWindowSubclass(edit, Some(input_proc), 1, 0);
            button(
                VOICE,
                if cfg!(feature = "desktop-test") {
                    "Start speech test"
                } else {
                    "Start listening"
                },
                rect(485, 62, 42, 42),
            );
            button(ARM, "Send command", rect(436, 62, 42, 42));
            button(PROVIDER, "Windows only", rect(18, 120, 174, 34));
            button(ACT, "Control", rect(386, 120, 148, 34));
            button(LOAD_GGUF, "Load GGUF file…", rect(0, 0, 1, 1));
            button(ENGINE, "", rect(0, 0, 1, 1));
            button(SEARCH, "Search the web", rect(0, 0, 1, 1));
            button(FORMAT, "", rect(0, 0, 1, 1));
            button(ASR, "", rect(0, 0, 1, 1));
            button(REPLIES, "", rect(0, 0, 1, 1));
            button(FOLLOW, "", rect(0, 0, 1, 1));
            for (id, len) in [(MODEL, 180), (URL, 512), (SECRET, 1024)] {
                let field = child(
                    w!("EDIT"),
                    "",
                    id,
                    WS_TABSTOP
                        | ES_AUTOHSCROLL as u32
                        | if id == SECRET { ES_PASSWORD as u32 } else { 0 },
                    rect(0, 0, 1, 1),
                );
                SendMessageW(field, WM_SETFONT, small_font as usize, 0);
                SendMessageW(field, EM_SETLIMITTEXT, len, 0);
            }
            let base = std::env::var("OPENDIVE_BASE_URL").unwrap_or_default();
            if !crate::privacy::active() && !base.is_empty() {
                SetWindowTextW(GetDlgItem(main, URL as i32), wide(&base).as_ptr());
            }

            let target = child(
                w!("STATIC"),
                "",
                TARGET,
                0x80 | 0x4000,
                rect(24, 284, 295, 23),
            );
            SendMessageW(target, WM_SETFONT, small_font as usize, 0);
            let hint = child(w!("STATIC"), "", KEY_HINT, 0x80, rect(0, 0, 1, 1));
            SendMessageW(hint, WM_SETFONT, small_font as usize, 0);
            let status = child(
                w!("STATIC"),
                "",
                STATUS,
                0x80, /* SS_NOPREFIX */
                rect(24, 326, 520, 39),
            );
            SendMessageW(status, WM_SETFONT, small_font as usize, 0);
            let overlay = |style| {
                CreateWindowExW(
                    WS_EX_LAYERED | style | WS_EX_NOACTIVATE | WS_EX_TOPMOST | WS_EX_TOOLWINDOW,
                    w!("OpendiveOverlay"),
                    w!(""),
                    WS_POPUP,
                    0,
                    0,
                    0,
                    0,
                    null_mut(),
                    null_mut(),
                    module,
                    null(),
                )
            };
            let bar = overlay(WS_EX_TRANSPARENT);
            let ring = overlay(WS_EX_TRANSPARENT);
            let drawing = overlay(WS_EX_TRANSPARENT);
            let picker = overlay(0);
            for hwnd in [bar, ring, picker, drawing] {
                ensure!(
                    !hwnd.is_null() && SetLayeredWindowAttributes(hwnd, 0, 255, LWA_COLORKEY) != 0,
                    "Cannot create overlay"
                );
            }
            SetWindowLongPtrW(picker, GWLP_USERDATA, main as isize);
            let mut p = Self {
                main,
                bar,
                picker,
                ring,
                drawing,
                edit_font,
                small_font,
                choice: 0,
                follow: false,
                mode: AUTO,
                speak: crate::reply::enabled(),
                nano: crate::transcribe::enabled(),
                text_only: true,
                expanded: false,
                shortcut: Binding::Denied,
                one_key: false,
                research: crate::research::Mode::load(),
                mic_shortcut: Binding::Denied,
                quick: None,
                embed: false,
                private_weights: if crate::privacy::active() && !cfg!(feature = "desktop-test") {
                    crate::privacy::weights()?
                } else {
                    None
                },
                standby: None,
                models: PROVIDERS
                    .map(|p| {
                        if p == crate::model::Provider::Custom && !crate::privacy::active() {
                            std::env::var("OPENDIVE_MODEL").unwrap_or_default()
                        } else {
                            p.default_model().to_owned()
                        }
                    })
                    .to_vec(),
                keys: vec![String::new(); PROVIDERS.len()],
            };
            p.standby = p.private_weights.clone().map(crate::privacy::Standby::new);
            p.choose(0);
            if crate::privacy::active() {
                SetWindowTextW(main, w!("OpenDive · Private"));
            }
            if visible {
                ShowWindow(main, SW_SHOW);
                UpdateWindow(main);
                SetFocus(edit);
            }
            Ok(p)
        }
    }
    pub fn field(&self, id: usize) -> HWND {
        unsafe { GetDlgItem(self.main, id as i32) }
    }
    pub fn preload(&self) {
        if let Some(source) = &self.standby {
            source.preload();
        }
    }
    pub fn windows_only(&mut self) {
        self.standby = None;
        self.choose(0);
    }

    pub fn is_empty(&self) -> bool {
        [
            self.field(EDIT),
            self.field(TARGET),
            self.field(STATUS),
            self.bar,
            self.picker,
            self.drawing,
        ]
        .iter()
        .all(|hwnd| text(*hwnd).is_empty())
    }

    pub fn forget(&self) {
        unsafe {
            KillTimer(self.main, FORGET);
            self.clear();
            for hwnd in [
                self.field(EDIT),
                self.field(TARGET),
                self.bar,
                self.picker,
                self.drawing,
            ] {
                SetWindowTextW(hwnd, w!(""));
            }
            SendMessageW(self.field(EDIT), EM_EMPTYUNDOBUFFER, 0, 0);
            self.status("");
        }
    }

    pub fn instruction(&self) -> String {
        text(self.field(EDIT)).trim().to_string()
    }
    pub fn model(&self) -> String {
        text(self.field(MODEL)).trim().to_string()
    }
    pub fn status(&self, s: &str) {
        unsafe {
            let compact = !self.expanded;
            let response = compact && !s.is_empty();
            let extended = s.chars().count() > 68;
            let off = extra(self.choice, self.expanded);
            let extra_height = if s.contains('\n') {
                let lines = s
                    .lines()
                    .map(|line| line.chars().count().div_ceil(65).max(1))
                    .sum::<usize>();
                21 * lines.saturating_sub(1).min(5) as i32
            } else if s.chars().count() > 128 {
                44
            } else if extended {
                21
            } else {
                0
            };
            SetWindowPos(
                self.field(STATUS),
                null_mut(),
                px(22),
                px(if compact { COMPACT + 3 } else { 158 + off }),
                px(W - 44),
                px(25 + extra_height),
                SWP_NOZORDER | SWP_NOACTIVATE,
            );
            SetWindowPos(
                self.main,
                null_mut(),
                0,
                0,
                px(W),
                px(if compact {
                    COMPACT + if response { 36 + extra_height } else { 0 }
                } else {
                    H + off + extra_height
                }),
                SWP_NOZORDER | SWP_NOACTIVATE | SWP_NOMOVE,
            );

            SetWindowTextW(self.field(STATUS), wide(s).as_ptr());
            ShowWindow(
                self.field(STATUS),
                if response || !compact {
                    SW_SHOWNOACTIVATE
                } else {
                    SW_HIDE
                },
            );
            if compact {
                let height = COMPACT + if response { 36 + extra_height } else { 0 };
                let radius = if response { 32 } else { COMPACT };
                let region =
                    CreateRoundRectRgn(0, 0, px(W) + 1, px(height) + 1, px(radius), px(radius));
                SetWindowRgn(self.main, region, 1);
            } else {
                SetWindowRgn(self.main, null_mut(), 1);
            }
        }
    }
    pub fn select_local(&mut self, name: String) {
        self.models[0] = name;
        self.follow = true;
        self.choose(1);
        self.expanded = false;
        self.refresh();
    }
    pub fn choose(&mut self, choice: usize) {
        unsafe {
            if self.choice > 0 {
                self.models[self.choice - 1] = self.model();
                self.keys[self.choice - 1] = text(self.field(SECRET));
            }
            self.embed = false;
            self.choice = choice;
            self.expanded = choice > 0;
            if choice > 0 {
                SetWindowTextW(self.field(MODEL), wide(&self.models[choice - 1]).as_ptr());
                SetWindowTextW(self.field(SECRET), wide(&self.keys[choice - 1]).as_ptr());
            } else {
                SetWindowTextW(self.field(SECRET), w!(""));
            }
            self.refresh();
            SetFocus(self.field(EDIT));
        }
    }
    pub fn selected_model(&self) -> Result<Option<crate::model::Model>> {
        if crate::privacy::active() {
            ensure!(
                self.choice == 0 && !self.embed && self.text_only,
                "Private mode requires local text processing."
            );
            return Ok(self.standby.clone().map(crate::model::Model::private));
        }
        if self.choice == 0 {
            return Ok(None);
        }
        let provider = PROVIDERS[self.choice - 1];
        let mut secret = text(self.field(SECRET));
        let url = text(self.field(URL));
        if provider == crate::model::Provider::Custom
            && secret.is_empty()
            && std::env::var("OPENDIVE_BASE_URL").is_ok_and(|base| base == url)
        {
            secret = std::env::var("OPENDIVE_API_KEY").unwrap_or_default();
        }
        crate::model::Model::configured(provider, self.model(), &url, &secret).map(Some)
    }
    fn menu(&self, id: usize, items: &[&str], current: usize) -> Option<usize> {
        unsafe {
            let menu = CreatePopupMenu();
            if menu.is_null() {
                return None;
            }
            for (i, s) in items.iter().enumerate() {
                AppendMenuW(
                    menu,
                    if current == i { MF_CHECKED } else { MF_STRING },
                    i + 1,
                    wide(s).as_ptr(),
                );
            }
            let mut r = RECT::default();
            GetWindowRect(self.field(id), &mut r);
            let selected = TrackPopupMenu(
                menu,
                TPM_RETURNCMD | TPM_NONOTIFY,
                r.left,
                r.bottom,
                0,
                self.main,
                null(),
            );
            DestroyMenu(menu);
            (selected > 0).then(|| selected as usize - 1)
        }
    }
    fn local_name(&self) -> String {
        match self
            .private_weights
            .as_ref()
            .and_then(|p| p.file_name())
            .and_then(|n| n.to_str())
        {
            Some(name)
                if name.starts_with("sha256-")
                    && std::env::var_os("OPENDIVE_GGUF").is_none()
                    && name.len() == 71 =>
            {
                "Qwen3.5 · 2B".into()
            }
            Some(name) => name.into(),
            None => "llama.cpp".into(),
        }
    }

    pub fn options(&mut self, id: usize) {
        match id {
            SETTINGS => self.expanded = !self.expanded,
            ENGINE if crate::privacy::active() => {
                self.status("Start with --connected to use online providers or search.");
                return;
            }
            LOAD_GGUF | PROVIDER if crate::privacy::active() => {
                let mut entries = vec!["Windows only", "Load GGUF file…"];
                let model = self.local_name();
                if self.private_weights.is_some() {
                    entries.push(&model);
                }
                let current = if self.standby.is_some() { 2 } else { 0 };
                let selected = if id == LOAD_GGUF {
                    Some(1)
                } else {
                    self.menu(id, &entries, current)
                };
                match selected {
                    Some(0) => self.standby = None,
                    Some(1) => match choose_file(self.main) {
                        Ok(Some(file)) => {
                            self.private_weights = Some(file.clone());
                            self.standby = Some(crate::privacy::Standby::new(file));
                            self.preload();
                        }
                        Ok(None) => return,
                        Err(err) => {
                            self.status(&format!("{err:#}"));
                            return;
                        }
                    },
                    Some(2) if self.standby.is_none() => {
                        self.standby = self
                            .private_weights
                            .clone()
                            .map(crate::privacy::Standby::new);
                        self.preload();
                    }
                    _ => return,
                }
            }
            FORMAT if crate::privacy::active() => return,
            ENGINE => {
                if crate::research::Mode::offline() {
                    self.status("OPENDIVE_OFFLINE=1 disables web search.");
                    return;
                }
                let modes = crate::research::Mode::ALL;
                let selected = modes
                    .iter()
                    .position(|v| *v == self.research)
                    .unwrap_or_default();
                if let Some(i) = self.menu(ENGINE, &modes.map(|e| e.label()), selected) {
                    self.research = modes[i];
                    self.refresh();
                    if self.research.save().is_err() {
                        self.status("Changed for this session only.");
                    } else {
                        self.status(match self.research {
                            crate::research::Mode::Auto => {
                                "Look up questions on DuckDuckGo and reply in text."
                            }
                            crate::research::Mode::Explicit => {
                                "Use the search icon to look up a question."
                            }
                            crate::research::Mode::Off => {
                                "Background search is off. You can still open websites."
                            }
                        });
                    }
                    return;
                }
            }
            ASR => {
                if let Some(i) = self.menu(
                    ASR,
                    &[
                        "Vosk · Live",
                        "Cohere Transcribe 2 Nano",
                        "Cohere 2B · GPU (Vulkan)",
                        "Cohere 2B · CPU",
                    ],
                    crate::transcribe::mode(),
                ) {
                    if (i == 1 && !crate::transcribe::installed())
                        || (i >= 2 && !crate::transcribe::full_installed())
                    {
                        self.status(if i >= 2 {
                            "Run Get-TranscribeFull.ps1 in the OpenDive folder."
                        } else {
                            "Run Get-Transcribe.ps1 in the OpenDive folder."
                        });
                        return;
                    }
                    self.nano = i != 0;
                    if crate::transcribe::save(i).is_err() {
                        self.refresh();
                        self.status("Speech recognition changed for this session only.");
                        return;
                    }
                }
            }
            REPLIES => {
                if let Some(i) = self.menu(
                    REPLIES,
                    &["Text only", "Text and voice"],
                    usize::from(self.speak),
                ) {
                    self.speak = i == 1;
                    if crate::reply::save(self.speak).is_err() {
                        self.refresh();
                        self.status("Voice replies changed for this session only.");
                        return;
                    }
                }
            }
            ACT => {
                if let Some(i) = self.menu(ACT, &["Guide", "Auto"], usize::from(self.mode == AUTO))
                {
                    self.mode = [GUIDE, AUTO][i];
                    if i != 0 {
                        self.embed = false;
                    }
                }
            }
            GUIDE => self.mode = GUIDE,
            PROVIDER => {
                let mut list = vec!["Windows only"];
                list.extend(PROVIDERS.iter().map(|p| {
                    if *p == crate::model::Provider::Local {
                        "Local API / LM Studio"
                    } else {
                        p.label()
                    }
                }));
                if self.mode == GUIDE {
                    list.push("Ollama + OCR");
                }
                if let Some(i) = self.menu(
                    id,
                    &list,
                    if self.embed {
                        PROVIDERS.len() + 1
                    } else {
                        self.choice
                    },
                ) {
                    if i > PROVIDERS.len() {
                        self.choose(0);
                        self.embed = true;
                    } else {
                        self.choose(i);
                    }
                }
            }
            FORMAT => {
                if let Some(i) = self.menu(
                    id,
                    &["Screen text (OCR)", "Window image"],
                    usize::from(!self.text_only),
                ) {
                    self.text_only = i == 0;
                }
            }
            FOLLOW => {
                if let Some(i) =
                    self.menu(id, &["One step", "Up to 6 steps"], usize::from(self.follow))
                {
                    self.follow = i == 1;
                }
            }
            _ => return,
        }
        self.refresh();
        unsafe {
            SetFocus(self.field(EDIT));
        }
    }
    pub fn refresh(&self) {
        let offset = extra(self.choice, self.expanded);
        let active = self.expanded && self.choice > 0;
        let multi = self.mode != GUIDE && active;
        let key = has_key(self.choice);
        let custom = self.choice == PROVIDERS.len();
        unsafe {
            let state = self.choice
                + 256 * usize::from(self.mode != GUIDE)
                + 512 * usize::from(self.expanded)
                + 1024 * usize::from(self.quick.is_some())
                + 4096 * usize::from(self.shortcut.available())
                + 65536 * usize::from(self.one_key)
                + 8192 * usize::from(self.mic_shortcut.available())
                + 16384 * usize::from(self.mic_shortcut == Binding::Alternate)
                + 32768 * usize::from(self.shortcut == Binding::Alternate);
            SetWindowLongPtrW(self.main, GWLP_USERDATA, state as isize);
            let set = |id, s: &str| {
                SetWindowTextW(self.field(id), wide(s).as_ptr());
            };
            let local_name = self.local_name();
            set(
                PROVIDER,
                if self.standby.is_some() {
                    &local_name
                } else if self.embed {
                    "Ollama + OCR"
                } else if self.choice == 0 {
                    "Windows only"
                } else {
                    PROVIDERS[self.choice - 1].label()
                },
            );
            if crate::privacy::active() {
                set(ENGINE, "Private · Web off");
            } else {
                set(ENGINE, &format!("Web · {}", self.research.label()));
            }
            set(ACT, if self.mode == AUTO { "Auto" } else { "Guide" });
            set(
                ASR,
                if crate::transcribe::mode() == 3 {
                    "Cohere 2B · CPU"
                } else if crate::transcribe::mode() == 2 {
                    "Cohere 2B · GPU"
                } else if self.nano {
                    "Cohere Transcribe 2 Nano"
                } else {
                    "Speech    ·    Vosk"
                },
            );
            set(
                REPLIES,
                if self.speak {
                    "Replies    ·    Text and voice"
                } else {
                    "Replies    ·    Text only"
                },
            );
            set(
                FORMAT,
                if self.text_only {
                    "Screen text (OCR)"
                } else {
                    "Window image"
                },
            );
            set(
                FOLLOW,
                if self.follow {
                    "Up to 6 steps"
                } else {
                    "One step"
                },
            );
            if let Some(t) = self.quick {
                set(TARGET, &text(t.hwnd as HWND));
            } else {
                set(TARGET, "");
            }
            let place = |id, x, y, w, h, visible| {
                let r = rect(x, y, w, h);
                SetWindowPos(
                    self.field(id),
                    null_mut(),
                    r.left,
                    r.top,
                    r.right - r.left,
                    r.bottom - r.top,
                    SWP_NOZORDER
                        | SWP_NOACTIVATE
                        | if visible {
                            SWP_SHOWWINDOW
                        } else {
                            SWP_HIDEWINDOW
                        },
                );
            };
            let full = self.expanded;
            place(TARGET, 157, 17, 245, 21, full && self.quick.is_some());
            place(PROVIDER, 18, 120, 174, 34, full);
            place(ENGINE, 199, 120, 181, 34, full);
            place(ACT, 386, 120, 148, 34, full);
            place(MINIMIZE, 458, 8, 36, 36, full);
            if full {
                place(EDIT, 31, 71, 346, 26, true);
                place(SEARCH, 390, 63, 40, 40, !crate::privacy::active());
                place(SETTINGS, 416, 8, 36, 36, true);
                place(CLOSE, 500, 8, 36, 36, true);
                place(ARM, 436, 62, 42, 42, true);
                place(VOICE, 485, 62, 42, 42, true);
            } else {
                place(EDIT, 23, 18, 295, 26, true);
                place(SEARCH, 328, 10, 40, 40, !crate::privacy::active());
                place(SETTINGS, 371, 12, 36, 36, true);
                place(VOICE, 411, 10, 40, 40, true);
                place(ARM, 456, 10, 40, 40, true);
                place(CLOSE, 499, 12, 36, 36, true);
            }
            place(FORMAT, 18, 174, if multi { 250 } else { 516 }, 35, active);
            place(FOLLOW, 282, 174, 252, 35, multi);
            let y = if custom { 314 } else { 247 };
            place(MODEL, 30, y, if key { 226 } else { 490 }, 23, active);
            place(SECRET, 294, y, 228, 23, key && active);
            place(URL, 30, 247, 490, 23, custom && active);
            place(
                LOAD_GGUF,
                354,
                203,
                180,
                37,
                full && crate::privacy::active(),
            );
            place(ASR, 18, 82 + offset, 246, 35, self.expanded);
            place(REPLIES, 272, 82 + offset, 262, 35, self.expanded);
            set(
                KEY_HINT,
                &format!(
                    "Voice   {}      ·      Panel   {}",
                    if self.one_key {
                        format!("F8  /  {}", self.mic_shortcut.caption('M'))
                    } else {
                        self.mic_shortcut.caption('M')
                    },
                    self.shortcut.caption('D')
                ),
            );
            place(KEY_HINT, 22, 128 + offset, 512, 24, self.expanded);
            place(STATUS, 22, 158 + offset, W - 44, 25, true);
            let mut work = MONITORINFO {
                cbSize: std::mem::size_of::<MONITORINFO>() as u32,
                ..Default::default()
            };
            GetMonitorInfoW(
                MonitorFromWindow(self.main, MONITOR_DEFAULTTONEAREST),
                &mut work,
            );
            let mut r = RECT::default();
            GetWindowRect(self.main, &mut r);
            let y = r
                .top
                .min(work.rcWork.bottom - px(H + offset))
                .max(work.rcWork.top);
            SetWindowPos(
                self.main,
                null_mut(),
                r.left,
                y,
                px(W),
                px(H + offset),
                SWP_NOZORDER | SWP_NOACTIVATE,
            );
            let hint = if cfg!(feature = "desktop-test") {
                "Test audio · Notepad → hallo welt → Calculator"
            } else if crate::privacy::active() {
                "Private   /   Session in memory only. Esc clears it."
            } else if self.embed {
                "Local text search with Ollama"
            } else if self.choice == 1 && self.text_only {
                "Ollama receives window text. Audio stays on this PC."
            } else if self.choice > 0 && self.text_only {
                "Provider receives your request and window text. Audio stays local."
            } else if self.choice > 0 {
                "Provider receives your request and window image. Audio stays local."
            } else if self.mode == AUTO {
                "Control apps by voice. Say “Stop” to end the session."
            } else {
                "Guide highlights targets and answers questions without taking actions."
            };
            self.status(if self.expanded { hint } else { "" });
            RedrawWindow(
                self.main,
                null(),
                null_mut(),
                RDW_INVALIDATE | RDW_ALLCHILDREN,
            );
        }
    }

    pub fn summon(&self) {
        self.clear();
        unsafe {
            ShowWindow(self.main, SW_RESTORE);
            SetForegroundWindow(self.main);
            SetFocus(self.field(EDIT));
            SendMessageW(self.field(EDIT), EM_SETSEL, 0, -1);
        }
    }

    pub fn hide(&self) {
        unsafe {
            ShowWindow(self.main, SW_HIDE);
        }
    }
    pub fn show(&self, s: &str) {
        self.clear();
        self.status(s);
        unsafe {
            ShowWindow(self.main, SW_SHOWNOACTIVATE);
        }
    }
    pub fn hide_drawing(&self) {
        unsafe {
            KillTimer(self.drawing, 71);
            ShowWindow(self.drawing, SW_HIDE);
        }
    }
    pub fn draw(&self, d: &crate::diagram::Diagram) {
        unsafe {
            let mut info = MONITORINFO {
                cbSize: std::mem::size_of::<MONITORINFO>() as u32,
                ..Default::default()
            };
            GetMonitorInfoW(
                MonitorFromWindow(GetForegroundWindow(), MONITOR_DEFAULTTOPRIMARY),
                &mut info,
            );
            let work = info.rcWork;
            let x = (work.left + work.right - px(512)) / 2;
            let y = (work.top + work.bottom - px(328)) / 2;
            SetWindowTextW(
                self.drawing,
                wide(&serde_json::to_string(d).unwrap_or_default()).as_ptr(),
            );
            RemovePropW(self.drawing, w!("Circuit"));
            if let Some(on) = d.circuit {
                SetPropW(self.drawing, w!("Circuit"), (1 + usize::from(on)) as _);
            }
            SetWindowPos(
                self.drawing,
                HWND_TOPMOST,
                x,
                y,
                px(512),
                px(328),
                SWP_NOACTIVATE | SWP_SHOWWINDOW,
            );
            InvalidateRect(self.drawing, null(), 0);
            UpdateWindow(self.drawing);
            SetTimer(self.drawing, 71, 60000, None);
        }
    }
    pub fn clear(&self) {
        self.hide_drawing();
        unsafe {
            ShowWindow(self.picker, SW_HIDE);
            ShowWindow(self.ring, SW_HIDE);
            ShowWindow(self.bar, SW_HIDE);
        }
    }
    pub fn pick(&self, message: &str) -> Result<()> {
        unsafe {
            SetWindowTextW(self.picker, wide(message).as_ptr());
            ensure!(
                SetWindowPos(
                    self.picker,
                    HWND_TOPMOST,
                    (GetSystemMetrics(SM_CXSCREEN) - px(600)) / 2,
                    px(14),
                    px(600),
                    px(100),
                    SWP_NOACTIVATE | SWP_SHOWWINDOW
                ) != 0,
                "Could not show window selection"
            );
            InvalidateRect(self.picker, null(), 0);
            UpdateWindow(self.picker);
        }
        Ok(())
    }
    pub fn live(&self, head: &str, body: &str, p: Option<(i32, i32)>) {
        unsafe {
            let mut info = MONITORINFO {
                cbSize: std::mem::size_of::<MONITORINFO>() as u32,
                ..Default::default()
            };
            GetMonitorInfoW(
                MonitorFromWindow(GetForegroundWindow(), MONITOR_DEFAULTTOPRIMARY),
                &mut info,
            );
            let work = info.rcWork;
            let x = (work.left + work.right - px(LIVE_W)) / 2;
            let caption = body;
            let marking = p.is_some() && head.starts_with("Highlighted");
            let body = if marking {
                "Highlighted · Click to hide"
            } else {
                body
            };
            let height = match body.chars().count() {
                _ if body.contains('\n') => 195,
                0..=33 if head == "Listening" || marking => 58,
                0..=57 => 88,
                58..=110 => 124,
                111..=164 => 164,
                _ => 207,
            };
            let y = if p.is_some_and(|(_, y)| y < work.top + px(height + 26)) {
                work.bottom - px(height + 17)
            } else {
                work.top + px(14)
            };
            SetWindowTextW(self.picker, wide(&format!("{head}\n{body}")).as_ptr());
            SetWindowPos(
                self.picker,
                HWND_TOPMOST,
                x,
                y,
                px(LIVE_W),
                px(height),
                SWP_NOACTIVATE | SWP_SHOWWINDOW,
            );
            InvalidateRect(self.picker, null(), 0);
            UpdateWindow(self.picker);
            if let Some((cx, cy)) = p.filter(|_| marking) {
                let left = if cx + px(400) < work.right {
                    cx + px(67)
                } else {
                    cx - px(381)
                };
                let top = if cy - px(85) > work.top {
                    cy - px(85)
                } else {
                    cy + px(42)
                };
                SetWindowTextW(self.bar, wide(caption).as_ptr());
                SetWindowPos(
                    self.bar,
                    HWND_TOPMOST,
                    left,
                    top,
                    px(314),
                    px(68),
                    SWP_NOACTIVATE | SWP_SHOWWINDOW,
                );
                InvalidateRect(self.bar, null(), 0);
                UpdateWindow(self.bar);
            } else {
                ShowWindow(self.bar, SW_HIDE);
            }
            if let Some((x, y)) = p {
                SetWindowPos(
                    self.ring,
                    HWND_TOPMOST,
                    x - px(52),
                    y - px(27),
                    px(104),
                    px(76),
                    SWP_NOACTIVATE | SWP_SHOWWINDOW,
                );
                InvalidateRect(self.ring, null(), 0);
                UpdateWindow(self.ring);
            } else {
                ShowWindow(self.ring, SW_HIDE);
            }
        }
    }
    pub fn level(&self, n: u8) {
        unsafe {
            SetPropW(self.picker, w!("Level"), (n as usize + 1) as _);
            InvalidateRect(self.picker, &rect(12, 13, 39, 82), 0);
        }
    }
    pub fn hint(&self, head: &str, body: &str, p: Option<(i32, i32)>) {
        unsafe {
            let mut info = MONITORINFO {
                cbSize: std::mem::size_of::<MONITORINFO>() as u32,
                ..Default::default()
            };
            GetMonitorInfoW(
                MonitorFromWindow(GetForegroundWindow(), MONITOR_DEFAULTTOPRIMARY),
                &mut info,
            );
            let work = info.rcWork;
            let x = (work.left + work.right - px(600)) / 2;
            let y = if p.is_some_and(|(_, y)| y < work.top + px(145)) {
                work.bottom - px(137)
            } else {
                work.top + px(15)
            };
            SetWindowTextW(self.bar, wide(&format!("{head}\n{body}")).as_ptr());
            SetWindowPos(
                self.bar,
                HWND_TOPMOST,
                x,
                y,
                px(600),
                px(122),
                SWP_NOACTIVATE | SWP_SHOWWINDOW,
            );
            InvalidateRect(self.bar, null(), 0);
            UpdateWindow(self.bar);
            if let Some((x, y)) = p {
                SetWindowPos(
                    self.ring,
                    HWND_TOPMOST,
                    x - px(52),
                    y - px(27),
                    px(104),
                    px(76),
                    SWP_NOACTIVATE | SWP_SHOWWINDOW,
                );
                InvalidateRect(self.ring, null(), 0);
                UpdateWindow(self.ring);
            } else {
                ShowWindow(self.ring, SW_HIDE);
            }
        }
    }
}
impl Drop for Panel {
    fn drop(&mut self) {
        unsafe {
            DestroyWindow(self.drawing);
            DestroyWindow(self.ring);
            DestroyWindow(self.picker);
            DestroyWindow(self.bar);
            DeleteObject(self.edit_font);
            DeleteObject(self.small_font);
        }
    }
}
#[test]
fn panel_profiles_and_layout() -> Result<()> {
    let private = std::env::var_os("OPENDIVE_PRIVATE_LAYOUT").is_some();
    if private {
        crate::privacy::initialize(std::iter::empty());
    }
    let mut panel = if std::env::var_os("OPENDIVE_LAYOUT_TEST").is_some() {
        Panel::create()?
    } else {
        Panel::overlay_only()?
    };
    panel.shortcut = Binding::Primary;
    panel.mic_shortcut = Binding::Alternate;
    panel.one_key = true;
    panel.refresh();
    for (profile, filename) in [
        (0, "compact"),
        (0, "circuit"),
        (0, "switch"),
        (0, "followup"),
        (0, "cycle"),
        (0, "offline"),
        (PROVIDERS.len(), "custom"),
        (1, "ollama"),
        (0, "listening"),
        (0, "settings"),
        (0, "answer"),
        (2, "local"),
        (3, "openai"),
        (4, "gemini"),
        (5, "claude"),
        (6, "openrouter"),
    ] {
        if private && profile != 0 {
            continue;
        }
        panel.choose(profile);
        if filename == "settings" {
            panel.expanded = true;
            panel.mode = AUTO;
            panel.refresh();
        }
        if profile > 0 {
            panel.mode = AUTO;
            panel.refresh();
        }
        unsafe {
            let mut r = RECT::default();
            GetClientRect(panel.main, &mut r);
            assert_eq!(r.right, px(W));
            assert_eq!(
                r.bottom,
                px(if panel.expanded {
                    H + extra(profile, true)
                } else {
                    COMPACT
                })
            );
            if profile == PROVIDERS.len() {
                SetWindowTextW(panel.field(URL), w!("https://example.org/v1"));
                SetWindowTextW(panel.field(MODEL), w!("my-model"));
                SetWindowTextW(panel.field(SECRET), w!("fixture"));
                assert_eq!(
                    panel.selected_model()?.unwrap().destination(),
                    "https://example.org"
                );
                SetWindowTextW(panel.field(URL), w!("https://example.net/v1"));
                assert!(text(panel.field(SECRET)).is_empty());
                SetWindowTextW(panel.field(EDIT), w!("Click Settings"));
            }
            if std::env::var_os("OPENDIVE_LAYOUT_TEST").is_none() {
                continue;
            }
            let render = if matches!(filename, "circuit" | "cycle" | "switch") {
                panel.draw(
                    &crate::diagram::Diagram::local(
                        match filename {
                            "circuit" => "draw a circuit",
                            "switch" => "open the switch",
                            _ => "draw the water cycle",
                        },
                        crate::diagram::Diagram::local("draw a circuit", None).as_ref(),
                    )
                    .unwrap(),
                );
                GetClientRect(panel.drawing, &mut r);
                panel.drawing
            } else if filename == "answer" {
                panel.live(
                    "Done  ·  3 steps",
                    "Your summary is in Notepad. The meeting starts tomorrow at 9 AM.",
                    None,
                );
                GetClientRect(panel.picker, &mut r);
                panel.picker
            } else if matches!(filename, "listening" | "followup") {
                panel.live(
                    "Listening",
                    if filename == "listening" {
                        "draw a circuit"
                    } else {
                        "open the switch"
                    },
                    None,
                );
                panel.level(48);
                GetClientRect(panel.picker, &mut r);
                panel.picker
            } else {
                panel.main
            };
            let bmi = BITMAPINFO {
                bmiHeader: BITMAPINFOHEADER {
                    biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                    biWidth: r.right,
                    biHeight: -r.bottom,
                    biPlanes: 1,
                    biBitCount: 32,
                    ..Default::default()
                },
                ..Default::default()
            };
            let dc = CreateCompatibleDC(null_mut());
            let mut bits = null_mut();
            let bmp = CreateDIBSection(dc, &bmi, DIB_RGB_COLORS, &mut bits, null_mut(), 0);
            assert!(!bits.is_null());
            let old = SelectObject(dc, bmp);
            SendMessageW(
                render,
                WM_PRINT,
                dc as usize,
                (PRF_CLIENT | PRF_CHILDREN | PRF_ERASEBKGND) as isize,
            );
            GdiFlush();
            let pixels =
                std::slice::from_raw_parts(bits.cast::<u8>(), (r.right * r.bottom * 4) as usize);
            let rgb = pixels
                .as_chunks::<4>()
                .0
                .iter()
                .flat_map(|p| [p[2], p[1], p[0]])
                .collect::<Vec<_>>();
            SelectObject(dc, old);
            DeleteObject(bmp);
            DeleteDC(dc);
            let f = std::fs::File::create(format!("target/{filename}.png"))?;
            let mut enc = png::Encoder::new(f, r.right as u32, r.bottom as u32);
            enc.set_color(png::ColorType::Rgb);
            enc.write_header()?.write_image_data(&rgb)?;
        }
    }
    panel.clear();
    if private {
        return Ok(());
    }
    panel.choose(PROVIDERS.len());
    assert_eq!(panel.model(), "my-model");
    assert!(panel.selected_model()?.is_some());
    Ok(())
}
