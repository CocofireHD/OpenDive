use crate::{
    capture::Feed,
    frame::Frame,
    local,
    lookup::Lookup,
    model::{Action, Model},
    target::{Target, cursor},
    voice,
};
use anyhow::{Context, Result, ensure};
use std::{
    sync::mpsc,
    time::{Duration, Instant},
};
use tokio::{sync::oneshot, task::JoinHandle, time::timeout};
use windows_sys::Win32::UI::WindowsAndMessaging::{PostMessageW, WM_APP};

pub const WAKE: u32 = WM_APP + 2;
const REVIEW: Duration = Duration::from_secs(15);
pub const LIMIT: usize = 6;

#[derive(Clone)]
pub struct Task {
    pub automatic: bool,
    pub history: Vec<Action>,
    pub instruction: String,
    pub model: Option<Model>,
    pub local_name: Option<String>,
    pub voice: bool,
    pub text_only: bool,
    pub continue_after: bool,
    pub preview_only: bool,
}

pub struct Preview {
    pub action: Action,
    pub point: Option<(i32, i32)>,
    pub timing: String,
    pub more: bool,
    pub automatic: bool,
    pub approval: Option<oneshot::Sender<()>>,
}

pub enum Event {
    Completed(&'static str),
    Guidance(String, String, Option<(i32, i32)>),
    Review(Preview),
    Write(usize, oneshot::Sender<()>),
    Approved(Action, Option<(i32, i32)>, oneshot::Sender<Instant>),
    End(String),
}

struct Out {
    tx: mpsc::Sender<Event>,
    ui: isize,
}
impl Out {
    fn send(&self, event: Event) -> Result<()> {
        self.tx
            .send(event)
            .map_err(|_| anyhow::anyhow!("Session closed"))?;
        unsafe {
            PostMessageW(self.ui as _, WAKE, 0, 0);
        }
        Ok(())
    }
}

// Once partial speech is available, overlap local screen understanding
// with dictation. Keep a single slot, verify every pixel at use time and
// close the producer as soon as the user pauses, corrects or leaves.
pub type Warm = tokio::sync::watch::Receiver<Option<std::sync::Arc<local::Observation>>>;
pub fn warm(target: Target) -> Warm {
    let (tx, rx) = tokio::sync::watch::channel(None);
    tokio::spawn(async move {
        let start = Instant::now();
        while !tx.is_closed() && start.elapsed() < Duration::from_secs(12) {
            let prev = tx.borrow().clone();
            let shot = tokio::task::spawn_blocking(move || -> Result<_> {
                target.check()?;
                if let Some(obs) = prev {
                    local::observe_again(target.hwnd, obs)
                } else {
                    local::observe(target.hwnd).map(std::sync::Arc::new)
                }
            })
            .await;
            let Ok(Ok(obs)) = shot else { break };
            if tx.send(Some(obs)).is_err() {
                break;
            }
            tokio::select! {_=tx.closed()=>break,_=tokio::time::sleep(Duration::from_millis(300))=>{}}
        }
    });
    rx
}
async fn current(
    target: Target,
    cache: &mut Option<Warm>,
) -> Result<std::sync::Arc<local::Observation>> {
    let initial = cache.take().and_then(|c| c.borrow().clone());
    tokio::task::spawn_blocking(move || {
        target.check()?;
        match initial {
            Some(obs) => local::observe_again(target.hwnd, obs),
            None => local::observe(target.hwnd).map(std::sync::Arc::new),
        }
    })
    .await?
}

// Scoped to read-only highlights. A quick press and release between timer ticks
// must dismiss the annotation too. Never retain input data or swallow events.
static DISMISSED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
struct DismissHook(windows_sys::Win32::UI::WindowsAndMessaging::HHOOK);
impl Drop for DismissHook {
    fn drop(&mut self) {
        unsafe {
            windows_sys::Win32::UI::WindowsAndMessaging::UnhookWindowsHookEx(self.0);
        }
    }
}
unsafe extern "system" fn dismiss(code: i32, wp: usize, lp: isize) -> isize {
    use windows_sys::Win32::UI::WindowsAndMessaging::*;
    if code >= 0 && matches!(wp as u32, WM_LBUTTONDOWN | WM_RBUTTONDOWN | WM_MOUSEWHEEL) {
        DISMISSED.store(true, std::sync::atomic::Ordering::Relaxed);
    }
    unsafe { CallNextHookEx(std::ptr::null_mut(), code, wp, lp) }
}
pub struct Session {
    dismissal: Option<DismissHook>,
    job: JoinHandle<()>,
    pub events: mpsc::Receiver<Event>,
    pub target: Target,
    pub origin: (i32, i32),
    pub review: Option<Preview>,
    pub count: usize,
    pub written: usize,
    pub task: Task,
    pub deadline: Instant,
}

impl Session {
    pub fn start(target: Target, task: Task, http: reqwest::Client, ui: isize) -> Result<Self> {
        Self::start_cached(target, task, http, ui, None)
    }
    pub fn start_cached(
        target: Target,
        task: Task,
        http: reqwest::Client,
        ui: isize,
        cache: Option<Warm>,
    ) -> Result<Self> {
        let origin = cursor()?;
        let (tx, events) = mpsc::channel();
        let out = Out { tx, ui };
        let spec = task.clone();
        let job = tokio::spawn(async move {
            let result = run(&out, target, spec, http, cache, origin).await;
            let info = match result {
                Ok(message) => message,
                Err(e) => format!("{e:#}"),
            };
            let _ = out.send(Event::End(info));
        });
        let duration = if task.voice { 55 } else { 38 };
        Ok(Self {
            dismissal: None,
            job,
            events,
            target,
            origin,
            review: None,
            count: 0,
            written: 0,
            task,
            deadline: Instant::now() + Duration::from_secs(duration),
        })
    }

