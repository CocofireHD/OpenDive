#![windows_subsystem = "windows"]
use anyhow::{Context, Result, bail, ensure};
use opendive::flow::{self, Step};
use opendive::model::Action;
use opendive::session;
use opendive::{
    live::{self, Command, Early, Live, Phase},
    speech::{Listener, Speech},
};
use opendive::{
    model::{self, PROVIDERS},
    target::{Target, cursor},
};
use opendive::{privacy, research, ui, web};
use session::{Event, Session, Task};
use std::{
    ptr::null_mut,
    time::{Duration, Instant},
};
use ui::{Panel, wide};
use windows_sys::{
    Win32::UI::{Input::KeyboardAndMouse::*, WindowsAndMessaging::*},
    core::w,
};

const SUMMON: i32 = 4;
const MIC_KEY: i32 = 5;
const ONE_KEY: i32 = 6;
const START: i32 = 1;
const STOP: i32 = 2;

struct Background {
    screen: bool,
    rx: tokio::sync::oneshot::Receiver<Result<String>>,
}
struct App {
    panel: Panel,
    questions: research::Dialogue,
    work: opendive::work::Work,
    background: Option<Background>,
    context: opendive::conversation::Conversation,
    sketch: Option<tokio::sync::oneshot::Receiver<Result<opendive::diagram::Diagram>>>,
    last_sketch: Option<opendive::diagram::Diagram>,
    live: Option<Live>,
    armed: Option<(Task, Instant)>,
    running: Option<Session>,
    client: reqwest::Client,
    settling: Option<Instant>,
}

impl App {
    fn reset(&mut self, info: &str) {
        self.background = None;
        self.sketch = None;
        self.last_sketch = None;
        if privacy::active() || self.work.working() || self.live.as_ref().is_some_and(|l| !l.typed)
        {
            self.work = Default::default();
        }
        if privacy::active() || self.live.as_ref().is_some_and(|l| !l.typed) {
            self.context.clear();
            self.questions = Default::default();
        }
        self.live = None;
        self.running = None;
        self.armed = None;
        self.settling = None;
        unsafe {
            for id in [START, STOP] {
                UnregisterHotKey(self.panel.main, id);
            }
            KillTimer(self.panel.main, 1);
        }
        if self.panel.quick.take().is_some() {
            self.panel.refresh();
        }
        if privacy::active() {
            self.panel.forget();
            self.panel.preload();
            // The one visible answer is the sole transient output after reset.
            // If a timer cannot be installed, do not leave it on display.
            if unsafe {
                SetTimer(
                    self.panel.main,
                    ui::FORGET,
                    opendive::settings::get().answer_seconds * 1000,
                    None,
                )
            } == 0
            {
                self.panel.show("");
                return;
            }
        }
        self.panel.show(info);
    }

    fn finish(&mut self, info: &str) {
        self.background = None;
        self.sketch = None;
        if self.live.as_ref().is_some_and(|l| l.typed) {
            self.reset(info);
            return;
        }
        self.running = None;
        self.settling = None;
        if let Some(live) = &mut self.live {
            if let Some(e) = &mut live.early {
                if e.phase == Phase::Running {
                    e.phase = Phase::Failed;
                } else if e.phase == Phase::Waiting {
                    live.early = None;
                }
            }
            live.pending.clear();
            live.cache = None;
            live.flow = None;
            live.prior = None;
            self.panel.live("Hört zu", info, None);
        } else {
            self.reset(info);
        }
    }

    fn answer(&mut self, text: &str) {
        let pending = self.live.as_mut().map(|l| std::mem::take(&mut l.pending));
        self.finish(text);
        if let Some(live) = &mut self.live {
            live.pending = pending.unwrap_or_default();
            let speak = live.pending.is_empty() && self.panel.speak && live.listener.reply(text);
            if speak {
                live.speaking = Some(text.to_owned());
            }
            self.panel.live(
                if speak {
                    "Liest vor  ·  Mikrofon pausiert"
                } else {
                    "Antwort  ·  Hört zu"
                },
                text,
                None,
            );
        } else if self.panel.speak {
            let phrase = text.to_owned();
            std::thread::spawn(move || {
                let _ = opendive::reply::speak(&phrase, || false);
            });
        }
    }

    fn step_done(&mut self, result: String, origin: (i32, i32)) {
        let Some(live) = &mut self.live else { return };
        let Some(plan) = &mut live.flow else { return };
        plan.completed += 1;
        plan.origin = origin;
        plan.after = Instant::now() + Duration::from_millis(125);
        self.running = None;
        self.settling = None;
        if let Some(early) = &mut live.early
            && early.phase == Phase::Running
        {
            early.phase = Phase::Done;
            live.flow = None;
            self.panel.live("Hört weiter zu", &result, None);
            return;
        }
        if plan.queue.is_empty() {
            let count = plan.completed;
            self.answer(&if count == 1 {
                result
            } else {
                format!("{count} Schritte · {result}")
            });
        } else {
            self.panel.live(
                &format!("Schritt {} von {}", plan.completed, plan.total),
                &result,
                None,
            );
        }
    }

