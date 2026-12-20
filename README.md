# OpenDive

A voice and text assistant for Windows 11 x64. Press **F8** once while working in an app, say what you want in German, and watch the result on screen. Use **Ctrl + Alt + D** to type instead. OpenDive is an independent open-source project. It does not use a ChatGPT subscription, Codex session or private OpenAI APIs.

## Private by default

OpenDive 0.9 starts in **Privat**. It uses Windows accessibility, local OCR and optional local speech and text models. A voice session can remember what you just asked. End it with **F8** or **Esc**. OpenDive clears the session, including completed analyses and hidden overlay text. Each typed task has its own context. The visible answer expires after 30 seconds by default.

OpenDive keeps no history files of your audio, prompts, screen contents or answers in this profile. It blocks third-party model APIs, browser extensions, background search, site-search URLs and workbook exports. Actions you request, such as opening a website, typing into an app and renaming a file, still affect the destination. Windows, browsers, other apps and sites may retain their own data.

Use **--connected** for external integrations and persistent exports. This is a separate launch mode. Read the [privacy boundaries, configuration and reproducible benchmark](docs/private-inference.md) before enabling it.

## Get started

Install Rust stable with the MSVC toolchain and Visual Studio Build Tools with **Desktop development with C++**. In PowerShell, from the checkout, run

```powershell
cargo build --release --locked
.\Get-Speech.ps1
.\Get-TranscribeFull.ps1
.\target\release\opendive.exe
```

For typed Windows commands you can skip both downloads. For local text inference, install the full pack above or run `.\Get-TranscribeFull.ps1 -RuntimeOnly`, then provide a GGUF chat model. OpenDive can find the local `qwen3.5:2b` blob installed by Ollama without contacting the daemon.

