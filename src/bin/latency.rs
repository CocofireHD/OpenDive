//! Repeatable, non-interactive benchmarks. Only the fixture created below is captured.
use anyhow::{Context, Result, ensure};
use opendive::{
    capture::Feed,
    frame::{Codec, EDGE, Sampler},
    lookup,
    model::{Model, PROVIDERS, client},
    target::Bounds,
};
use std::{
    ptr::{null, null_mut},
    sync::mpsc,
    time::{Duration, Instant},
};
use windows_sys::{
    Win32::{
        Foundation::*,
        Graphics::Gdi::*,
        System::LibraryLoader::GetModuleHandleW,
        UI::{HiDpi::*, WindowsAndMessaging::*},
    },
    core::w,
};

#[derive(Default)]
struct Times(Vec<f64>);
impl Times {
    fn push(&mut self, t: Instant) {
        self.0.push(t.elapsed().as_secs_f64() * 1000.0);
    }
    fn show(&mut self, label: &str) {
        self.0.sort_by(f64::total_cmp);
        let n = self.0.len();
        if n == 0 {
            return;
        }
        let q = |p: usize| self.0[(n * p).div_ceil(100) - 1];
        println!(
            "{label:36} n={n:3}   p50={:7.3}   p95={:7.3}   p99={:7.3} ms",
            q(50),
            q(95),
            q(99)
        );
    }
}

// A more representative second workload. Render a directory of generated
// project names, dates, status and sizes in a private, memory-only bitmap.
fn text_surface(w: usize, h: usize) -> Result<Vec<u8>> {
    let bmi = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: w as i32,
            biHeight: -(h as i32),
            biBitCount: 32,
            biPlanes: 1,
            biCompression: BI_RGB,
            ..Default::default()
        },
        ..Default::default()
    };
    unsafe {
        let dc = CreateCompatibleDC(null_mut());
        ensure!(!dc.is_null(), "Cannot allocate memory DC");
        let mut pixels = null_mut();
        let bitmap = CreateDIBSection(dc, &bmi, DIB_RGB_COLORS, &mut pixels, null_mut(), 0);
        if bitmap.is_null() || pixels.is_null() {
            DeleteDC(dc);
            anyhow::bail!("Cannot allocate text fixture");
        }
        let old = SelectObject(dc, bitmap);
        let font = CreateFontW(-19, 0, 0, 0, 400, 0, 0, 0, 1, 0, 0, 5, 0, w!("Segoe UI"));
        let prior = SelectObject(dc, font);
        SetBkMode(dc, TRANSPARENT as i32);
        let write = |x: i32, y: i32, s: &str| {
            let chars: Vec<u16> = s.encode_utf16().collect();
            TextOutW(dc, x, y, chars.as_ptr(), chars.len() as i32);
        };
        for i in 0..30 {
            let y = i * 36;
            let brush = CreateSolidBrush(if i == 0 {
                0x302119
            } else if i % 2 == 0 {
                0xeaeef2
            } else {
                0xffffff
            });
            FillRect(
                dc,
                &RECT {
                    left: 0,
                    top: y,
                    right: w as i32,
                    bottom: y + 36,
                },
                brush,
            );
            DeleteObject(brush);
            SetTextColor(dc, if i == 0 { 0xffffff } else { 0x47372c });
            if i == 0 {
                for (col, name) in [
                    "Project", "Updated", "Owner", "Progress", "Document", "Status", "Revision",
                ]
                .into_iter()
                .enumerate()
                {
                    write(20 + col as i32 * 270, y + 5, name);
                }
                continue;
            }
            write(
                20,
                y + 5,
                &format!(
                    "{} / Lab {:03}",
                    ["Sierra", "Mason", "Harbor", "Field", "Cobalt"][(i % 5) as usize],
                    i * 127 % 103
                ),
            );
            write(
                290,
                y + 5,
                &format!(
                    "Dec {:02}, 2026   {:02}:{:02}",
                    i % 28 + 1,
                    i * 7 % 24,
                    i * 37 % 60
                ),
            );
            write(
                560,
                y + 5,
                &format!("Team {:02}    /    Group {:02}", i * 29 % 41, i * 13 % 76),
            );
            let bar = CreateSolidBrush(0xa98227);
            FillRect(
                dc,
                &RECT {
                    left: 830,
                    top: y + 12,
                    right: 840 + i * 31 % 200,
                    bottom: y + 23,
                },
                bar,
            );
            DeleteObject(bar);
            write(1100, y + 5, &format!("Report_{:05}.pdf", i * 733));
            write(
                1370,
                y + 5,
                ["Approved", "Pending", "In review"][(i % 3) as usize],
            );
            write(
                1640,
                y + 5,
                &format!("v{}.{}    /    {} KB", i % 7, i * 29 % 14, i * 351 % 5217),
            );
        }
        GdiFlush();
        let data = std::slice::from_raw_parts(pixels.cast::<u8>(), w * h * 4).to_vec();
        SelectObject(dc, prior);
        DeleteObject(font);
        SelectObject(dc, old);
        DeleteObject(bitmap);
        DeleteDC(dc);
        Ok(data)
    }
}