    /// The UI thread is the only owner of the current target. Between
    /// sessions only an explicit switch may change this identity.
    fn advance(&mut self) -> Result<()> {
        if let Some(rx) = &mut self.sketch {
            use tokio::sync::oneshot::error::TryRecvError;
            let d = match rx.try_recv() {
                Ok(value) => value?,
                Err(TryRecvError::Empty) => return Ok(()),
                Err(TryRecvError::Closed) => bail!("Zeichnung abgebrochen."),
            };
            self.sketch = None;
            if self
                .live
                .as_ref()
                .is_some_and(|l| l.template.model.as_ref().is_none_or(|m| m.local_context()))
            {
                self.context.remember(&d.title, &d.explanation);
            }
            self.answer(&d.explanation);
            self.panel.draw(&d);
            if !privacy::active() || self.live.is_some() {
                self.last_sketch = Some(d);
            }
            return Ok(());
        }
        if self.running.is_some() {
            return Ok(());
        }
        let Some(live) = &mut self.live else {
            return Ok(());
        };
        if live.flow.is_none()
            && let Some(e) = &mut live.early
            && e.phase == Phase::Waiting
            && e.since.elapsed() >= Duration::from_millis(180)
            && !live::crosses_focus_change(e.started, live.changed_at)
            && self.background.is_none()
            && live.pending.is_empty()
            && live.template.automatic
            && !live.template.preview_only
            && self.panel.mode == ui::AUTO
        {
            e.phase = Phase::Running;
            live.flow = Some(live::Plan::new([e.step.clone()].into(), cursor()?));
        }
        let Some(plan) = &mut live.flow else {
            return Ok(());
        };
        let origin = plan.origin;
        ensure!(cursor()? == origin, "Maus bewegt. Auftrag angehalten.");
        if Instant::now() < plan.after {
            return Ok(());
        }
        if let Some(until) = plan.desktop_until {
            if opendive::desktop::active() {
                live.target = Target::foreground().ok();
                self.context.focus(live.target);
                plan.desktop_until = None;
                self.step_done("Desktop ist aktiv.".into(), origin);
            } else {
                ensure!(
                    Instant::now() < until,
                    "Desktop konnte nicht aktiviert werden."
                );
            }
            return Ok(());
        }
        if let Some(job) = &mut plan.planner {
            use tokio::sync::oneshot::error::TryRecvError;
            match job.try_recv() {
                Ok(q) => {
                    plan.queue = q?;
                    plan.total = plan.queue.len();
                    plan.planner = None;
                }
                Err(TryRecvError::Empty) => return Ok(()),
                Err(TryRecvError::Closed) => bail!("Planung abgebrochen."),
            }
        }
        if let Some(job) = &mut plan.browse {
            use tokio::sync::oneshot::error::TryRecvError;
            match job.try_recv() {
                Ok(value) => {
                    plan.browse = None;
                    self.step_done(value?, origin);
                }
                Err(TryRecvError::Empty) => (),
                Err(TryRecvError::Closed) => bail!("Browse abgebrochen."),
            }
            return Ok(());
        }
        if let Some(job) = &mut plan.calculation {
            use tokio::sync::oneshot::error::TryRecvError;
            match job.try_recv() {
                Ok(value) => {
                    plan.calculation = None;
                    let result = value?;
                    if let Some((_, answer)) = result.rsplit_once(" = ") {
                        self.context.number(answer);
                        plan.answer = Some(answer.to_string());
                    }
                    self.step_done(result, origin);
                }
                Err(TryRecvError::Empty) => {}
                Err(TryRecvError::Closed) => bail!("Berechnung abgebrochen."),
            }
            return Ok(());
        }
        if let Some(browser) = &mut plan.browser {
            let Some(target) = browser.poll()? else {
                plan.after = Instant::now() + Duration::from_millis(100);
                return Ok(());
            };
            let site = browser.site;
            let searched = browser.query.is_some();
            self.context.visited(site, target);
            live.target = Some(target);
            plan.browser = None;
            self.step_done(
                if searched {
                    format!("Suchergebnisse auf {} geöffnet.", site.name())
                } else {
                    format!("{} ist im Browser geöffnet.", site.name())
                },
                origin,
            );
            return Ok(());
        }
        if let Some(change) = &mut plan.switch {
            let Some(target) = change.poll(live.target)? else {
                if change.needs_focus {
                    self.panel.live(
                        "Windows wartet auf den Fensterwechsel",
                        &format!("Aktiviere {} mit Alt + Tab.", flow::display(&change.name)),
                        None,
                    );
                    plan.after = Instant::now() + Duration::from_millis(120);
                }
                return Ok(());
            };
            self.context.switched(&change.name, target);
            let name = change.name.clone();
            live.target = Some(target);
            live.prior = None;
            live.cache = None;
            plan.switch = None;
            self.step_done(format!("{} ist aktiv.", flow::display(&name)), origin);
            return Ok(());
        }
        let head = format!("Schritt {} von {}", plan.completed + 1, plan.total);
        let step = plan.queue.pop_front().context("Auftrag unvollständig.")?;
        plan.reading = matches!(&step, Step::Read(_));
        let instruction = match step {
            Step::Read(prompt) => {
                ensure!(
                    live.template.model.is_some(),
                    "Für diese Frage bitte zuerst ein Chatmodell wählen."
                );
                format!(
                    "Antworte ausschließlich mit dem gewünschten Text als answer, höchstens 140 Zeichen. Keine Eingaben. {prompt}"
                )
            }
            Step::Calculate(expr) => {
                ensure!(
                    !live.template.preview_only && self.panel.mode == ui::AUTO,
                    "Wähle Automatik zum Rechnen."
                );
                let target = live.target.context("Kein Rechner ausgewählt.")?;
                self.panel.live(&head, &expr.label(), None);
                let (tx, rx) = tokio::sync::oneshot::channel();
                tokio::task::spawn_blocking(move || {
                    let result = expr.run(target, origin, &tx);
                    let _ = tx.send(result);
                });
                plan.calculation = Some(rx);
                return Ok(());
            }
            Step::Desktop => {
                ensure!(
                    live.template.automatic && !live.template.preview_only,
                    "Automatik ist aus."
                );
                live.cache = None;
                live.prior = None;
                self.panel.clear();
                opendive::desktop::show(live.target)?;
                live.target = None;
                plan.desktop_until = Some(Instant::now() + Duration::from_secs(2));
                return Ok(());
            }
            Step::Rename(rename) => {
                ensure!(
                    live.template.automatic && !live.template.preview_only && live.early.is_none(),
                    "Umbenennen erst nach dem vollständigen Auftrag."
                );
                let result = rename.run()?;
                self.step_done(result, origin);
                return Ok(());
            }
            Step::Tab(shortcut) => {
                ensure!(
                    live.template.automatic
                        && !live.template.preview_only
                        && self.panel.mode == ui::AUTO,
                    "Tab-Wechsel ist nur in der Automatik möglich."
                );
                let target = Target::foreground()?;
                ensure!(
                    live.target.is_some_and(|t| t.same_window(target)),
                    "Browserfenster gewechselt."
                );
                live.cache = None;
                live.prior = None;
                self.panel.clear();
                target.tab_shortcut(shortcut)?;
                self.context.focus(None);
                self.step_done(shortcut.status().into(), origin);
                return Ok(());
            }
            Step::Browse(batch) => {
                ensure!(
                    live.template.automatic
                        && !live.template.preview_only
                        && self.panel.mode == ui::AUTO,
                    "Browse braucht Automatik."
                );
                live.cache = None;
                live.prior = None;
                self.panel
                    .live("OpenCode Browse", "Arbeite im Hintergrund …", None);
                let (mut tx, rx) = tokio::sync::oneshot::channel();
                plan.browse = Some(rx);
                tokio::spawn(async move {
                    tokio::select! {
                        biased;
                        _ = tx.closed() => (),
                        result = batch.run() => { let _ = tx.send(result); }
                    }
                });
                return Ok(());
            }
            Step::Search(site, query) => {
                ensure!(
                    !live.template.preview_only && self.panel.mode == ui::AUTO,
                    "Suche nur in der Automatik."
                );
                self.panel
                    .live(&head, &format!("Suche auf {} …", site.name()), None);
                site.search(&query)?;
                live.cache = None;
                live.prior = None;
                live.target = None;
                let mut opening = web::Opening::new(site);
                opening.query = Some(query);
                plan.browser = Some(opening);
                plan.after = Instant::now() + Duration::from_millis(650);
                return Ok(());
            }
            Step::Website(site) => {
                ensure!(
                    !live.template.preview_only && self.panel.mode == ui::AUTO,
                    "Öffnen ist nur in der Automatik möglich."
                );
                self.panel
                    .live(&head, &format!("Öffne {} im Browser …", site.name()), None);
                live.cache = None;
                live.prior = None;
                if let Some(native) = site.native()
                    && (!opendive::apps::candidates(native).is_empty()
                        || opendive::apps::installed(native).is_some())
                {
                    plan.switch = Some(self.context.switch(native.into()));
                    return Ok(());
                }
                if plan.queue.is_empty() || site.active().is_none() {
                    site.open()?;
                }
                live.target = None;
                plan.browser = Some(web::Opening::new(site));
                return Ok(());
            }
            Step::Switch(name) => {
                self.panel.live(
                    &head,
                    &format!("Wechsle zu {} …", flow::display(&name)),
                    None,
                );
                live.cache = None;
                plan.switch = Some(self.context.switch(name));
                return Ok(());
            }
            Step::Task(instruction) => instruction,
            Step::InsertAnswer => {
                ensure!(
                    live.target
                        .and_then(|t| opendive::apps::process_of(t.hwnd))
                        .as_deref()
                        == Some("notepad"),
                    "Eine Modellantwort kann nur in den Windows-Editor übernommen werden."
                );
                flow::insert(
                    plan.answer
                        .as_deref()
                        .context("Keine Antwort zum Einfügen.")?,
                )?
            }
        };
        let current = Target::foreground()
            .ok()
            .filter(|t| live.target.is_some_and(|old| old.same_window(*t)))
            .context("Nenne die App zuerst, zum Beispiel „Öffne den Editor“.")?;
        live.target = Some(current);
        let mut task = live.template.clone();
        task.continue_after &= plan.total == 1 && !plan.reading;
        task.preview_only |= plan.reading;
        if task.model.as_ref().is_some_and(|m| m.local_context()) {
            task.history = self.context.history(&instruction);
        }
        task.instruction = instruction;
        if opendive::intent::scroll(&task.instruction).is_some()
            || opendive::media::Playback::parse(&task.instruction).is_some()
            || task.instruction.starts_with("Klicke auf tab ")
            || task.instruction.starts_with("Zeige mir tab ")
        {
            task.model = None;
            task.continue_after = false;
        }
        if task.model.is_some() {
            ensure!(
                live.requests < 6,
                "Modell-Limit für diese Sprachsitzung erreicht."
            );
            live.requests += 1;
        }
        self.panel.live(&head, &task.instruction, None);
        self.running = Some(Session::start_cached(
            current,
            task,
            self.client.clone(),
            self.panel.main as isize,
            live.cache.take(),
        )?);
        Ok(())
    }