    pub fn watch_click(&mut self) {
        use windows_sys::Win32::UI::WindowsAndMessaging::*;
        DISMISSED.store(false, std::sync::atomic::Ordering::Relaxed);
        unsafe {
            let module =
                windows_sys::Win32::System::LibraryLoader::GetModuleHandleW(std::ptr::null());
            let hook = SetWindowsHookExW(WH_MOUSE_LL, Some(dismiss), module, 0);
            self.dismissal = (!hook.is_null()).then(|| DismissHook(hook));
        }
    }
    pub fn marking(&self) -> bool {
        self.review
            .as_ref()
            .is_some_and(|p| p.point.is_some() && !p.action.executable())
    }
    pub fn guard(&self) -> Result<()> {
        ensure!(Instant::now() < self.deadline, "Timed out.");
        if self.marking() {
            ensure!(
                !DISMISSED.load(std::sync::atomic::Ordering::Relaxed),
                "Highlight removed."
            );
            use windows_sys::Win32::UI::Input::KeyboardAndMouse::*;
            ensure!(
                unsafe { GetAsyncKeyState(VK_LBUTTON as i32) } >= 0
                    && self.target.same_window(Target::foreground()?),
                "Highlight removed."
            );
            return Ok(());
        }
        let read_only = self.task.preview_only
            || matches!(
                crate::intent::parse(&self.task.instruction),
                crate::intent::Intent::Label { guide: true, .. }
            );
        ensure!(
            read_only || cursor()? == self.origin,
            "Pointer moved. You have control again."
        );
        // An accessibility selection can move keyboard focus to the new
        // tab before its provider reports success. Keep the window pinned.
        // Each actual input still checks the exact focus at dispatch.
        if self
            .review
            .as_ref()
            .is_some_and(|p| p.approval.is_none() && matches!(p.action, Action::Click { .. }))
            && self.task.instruction.starts_with("Klicke auf tab ")
        {
            ensure!(
                self.target.same_window(Target::foreground()?),
                "Window changed."
            );
            return Ok(());
        }
        self.target.check()
    }