fn cpu() -> Result<()> {
    let (w, h) = (1920usize, 1080usize);
    let mut surface = vec![0u8; w * h * 4];
    // Synthetic UI with separators and small text-like marks. No user pixels.
    for (i, p) in surface.as_chunks_mut::<4>().0.iter_mut().enumerate() {
        let (x, y) = (i % w, i / w);
        let c = if x < 300 || y < 96 {
            30
        } else if y % 42 == 0 {
            95
        } else if y % 42 < 14 && x % 260 < 150 && (x * 7 + y * 13) % 17 < 6 {
            184
        } else {
            51
        };
        p.copy_from_slice(&[c + 18, c + 6, c, 255]);
    }
    for (fixture, surface) in [("Pattern", surface), ("GDI text", text_surface(w, h)?)] {
        for (edge, mode) in [
            (1920, Codec::Fast),
            (EDGE, Codec::Fast),
            (EDGE, Codec::Fastest),
            (EDGE, Codec::Level1),
            (EDGE, Codec::Balanced),
            (768, Codec::Fast),
        ] {
            let map = Sampler::new(w, h, edge)?;
            let (mut resample, mut png, mut total) =
                (Times::default(), Times::default(), Times::default());
            let mut size = 0;
            for i in 0..110 {
                let t = Instant::now();
                let f = map.sample(&surface, w * 4, t, i)?;
                let t2 = Instant::now();
                let bytes = std::hint::black_box(f.encode(mode)?);
                let end = Instant::now();
                if i >= 10 {
                    total.0.push((end - t).as_secs_f64() * 1000.0);
                    png.0.push((end - t2).as_secs_f64() * 1000.0);
                    resample.0.push((t2 - t).as_secs_f64() * 1000.0);
                }
                size = bytes.len();
            }
            println!("{fixture}, edge {edge}, {mode:?}, base64 {size} bytes");
            resample.show("  sample");
            png.show("  PNG + base64");
            total.show("  entire CPU path");
        }
    }
    Ok(())
}

const PAINT: u32 = WM_APP + 10;
const LABELS: [&str; 6] = [
    "Settings",
    "Search",
    "Calendar",
    "Print",
    "Downloads",
    "Help",
];
const REQUESTS: [&str; 6] = [
    "change preferences",
    "find a document",
    "view my schedule",
    "send to printer",
    "downloaded files",
    "get assistance",
];
fn layout(mut seed: usize) -> [usize; 6] {
    let mut ids = [0, 1, 2, 3, 4, 5];
    for i in (1..ids.len()).rev() {
        seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
        ids.swap(i, (seed >> 10) % (i + 1));
    }
    ids
}
fn cell(i: usize) -> (i32, i32) {
    (215 + 370 * (i as i32 % 2), 90 + 135 * (i as i32 / 2))
}
unsafe fn paint_labels(dc: HDC, seed: usize) {
    unsafe {
        let brush = CreateSolidBrush(0xfafafa);
        let f = CreateFontW(-32, 0, 0, 0, 500, 0, 0, 0, 1, 0, 0, 5, 0, w!("Segoe UI"));
        let old = SelectObject(dc, f);
        SetBkMode(dc, TRANSPARENT as i32);
        SetTextColor(dc, 0x231e14);
        for (i, key) in layout(seed).into_iter().enumerate() {
            let (x, y) = cell(i);
            let mut r = RECT {
                left: x - 152,
                top: y - 42,
                right: x + 152,
                bottom: y + 42,
            };
            FillRect(dc, &r, brush);
            let label = LABELS[key].encode_utf16().collect::<Vec<_>>();
            DrawTextW(
                dc,
                label.as_ptr(),
                label.len() as i32,
                &mut r,
                DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX,
            );
        }
        SelectObject(dc, old);
        DeleteObject(f);
        DeleteObject(brush);
    }
}
fn tile(i: usize) -> (i32, i32) {
    (48 + ((i * 347) % 690) as i32, 90 + ((i * 131) % 310) as i32)
}
unsafe extern "system" fn fixture_proc(h: HWND, msg: u32, wp: usize, lp: isize) -> isize {
    unsafe {
        match msg {
            PAINT => {
                SetWindowLongPtrW(h, GWLP_USERDATA, wp as isize);
                InvalidateRect(h, null(), 0);
                UpdateWindow(h);
                0
            }
            WM_COMMAND if wp == 72 && lp != 0 && GetDlgItem(h, 72) as isize == lp => {
                SetWindowLongPtrW(h, GWLP_USERDATA, GetWindowLongPtrW(h, GWLP_USERDATA) + 1);
                0
            }
            WM_PAINT | WM_PRINTCLIENT => {
                let mut ps = PAINTSTRUCT::default();
                let dc = if msg == WM_PAINT {
                    BeginPaint(h, &mut ps)
                } else {
                    wp as HDC
                };
                if dc.is_null() {
                    return 0;
                }
                let mut r = RECT::default();
                GetClientRect(h, &mut r);
                let bg = CreateSolidBrush(0x221a12);
                FillRect(dc, &r, bg);
                DeleteObject(bg);
                let id = GetWindowLongPtrW(h, GWLP_USERDATA) as usize;
                if id >= 10000 {
                    paint_labels(dc, id);
                    GdiFlush();
                    if msg == WM_PAINT {
                        EndPaint(h, &ps);
                    }
                    return 0;
                }
                let (x, y) = tile(id);
                let blue = CreateSolidBrush(0xf56026);
                FillRect(
                    dc,
                    &RECT {
                        left: x - 23,
                        top: y - 23,
                        right: x + 23,
                        bottom: y + 23,
                    },
                    blue,
                );
                DeleteObject(blue);
                SetTextColor(dc, 0xe3dbce);
                SetBkMode(dc, TRANSPARENT as i32);
                let s: Vec<u16> = "Opendive     /     Window capture test     /     No input"
                    .encode_utf16()
                    .collect();
                TextOutW(dc, 24, 24, s.as_ptr(), s.len() as i32);
                GdiFlush();
                if msg == WM_PAINT {
                    EndPaint(h, &ps);
                }
                0
            }
            WM_DESTROY => {
                PostQuitMessage(0);
                0
            }
            _ => DefWindowProcW(h, msg, wp, lp),
        }
    }
}