    fn listen(&mut self) -> Result<()> {
        if self.live.is_none() {
            return Ok(());
        }
        let mut level = None;
        // Never hold a reference into the listener while processing commands.
        for _ in 0..32 {
            let Some(live) = &mut self.live else { break };
            let queued = if live.flow.is_none() && self.running.is_none() && self.sketch.is_none() {
                live.pending.pop_front()
            } else {
                None
            };
            let speech = if let Some((text, started)) = queued {
                if started.elapsed() > Duration::from_secs(12) {
                    self.finish("Folgeauftrag abgelaufen. Bitte wiederholen.");
                    continue;
                }
                Speech::Final(text, started)
            } else {
                match live.listener.events.try_recv() {
                    Ok(event) => event,
                    Err(std::sync::mpsc::TryRecvError::Empty) => break,
                    Err(_) if live.typed => break,
                    Err(_) => bail!("Spracherkennung beendet."),
                }
            };
            match speech {
                Speech::Level(n) => level = Some(n),
                Speech::Ready => {
                    // Hiding the panel and restoring the previous app are asynchronous.
                    // Never bind to a different source while the audio engine starts.
                    if self.panel.mode == ui::AUTO {
                        if live.typed && self.panel.quick.is_some() && live.target.is_some() {
                            ensure!(
                                Target::foreground().is_ok_and(|t| live
                                    .target
                                    .is_some_and(|origin| origin.same_window(t))),
                                "Fenster beim Start gewechselt. Drücke F8 im Zielfenster."
                            );
                        }
                        live.target = live.target.filter(|t| {
                            Target::foreground().is_ok_and(|current| t.same_window(current))
                        });
                    }
                    live.ready = true;
                    self.panel.live(
                        "Hört zu",
                        if live.target.is_none() {
                            "Sag zum Beispiel „Öffne YouTube“ oder „Zeichne einen Stromkreis“."
                        } else {
                            "Sag mir, was ich tun soll."
                        },
                        None,
                    );
                }
                Speech::Resumed(ok) => {
                    if let Some(text) = live.speaking.take() {
                        self.panel.live(
                            if ok {
                                "Antwort  ·  Hört zu"
                            } else {
                                "Stimme nicht verfügbar  ·  Hört zu"
                            },
                            &text,
                            None,
                        );
                    }
                }
                Speech::Final(..) | Speech::Partial(..) if live.speaking.is_some() => (),
                Speech::Skipped(started) => {
                    let info = "Kein aktueller Sprachbefehl erkannt. Bitte wiederholen.";
                    if live.early.as_ref().is_some_and(|e| e.started == started) {
                        live.early = None;
                        self.finish(info);
                    } else if live.flow.is_none()
                        && self.running.is_none()
                        && live.speaking.is_none()
                        && self.background.is_none()
                        && self.sketch.is_none()
                    {
                        live.cache = None;
                        self.panel.live("Hört zu", info, None);
                    }
                }
                Speech::End(reason) => {
                    self.reset(&reason);
                    return Ok(());
                }
                Speech::Partial(text, started) => {
                    if live.template.automatic
                        && !live.typed
                        && live.flow.is_none()
                        && self.running.is_none()
                        && self.background.is_none()
                        && self.sketch.is_none()
                        && live.pending.is_empty()
                        && !live::crosses_focus_change(started, live.changed_at)
                    {
                        Early::update(&mut live.early, &text, started);
                    }
                    if live.flow.is_none() && !self.running.as_ref().is_some_and(Session::marking) {
                        if self.background.is_none()
                            && live.cache.is_none()
                            && !research::may_be_question(&text)
                            && !["scroll", "skroll", "paus", "spiel", "klick", "drück"]
                                .iter()
                                .any(|prefix| text.starts_with(prefix))
                            && (live.template.text_only || live.template.model.is_none())
                        {
                            live.cache = live.target.map(session::warm);
                        }
                        self.panel.live(
                            if self.panel.nano {
                                "Vorläufig · Hört zu"
                            } else {
                                "Hört zu"
                            },
                            &text,
                            None,
                        );
                    }
                }
                Speech::Final(text, started) => match live::command(&text) {
                    Command::Stop => {
                        self.reset("Mikrofon aus.");
                        return Ok(());
                    }
                    Command::Cancel => {
                        self.work = Default::default();
                        live.early = None;
                        self.panel.hide_drawing();
                        self.last_sketch = None;
                        self.finish("Abgebrochen. Was möchtest du stattdessen tun?");
                    }
                    // There is no pending permission to grant. Never let a
                    // stray confirmation become a new desktop instruction.
                    Command::Confirm => (),
                    Command::Submit(_) if live::crosses_focus_change(started, live.changed_at) => {
                        self.finish(
                            "Das Fenster hat während der Eingabe gewechselt. Bitte wiederholen.",
                        );
                    }
                    Command::Submit(mut instruction) => {
                        self.panel.hide_drawing();
                        self.sketch = None;
                        self.background = None;
                        let query = text.trim().to_lowercase();
                        if live.early.as_ref().is_some_and(|e| {
                            e.started < started
                                || (e.started == started && e.phase == Phase::Waiting)
                        }) {
                            live.early = None;
                        }
                        let continued = live.early.as_ref().is_some_and(|e| e.started == started);
                        if !continued
                            && live.template.automatic
                            && !live.template.preview_only
                            && live.flow.is_none()
                            && self.running.is_none()
                            && let Some(text) = self.work.for_editor(&text)
                        {
                            match text {
                                Ok(answer) => {
                                    let mut plan = live::Plan::new(
                                        [Step::Switch("notepad".into()), Step::InsertAnswer].into(),
                                        cursor()?,
                                    );
                                    plan.answer = Some(answer);
                                    live.flow = Some(plan);
                                }
                                Err(e) => self.finish(&e.to_string()),
                            }
                            continue;
                        }
                        if !continued
                            && live.template.automatic
                            && !live.template.preview_only
                            && let Some(message) = self.work.submit(
                                &text,
                                live.target,
                                live.template.model.as_ref(),
                                &self.client,
                                self.panel.research,
                            )
                        {
                            if live.typed && !self.work.working() {
                                self.reset(&message);
                            } else {
                                self.panel.live(
                                    if live.typed {
                                        "Analyse"
                                    } else {
                                        "Analyse · Hört zu"
                                    },
                                    &message,
                                    None,
                                );
                            }
                            continue;
                        }
                        if !live.typed && !continued {
                            let request = self.questions.route(&query, self.panel.research, false);
                            if !matches!(request, research::Request::Local) {
                                let model = live.template.model.clone();
                                self.lookup(request, model)?;
                                continue;
                            }
                        }
                        if live.flow.is_none()
                            && self.running.is_none()
                            && let Some(reply) = self.context.recall(&query)
                        {
                            self.last_sketch = None;
                            self.answer(&reply);
                            continue;
                        }
                        if !continued
                            && opendive::diagram::requested(&query, self.last_sketch.as_ref())
                        {
                            let model = live.template.model.clone();
                            let prior = self.last_sketch.take();
                            let http = self.client.clone();
                            live.flow = None;
                            live.cache = None;
                            live.pending.clear();
                            live.prior = None;
                            self.running = None;
                            self.settling = None;
                            self.panel.clear();
                            self.panel.live("Zeichne …", &query, None);
                            let (mut tx, rx) = tokio::sync::oneshot::channel();
                            self.sketch = Some(rx);
                            tokio::spawn(async move {
                                if let Some(d) =
                                    opendive::diagram::Diagram::local(&query, prior.as_ref())
                                {
                                    let _ = tx.send(Ok(d));
                                } else if let Some(m) = model {
                                    tokio::select! {_=tx.closed()=>(),value=m.diagram(&http,&query,prior.as_ref())=>{let _=tx.send(value);}}
                                } else {
                                    let _ = tx.send(Err(anyhow::anyhow!(
                                        "Für eigene Diagramme brauche ich ein Chatmodell."
                                    )));
                                }
                            });
                            continue;
                        }
                        self.last_sketch = None;
                        if live
                            .template
                            .model
                            .as_ref()
                            .is_some_and(|model| model.local_context())
                        {
                            live.requests = 0;
                        }
                        if live.flow.is_some()
                            && !continued
                            && (opendive::media::Playback::parse(&query).is_some()
                                || opendive::intent::scroll(&query).is_some())
                            && live.flow.as_ref().is_some_and(|p| {
                                p.planner.is_some()
                                    || (p.calculation.is_none()
                                        && p.switch.is_none()
                                        && p.browser.is_none()
                                        && self
                                            .running
                                            .as_ref()
                                            .is_some_and(|s| s.written == 0 && s.review.is_none()))
                            })
                        {
                            self.running = None;
                            live.flow = None;
                            live.pending.clear();
                            self.settling = None;
                        }
                        if live.flow.is_some()
                            && !self.running.as_ref().is_some_and(Session::marking)
                        {
                            if live.pending.len() < 3 {
                                live.pending.push_back((text, started));
                                self.panel.live(
                                    "Auftrag läuft",
                                    "Dein nächster Auftrag ist vorgemerkt.",
                                    None,
                                );
                            } else {
                                self.finish("Zu viele gleichzeitige Aufträge. Bitte wiederholen.");
                            }
                            continue;
                        }
                        if let Some(old) = live.target {
                            ensure!(
                                old.same_window(Target::foreground()?),
                                "Fenster gewechselt. Mikrofon aus."
                            );
                        }
                        let follow_up = matches!(
                            text.as_str(),
                            "klicke darauf"
                                | "klick darauf"
                                | "klick drauf"
                                | "klicke drauf"
                                | "öffne das"
                        );
                        if follow_up {
                            let Some(label) = &live.prior else {
                                self.finish("Nenne zuerst ein Ziel.");
                                continue;
                            };
                            instruction = format!("Klicke auf {label}");
                        }
                        live.prior = None;
                        if self.panel.mode == ui::AUTO {
                            self.running = None;
                            self.settling = None;
                            live.flow = None;
                            let mut queue = if follow_up {
                                [Step::Task(instruction)].into()
                            } else {
                                let request = self.context.resolve(&text, live.target);
                                match flow::compile(&request) {
                                    Ok(steps) => steps,
                                    Err(e) => {
                                        self.finish(&e.to_string());
                                        continue;
                                    }
                                }
                            };
                            if continued && let Some(early) = live.early.take() {
                                if let Err(e) = early.reconcile(&mut queue) {
                                    self.finish(&e.to_string());
                                    continue;
                                }
                                if queue.is_empty() {
                                    self.finish("Bereits ausgeführt.");
                                    continue;
                                }
                            }
                            let mut planner = None;
                            if !continued && !follow_up && flow::needs_planning(&text, &queue) {
                                let Some(model) = live.template.model.clone() else {
                                    self.finish("Bitte zuerst „Wechsle zu …“ sagen oder ein Chatmodell wählen.");
                                    continue;
                                };
                                ensure!(
                                    live.requests < 6,
                                    "Modell-Limit für diese Sprachsitzung erreicht."
                                );
                                live.requests += 1;
                                self.panel.live("Plane den Ablauf …", &text, None);
                                let client = self.client.clone();
                                let (mut tx, rx) = tokio::sync::oneshot::channel();
                                tokio::spawn(async move {
                                    tokio::select! {
                                        _=tx.closed()=>(),
                                        result=model.plan(&client,&text)=>{let _=tx.send(result);}
                                    }
                                });
                                planner = Some(rx);
                            }
                            let mut plan = live::Plan::new(queue, cursor()?);
                            plan.planner = planner;
                            live.flow = Some(plan);
                            continue;
                        }
                        let current = Target::foreground()?;
                        let mut task = live.template.clone();
                        task.instruction = instruction;
                        if task.model.is_some() {
                            if live.requests >= 6 {
                                self.reset(
                                    "Sechs Sprachaufträge mit Modell erreicht. Mikrofon aus.",
                                );
                                return Ok(());
                            }
                            live.requests += 1;
                        }
                        let cache = live.cache.take();
                        self.running = None;
                        self.settling = None;
                        self.panel.live("Verarbeite", &text, None);
                        self.running = Some(Session::start_cached(
                            current,
                            task,
                            self.client.clone(),
                            self.panel.main as isize,
                            cache,
                        )?);
                    }
                },
            }
        }
        if let Some(n) = level
            && self.live.is_some()
        {
            self.panel.level(n);
        }
        Ok(())
    }