The first script installs Vosk and a German model for live partial transcripts. The second adds [Cohere Transcribe 2 (2B)](https://huggingface.co/ggml-org/cohere-transcribe-2.0-GGUF) for final recognition, with a pinned Windows llama.cpp runtime. Allow about 2.4 GB of disk space. For smaller machines, use `Get-Transcribe.ps1` for Nano instead. Both packs can coexist. Both scripts verify pinned downloads with SHA-256. The speech assets live in the speech directory beside the portable executable or at the root of a source checkout. Keep them together.

The interface and voice commands currently target German. The assistant can also locate English labels. The gear opens settings. Text replies are the default. Spoken replies are optional. Press **Esc** during a task to stop. F8 toggles the microphone globally while the app runs. Ctrl + Alt + M remains available, with Shift added if that combination is taken. Settings show the registered shortcuts. Wait for “Hört zu” before speaking. The streaming decoder and GPU model warm up in the background. With Cohere enabled, short playback and scrolling commands also use the final model. The first command can take longer while the model loads.

## Tabs and live commands

With **Automatik** selected, press **F8** in the target window. Use **Esc** to cancel. Switch to **Nur zeigen** for read-only guidance.

| Example | What happens |
| --- | --- |
| Öffne einen Tab | Sends Ctrl + T in the active supported browser |
| Wechsle zum zweiten Tab | Selects the second visible tab in visual order |
| Öffne den YouTube-Tab | Matches a unique visible tab title |
| Zeig mir den zweiten Tab | Marks its position |
| Geh einen Tab zurück | Sends Ctrl + Shift + Tab |
| Runterscrollen | Scrolls down, using Windows accessibility when available and mouse wheel input otherwise |
| Geh auf den Desktop und benenne den Ordner Videos in Urlaub um | Shows the Windows desktop and renames the matching folder on your personal desktop |
| Benenne die Datei Notizen in Ideen um | On the desktop, renames a unique matching file and preserves its extension |

For a longer request, OpenDive can start the first step once it hears “und” after a stable desktop, common app, browser shortcut or directional scroll command. The first step can already have taken effect if you change your mind. The final transcript is checked against that step before the rest runs. A mismatch stops the sequence. File operations, typing and clicks wait for the full instruction.

Renaming is limited to a single directly named item on the active desktop. Hidden items, system entries and reparse points are excluded. Existing files are never replaced. If you say “Benenne den Videos-Folder um” without a new name, OpenDive asks Windows to start inline editing. Enter the new name and press Enter.

## Background analysis in Automatik

In Privat you can analyze the active window and follow up within the same voice session. **--connected** enables Browse, external research, Excel and analysis follow-ups across separate typed tasks.

Press **F8** and start a task. Keep speaking after the first command. You can scroll, switch tabs and change windows while an analysis runs. Speak the commands below separately. You can also use **Ctrl + Alt + D** for one typed command at a time.

| Example | What happens |
| --- | --- |
| Analysiere dieses Fenster | Reads visible text in the active app. Shared browser tabs can provide structured entries. |
| Nimm diese Seite dazu | After the first capture, adds another window or page to the same analysis. |
| Suche auf YouTube nach Rust und vergleiche die ersten fünf Videos | Uses an OpenCode Browse background tab. GitHub projects and X posts also support a named search. |
| Gehe zu meinem YouTube-Kanal und analysiere meine letzten fünf Videos mit Klickrate | Reads the upload list of the current Studio channel. With an explicit request for Klickrate or CTR, tries the reach page of up to five videos. |
| Recherchiere Rust und vergleiche die ersten fünf Quellen | Uses public DuckDuckGo result snippets if research is enabled. |
| Berücksichtige vor allem die Aufrufe | Revises the selected task, keeping the collected data. |
| Zur Analyse, erstelle einen Plan für sieben Tage | Sends a custom follow-up to the local model. |
| Mach daraus eine Excel-Tabelle mit Diagramm | Creates a new workbook in Documents under OpenDive when ready. |
| Was hast du bisher herausgefunden | Shows the latest result or progress. Say “Mehr Details” and then “Lies weiter” for longer answers. |
| Schreib das Ergebnis in den Editor | Sends the short answer as text to Windows Notepad. |
| Zurück zur ersten Aufgabe | Selects one of two independent tasks. “Aufgabe zwei” switches back. |
| Analyse abbrechen | Cancels the selected task. Esc or F8 ends the voice session and stops all pending analyses. |

You can ask for an Excel export or revise the goal while OpenDive gathers evidence. Capture the first window before changing focus. Once captured, its contents remain available across window changes. Up to three sources and 24 entries per capture are retained. The next task after the first two replaces the least recently used finished task. Work is kept in memory and expires after ten minutes without activity. The voice session now uses a ten-minute idle timeout since the last recognized command.

Analysis uses the private llama.cpp worker or a selected local, non-cloud Ollama model in connected mode. Without one, OpenDive can show extracted text and compare recognized view or star counts. Window capture uses Windows accessibility and OCR if no shared tab is available. The analysis reads text and metadata only. It cannot judge a thumbnail image or play through a video. A Studio request requires a connected, signed-in browser. The order follows the current upload list. Check the sort order before interpreting it as recency. Changed layouts, unavailable metrics and sign-in screens can limit the results.

Files use the Windows Documents folder, which may be synced if Windows redirects it. Say “Wo ist die Tabelle” to see the last file path. The workbook includes source rows and a summary. The chart uses at least two comparable view counts or star counts, including rounded values when a site abbreviates them. Missing values are left blank. This export does not create Google Sheets or upload files.

## OpenCode Browse in connected mode

OpenDive uses the local [OpenCode Browse](https://opencode.ai/product/browse) MCP server when installed. The default executable is `%USERPROFILE%\.local\bin\browse.exe`. To select a different installation, set `OPENDIVE_BROWSE` to an absolute executable path before launch. Set it to `off` to disable the integration. No separate OpenCode chat session is needed.

1. Install the Browse browser extension and pair it once with `browse pair` if needed. Open the paired browser and run `browse status` to check the connection.
2. To use Browse on an existing page, click the extension button for that tab. With the page focused, use F8 in Automatik and say “Runterscrollen”, “Klicke auf Einstellungen” or “Pausiere das Video”. The status includes “Browse” for actions handled through the extension. Other foreground windows retain Windows input. Visible tab creation and switching use Windows because Browse creates background tabs.
3. For an independent Browse tab say “Öffne YouTube im Hintergrund und scrolle runter” or “Suche auf GitHub nach OpenDive im Hintergrund”. The supported steps in that request stay in the new tab. If Browse is unavailable the request stops. Later ordinary commands address your foreground window.

Browse can use the signed-in browser profile. OpenDive sends fixed browser operations, named destinations and explicit site searches. A Studio analysis can follow validated channel and video IDs on the same origin. It uses the tab list locally to check the target. Closing the tab or detaching it via the extension ends access. Browser sign-in and payment handoffs stay with you.

## Playback, scrolling and screen questions

Press **F8** while the player is in front. In **Automatik**, say “Pausiere das Video”, “Spiel das Video weiter”, “Scrolle mal bitte runter” or “Scroll wieder nach oben”. These commands bypass the chat model. OpenDive checks for a unique directional player button and can also use a matching Windows media session. Hidden controls, multiple media sessions and custom players can prevent playback control. Scrolling targets a scrollable region under the pointer or a visible scroll area. Apps can ignore wheel input.

“Klicke auf Einstellungen” requests a click. “Zeig mir Einstellungen” highlights the control. Automatic clicks require a verified target and a supported action. Automatik runs supported commands directly. An ambiguous or unsupported action stops with a status message. **Nur zeigen** is read-only.

Ask “Was steht auf meinem Bildschirm?”, “Was siehst du auf dem zweiten Monitor?” or “Analysiere beide Bildschirme”. A single explicit display question captures the visible monitor once, including other visible apps. Numbering runs from left to right. Windows OCR reads the text. The private model can summarize extracted text. In connected mode a local non-cloud Ollama model can also receive downscaled images when you select image mode. Without a local model you get a text excerpt. Display answers never trigger actions. Hide sensitive content before asking. Protected video and some hardware overlays can appear blank.

## Search the web in connected mode

Press **F8** and ask “Wann erschien GPT-5?” or type the question and press **Enter**. OpenDive displays a short text answer and its source domain. If you ask “Wann released das neue KI-Modell?” without a recent topic, it asks for the name. Say the name within a minute. Press **Esc** to cancel.

Use the gear to set **Web**.

- **Automatisch** (default) looks up recognized factual and time-sensitive questions automatically.
- **Auf Anfrage** searches only when you click the magnifying glass or explicitly ask, for example “Suche im Web nach Polarlichtern”. The magnifying glass treats the entire field as search text.
- **Aus** disables background web searches. Explicit app commands like “Suche auf YouTube nach Jazz” still control the requested site.

OpenDive sends the search topic to DuckDuckGo’s free Instant Answer API. When the evidence is missing or the question needs recent information, it can also request DuckDuckGo’s public HTML results in the background. It never opens a browser or follows result links for research. DuckDuckGo may return no results or limit requests. No search API key is needed.

The search request contains text only. If you select a chat model, it receives the question and short evidence snippets to draft an answer. Choose a local model to keep that step on your PC. Without a usable model, OpenDive shows a source excerpt. Search responses cannot trigger desktop actions. Press **Esc** to cancel.

## Try a conversation

Leave the microphone on between sentences. These examples use separate turns.

1. Say “Öffne YouTube”. Once it opens, say “Öffne das erste Video”. The assistant looks for visible watch links inside the page. A browser tab, bookmark or generic OCR match cannot qualify as a video.
2. In connected mode, say “Such dort nach Katzenvideos”, then “Zeig mir das dritte”. The assistant points to the third visible matching video. A click dismisses the marker.
3. Say “Öffne den Rechner und berechne 27 mal 4”, “Teile das Ergebnis durch sechs”, “Multipliziere das mit fünf” and “Und jetzt plus drei”. Expect 108, 18, 90 and 93 in Windows Calculator.
4. Say “Erkläre mir den Stromkreislauf”, then “Öffne den Schalter”. Say “Zeichnung weg” to dismiss the overlay. Try “Zeig mir als Diagramm, wie eine Anfrage vom Browser über den Server zur Datenbank geht” with a chat model.

## Other commands

| Say or type | Expected behavior |
| --- | --- |
| Öffne den Rechner und rechne acht mal sieben | Activates Calculator, uses its buttons and checks the displayed result |
| Zeig mir, wo ich den Verlauf finde | Finds the matching visible control in the current window |
| Wo kann ich das exportieren? | Points to an available control and leaves the click to you |
| Markiere den zweiten Link | Highlights a visible link in visual order |
| Suche auf YouTube nach Katzen und öffne das erste Video | Sends the spoken search terms to YouTube and selects a visible result |
| Öffne das erste Video auf YouTube | Looks for a visible YouTube watch link in a supported browser |
| Wechsle zum Editor und schreibe Hallo Welt | Switches to Notepad and checks the inserted text |
| Fasse den Text zusammen und schreibe die Zusammenfassung in den Editor | Uses the selected model to read the current window and transfer a short answer |

Start from an empty editor when testing dictation. Calculator should be in standard mode. A site may require sign-in, a cookie choice or scrolling before there is a matching link. A click dismisses the highlight and reaches the app underneath.

## Local models in connected mode

Windows-only commands, accessibility lookup, OCR and speech run without a chat model. For open-ended questions, translation across unfamiliar labels and planning, install [Ollama](https://ollama.com/) and pull a model that fits your machine. For example, on an 8 GB dedicated GPU, try

```powershell
ollama pull qwen3.5:4b
.\Measure-Models.ps1
```

Restart OpenDive after benchmarking. The script compares up to five installed candidates on 12 synthetic German control-selection requests. It excludes warm-up and records hits, average server duration, prefill and generation time. It does not capture your screen. The local profile is tied to model digests. The profile measures a small task sample. Actual performance depends on screen complexity, model load time, context length, drivers and free memory.

In connected mode OpenDive checks the local Ollama catalog on port 11434. It uses dedicated video memory and available RAM to filter known model families. Among measured candidates, it prefers higher accuracy and then lower latency. With no suitable measurements it may suggest an unmeasured model by size. If the memory budget rules out every candidate, OpenDive checks for an already GPU-resident model with a matching local name and digest. With no suitable model it starts in Windows-only mode. Set **OPENDIVE_OFFLINE=1** to skip discovery and disable background web searches. This setting does not block explicit website requests or manually selected providers. No weights are pulled on startup.

## Speech and context

The gear lets you select Vosk, Nano, or the full model on GPU or CPU. When the full pack is installed and no preference is saved, OpenDive tries Vulkan on machines with at least 6 GiB dedicated graphics memory and adequate RAM. A failed GPU startup falls back to CPU. The full model uses a private, authenticated loopback worker with no web UI, started and stopped with the app. No microphone audio is recorded during warm-up. Vosk previews can change. An early navigation step can run while you finish speaking. The final transcript determines the rest of the plan.

Within a session, OpenDive keeps references to selected apps, the last verified small nonnegative integer and the active supported site. The private model and local Ollama can use up to 12 recent question/answer pairs in the same window for follow-ups. Switching windows drops this per-window history. The two background analyses have separate session memory. Context expires after 10 minutes of inactivity. Stopping a voice session clears its context. No conversation log is written to disk by OpenDive.

## Providers and privacy

In connected mode, open the gear and select Windows local, Ollama, Local API, OpenAI, Gemini, Claude, OpenRouter or a custom OpenAI-compatible endpoint. Use a valid model ID for your account. The local compatible endpoint defaults to port 1234. Set OPENDIVE_PORT to change it. Custom endpoints support HTTPS and loopback HTTP. You can set OPENDIVE_BASE_URL, OPENDIVE_MODEL and OPENDIVE_API_KEY. Keep keys out of source control.

Audio stays on the PC. A model request can include the instruction, previous steps and visible text or a screenshot of the selected window, depending on the mode. Remote providers may bill requests and retain data under their own policies. Avoid sensitive windows. OCR and screenshots can include private content. Selecting Windows-only mode disables chat-model calls.

## Scope

OpenDive uses bounded task plans, Windows accessibility information, OCR and optional model inference. It can switch between uniquely identified windows, start selected applications, show suggestions, scroll, click and dictate. It checks the active window and target before acting. Automatic mode handles verified navigation and some routine actions directly. Unsupported actions stop without a confirmation prompt. Moving the mouse interrupts execution. In local automatic voice mode you can switch windows between requests. A highlighted suggestion remains available while you move toward it.

This is experimental software. Not every app exposes controls, and a model can select the wrong one. Windows may block foreground activation, elevated windows and global shortcuts. Password managers, payments, security dialogs and unattended high-impact actions are outside the intended use. Keep the desktop supervised.

## Development

```powershell
cargo fmt --check
cargo test --locked --release
cargo clippy --locked --all-targets --all-features -- -D warnings
.\target\release\opendive.exe --smoke | Out-Null
.\target\release\latency.exe replay .\tests\voice\order.pcm
```

See [speech](docs/live-0.4.md), [automation](docs/automation-0.5.md) and [desktop integration](docs/desktop-0.6.md) for implementation details and test limits.

The application source is [MIT licensed](LICENSE). Third-party binaries and model weights have separate licenses. Speech installers preserve the supplied model licenses and ONNX Runtime notices.