struct Fixture(isize);
impl Drop for Fixture {
    fn drop(&mut self) {
        unsafe {
            PostMessageW(self.0 as _, WM_CLOSE, 0, 0);
        }
    }
}
fn fixture(semantic: bool) -> Result<Fixture> {
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || unsafe {
        let module = GetModuleHandleW(null());
        let class = w!("OpendiveTimingFixture");
        let wc = WNDCLASSW {
            lpfnWndProc: Some(fixture_proc),
            hInstance: module,
            lpszClassName: class,
            ..Default::default()
        };
        if RegisterClassW(&wc) == 0 {
            return;
        }
        let h = CreateWindowExW(
            WS_EX_APPWINDOW,
            class,
            w!("Opendive timing fixture"),
            WS_POPUP | WS_CLIPCHILDREN,
            24,
            24,
            800,
            450,
            null_mut(),
            null_mut(),
            module,
            null(),
        );
        if h.is_null() {
            return;
        }
        if matches!(
            std::env::args().nth(1).as_deref(),
            Some("voice-fixture" | "flow-child")
        ) {
            if std::env::args().nth(1).as_deref() == Some("flow-child") {
                CreateWindowExW(
                    0,
                    w!("EDIT"),
                    w!(""),
                    WS_VISIBLE | WS_CHILD,
                    200,
                    230,
                    280,
                    48,
                    h,
                    73usize as _,
                    module,
                    null(),
                );
            }
            CreateWindowExW(
                0,
                w!("BUTTON"),
                w!("Einstellungen"),
                WS_VISIBLE | WS_CHILD,
                200,
                120,
                280,
                60,
                h,
                72usize as _,
                module,
                null(),
            );
        } else if !semantic {
            CreateWindowExW(
                0,
                w!("BUTTON"),
                w!("Launch"),
                WS_VISIBLE | WS_CHILD,
                670,
                14,
                106,
                38,
                h,
                null_mut(),
                module,
                null(),
            );
        }
        ShowWindow(
            h,
            if std::env::args().nth(1).as_deref() == Some("fixture") {
                SW_SHOW
            } else {
                SW_SHOWNOACTIVATE
            },
        );
        UpdateWindow(h);
        if tx.send(h as isize).is_err() {
            DestroyWindow(h);
            return;
        }
        let mut msg = MSG::default();
        while GetMessageW(&mut msg, null_mut(), 0, 0) > 0 {
            TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    });
    Ok(Fixture(
        rx.recv_timeout(Duration::from_secs(3))
            .context("Window unavailable")?,
    ))
}

async fn live(n: usize, model: Option<Model>) -> Result<()> {
    let win = fixture(false)?;
    let b = Bounds::read(win.0)?;
    if std::env::args().nth(1).as_deref() == Some("ocr") {
        let reader = opendive::reading::Reader::new()?;
        for _ in 0..3 {
            let t = Instant::now();
            let shot = opendive::client::Shot::from_window(win.0)?;
            let captured = t.elapsed();
            let labels = reader.read(&shot)?;
            println!(
                "Captured {captured:?}, through OCR {:?}, {} lines",
                t.elapsed(),
                labels.len()
            );
        }
        return Ok(());
    }
    ensure!(
        (b.w, b.h) == (800, 450),
        "Unexpected fixture dimensions {b:?}"
    );
    let mut uia = Times::default();
    let cold = Instant::now();
    let api = lookup::Lookup::new()?;
    for i in 0..n + 1 {
        let t = Instant::now();
        match api.find(win.0, "Launch") {
            Ok((x, y)) => {
                ensure!(
                    (x - b.x - 723).abs() <= 2 && (y - b.y - 33).abs() <= 2,
                    "Incorrect control"
                );
                if i > 0 {
                    uia.push(t);
                } else {
                    println!("Cold UIA {:.3} ms", cold.elapsed().as_secs_f64() * 1000.0);
                }
            }
            Err(e) => return Err(e.context("UIA unavailable")),
        }
    }
    uia.show("UIA exact button lookup");
    drop(api);
    if std::env::args().nth(1).as_deref() == Some("lookup") {
        return Ok(());
    }
    let http = client()?;
    let start = Instant::now();
    let mut feed = Feed::start(win.0, (b.w, b.h))?;
    let f = tokio::time::timeout(Duration::from_secs(4), feed.after(start))
        .await
        .context("No first frame")??;
    println!(
        "Cold WGC first sample {}x{} {:.3} ms",
        f.w,
        f.h,
        start.elapsed().as_secs_f64() * 1000.0
    );
    let (mut visual, mut encoded, mut replies, mut hits) =
        (Times::default(), Times::default(), Times::default(), 0);
    for i in 1..=n {
        let (x, y) = tile(i);
        let start = Instant::now();
        ensure!(
            unsafe { PostMessageW(win.0 as _, PAINT, i, 0) } != 0,
            "Fixture closed"
        );
        let f = tokio::time::timeout(Duration::from_secs(2), async {
            let mut after = start;
            loop {
                let f = feed.after(after).await?;
                let p = (y as usize * f.w + x as usize) * 3;
                if f.rgb[p + 2] > 180 && f.rgb[p] < 100 {
                    return Ok::<_, anyhow::Error>(f);
                }
                after = f.received + Duration::from_nanos(1);
            }
        })
        .await
        .context("No fresh tile")??;
        visual.push(start);
        let data = f.encode(model.as_ref().map_or(Codec::Fast, |m| m.provider.codec()))?;
        encoded.push(start);
        if let Some(m) = &model {
            let request = m.body("Point at the center of the blue square.", &[], &data);
            let result = m.send(&http, request).await?;
            replies.push(start);
            if let Some(pt) = result.point() {
                let (px, py) = b.point(pt);
                if (px - b.x - x).abs() < 23 && (py - b.y - y).abs() < 23 {
                    hits += 1;
                }
            }
        }
    }
    visual.show("Repaint signal to sampled tile");
    encoded.show("Repaint signal through base64");
    if model.is_some() {
        replies.show("Repaint to parsed model action");
        println!("Tile hits {hits}/{n}");
    }
    Ok(())
}