    fn arm(&mut self, voice: bool) -> Result<()> {
        if self.background.is_some() {
            return Ok(());
        }
        let p = &self.panel;
        let instruction = if voice && privacy::active() {
            String::new()
        } else {
            p.instruction()
        };
        if privacy::active() {
            p.forget();
        }

        ensure!(
            voice || !instruction.is_empty(),
            "Gib zuerst einen Auftrag ein."
        );
        if voice {
            self.work = Default::default();
        } else {
            self.work.expire();
        }
        if !voice && !(p.mode == ui::AUTO && !p.embed && self.work.recognizes(&instruction)) {
            let request = self.questions.route(&instruction, p.research, false);
            if !matches!(request, research::Request::Local) {
                return self.lookup(request, p.selected_model().ok().flatten());
            }
        }
        let model = p.selected_model()?;
        let preview_only = p.mode == ui::GUIDE || p.embed;
        let destination = if let Some(m) = &model {
            format!(
                "{} · {}",
                if p.text_only { "Text" } else { "Bild" },
                m.destination()
            )
        } else if voice {
            "Mikrofon · Lokal".into()
        } else if p.embed {
            "Text · lokales Ollama".into()
        } else {
            "Lokal".into()
        };
        let hotkey = unsafe {
            // Some window managers reserve Escape. The timer also checks
            // the key while an operation is pending.
            RegisterHotKey(p.main, STOP, MOD_NOREPEAT, VK_ESCAPE as u32);
            let ok = RegisterHotKey(
                p.main,
                START,
                MOD_CONTROL | MOD_ALT | MOD_NOREPEAT,
                VK_SPACE as u32,
            ) != 0;
            ensure!(
                SetTimer(p.main, 1, 16, None) != 0,
                "Sitzung konnte nicht starten."
            );
            ok
        };
        self.armed = Some((
            Task {
                automatic: p.mode == ui::AUTO && !preview_only,
                history: vec![],
                instruction,
                model,
                voice,
                text_only: p.text_only,
                local_name: p.embed.then(opendive::local::default_model),
                continue_after: p.follow && !preview_only && p.choice > 0,
                preview_only,
            },
            Instant::now(),
        ));
        let auto = !preview_only && p.mode == ui::AUTO;
        if let Some(target) = p.quick {
            // Transfer foreground rights while the summoned panel is still
            // active. Hiding it first lets Windows choose an unrelated window.
            if !Target::foreground().is_ok_and(|t| target.same_window(t)) {
                unsafe {
                    let mut pid = 0;
                    GetWindowThreadProcessId(target.hwnd as _, &mut pid);
                    if target.owns_process(pid) {
                        SetForegroundWindow(target.hwnd as _);
                    }
                }
            }
            p.hide();
            if let Ok(current) = Target::foreground()
                && target.same_window(current)
            {
                return self.start(Some(current));
            }
            if auto {
                // Activation across input queues can complete asynchronously.
                // Keep the command armed until the selected window is confirmed.
                p.live(
                    "Fensterwechsel",
                    "Warte auf das ausgewählte Fenster …",
                    None,
                );
                return Ok(());
            }
        } else {
            p.hide();
        }
        // Remote profiles require an explicit source or a spoken app name.
        if auto {
            return self.start(
                if p.choice == 0 || (p.choice == 1 && !p.model().to_lowercase().contains("cloud")) {
                    Target::foreground().ok()
                } else {
                    None
                },
            );
        }
        let instruction = if hotkey {
            "App fokussieren · Strg + Alt + Leertaste"
        } else {
            "Zuerst die gewünschte App fokussieren"
        };
        p.pick(&format!("{destination}    /    {instruction}"))
    }