    pub fn approve(&mut self) -> Result<()> {
        self.guard()?;
        let tx = self
            .review
            .as_mut()
            .and_then(|r| r.approval.take())
            .context("No action awaiting approval")?;
        tx.send(())
            .map_err(|_| anyhow::anyhow!("Preview expired"))?;
        self.deadline = Instant::now() + Duration::from_secs(12);
        Ok(())
    }
}
impl Drop for Session {
    fn drop(&mut self) {
        self.job.abort();
    }
}

fn explicit_click(s: &str) -> bool {
    matches!(
        crate::intent::parse(s),
        crate::intent::Intent::Label {
            explicit: true,
            guide: false,
            ..
        }
    )
}
async fn named(target: Target, name: &str) -> Result<(i32, i32)> {
    let label = name.to_owned();
    tokio::task::spawn_blocking(move || Lookup::new()?.find(target.hwnd, &label)).await?
}

async fn navigation(target: Target, name: &str) -> Result<(i32, i32)> {
    let label = name.to_owned();
    tokio::task::spawn_blocking(move || Lookup::new()?.navigation(target.hwnd, &label)).await?
}
fn fresh(feed: &Feed, source: &Frame, action: &Action) -> Result<()> {
    ensure!(
        source.compatible(feed.latest()?.as_ref(), action.point()),
        "Window contents changed. Try again."
    );
    Ok(())
}

struct Proposal {
    action: Action,
    point: Option<(i32, i32)>,
    detail: String,
    proof: Proof,
}
enum Proof {
    Name(String),
    Control(crate::controls::Control),
    Tab(String, crate::controls::Control),
    Ocr(std::sync::Arc<local::Observation>),
    Pixels(std::sync::Arc<Frame>),
    Scroll((i32, i32)),
    Direct,
}
impl Proposal {
    fn at(point: (i32, i32), guide: bool, detail: String, proof: Proof) -> Self {
        Self {
            action: if guide {
                Action::Point { x: 0, y: 0 }
            } else {
                Action::Click { x: 0, y: 0 }
            },
            point: Some(point),
            detail,
            proof,
        }
    }
}

// A recognized command is a complete task. It cannot fall through to a paid
// second step after a successful click, scroll or literal input.
async fn shortcut(
    target: Target,
    task: &Task,
    http: &reqwest::Client,
    cache: &mut Option<Warm>,
) -> Result<Option<Proposal>> {
    use crate::intent::{Intent, hint, parse};
    let (name, guide, explicit) = match parse(&task.instruction) {
        Intent::Type(text) if !task.preview_only => {
            // The local path can also insert a bounded answer into a named editor.
            Action::parse(&serde_json::json!({"action":"answer","text":text}).to_string())?;
            let action = Action::Type {
                text: text.to_owned(),
            };
            tokio::task::spawn_blocking(move || Lookup::new()?.check_edit(target.hwnd)).await??;
            return Ok(Some(Proposal {
                action,
                point: None,
                detail: "Local input".into(),
                proof: Proof::Direct,
            }));
        }
        Intent::Scroll(steps) if !task.preview_only => {
            let pos = cursor()?;
            let found = timeout(
                Duration::from_millis(220),
                tokio::task::spawn_blocking(move || Lookup::new()?.scroll_area(target, pos)),
            )
            .await;
            let (point, proof) = match found {
                Ok(Ok(Ok(p))) => (p, Proof::Scroll(pos)),
                _ => (target.scroll_point()?, Proof::Direct),
            };
            return Ok(Some(Proposal {
                action: Action::Scroll {
                    x: 500,
                    y: 500,
                    steps,
                },
                point: Some(point),
                detail: "Local".into(),
                proof,
            }));
        }
        Intent::Label {
            name,
            guide,
            explicit,
        } => (name, guide || task.preview_only, explicit),
        _ => anyhow::bail!("Choose Auto to type or scroll."),
    };
    if let Some(want) = crate::media::Playback::parse(&task.instruction) {
        let controls = crate::controls::buttons(target).await.unwrap_or_default();
        let mut buttons = controls.iter().filter(|c| c.playback() == Some(want));
        if let Some(c) = buttons.next() {
            ensure!(
                buttons.next().is_none(),
                "Multiple players visible. Select the one to use."
            );
            return Ok(Some(Proposal::at(
                c.center,
                guide,
                format!("Player · {}", c.name),
                Proof::Control(c.clone()),
            )));
        }
        if task.automatic
            && !guide
            && let Some(msg) = crate::media::change(target, want).await?
        {
            return Ok(Some(Proposal {
                action: Action::Answer { text: msg.into() },
                point: None,
                detail: "Windows Media".into(),
                proof: Proof::Direct,
            }));
        }
        if controls.iter().any(|c| c.playback().is_some()) {
            anyhow::bail!(match want {
                crate::media::Playback::Pause => "Player already shows Play. Leaving it paused.",
                crate::media::Playback::Play => "Player already shows Pause. Leaving it playing.",
            });
        }
        anyhow::bail!("No controllable player in the active window.");
    }
    if let Some(label) = crate::settings::get().label(name, explicit && guide) {
        // Match literal label text only. Never feed an alias back through the
        // task parser or let the configured string become a click or input.
        let point = named(target, label).await?;
        return Ok(Some(Proposal::at(
            point,
            true,
            format!("Windows · {label}"),
            Proof::Name(label.into()),
        )));
    }
    if explicit && let Some(query) = name.strip_prefix("tab ") {
        let tab = crate::controls::tab(target, query).await?;
        return Ok(Some(Proposal::at(
            tab.center,
            guide,
            format!("Tab · {}", tab.name),
            Proof::Tab(query.into(), tab),
        )));
    }
    if explicit && let Some(s) = crate::controls::selector(name) {
        let c = crate::controls::ordinal(target, s).await?;
        return Ok(Some(Proposal::at(
            c.center,
            guide,
            format!("Windows · {}", c.name),
            Proof::Control(c),
        )));
    }
    if task.model.is_some() && !explicit && name.split_whitespace().count() > 3 {
        return Ok(None);
    }
    let named_query = async {
        if explicit && !guide && crate::flow::navigation(name) {
            navigation(target, name).await
        } else {
            named(target, name).await
        }
    };
    if let Ok(Ok(p)) = timeout(Duration::from_millis(180), named_query).await {
        return Ok(Some(Proposal::at(
            p,
            guide,
            format!("Windows · {name}"),
            Proof::Name(name.into()),
        )));
    }
    if explicit
        && let Ok(items) = crate::controls::snapshot(target, false).await
        && !items.is_empty()
    {
        let mut labels: Vec<_> = items.iter().map(|c| c.label()).collect();
        if let Some(i) = hint(name, &labels)? {
            let c = items[i].clone();
            return Ok(Some(Proposal::at(
                c.center,
                guide,
                format!("Windows · {}", c.name),
                Proof::Control(c),
            )));
        }
        if guide
            && task.text_only
            && let Some(model) = &task.model
        {
            labels.truncate(500);
            for l in &mut labels {
                l.text = l.text.chars().take(64).collect();
            }
            target.check()?;
            if let Some(i) = model.locate(http, &task.instruction, &labels).await? {
                let c = items[i].clone();
                ensure!(
                    crate::controls::snapshot(target, false).await?.contains(&c),
                    "Target moved."
                );
                return Ok(Some(Proposal::at(
                    c.center,
                    true,
                    format!("{} · {}", model.destination(), c.name),
                    Proof::Control(c),
                )));
            }
        }
    }
    if task.model.is_some() {
        return Ok(None);
    }
    let obs = current(target, cache).await?;
    let i = hint(name, &obs.labels)?
        .with_context(||{
            let query:String=name.chars().take(55).collect();
            if explicit {
                format!("„{query}“ ist in diesem Fenster nicht sichtbar. Nenne die Beschriftung des Elements.")
            } else {
                format!("Couldn’t find “{query}”. Try “Open YouTube” or “Click Help”.")
            }
        })?;
    let label = &obs.labels[i];
    let exact = label.text.to_lowercase() == name.to_lowercase();
    local::recheck(target.hwnd, &obs, label.center)?;
    Ok(Some(Proposal::at(
        label.center,
        guide || (!exact && !explicit),
        format!("OCR · {}", label.text),
        Proof::Ocr(obs),
    )))
}

async fn run(
    out: &Out,
    mut target: Target,
    task: Task,
    http: reqwest::Client,
    mut cache: Option<Warm>,
    origin: (i32, i32),
) -> Result<String> {
    if task.automatic
        && !task.preview_only
        && let Some(result) = crate::browse::foreground(target, &task.instruction, origin).await?
    {
        out.send(Event::Completed(result))?;
        std::future::pending::<()>().await;
    }
    if let Some(model) = &task.local_name {
        ensure!(
            task.preview_only && task.model.is_none() && !task.continue_after,
            "Voice search can only highlight."
        );
        return screen(out, target, &task, &http, model).await;
    }
    let mut start = Instant::now();
    let mut local_result = shortcut(target, &task, &http, &mut cache).await?;
    if let Some(Proposal {
        action: Action::Answer { .. },
        proof: Proof::Direct,
        ..
    }) = &local_result
        && let Some(want) = crate::media::Playback::parse(&task.instruction)
    {
        out.send(Event::Completed(want.result()))?;
        std::future::pending::<()>().await;
    }
    let mut history = task.history.clone();
    let mut previous: Option<Proof> = None;
    let mut feed = None;
    let mut requests = 0;
    for step in 1..=LIMIT {
        target.check()?;
        let mut proposal = if let Some(local) = local_result.take() {
            local
        } else {
            let model = task.model.as_ref().context("No provider selected.")?;
            let update = |s: &str| {
                let _ = out.send(Event::Guidance("Answering …".into(), s.into(), None));
            };
            let progress = |n: usize| {
                out.send(Event::Guidance(
                    format!(
                        "{} · Anfrage {n} von {}",
                        model.destination(),
                        if task.continue_after { LIMIT } else { 1 }
                    ),
                    "Waiting for a reply. Move the pointer to cancel.".into(),
                    None,
                ))
            };
            if task.text_only {
                // Read the interactive tree and the rendered text in parallel.
                // IDs in the compact prompt map back to immutable local evidence.
                let searched = task.local_name.is_some()
                    || matches!(
                        crate::intent::parse(&task.instruction),
                        crate::intent::Intent::Label {
                            guide: true,
                            explicit: true,
                            ..
                        }
                    );
                let (obs, mut tree) = tokio::join!(current(target, &mut cache), async {
                    if searched {
                        Vec::new()
                    } else {
                        crate::controls::snapshot(target, false)
                            .await
                            .unwrap_or_default()
                    }
                });
                let obs = obs?;
                tree.truncate(40);
                let mut rows: Vec<_> = tree.iter().map(|c| c.label()).collect();
                for label in &obs.labels {
                    if rows.len() >= 80 {
                        break;
                    }
                    if !tree
                        .iter()
                        .any(|c| c.name.eq_ignore_ascii_case(&label.text))
                    {
                        rows.push(label.clone());
                    }
                }
                for label in &mut rows {
                    label.text = label.text.chars().take(78).collect();
                }
                let lines = rows.as_slice();
                if let Some(Proof::Ocr(old)) = previous.take() {
                    ensure!(
                        !old.labels
                            .iter()
                            .map(|l| &l.text)
                            .eq(obs.labels.iter().map(|l| &l.text)),
                        "Text unchanged. No further request sent."
                    );
                }
                // Exact label commands still work if UI Automation is unavailable.
                let direct = if step == 1
                    && let crate::intent::Intent::Label { name, guide, .. } =
                        crate::intent::parse(&task.instruction)
                {
                    let mut matches = lines
                        .iter()
                        .enumerate()
                        .filter(|(_, l)| l.text.eq_ignore_ascii_case(name));
                    matches
                        .next()
                        .filter(|_| matches.next().is_none())
                        .map(|(i, _)| {
                            (
                                if guide {
                                    Action::Point { x: 0, y: 0 }
                                } else {
                                    Action::Click { x: 0, y: 0 }
                                },
                                Some(i),
                            )
                        })
                } else {
                    None
                };
                let (action, id) = if let Some(pair) = direct {
                    pair
                } else {
                    target.check()?;
                    requests += 1;
                    progress(requests)?;
                    if matches!(
                        crate::intent::parse(&task.instruction),
                        crate::intent::Intent::Label { guide: true, .. }
                    ) {
                        let found = model
                            .locate(&http, &task.instruction, lines)
                            .await?
                            .context("No matching control visible. Open its menu first.")?;
                        (Action::Point { x: 0, y: 0 }, Some(found))
                    } else {
                        model
                            .labels_live(&http, &task.instruction, &history, lines, update)
                            .await?
                    }
                };
                target.check()?;
                let point = id.map(|i| lines[i].center);
                let proof = if let Some(c) = id.and_then(|i| tree.get(i)) {
                    ensure!(
                        crate::controls::snapshot(target, false).await?.contains(c),
                        "Target no longer visible."
                    );
                    Proof::Control(c.clone())
                } else {
                    if let Some(p) = point {
                        local::recheck(target.hwnd, &obs, p)?;
                    }
                    Proof::Ocr(obs)
                };
                let detail =
                    id.map_or_else(|| "Text".into(), |i| format!("Text · {}", lines[i].text));
                ensure!(
                    !history.iter().any(
                        |a| matches!(a,Action::Answer{text} if text==&format!("Clicked {detail}"))
                    ),
                    "Already done. Check the result."
                );
                Proposal {
                    action,
                    point,
                    detail,
                    proof,
                }
            } else {
                if feed.is_none() {
                    feed = Some(Feed::start(
                        target.hwnd,
                        (target.bounds.w, target.bounds.h),
                    )?);
                }
                let stream = feed.as_mut().context("Capture unavailable")?;
                let frame = timeout(Duration::from_secs(4), stream.after(start))
                    .await
                    .context("No new window image.")??;
                if let Some(Proof::Pixels(old)) = previous.take() {
                    ensure!(
                        !old.compatible(&frame, None),
                        "Image unchanged. No further request sent."
                    );
                }
                let encoded = frame.encode(model.provider.codec())?;
                let body = model.body(&task.instruction, &history, &encoded);
                drop(encoded);
                tokio::task::yield_now().await;
                target.check()?;
                requests += 1;
                progress(requests)?;
                let action = model.send_live(&http, body, update).await?;
                fresh(stream, &frame, &action)?;
                let point = action.point().map(|pos| target.bounds.point(pos));
                Proposal {
                    action,
                    point,
                    detail: "Image".into(),
                    proof: Proof::Pixels(frame),
                }
            }
        };
        target.check()?;
        let point = proposal.point;
        // The UI first moves its overlay out of the way, then checks the hit.
        // Dispatch performs an independent final hit test.
        if task.preview_only
            || matches!(
                crate::intent::parse(&task.instruction),
                crate::intent::Intent::Label { guide: true, .. }
            )
        {
            proposal.action = guidance(proposal.action);
        }
        let a = proposal.action;
        if task.automatic && explicit_click(&task.instruction) && matches!(a, Action::Point { .. })
        {
            anyhow::bail!("Ambiguous target. Nothing clicked.");
        }
        if let Action::Type { text } = &a {
            ensure!(
                task.instruction.contains(text.as_str()),
                "Only text from your request is allowed."
            );
        }
        let (tx, rx) = oneshot::channel();
        let timing = format!(
            "{} ms  ·  {} API  ·  {}",
            start.elapsed().as_millis(),
            requests,
            proposal.detail
        );
        let more = task.continue_after && requests > 0 && step < LIMIT;
        let nav = match (&a, &proposal.proof) {
            (Action::Click { .. }, Proof::Control(c)) => Some(c.name.clone()),
            (Action::Click { .. }, Proof::Name(name)) => Some(name.clone()),
            (Action::Click { .. }, Proof::Ocr(_)) => proposal
                .detail
                .strip_prefix("Text · ")
                .or_else(|| proposal.detail.strip_prefix("OCR · "))
                .map(str::to_owned),
            _ => None,
        };
        let auto_label = nav.filter(|s| crate::flow::navigation(s));
        let automatic = match (&a, &proposal.proof) {
            (Action::Type { .. }, Proof::Direct) => {
                tokio::task::spawn_blocking(move || Lookup::new()?.can_dictate(target.hwnd))
                    .await?
                    .is_ok()
            }
            (Action::Scroll { .. }, _) => true,
            (Action::Click { .. }, Proof::Tab(..)) => true,
            (Action::Click { .. }, Proof::Control(c)) if c.video() => true,
            (Action::Click { .. }, Proof::Control(c))
                if c.playback().is_some()
                    && c.playback() == crate::media::Playback::parse(&task.instruction) =>
            {
                true
            }
            (Action::Click { .. }, Proof::Control(_))
                if auto_label.is_some() && explicit_click(&task.instruction) =>
            {
                true
            }
            (Action::Click { .. }, Proof::Name(_))
                if auto_label.is_some() && explicit_click(&task.instruction) =>
            {
                true
            }
            (Action::Click { .. }, _) => {
                if let Some(label) = &auto_label {
                    navigation(target, label).await.ok() == point && point.is_some()
                } else {
                    false
                }
            }
            _ => false,
        };
        #[cfg(feature = "desktop-test")]
        if matches!(a, Action::Type { .. }) && !automatic {
            tokio::task::spawn_blocking(move || Lookup::new()?.can_dictate(target.hwnd)).await??;
        }
        out.send(Event::Review(Preview {
            automatic,
            action: a.clone(),
            point,
            timing,
            more,
            approval: a.executable().then_some(tx),
        }))?;
        if !a.executable() {
            std::future::pending::<()>().await;
        }
        timeout(REVIEW, rx).await.context("Preview expired")??;
        match &proposal.proof {
            Proof::Tab(query, c) => {
                let origin = cursor()?;
                let fresh = crate::controls::tab(target, query).await?;
                ensure!(c.still_matches(&fresh), "Tab changed. Task stopped.");
                let (tx, rx) = oneshot::channel();
                tokio::task::spawn_blocking(move || {
                    let result = Lookup::new().and_then(|api| {
                        api.select_tab(target.hwnd, &fresh.name, fresh.center, || {
                            ensure!(
                                !tx.is_closed() && cursor()? == origin,
                                "Tab switch canceled."
                            );
                            target.check()?;
                            target.hit(fresh.center)
                        })
                    });
                    let _ = tx.send(result);
                });
                if rx.await?? {
                    out.send(Event::Completed("Tab is active."))?;
                    std::future::pending::<()>().await;
                }
            }
            Proof::Control(c) => {
                let fresh = if c.playback().is_some() {
                    crate::controls::buttons(target).await?
                } else {
                    crate::controls::snapshot(target, c.video()).await?
                };
                ensure!(fresh.iter().any(|v| c.still_matches(v)), "Target moved.");
            }
            Proof::Name(_) if automatic => {}
            Proof::Name(name) => {
                ensure!(Some(named(target, name).await?) == point, "Target moved.")
            }
            Proof::Ocr(obs) => local::recheck(target.hwnd, obs, point.context("No target")?)?,
            Proof::Pixels(frame) => fresh(feed.as_ref().context("No capture")?, frame, &a)?,
            Proof::Scroll(origin) => {
                let origin = *origin;
                let point = point.context("No scroll area")?;
                let Action::Scroll { steps, .. } = a else {
                    anyhow::bail!("Invalid scroll request.")
                };
                let (tx, rx) = oneshot::channel();
                tokio::task::spawn_blocking(move || {
                    let result = Lookup::new().and_then(|api| {
                        api.scroll_native(target, origin, point, steps, || tx.is_closed())
                    });
                    let _ = tx.send(result);
                });
                if rx.await?? {
                    out.send(Event::Completed(if steps > 0 {
                        "Scrolled up."
                    } else {
                        "Scrolled down."
                    }))?;
                    std::future::pending::<()>().await;
                }
            }
            Proof::Direct => {}
        }
        if automatic
            && !matches!(proposal.proof, Proof::Control(_))
            && let Some(label) = auto_label
        {
            ensure!(
                Some(navigation(target, &label).await?) == point,
                "Target moved."
            );
        }
        if matches!(a, Action::Type { .. }) {
            tokio::task::spawn_blocking(move || {
                if automatic {
                    Lookup::new()?.can_dictate(target.hwnd)
                } else {
                    Lookup::new()?.check_edit(target.hwnd)
                }
            })
            .await??;
            if let Proof::Pixels(frame) = &proposal.proof {
                fresh(feed.as_ref().context("No capture")?, frame, &a)?;
            }
        }
        if let Action::Type { text } = &a {
            // Some modern editors coalesce a whole batch of Unicode packets
            // into repeated characters. Give each scalar its own UI turn.
            for (i, _) in text.chars().enumerate() {
                let (tx, rx) = oneshot::channel();
                out.send(Event::Write(i, tx))?;
                rx.await?;
                tokio::time::sleep(Duration::from_millis(14)).await;
            }
            let expected = text.clone();
            tokio::task::spawn_blocking(move || -> Result<()> {
                let api = Lookup::new()?;
                for delay in [30, 80, 160, 240] {
                    std::thread::sleep(Duration::from_millis(delay));
                    target.check()?;
                    if api.matches_insert(target.hwnd, &expected).unwrap_or(false) {
                        return Ok(());
                    }
                }
                anyhow::bail!(
                    "Could not confirm the input. Check the text. Remaining steps stopped."
                )
            })
            .await??;
        }
        previous = Some(proposal.proof);
        let (tx, rx) = oneshot::channel();
        out.send(Event::Approved(a.clone(), point, tx))?;
        let sent = rx.await?;
        if !more {
            return Ok(format!("Sent {step} action(s). Check the window."));
        }
        history.push(if task.text_only {
            Action::Answer {
                text: format!("Clicked {}", proposal.detail),
            }
        } else {
            a
        });
        start = sent;
        tokio::time::sleep(Duration::from_millis(if task.text_only { 120 } else { 55 })).await;
        let next = Target::foreground()?;
        ensure!(next.same_window(target), "Window changed.");
        target = next;
    }
    unreachable!()
}

fn guidance(action: Action) -> Action {
    match action {
        Action::Click { x, y } | Action::Scroll { x, y, .. } => Action::Point { x, y },
        Action::Type { .. } => Action::Answer {
            text: "Choose Auto to type.".into(),
        },
        other => other,
    }
}

async fn observe(target: Target) -> Result<local::Observation> {
    tokio::task::spawn_blocking(move || {
        target.check()?;
        local::observe(target.hwnd)
    })
    .await?
}

// A voice session can reuse OCR results only for an identical client area.
// Each utterance still needs a fresh capture and a final target check.
struct VoiceCache {
    initial: std::sync::Arc<local::Observation>,
    index: Option<std::sync::Arc<local::Index>>,
}
async fn suggest(
    target: Target,
    http: &reqwest::Client,
    model: &str,
    query: String,
    start: Instant,
    cache: Option<VoiceCache>,
) -> Result<Event> {
    let mic = cache.is_some();
    let (obs, index) = if let Some(cache) = cache {
        let obs = tokio::task::spawn_blocking(move || {
            target.check()?;
            local::observe_again(target.hwnd, cache.initial)
        })
        .await??;
        (obs, cache.index)
    } else {
        (std::sync::Arc::new(observe(target).await?), None)
    };
    target.check()?;
    let (index, route) = if let Some(index) = crate::intent::hint(&query, &obs.labels)? {
        (index, "OCR")
    } else {
        ensure!(!model.is_empty(), "No unique match. Say the exact label.");
        let m = match index {
            Some(idx) => idx.locate(http, &query, &obs.labels).await?,
            None => local::locate(http, model, &query, &obs.labels).await?,
        };
        (m.index, "Local model")
    };
    let label = &obs.labels[index];
    target.check()?;
    local::recheck(target.hwnd, &obs, label.center)?;
    let title = if mic {
        format!(
            "Listening · {route} · {} ms · Say “Stop” to end",
            start.elapsed().as_millis()
        )
    } else {
        format!(
            "{route} · {} ms · Move the pointer to dismiss",
            start.elapsed().as_millis()
        )
    };
    Ok(Event::Guidance(
        title,
        format!("{query}    /    {}", label.text),
        Some(label.center),
    ))
}

async fn screen(
    out: &Out,
    target: Target,
    task: &Task,
    http: &reqwest::Client,
    model: &str,
) -> Result<String> {
    if !task.voice {
        out.send(
            suggest(
                target,
                http,
                model,
                task.instruction.clone(),
                Instant::now(),
                None,
            )
            .await?,
        )?;
        tokio::time::sleep(Duration::from_secs(12)).await;
        return Ok("Preview ended.".into());
    }
    let initial = std::sync::Arc::new(observe(target).await?);
    let labels = initial.labels.iter().map(|l| l.text.clone()).collect();
    target.check()?;
    let mut rx = voice::listen(labels, task.instruction.clone())?;
    let mut index = None;
    // Exact-label sessions can run without Ollama. With registered phrases,
    // prepare the label vectors concurrently with the speech recognizer.
    let mut preparing = !model.is_empty() && !task.instruction.trim().is_empty();
    let preparation = local::Index::prepare(http, model, &initial.labels);
    tokio::pin!(preparation);
    // At most one inference may publish a result. A new final utterance
    // replaces the outstanding work and stop drops the entire future.
    let mut pending: std::pin::Pin<
        Box<dyn std::future::Future<Output = Result<Event>> + Send + '_>,
    > = Box::pin(std::future::pending());
    loop {
        tokio::select! {
            biased;
            heard=rx.recv()=>match heard {
                Some(voice::Heard::Ready)=>out.send(Event::Guidance("Listening · Say “Stop” or move the pointer".into(),"Say a visible label or a search term.".into(),None))?,
                Some(voice::Heard::Partial(text))=>out.send(Event::Guidance("Listening · Say “Stop” to end".into(),text,None))?,
                Some(voice::Heard::Request(text,time))=>{
                    pending=Box::pin(suggest(target,http,model,text,time.result,Some(VoiceCache{initial:initial.clone(),index:index.clone()})));
                }
                Some(voice::Heard::Stop) | None=>return Ok("Mic off.".into()),
                Some(voice::Heard::Closed(reason))=>return Ok(reason),
            },
            result=&mut preparation,if preparing=>{
                preparing=false;
                index=result.ok().map(std::sync::Arc::new);
            },
            result=&mut pending=>{
                pending=Box::pin(std::future::pending());
                target.check()?;
                out.send(result.unwrap_or_else(|e|Event::Guidance("Listening · Say “Stop” to end".into(),format!("{e:#}"),None)))?;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn read_only_never_executes() {
        for a in [
            Action::Click { x: 1, y: 1 },
            Action::Scroll {
                x: 2,
                y: 2,
                steps: 1,
            },
            Action::Type { text: "abc".into() },
        ] {
            assert!(!guidance(a).executable());
        }
    }
}