// Isolate inference when screen capture is unavailable. These pixels are
// generated in memory. No real window, desktop data or input dispatch.
async fn sample(model: Model) -> Result<()> {
    let b = Bounds {
        x: 0,
        y: 0,
        w: 800,
        h: 450,
    };
    let map = Sampler::new(800, 450, EDGE)?;
    let http = client()?;
    let mut replies = Times::default();
    let mut hits = 0;
    for i in 1..=10 {
        let (x, y) = tile(i);
        let mut pixels = vec![235; 800 * 450 * 4];
        for row in y - 23..y + 23 {
            for col in x - 23..x + 23 {
                let i = ((row * 800 + col) * 4) as usize;
                pixels[i..i + 4].copy_from_slice(&[245, 96, 38, 255]);
            }
        }
        let start = Instant::now();
        let data = map
            .sample(&pixels, 3200, start, i as u64)?
            .encode(model.provider.codec())?;
        let body = model.body("Point at the center of the blue square.", &[], &data);
        let reply = model.send(&http, body).await?;
        if i == 1 {
            println!(
                "Cold request {:.3} ms",
                start.elapsed().as_secs_f64() * 1000.0
            );
        } else {
            replies.push(start);
        }
        if let Some(pt) = reply.point() {
            let (px, py) = b.point(pt);
            if (px - x).abs() < 23 && (py - y).abs() < 23 {
                hits += 1;
            }
        }
    }
    replies.show("Synthetic image to parsed action");
    println!("Tile hits {hits}/10 including first request");
    Ok(())
}

fn present() -> Result<()> {
    ensure!(
        unsafe { windows_sys::Win32::Graphics::Dwm::DwmFlush() } >= 0,
        "Compositor flush failed"
    );
    Ok(())
}
async fn desktop(n: usize, indexed: bool, offline: bool) -> Result<()> {
    use opendive::{local, ui::Panel};
    let panel = Panel::overlay_only()?;
    let win = fixture(true)?;
    let http = client()?;
    let name = if offline {
        "Windows offline".into()
    } else {
        local::default_model()
    };
    let queries = if offline {
        [
            "Einstellungen",
            "Suche",
            "Kalender",
            "Drucken",
            "Downloads",
            "Hilfe",
        ]
    } else {
        REQUESTS
    };
    let (mut draw, mut capture, mut ocr, mut inference, mut preview, mut total) = (
        Times::default(),
        Times::default(),
        Times::default(),
        Times::default(),
        Times::default(),
        Times::default(),
    );
    let mut hits = 0;
    let mut fast_hits = 0;
    let index = if indexed {
        let t = Instant::now();
        unsafe {
            SendMessageW(win.0 as _, PAINT, 12345, 0);
        }
        present()?;
        let hwnd = win.0;
        let obs = tokio::task::spawn_blocking(move || local::observe(hwnd)).await??;
        validate_fixture(&obs)?;
        let idx = local::Index::prepare(&http, &name, &obs.labels).await?;
        println!(
            "Initial screen and label vector preparation {:.3} ms. Fresh model inference on every query.",
            t.elapsed().as_secs_f64() * 1000.
        );
        Some(idx)
    } else {
        None
    };
    let mut counts = [0usize; 6];
    println!("Desktop / {name} / Windows OCR / 6 shuffled labels");
    println!(
        "index,request,predicted,hit,paint_ms,capture_ms,ocr_ms,model_ms,preview_ms,total_ms,score,margin"
    );
    for i in 0..=n {
        let target = (i + 5) % 6;
        let seed = 10000 + i * 71;
        panel.clear();
        let start = Instant::now();
        unsafe {
            SendMessageW(win.0 as _, PAINT, seed, 0);
        }
        present()?;
        let painted = Instant::now();
        let hwnd = win.0;
        let obs = tokio::task::spawn_blocking(move || local::observe(hwnd)).await??;
        validate_fixture(&obs)?;
        let ready = Instant::now();
        // Only the captured pixels and query feed the model. Expected
        // coordinates are computed below, after presentation.
        let m = if offline {
            local::Match {
                index: opendive::intent::hint(queries[target], &obs.labels)?
                    .context("No offline match")?,
                similarity: f32::NAN,
                margin: f32::NAN,
            }
        } else {
            match &index {
                Some(idx) => idx.locate(&http, queries[target], &obs.labels).await?,
                None => local::locate(&http, &name, queries[target], &obs.labels).await?,
            }
        };
        let result = Instant::now();
        let p = obs.labels[m.index].center;
        local::recheck(hwnd, &obs, p)?;
        panel.hint(
            "Opendive   /   Local model benchmark",
            &format!("{}   /   {}", queries[target], obs.labels[m.index].text),
            Some(p),
        );
        present()?;
        let elapsed = start.elapsed().as_secs_f64() * 1000.;
        let (x, y) = cell(layout(seed).iter().position(|v| *v == target).unwrap());
        let hit = (p.0 - obs.shot.area.x - x).abs() < 152 && (p.1 - obs.shot.area.y - y).abs() < 42;
        let ms = |t: Duration| t.as_secs_f64() * 1000.;
        let (a, b, c, d, e) = (
            ms(painted - start),
            ms(obs.capture),
            ms(obs.ocr),
            ms(result - ready),
            elapsed - ms(result - start),
        );
        println!(
            "{i},{},{},{hit},{a:.3},{b:.3},{c:.3},{d:.3},{e:.3},{elapsed:.3},{:.4},{:.4}",
            queries[target], obs.labels[m.index].text, m.similarity, m.margin
        );
        if i > 0 {
            hits += usize::from(hit);
            counts[target] += usize::from(hit);
            fast_hits += usize::from(hit && elapsed < 300.);
            draw.0.push(a);
            capture.0.push(b);
            ocr.0.push(c);
            inference.0.push(d);
            preview.0.push(e);
            total.0.push(elapsed);
        }
    }
    panel.clear();
    println!("First request above excluded from warm statistics");
    draw.show("Repaint and compositor flush");
    capture.show("Client capture");
    ocr.show("Windows OCR including reader init");
    inference.show(if offline {
        "Local name matching"
    } else {
        "Local Ollama request and ranking"
    });
    preview.show("Recheck, preview and DWM flush");
    total.show("Repaint to preview");
    println!("Hits {hits}/{n} | correct under 300 ms {fast_hits}/{n} | by label {counts:?}");
    Ok(())
}
async fn spoken() -> Result<()> {
    use opendive::{
        local,
        ui::Panel,
        voice::{self, Heard},
    };
    let panel = Panel::overlay_only()?;
    let win = fixture(true)?;
    let http = client()?;
    let name = local::default_model();
    let mut asr = Times::default();
    let mut post = Times::default();
    let mut total = Times::default();
    let mut entire = Times::default();
    let mut hits = 0;
    let mut fast = 0;
    let mut attempts = 0;
    panel.hint(
        "Voice benchmark    /    Preparing local model",
        "When listening starts, read each prompt aloud. Say stop to finish.",
        None,
    );
    unsafe {
        SendMessageW(win.0 as _, PAINT, 10000, 0);
    }
    present()?;
    let hwnd = win.0;
    let obs = tokio::task::spawn_blocking(move || local::observe(hwnd)).await??;
    validate_fixture(&obs)?;
    let index = local::Index::prepare(&http, &name, &obs.labels).await?;
    let start = Instant::now();
    let mut rx = voice::listen(vec![], REQUESTS.join("|"))?;
    match rx.recv().await {
        Some(Heard::Ready) => println!(
            "Microphone ready in {:.1} ms",
            start.elapsed().as_secs_f64() * 1000.
        ),
        Some(Heard::Closed(s)) => anyhow::bail!(s),
        _ => anyhow::bail!("Could not start microphone"),
    }
    let ms = |t: Duration| t.as_secs_f64() * 1000.;
    'round: for (i, prompt) in REQUESTS.iter().enumerate() {
        let seed = 10000 + i * 71;
        panel.clear();
        unsafe {
            SendMessageW(win.0 as _, PAINT, seed, 0);
        }
        present()?;
        panel.hint(
            "Listening   /   Read this aloud   /   Say stop to finish",
            prompt,
            None,
        );
        println!("{} of 6    Say {prompt}", i + 1);
        let until = tokio::time::Instant::now() + Duration::from_secs(7);
        let (query, timing) = loop {
            match tokio::time::timeout_at(until, rx.recv()).await {
                Ok(Some(Heard::Request(q, t))) => break (q, t),
                Ok(Some(Heard::Stop | Heard::Closed(_))) | Ok(None) => break 'round,
                Err(_) => {
                    attempts += 1;
                    println!("No accepted command");
                    continue 'round;
                }
                _ => {}
            }
        };
        attempts += 1;
        ensure!(REQUESTS.contains(&query.as_str()), "Expected a test phrase");
        panel.clear();
        let obs = tokio::task::spawn_blocking(move || local::observe(hwnd)).await??;
        validate_fixture(&obs)?;
        let m = index.locate(&http, &query, &obs.labels).await?;
        let label = &obs.labels[m.index];
        let p = label.center;
        local::recheck(hwnd, &obs, p)?;
        panel.hint("Listening    /    Local model", &label.text, Some(p));
        present()?;
        let tail = ms(timing.result.elapsed());
        let (x, y) = cell(layout(seed).iter().position(|v| *v == i).unwrap());
        let hit = query == *prompt
            && (p.0 - obs.shot.area.x - x).abs() < 152
            && (p.1 - obs.shot.area.y - y).abs() < 42;
        hits += usize::from(hit);
        post.0.push(tail);
        if let (Some(delay), Some(speech)) = (timing.end_to_result, timing.speech) {
            let t = ms(delay) + tail;
            asr.0.push(ms(delay));
            total.0.push(t);
            entire.0.push(t + ms(speech));
            fast += usize::from(hit && t < 300.);
            println!(
                "hit={hit}  speech={:.1}  end_to_result={:.1}  result_to_preview={tail:.1}  end_to_preview={t:.1} ms",
                ms(speech),
                ms(delay)
            );
        } else {
            println!("hit={hit}  result_to_preview={tail:.1} ms  speech timing unavailable");
        }
        tokio::time::sleep(Duration::from_millis(650)).await;
    }
    drop(rx);
    panel.clear();
    println!(
        "Completed {attempts}/6 | correct {hits} | correct under 300 ms from estimated speech end {fast}"
    );
    asr.show("Windows speech end to final result");
    post.show("Final result to preview");
    total.show("Windows speech end to preview");
    entire.show("Speech onset to preview");
    ensure!(!post.0.is_empty(), "No spoken command measured");
    Ok(())
}
fn validate_fixture(obs: &opendive::local::Observation) -> Result<()> {
    ensure!(
        obs.labels.len() == LABELS.len()
            && LABELS.iter().all(|l| obs
                .labels
                .iter()
                .any(|a| a.text.trim().eq_ignore_ascii_case(l))),
        "Could not read the generated labels. No model request sent."
    );
    Ok(())
}
fn external_window() -> Result<()> {
    use std::io::Write;
    let win = fixture(true)?;
    unsafe {
        SendMessageW(win.0 as _, PAINT, 10000, 0);
        SetForegroundWindow(win.0 as _);
    }
    present()?;
    println!("{}", win.0);
    std::io::stdout().flush()?;
    std::io::stdin().read_line(&mut String::new())?;
    Ok(())
}