    fn start(&mut self, expected: Option<Target>) -> Result<()> {
        let Some((task, _)) = self.armed.take() else {
            return Ok(());
        };
        self.panel.clear();
        let auto = !task.preview_only && self.panel.mode == ui::AUTO;
        let target = if auto {
            // This is a candidate only. Revalidate it on Speech::Ready before
            // warming any OCR cache or accepting a command.
            expected
        } else {
            let current = Target::foreground()?;
            ensure!(
                expected.is_none_or(|selected| selected.same_window(current)),
                "Ziel gewechselt. Bitte das Fenster erneut auswählen."
            );
            Some(current)
        };
        unsafe {
            UnregisterHotKey(self.panel.main, START);
        }
        if task.voice || auto {
            let typed = !task.voice;
            let input = task.instruction.clone();
            let mut template = task;
            template.voice = false;
            template.instruction.clear();
            self.panel.live(
                if typed { "Auftrag" } else { "Sprachsteuerung" },
                if typed {
                    "Verarbeite …"
                } else {
                    "Mikrofon wird gestartet …"
                },
                None,
            );
            #[cfg(feature = "desktop-test")]
            ensure!(
                template.model.is_none() && !template.preview_only && auto,
                "Test nur mit Windows lokal und Automatik."
            );
            self.live = Some(Live {
                #[cfg(not(feature = "desktop-test"))]
                listener: if typed {
                    Listener::typed(input.clone())
                } else {
                    Listener::start_with(self.panel.nano)?
                },
                #[cfg(feature = "desktop-test")]
                listener: if typed {
                    Listener::typed(input)
                } else {
                    Listener::replay_test()?
                },
                typed,
                ready: false,
                target,
                template,
                changed_at: None,
                prior: None,
                cache: None,
                pending: Default::default(),
                requests: 0,
                flow: None,
                early: None,
                speaking: None,
            });
            return Ok(());
        }
        self.panel.hint(
            "Suche im gewählten Fenster …",
            "Maus bewegen zum Abbrechen.",
            None,
        );
        self.running = Some(Session::start(
            target.context("Fenster fehlt.")?,
            task,
            self.client.clone(),
            self.panel.main as isize,
        )?);
        Ok(())
    }

    fn lookup(&mut self, request: research::Request, model: Option<model::Model>) -> Result<()> {
        self.sketch = None;
        self.last_sketch = None;
        self.running = None;
        self.settling = None;
        if let Some(l) = &mut self.live {
            l.flow = None;
            l.prior = None;
            l.cache = None;
            l.pending.clear();
        }
        self.panel.clear();
        let (q, display) = match request {
            research::Request::Display(scope, q) => (q, Some(scope)),
            research::Request::Ask(q) => (q, None),
            research::Request::Reply(msg) => {
                self.finish(msg);
                return Ok(());
            }
            research::Request::Local => return Ok(()),
        };
        if self.live.is_none() {
            unsafe {
                ensure!(
                    SetTimer(self.panel.main, 1, 25, None) != 0,
                    "Websuche nicht verfügbar."
                );
                RegisterHotKey(self.panel.main, STOP, MOD_NOREPEAT, VK_ESCAPE as u32);
            }
            if display.is_some() {
                self.panel.hide()
            } else {
                self.panel.status("Suche mit DuckDuckGo …");
            }
        } else if display.is_none() {
            self.panel.live("Suche mit DuckDuckGo …", &q, None);
        }
        let http = self.client.clone();
        let (mut tx, rx) = tokio::sync::oneshot::channel();
        self.background = Some(Background {
            screen: display.is_some(),
            rx,
        });
        let images = !self.panel.text_only;
        tokio::spawn(async move {
            let lookup = async {
                if let Some(scope) = display {
                    tokio::time::sleep(Duration::from_millis(45)).await;
                    opendive::screens::answer(scope, &http, model.as_ref(), &q, images).await
                } else {
                    research::answer(&http, model.as_ref(), &q).await
                }
            };
            tokio::select! {
                _=tx.closed()=>(),
                value=lookup=>{let _=tx.send(value);}
            }
        });
        Ok(())
    }
    fn check(&mut self) -> Result<()> {
        if (self.armed.is_some()
            || self.live.is_some()
            || self.running.is_some()
            || self.background.is_some())
            && unsafe { GetAsyncKeyState(VK_ESCAPE as i32) } < 0
        {
            self.reset("Abgebrochen.");
            return Ok(());
        }
        if let Some((task, since)) = &self.armed
            && self.panel.mode == ui::AUTO
            && !task.preview_only
            && let Some(expected) = self.panel.quick
        {
            if let Ok(current) = Target::foreground()
                && expected.same_window(current)
            {
                return self.start(Some(current));
            }
            ensure!(
                since.elapsed() < Duration::from_secs(2),
                "Windows konnte das ausgewählte Fenster nicht aktivieren. Aktiviere es und drücke F8."
            );
            return Ok(());
        }
        if let Some(Background { screen, rx }) = &mut self.background {
            let display = *screen;
            use tokio::sync::oneshot::error::TryRecvError;
            let response = match rx.try_recv() {
                Ok(Ok(reply)) => Some(reply),
                Err(TryRecvError::Empty) => None,
                Ok(Err(err)) if display => Some(err.to_string()),
                _ => Some("Abfrage fehlgeschlagen. Bitte erneut versuchen.".into()),
            };
            if let Some(reply) = response {
                self.background = None;
                // Always plain text, never dispatch or speak network data.
                if self.live.as_ref().is_some_and(|l| !l.typed) {
                    self.panel.live(
                        if display {
                            "Bildschirm · Hört zu"
                        } else {
                            "Webantwort · Hört zu"
                        },
                        &reply,
                        None,
                    );
                } else {
                    self.reset(&reply);
                }
                return Ok(());
            }
        }
        if let Some(live) = &mut self.live {
            // A fresh local request can follow an idle foreground change.
            // Never transfer a pending click, partial utterance or remote scope.
            if self.panel.mode == ui::AUTO && self.running.is_none() && live.follows_focus() {
                let next = Target::foreground().ok();
                let changed = match (live.target, next) {
                    (Some(a), Some(b)) => !a.same_window(b),
                    (None, None) => false,
                    _ => true,
                };
                if changed {
                    self.context.focus(next);
                    live.pending.clear();
                    live.changed_at = Some(Instant::now());
                    live.target = next;
                    live.cache = None;
                    live.prior = None;
                    if self.background.is_none() {
                        let message = next
                            .and_then(|t| opendive::apps::process_of(t.hwnd))
                            .map_or_else(
                                || "Nenne die App, mit der wir arbeiten.".to_string(),
                                |n| format!("{} ist aktiv.", flow::display(&n)),
                            );
                        self.panel.live("Hört zu", &message, None);
                    }
                }
            } else if (live.ready || self.panel.mode != ui::AUTO)
                && let Some(source) = live.target
                && !live.flow.as_ref().is_some_and(|p| p.switch.is_some())
            {
                ensure!(
                    Target::foreground().is_ok_and(|t| source.same_window(t)),
                    "Fenster gewechselt. Mikrofon aus."
                );
            }
            self.listen()?;
            // An analysis may finish while another foreground action runs.
            // Never terminate that action, clear its plan or speak page data.
            if let Some(message) = self.work.poll(&self.client)
                && let Some(live) = &self.live
            {
                if live.typed && !self.work.working() {
                    self.reset(&message);
                    return Ok(());
                }
                if live.speaking.is_none()
                    && live.flow.is_none()
                    && self.running.is_none()
                    && self.background.is_none()
                    && self.sketch.is_none()
                {
                    self.panel.live(
                        if live.typed {
                            "Analyse"
                        } else {
                            "Analyse · Hört zu"
                        },
                        &message,
                        None,
                    );
                }
            }
            if let Err(e) = self.advance() {
                self.finish(&format!("{e:#}"));
            }
        }
        if self
            .armed
            .as_ref()
            .is_some_and(|(_, time)| time.elapsed() > Duration::from_secs(60))
        {
            bail!("Fensterwahl abgelaufen.");
        }
        let Some(s) = &mut self.running else {
            return Ok(());
        };
        if let Some(t) = self.settling {
            if t.elapsed() < Duration::from_millis(55) {
                return Ok(());
            }
            let next = Target::foreground()?;
            ensure!(s.target.same_window(next), "Window changed. Stopped.");
            s.target = next;
            self.settling = None;
        }
        if let Err(e) = s.guard() {
            if s.marking() {
                if self.live.as_ref().is_some_and(|l| l.typed) {
                    self.running = None;
                    self.live = None;
                    if privacy::active() {
                        self.reset("");
                        self.panel.forget();
                    } else {
                        self.panel.clear();
                    }
                    self.panel.quick = None;
                    self.panel.refresh();
                    unsafe {
                        ShowWindow(self.panel.main, SW_SHOWMINNOACTIVE);
                        KillTimer(self.panel.main, 1);
                        for id in [START, STOP] {
                            UnregisterHotKey(self.panel.main, id);
                        }
                    }
                } else {
                    self.finish("Markierung entfernt.");
                }
                return Ok(());
            }
            if self.live.is_some() {
                self.finish(&e.to_string());
                return Ok(());
            }
            if let Some(review) = &s.review
                && !review.action.executable()
            {
                let result = review.action.describe();
                self.reset(&result);
                return Ok(());
            }
            return Err(e);
        }
        Ok(())
    }