async fn external(n: usize) -> Result<()> {
    use opendive::{
        local,
        session::{Event, Session, Task},
        target::Target,
        ui::Panel,
    };
    use std::{
        io::{BufRead, BufReader},
        os::windows::process::CommandExt,
        process::{Command, Stdio},
    };
    let panel = Panel::create()?;
    panel.status("Select the Opendive timing fixture to start the screen test.");
    let http = client()?;
    let mut child = Command::new(std::env::current_exe()?)
        .arg("fixture")
        .creation_flags(0x08000000)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()?;
    let mut line = String::new();
    BufReader::new(child.stdout.take().context("Missing fixture output")?).read_line(&mut line)?;
    let hwnd = line
        .trim()
        .parse::<isize>()
        .context("Test child did not create its window")?;
    let mut pid = 0;
    unsafe {
        GetWindowThreadProcessId(hwnd as _, &mut pid);
    }
    ensure!(pid == child.id(), "Unverified fixture");
    panel.hide();
    panel.hint(
        "Select the Opendive timing fixture",
        "Focus the six-button window and keep the pointer still.",
        None,
    );
    let mut times = Times::default();
    let mut hits = 0;
    let mut fast = 0;
    let ready = Instant::now();
    while unsafe { GetForegroundWindow() } as isize != hwnd {
        ensure!(
            ready.elapsed() < Duration::from_secs(12),
            "The test window did not receive foreground focus. No capture performed."
        );
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    panel.clear();
    let target = Target::foreground()?;
    ensure!(target.hwnd == hwnd, "Fixture lost focus");
    let obs = tokio::task::spawn_blocking(move || local::observe(hwnd)).await??;
    validate_fixture(&obs)?;
    println!(
        "External foreground window / production session / {} / six controls",
        local::default_model()
    );
    println!("index,request,hit,total_ms");
    for i in 0..n {
        let j = i % 6;
        let seed = 10000 + i * 71;
        panel.clear();
        let task = Task {
            automatic: false,
            history: vec![],
            instruction: REQUESTS[j].to_string(),
            voice: false,
            text_only: true,
            preview_only: true,
            continue_after: false,
            model: None,
            local_name: Some(local::default_model()),
        };
        let start = Instant::now();
        target.check()?;
        unsafe {
            SendMessageW(hwnd as _, PAINT, seed, 0);
        }
        present()?;
        let s = Session::start(target, task, http.clone(), panel.main as isize)?;
        let event = loop {
            if let Ok(e) = s.events.try_recv() {
                break e;
            }
            ensure!(start.elapsed() < Duration::from_secs(35), "Session timeout");
            tokio::time::sleep(Duration::from_millis(1)).await;
        };
        let (heading, body, p) = match event {
            Event::Guidance(title, body, Some(p)) => (title, body, p),
            Event::End(msg) => anyhow::bail!(msg),
            _ => anyhow::bail!("Expected guidance"),
        };
        s.guard()?;
        s.target.hit(p)?;
        panel.hint(&heading, &body, Some(p));
        present()?;
        let elapsed = start.elapsed().as_secs_f64() * 1000.;
        let (x, y) = cell(layout(seed).iter().position(|v| *v == j).unwrap());
        let hit = (p.0 - obs.shot.area.x - x).abs() < 152 && (p.1 - obs.shot.area.y - y).abs() < 42;
        println!("{i},{},{hit},{elapsed:.3}", REQUESTS[j]);
        times.0.push(elapsed);
        hits += usize::from(hit);
        fast += usize::from(hit && elapsed < 300.);
        drop(s);
    }
    panel.clear();
    drop(child.stdin.take());
    child.wait()?;
    times.show("External repaint to preview");
    println!("Hits {hits}/{n} | correct under 300 ms {fast}/{n}");
    Ok(())
}
fn check_reuse() -> Result<()> {
    use opendive::local;
    use std::sync::Arc;
    let win = fixture(true)?;
    let draw = |seed| {
        unsafe {
            SendMessageW(win.0 as _, PAINT, seed, 0);
        }
        present()
    };
    draw(10000)?;
    let initial = Arc::new(local::observe(win.0)?);
    validate_fixture(&initial)?;
    let mut warm = Times::default();
    for _ in 0..30 {
        let t = Instant::now();
        let same = local::observe_again(win.0, initial.clone())?;
        warm.push(t);
        ensure!(
            Arc::ptr_eq(&same, &initial),
            "Static frame did not reuse OCR"
        );
    }
    warm.show("Unchanged client through labels");
    draw(10071)?;
    let changed = local::observe_again(win.0, initial.clone())?;
    ensure!(
        !Arc::ptr_eq(&initial, &changed),
        "Changed frame reused labels"
    );
    validate_fixture(&changed)?;
    println!("Changed client correctly invalidated OCR");
    Ok(())
}
fn voice_fixture(files: &[String]) -> Result<()> {
    use opendive::{
        intent::{self, Intent},
        live::{self, Command},
        speech::{Decoder, Speech},
    };
    ensure!(
        files.len() == 2,
        "Expected two 16 kHz s16le files, click then confirm"
    );
    let win = fixture(false)?;
    let parent = win.0 as HWND;
    let button = unsafe { GetDlgItem(parent, 72) };
    ensure!(!button.is_null(), "Fixture button missing");
    let api = lookup::Lookup::new()?;
    let mut decoder = Decoder::new()?;
    let mut review = None;
    let mut location = None;
    let mut completed = false;
    for file in files {
        let bytes = std::fs::read(file)?;
        let samples: Vec<_> = bytes
            .as_chunks::<2>()
            .0
            .iter()
            .map(|b| i16::from_le_bytes(*b))
            .collect();
        let mut partials = 0;
        for block in samples.chunks(640) {
            let clock = Instant::now();
            let result = decoder.push(block, clock)?;
            match result {
                Some(Speech::Partial(..)) => {
                    partials += 1;
                    ensure!(
                        unsafe { GetWindowLongPtrW(parent, GWLP_USERDATA) } == 0,
                        "Click during partial speech"
                    );
                }
                Some(Speech::Final(text, began)) => {
                    println!("Final {text:?} after {partials} partials");
                    match live::command(&text) {
                        Command::Submit(s) => {
                            let Intent::Label {
                                name,
                                guide: false,
                                explicit: true,
                            } = intent::parse(&s)
                            else {
                                anyhow::bail!("Expected click command")
                            };
                            ensure!(name == "einstellungen", "Unexpected button");
                            let point = api.find(win.0, name)?;
                            let mut bounds = RECT::default();
                            ensure!(
                                unsafe { GetWindowRect(button, &mut bounds) } != 0
                                    && (bounds.left..bounds.right).contains(&point.0)
                                    && (bounds.top..bounds.bottom).contains(&point.1),
                                "Wrong UI Automation target"
                            );
                            location = Some(point);
                            review = Some(Instant::now());
                            println!(
                                "Matched own window using UI Automation. Waiting for confirmation."
                            );
                        }
                        Command::Confirm => {
                            ensure!(
                                live::may_approve(review.take(), began),
                                "Premature confirmation"
                            );
                            ensure!(
                                location == Some(api.find(win.0, "Einstellungen")?),
                                "Control moved"
                            );
                            // Deliberately use only a private child. Never inject test input
                            // into the user's foreground window, even if it changes.
                            unsafe {
                                let mut pid = 0;
                                GetWindowThreadProcessId(button, &mut pid);
                                ensure!(
                                    pid == std::process::id() && GetParent(button) == parent,
                                    "Unexpected fixture owner"
                                );
                                SendMessageW(button, BM_CLICK, 0, 0);
                                ensure!(
                                    GetWindowLongPtrW(parent, GWLP_USERDATA) == 1,
                                    "No click received"
                                );
                            }
                            completed = true;
                        }
                        _ => anyhow::bail!("Unexpected control utterance"),
                    }
                }
                _ => {}
            }
            std::thread::sleep(Duration::from_millis(40).saturating_sub(clock.elapsed()));
        }
    }
    ensure!(completed && review.is_none(), "No confirmed click");
    println!("PASS: one confirmed button event in private fixture via BM_CLICK. No SendInput.");
    Ok(())
}

fn replay(files: &[String]) -> Result<()> {
    use opendive::speech::{Decoder, Speech};
    ensure!(!files.is_empty(), "Expected 16 kHz mono s16le PCM file(s)");
    let t = Instant::now();
    let mut decoder = Decoder::new()?;
    println!("Loaded German decoder in {:?}", t.elapsed());
    for name in files {
        decoder.reset();
        let bytes = std::fs::read(name)?;
        let samples: Vec<_> = bytes
            .as_chunks::<2>()
            .0
            .iter()
            .map(|b| i16::from_le_bytes(*b))
            .collect();
        let start = Instant::now();
        let mut partials = 0;
        let mut final_text = Vec::new();
        for block in samples.chunks(640) {
            match decoder.push(block, Instant::now())? {
                Some(Speech::Partial(..)) => partials += 1,
                Some(Speech::Final(s, _)) => final_text.push(s),
                _ => {}
            }
        }
        println!(
            "{name}: {partials} partials, {:.0} ms processing / {} ms PCM, {}",
            start.elapsed().as_secs_f32() * 1000.,
            samples.len() / 16,
            final_text.join(" | ")
        );
    }
    Ok(())
}
// Input never leaves the two private fixtures. The pipe accepts two fixed
// assertions only. No foreground change, clipboard or desktop input needed.
fn flow_child() -> Result<()> {
    use std::io::Write;
    let win = fixture(false)?;
    println!("{}", win.0);
    std::io::stdout().flush()?;
    let mut op = String::new();
    std::io::stdin().read_line(&mut op)?;
    let parent = win.0 as HWND;
    unsafe {
        let control = GetDlgItem(parent, if op.trim() == "write" { 73 } else { 72 });
        let mut pid = 0;
        GetWindowThreadProcessId(control, &mut pid);
        ensure!(
            pid == std::process::id() && GetParent(control) == parent,
            "Fixture mismatch"
        );
        match op.trim() {
            "write" => {
                let words = w!("hallo welt");
                SendMessageW(
                    control,
                    windows_sys::Win32::UI::Controls::EM_REPLACESEL,
                    1,
                    words as isize,
                );
                let mut buf = [0u16; 80];
                let n = GetWindowTextW(control, buf.as_mut_ptr(), 80);
                ensure!(
                    String::from_utf16(&buf[..n as usize])? == "hallo welt",
                    "Edit failed"
                );
            }
            "click" => {
                let point = lookup::Lookup::new()?.navigation(win.0, "einstellungen")?;
                let mut bounds = RECT::default();
                ensure!(
                    GetWindowRect(control, &mut bounds) != 0
                        && (bounds.left..bounds.right).contains(&point.0)
                        && (bounds.top..bounds.bottom).contains(&point.1),
                    "Wrong control"
                );
                SendMessageW(control, BM_CLICK, 0, 0);
                ensure!(
                    GetWindowLongPtrW(parent, GWLP_USERDATA) == 1,
                    "Bad event count"
                );
            }
            _ => anyhow::bail!("Not a fixture operation"),
        }
    }
    Ok(())
}
fn flow_fixture(path: &str) -> Result<()> {
    use opendive::{
        apps,
        flow::{self, Step},
        intent::{self, Intent},
        speech::{Decoder, Speech},
    };
    use std::{
        io::{BufRead, BufReader, Write},
        os::windows::process::CommandExt,
        process::{Command, Stdio},
    };
    let mut decoder = Decoder::new()?;
    let raw = std::fs::read(path)?;
    let mut words = vec![];
    let mut partials = 0;
    for chunk in raw.chunks(1280) {
        let samples: Vec<_> = chunk
            .as_chunks::<2>()
            .0
            .iter()
            .map(|b| i16::from_le_bytes(*b))
            .collect();
        match decoder.push(&samples, Instant::now())? {
            Some(Speech::Partial(..)) => partials += 1,
            Some(Speech::Final(s, _)) => words.push(s),
            _ => (),
        }
    }
    ensure!(words.len() == 1, "Expected a single utterance");
    println!("{partials} partials. Final {:?}", words[0]);
    let mut steps = flow::compile(&words[0])?;
    let spoken = steps.len();
    // The bundled desktop recording ends after switching to Calculator.
    // Keep the four-step fixture's click check as a separate user turn.
    if spoken == 3 && words[0] == "öffne den editor und schreibe hallo welt und öffne den rechner"
    {
        steps.extend(flow::compile("klicke auf Einstellungen")?);
        println!("Running separate fixture follow-up: klicke auf Einstellungen");
    }
    ensure!(steps.len() == 4, "Expected 4 steps");
    let exe = std::env::current_exe()?;
    let exe_name = exe.file_stem().unwrap().to_string_lossy().to_lowercase();
    let mut children = Vec::new();
    for _ in 0..2 {
        let mut child = Command::new(&exe)
            .arg("flow-child")
            .creation_flags(0x08000000)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()?;
        let mut line = String::new();
        BufReader::new(child.stdout.take().unwrap()).read_line(&mut line)?;
        let hwnd = line.trim().parse::<isize>()?;
        children.push((child, hwnd));
    }
    let mut selected = None;
    for (i, s) in steps.into_iter().enumerate() {
        match s {
            Step::Switch(name) => {
                let id = match (i, name.as_str()) {
                    (0, "notepad") => 0,
                    (2, "calculator") => 1,
                    _ => anyhow::bail!("Unexpected app"),
                };
                let (child, hwnd) = &children[id];
                let mut pid = 0;
                unsafe {
                    GetWindowThreadProcessId(*hwnd as _, &mut pid);
                }
                ensure!(pid == child.id(), "Unverified fixture");
                let windows = apps::candidates(&exe_name);
                ensure!(
                    windows.iter().any(|w| w.pid == pid && w.hwnd == *hwnd),
                    "Child not listed by Windows"
                );
                println!(
                    "Fixture {id}: verified child {pid}, enumerated={}",
                    windows.iter().any(|w| w.pid == pid && w.hwnd == *hwnd)
                );
                selected = Some(id);
            }
            Step::Task(instruction) => {
                let id = selected.take().context("No app")?;
                let op = match (id, intent::parse(&instruction)) {
                    (0, Intent::Type("hallo welt")) => "write",
                    (
                        1,
                        Intent::Label {
                            name: "einstellungen",
                            guide: false,
                            explicit: true,
                        },
                    ) if flow::navigation("einstellungen") => "click",
                    _ => anyhow::bail!("Unexpected task"),
                };
                let (child, _) = &mut children[id];
                writeln!(child.stdin.take().unwrap(), "{op}")?;
                ensure!(child.wait()?.success(), "Fixture {id} failed");
                println!("PASS {op} in fixture {id}");
            }
            _ => anyhow::bail!("Bad plan"),
        }
    }
    println!(
        "PASS: {spoken} spoken steps, 4 total, two child processes. Fixture routing by PID, no foreground switch or SendInput."
    );
    Ok(())
}

fn shortcuts() -> Result<()> {
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::*;
    let panel = opendive::ui::Panel::overlay_only()?;
    for (name, key, mods) in [
        ("Ctrl+Alt+M", b'M' as u32, MOD_CONTROL | MOD_ALT),
        ("Ctrl+Alt+D", b'D' as u32, MOD_CONTROL | MOD_ALT),
        ("Ctrl+Alt+Space", VK_SPACE as u32, MOD_CONTROL | MOD_ALT),
        ("Esc", VK_ESCAPE as u32, 0),
        ("F8", VK_F8 as u32, 0),
        ("Ctrl+Enter", VK_RETURN as u32, MOD_CONTROL),
    ] {
        unsafe {
            if RegisterHotKey(panel.main, 1, mods | MOD_NOREPEAT, key) != 0 {
                UnregisterHotKey(panel.main, 1);
                println!("{name} available");
            } else {
                println!("{name} unavailable: {}", std::io::Error::last_os_error());
            }
        }
    }
    Ok(())
}
#[tokio::main(flavor = "current_thread")]
async fn main() -> Result<()> {
    unsafe {
        SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
    }
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.first().map(String::as_str) {
        Some("flow-child") => flow_child(),
        Some("flow-fixture") if args.len() == 2 => flow_fixture(&args[1]),
        Some("fixture") => external_window(),
        Some("web") => {
            let query = args.get(1).context("Provide a public query")?;
            let http = opendive::model::client()?;
            let model = args
                .get(2)
                .map(|name| {
                    opendive::model::Model::new(opendive::model::Provider::Ollama, name.clone())
                })
                .transpose()?;
            let now = Instant::now();
            let reply = opendive::research::answer(&http, model.as_ref(), query).await?;
            println!("{reply} ({} ms)", now.elapsed().as_millis());
            Ok(())
        }
        Some("private") => {
            opendive::privacy::initialize(std::iter::empty());
            opendive::model::benchmark_lookup(
                args.get(1).map(|s| s.parse()).transpose()?.unwrap_or(3),
            )
            .await
        }
        Some("shortcuts") => shortcuts(),
        Some("voice-fixture") => voice_fixture(&args[1..]),
        Some("replay") => replay(&args[1..]),
        Some("speaker") => {
            let wave = opendive::reply::synthesize("Dein Auftrag ist erledigt.")?;
            println!("{} WAV bytes generated locally. No playback.", wave.len());
            Ok(())
        }
        Some("mic") => opendive::speech::check_mic(),
        Some("reuse") => check_reuse(),
        Some("external") => {
            external(
                args.get(1)
                    .map(|s| s.parse::<usize>())
                    .transpose()?
                    .unwrap_or(24)
                    .clamp(1, 1000),
            )
            .await
        }
        Some("voice-check") => opendive::voice::device_check(),
        Some("speak") => spoken().await,
        Some("desktop" | "indexed" | "offline") => {
            desktop(
                args.get(1)
                    .map(|s| s.parse::<usize>())
                    .transpose()?
                    .unwrap_or(60)
                    .clamp(1, 1000),
                args[0] == "indexed",
                args[0] == "offline",
            )
            .await
        }
        Some("window" | "lookup" | "ocr") => live(100, None).await,
        Some("model" | "sample") if args.len() == 3 => {
            let p = PROVIDERS
                .into_iter()
                .find(|p| p.label().eq_ignore_ascii_case(&args[1]))
                .context("Unknown provider")?;
            let model = Model::new(p, args[2].clone())?;
            if args[0] == "sample" {
                sample(model).await
            } else {
                live(10, Some(model)).await
            }
        }
        None | Some("cpu") => cpu(),
        _ => anyhow::bail!(
            "usage: latency [private [ROUNDS] | web QUERY [OLLAMA_MODEL] | mic | speaker | flow-fixture ORDER | replay FILE... | voice-fixture ORDER CONFIRM | reuse | shortcuts | offline COUNT | desktop COUNT | indexed COUNT | external COUNT | speak | voice-check | cpu | lookup | ocr | window | model PROVIDER MODEL_ID | sample PROVIDER MODEL_ID]"
        ),
    }
}