    fn event(&mut self) -> Result<()> {
        let Some(s) = &mut self.running else {
            return Ok(());
        };
        let Ok(ev) = s.events.try_recv() else {
            return Ok(());
        };
        match ev {
            Event::Guidance(title, body, point) => {
                s.guard()?;
                if let Some(p) = point {
                    self.panel.clear();
                    s.target.hit(p)?;
                }
                if self.live.is_some() {
                    self.panel.live(&title, &body, point);
                } else {
                    self.panel.hint(&title, &body, point);
                }
            }
            Event::Review(preview) => {
                if self.settling.take().is_some() {
                    let next = Target::foreground()?;
                    ensure!(s.target.same_window(next), "Window changed");
                    s.target = next;
                }
                s.guard()?;
                if let Some(point) = preview.point {
                    self.panel.clear();
                    s.target.hit(point)?;
                }
                s.deadline = Instant::now()
                    + Duration::from_secs(if preview.approval.is_none() { 60 } else { 15 });
                let executable = preview.approval.is_some();
                if !executable && preview.point.is_some() {
                    s.watch_click();
                }
                if executable {
                    if !(preview.automatic
                        && s.task.automatic
                        && !s.task.preview_only
                        && self.live.as_ref().is_some_and(|l| l.flow.is_some())
                        && self.panel.mode == ui::AUTO)
                    {
                        self.finish("Aktion nicht eindeutig geprüft. Nichts ausgeführt.");
                        return Ok(());
                    }
                    self.panel
                        .live("Automatik", &preview.action.describe(), None);
                    s.review = Some(preview);
                    s.approve()?;
                    return Ok(());
                }
                let detail = preview.action.describe();
                if let Action::Answer { text } = &preview.action {
                    if s.task.model.as_ref().is_some_and(|m| m.local_context()) {
                        self.context.remember(&s.task.instruction, text);
                    }
                    if let Some(plan) = self.live.as_mut().and_then(|l| l.flow.as_mut())
                        && !plan.queue.is_empty()
                        && plan.reading
                    {
                        plan.answer = Some(text.clone());
                        let origin = s.origin;
                        self.step_done(text.clone(), origin);
                    } else {
                        self.answer(text);
                    }
                    return Ok(());
                }
                if let Some(live) = &mut self.live {
                    if preview.point.is_some()
                        && let opendive::intent::Intent::Label { name, .. } =
                            opendive::intent::parse(&s.task.instruction)
                    {
                        live.prior = Some(name.into());
                    }
                    if let Some(plan) = &mut live.flow {
                        // A hint does not prove a requested click happened.
                        if !plan.queue.is_empty() {
                            let opendive::intent::Intent::Label { guide: true, .. } =
                                opendive::intent::parse(&s.task.instruction)
                            else {
                                self.finish("Ziel nur ungefähr erkannt. Die weiteren Schritte wurden angehalten.");
                                return Ok(());
                            };
                            let origin = s.origin;
                            self.step_done(detail, origin);
                            return Ok(());
                        }
                        live.flow = None;
                    }
                    let transcript = preview
                        .timing
                        .rsplit_once(" · ")
                        .map(|(_, s)| s.chars().take(100).collect())
                        .unwrap_or(detail);
                    self.panel.live(
                        if privacy::active() && s.task.model.is_some() {
                            "Möglicher Treffer · Zum Ausblenden klicken"
                        } else {
                            "Markiert · Zum Ausblenden klicken"
                        },
                        &transcript,
                        preview.point,
                    );
                } else {
                    let head = format!("Klicken zum Ausblenden   ·   {}", preview.timing);
                    self.panel.hint(&head, &detail, preview.point);
                }
                s.review = Some(preview);
            }
            Event::Write(i, ack) => {
                s.guard()?;
                let prev = s.review.as_ref().context("Vorschau fehlt.")?;
                let Action::Type { text } = &prev.action else {
                    bail!("Keine Texteingabe freigegeben.")
                };
                ensure!(
                    !s.task.preview_only
                        && prev.approval.is_none()
                        && s.written == i
                        && prev.point.is_none(),
                    "Keine gültige Freigabe."
                );
                #[cfg(feature = "desktop-test")]
                ensure!(
                    opendive::apps::process_of(s.target.hwnd).as_deref() == Some("notepad")
                        && text == "hallo welt",
                    "Unerwartetes Testziel."
                );
                if i == 0 && self.live.is_some() {
                    self.panel.live("Schreibe …", text, None);
                }
                let unit = text.chars().nth(i).context("Ungültige Textposition.")?;
                s.target
                    .dispatch(&Action::Type { text: unit.into() }, None)?;
                s.written += 1;
                let _ = ack.send(());
            }
            Event::Approved(action, p, ack) => {
                ensure!(!s.task.preview_only, "Read-only session");
                s.guard()?;
                let prev = s.review.take().context("Review closed")?;
                ensure!(
                    prev.action == action && prev.point == p && prev.approval.is_none(),
                    "Preview mismatch"
                );
                // Clear our own marker before the final WindowFromPoint check.
                self.panel.clear();
                #[cfg(feature = "desktop-test")]
                if self.live.is_some() {
                    ensure!(
                        opendive::apps::process_of(s.target.hwnd).as_deref() == Some("notepad")
                            && matches!(&action,Action::Type{text} if text=="hallo welt"),
                        "Unerwartetes Testziel."
                    );
                }
                if let Action::Type { text } = &action {
                    ensure!(s.written == text.chars().count(), "Eingabe unvollständig.");
                    s.written = 0;
                } else {
                    s.target.dispatch(&action, p)?;
                }
                let now = Instant::now();
                s.count += 1;
                let _ = ack.send(now);
                if prev.more
                    && s.task.continue_after
                    && s.task.model.is_some()
                    && s.count < session::LIMIT
                {
                    s.origin = p.unwrap_or(cursor()?);
                    self.settling = Some(now);
                    s.deadline = now + Duration::from_secs(38);
                    if self.live.is_some() {
                        self.panel.live("Weiter", "Prüfe das Fenster …", None);
                    } else {
                        self.panel.hint(
                            "Nächster Schritt  ·  Esc zum Stoppen",
                            "Prüfe das Fenster …",
                            None,
                        );
                    }
                } else {
                    let count = s.count;
                    if self.live.as_ref().is_some_and(|l| l.flow.is_some()) {
                        let result = match &action {
                            Action::Type { text } => format!("Text geprüft · „{text}“"),
                            Action::Click { .. } => {
                                match opendive::media::Playback::parse(&s.task.instruction) {
                                    Some(opendive::media::Playback::Pause) => {
                                        "Pause gedrückt.".into()
                                    }
                                    Some(opendive::media::Playback::Play) => {
                                        "Wiedergabe gedrückt.".into()
                                    }
                                    None => "Klick ausgeführt.".into(),
                                }
                            }
                            Action::Scroll { steps, .. } => if *steps > 0 {
                                "Mausrad nach oben gesendet."
                            } else {
                                "Mausrad nach unten gesendet."
                            }
                            .into(),
                            _ => unreachable!(),
                        };
                        self.step_done(result, p.unwrap_or(cursor()?));
                    } else {
                        self.answer(&format!(
                            "{count} Aktion(en) gesendet. Prüfe das Ergebnis in deiner App."
                        ));
                    }
                }
            }
            Event::Completed(text) => {
                ensure!(
                    s.target.same_window(Target::foreground()?) && cursor()? == s.origin,
                    "Fenster oder Mausposition geändert."
                );
                let origin = s.origin;
                self.step_done(text.into(), origin);
            }
            Event::End(msg) => self.finish(&msg),
        }
        Ok(())
    }

    fn handle(&mut self, msg: &MSG) -> Result<bool> {
        match msg.message {
            ui::PICK if self.live.is_some() => {
                let target = self.live.as_ref().and_then(|l| l.target);
                self.reset("Mikrofon aus.");
                if msg.wParam == 2 {
                    self.panel.quick = target;
                    self.panel.refresh();
                    self.panel.summon();
                }
            }
            ui::PICK if self.armed.is_some() => {
                if msg.wParam == 1 {
                    self.start(None)?;
                } else {
                    self.reset("Fensterwahl abgebrochen.");
                }
            }
            ui::CONTROL
                if self.armed.is_none()
                    && self.running.is_none()
                    && self.live.is_none()
                    && self.background.is_none() =>
            {
                match msg.wParam {
                    ui::ARM => self.arm(false)?,
                    ui::VOICE => self.arm(true)?,
                    ui::SEARCH => {
                        let q = self.panel.instruction();
                        if q.is_empty() {
                            self.panel
                                .status("Suchbegriff eingeben und auf die Lupe klicken.");
                            unsafe {
                                SetFocus(self.panel.field(ui::EDIT));
                            }
                        } else {
                            let request = self.questions.route(&q, self.panel.research, true);
                            let model = self.panel.selected_model().ok().flatten();
                            self.lookup(request, model)?;
                        }
                    }
                    ui::ENGINE
                    | ui::ASR
                    | ui::REPLIES
                    | ui::FOLLOW
                    | ui::PROVIDER
                    | ui::FORMAT
                    | ui::GUIDE..=ui::ACT
                    | ui::SETTINGS => self.panel.options(msg.wParam),
                    _ => {}
                }
            }
            WM_SYSKEYDOWN | WM_KEYDOWN
                if !self.panel.mic_shortcut.available()
                    && msg.wParam == b'M' as usize
                    && self.live.is_none()
                    && self.running.is_none()
                    && self.armed.is_none()
                    && (msg.hwnd == self.panel.main
                        || unsafe { IsChild(self.panel.main, msg.hwnd) != 0 })
                    && unsafe {
                        GetKeyState(VK_CONTROL as i32) < 0
                            && GetKeyState(VK_MENU as i32) < 0
                            && GetKeyState(VK_RMENU as i32) >= 0
                    }
                    && msg.lParam & (1 << 30) == 0 =>
            {
                self.arm(true)?
            }
            WM_HOTKEY => match msg.wParam as i32 {
                MIC_KEY | ONE_KEY => {
                    if self.live.is_some()
                        || self.armed.is_some()
                        || self.running.is_some()
                        || self.background.is_some()
                    {
                        self.reset("Gestoppt. Mikrofon aus.");
                    } else {
                        self.panel.quick = Target::foreground().ok();
                        self.arm(true)?;
                    }
                }
                SUMMON => {
                    let selected = Target::foreground().ok();
                    self.reset("Bereit für einen neuen Auftrag.");
                    self.panel.quick = selected;
                    self.panel.refresh();
                    self.panel.summon();
                }
                START => self.start(None)?,
                STOP => self.reset("Gestoppt. Keine Aktion ausstehend."),
                _ => {}
            },
            WM_TIMER if msg.hwnd == self.panel.main && msg.wParam == ui::FORGET => {
                if privacy::active()
                    && self.live.is_none()
                    && self.armed.is_none()
                    && self.running.is_none()
                    && self.background.is_none()
                {
                    self.panel.quick = None;
                    self.panel.refresh();
                    self.panel.forget();
                    self.last_sketch = None;
                }
            }
            WM_TIMER if msg.hwnd == self.panel.main => self.check()?,
            session::WAKE => self.event()?,
            WM_KEYDOWN if msg.wParam == VK_ESCAPE as usize && self.last_sketch.is_some() => {
                self.panel.hide_drawing();
                self.last_sketch = None;
            }
            WM_KEYDOWN
                if msg.wParam == VK_ESCAPE as usize
                    && self.running.is_none()
                    && self.live.is_none()
                    && self.armed.is_none() =>
            unsafe {
                if privacy::active() {
                    self.panel.quick = None;
                    self.panel.forget();
                }
                ShowWindow(self.panel.main, SW_MINIMIZE);
            },
            WM_KEYDOWN
                if msg.wParam == VK_RETURN as usize
                    && self.running.is_none()
                    && self.live.is_none()
                    && self.armed.is_none()
                    && msg.hwnd == self.panel.field(ui::EDIT) =>
            {
                self.arm(false)?
            }
            _ => return Ok(false),
        }
        Ok(true)
    }
}

fn app(local: Option<String>) -> Result<()> {
    let mut app = App {
        panel: Panel::create()?,
        questions: Default::default(),
        work: Default::default(),
        background: None,
        context: Default::default(),
        sketch: None,
        last_sketch: None,
        live: None,
        armed: None,
        running: None,
        client: model::client()?,
        settling: None,
    };
    let smoke = std::env::args().any(|s| s == "--smoke");
    #[cfg(feature = "desktop-test")]
    {
        unsafe {
            SetWindowTextW(app.panel.main, w!("OpenDive Praxistest"));
        }
        app.panel.speak = false;
    }
    if !smoke {
        app.panel.preload();
        opendive::browse::warm();
        if let Some(name) = local {
            app.panel.select_local(name);
        }
        std::thread::spawn(|| {
            let _ = opendive::speech::prepare_streaming();
        });
        if app.panel.nano && (!privacy::active() || opendive::settings::get().preload) {
            // Load local weights in the background without opening the microphone.
            std::thread::spawn(|| {
                let _ = opendive::transcribe::prepare();
            });
        }
        app.panel.shortcut = opendive::hotkeys::register(app.panel.main as isize, SUMMON, b'D');
        app.panel.one_key =
            unsafe { RegisterHotKey(app.panel.main, ONE_KEY, MOD_NOREPEAT, VK_F8 as u32) != 0 };
        app.panel.mic_shortcut =
            opendive::hotkeys::register(app.panel.main as isize, MIC_KEY, b'M');
        app.panel.refresh();
    }
    if smoke {
        ensure!(app.panel.mode == ui::AUTO, "Auto mode missing");
        for i in 1..=PROVIDERS.len() {
            app.panel.choose(i);
            ensure!(
                i == PROVIDERS.len() || !app.panel.model().is_empty(),
                "No model label"
            );
            app.panel.mode = ui::AUTO;
            app.panel.refresh();
            app.panel.options(ui::GUIDE);
        }
        app.panel.choose(0);
        if privacy::active() {
            ensure!(
                app.panel.research == research::Mode::Off,
                "Private mode enabled web search"
            );
            app.panel.windows_only();
        }
        app.arm(true)?;
        ensure!(
            app.armed
                .as_ref()
                .is_some_and(|(t, _)| t.voice && t.preview_only && t.model.is_none()),
            "Guide mode must be read only"
        );
        app.reset("Cancelled before capture");
        app.panel.mode = ui::AUTO;
        app.panel.refresh();
        ensure!(!app.panel.embed, "Automatik darf nicht nur markieren");
        app.panel.choose(0);
        app.panel.options(ui::GUIDE);
        unsafe {
            SetWindowTextW(app.panel.field(ui::EDIT), w!("Launch"));
        }
        app.arm(false)?;
        ensure!(app.armed.is_some(), "Could not arm");
        app.context.remember("fixture", "private answer");
        app.reset("Smoke check complete");
        if privacy::active() {
            ensure!(
                app.panel.instruction().is_empty()
                    && app.context.recall("wiederhole deine antwort").is_none(),
                "Private command survived reset"
            );
            app.handle(&MSG {
                hwnd: app.panel.main,
                message: WM_TIMER,
                wParam: ui::FORGET,
                ..Default::default()
            })?;
            ensure!(app.panel.is_empty(), "Expired panel retained text");
        }
        ensure!(
            app.armed.is_none() && app.running.is_none(),
            "Did not cancel"
        );
        app.panel.hint(
            "Opendive   /   Local preview",
            "The marker shows where an action would run.",
            Some((360, 260)),
        );
        unsafe {
            ensure!(
                SetTimer(app.panel.main, 9, 800, None) != 0,
                "Smoke timer unavailable"
            );
        }
    }
    unsafe {
        let mut msg = MSG::default();
        loop {
            let code = GetMessageW(&mut msg, null_mut(), 0, 0);
            if code <= 0 {
                break;
            }
            if smoke && msg.message == WM_TIMER && msg.wParam == 9 {
                DestroyWindow(app.panel.main);
                continue;
            }
            match app.handle(&msg) {
                Ok(true) => continue,
                Err(e) => {
                    app.reset(&format!("{e:#}"));
                    continue;
                }
                Ok(false) => {}
            }
            if IsDialogMessageW(app.panel.main, &msg) == 0 {
                TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
        }
    }
    Ok(())
}

#[tokio::main(worker_threads = 2)]
async fn main() {
    if std::env::args().nth(1).as_deref() == Some("--read-aloud") {
        if opendive::reply::playback().is_err() {
            std::process::exit(1);
        }
        return;
    }
    privacy::initialize(std::env::args().skip(1));
    let local = if cfg!(feature = "desktop-test") || std::env::args().any(|a| a == "--smoke") {
        None
    } else {
        opendive::hardware::auto().await
    };
    if let Err(e) = opendive::settings::load().and_then(|_| app(local)) {
        if std::env::args().any(|a| a == "--smoke") {
            eprintln!("{e:#}");
            std::process::exit(1);
        }
        unsafe {
            MessageBoxW(
                null_mut(),
                wide(&format!("{e:#}")).as_ptr(),
                w!("Opendive"),
                MB_ICONERROR,
            );
        }
    }
}
