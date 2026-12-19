# OpenDive

A voice and text assistant for Windows 11 x64. Press **F8** once while working in an app, say what you want in German, and watch the result on screen. Use **Ctrl + Alt + D** to type instead. OpenDive is an independent open-source project. It does not use a ChatGPT subscription, Codex session or private OpenAI APIs.

## Get started

Install Rust stable with the MSVC toolchain and Visual Studio Build Tools with **Desktop development with C++**. In PowerShell, from the checkout, run

```powershell
cargo build --release --locked
.\Get-Speech.ps1
.\Get-TranscribeFull.ps1
.\target\release\opendive.exe
```

You can skip both downloads for typed input. The first script installs Vosk and a German model for live partial transcripts. The second adds [Cohere Transcribe 2 (2B)](https://huggingface.co/ggml-org/cohere-transcribe-2.0-GGUF) for final recognition, with a pinned Windows llama.cpp runtime. Allow about 2.4 GB of disk space. For smaller machines, use `Get-Transcribe.ps1` for Nano instead. Both packs can coexist. Both scripts verify pinned downloads with SHA-256. The speech assets live in the speech directory beside the portable executable or at the root of a source checkout. Keep them together.

The interface and voice commands currently target German. The assistant can also locate English labels. The gear opens settings. Text replies are the default. Spoken replies are optional. Press **Esc** during a task to stop. F8 toggles the microphone globally while the app runs. Ctrl + Alt + M remains available, with Shift added if that combination is taken. Settings show the registered shortcuts. Wait for “Hört zu” before speaking. The streaming decoder and GPU model warm up in the background. Short playback and scrolling commands can use a finalized streaming transcript while the larger model loads. Other requests can still take longer during startup.

## Playback, scrolling and screen questions

Press **F8** while the player is in front. In **Automatik**, say “Pausiere das Video”, “Spiel das Video weiter”, “Scrolle mal bitte runter” or “Scroll wieder nach oben”. These commands bypass the chat model. OpenDive checks for a unique directional player button and can also use a matching Windows media session. Hidden controls, multiple media sessions and custom players can prevent playback control. Scrolling targets a scrollable region under the pointer or a visible scroll area. Apps can ignore wheel input.

“Klicke auf Einstellungen” requests a click. “Zeig mir Einstellungen” highlights the control. Automatic clicks require a verified target and a supported action. Uncertain actions can require confirmation. **Nur zeigen** is read-only.

Ask “Was steht auf meinem Bildschirm?”, “Was siehst du auf dem zweiten Monitor?” or “Analysiere beide Bildschirme”. A single explicit display question captures the visible monitor once, including other visible apps. Numbering runs from left to right. Windows OCR reads the text. If selected, a local non-cloud Ollama model can summarize it. In image mode, it can also receive downscaled images. Without a local model you get a text excerpt. Display answers never trigger actions. Hide sensitive content before asking. Protected video and some hardware overlays can appear blank.

## Search the web

Press **F8** and ask “Wann erschien GPT-5?” or type the question and press **Enter**. OpenDive displays a short text answer and its source domain. If you ask “Wann released das neue KI-Modell?” without a recent topic, it asks for the name. Say the name within a minute. Press **Esc** to cancel.

Use the gear to set **Web**.

- **Automatisch** (default) looks up recognized factual and time-sensitive questions automatically.
- **Auf Anfrage** searches only when you click the magnifying glass or explicitly ask, for example “Suche im Web nach Polarlichtern”. The magnifying glass treats the entire field as search text.
- **Aus** disables background web searches. Explicit app commands like “Suche auf YouTube nach Jazz” still control the requested site.

OpenDive sends the search topic to DuckDuckGo’s free Instant Answer API. When the evidence is missing or the question needs recent information, it can also request DuckDuckGo’s public HTML results in the background. It never opens a browser or follows result links for research. DuckDuckGo may return no results or limit requests. No search API key is needed.

The search request contains text only. If you select a chat model, it receives the question and short evidence snippets to draft an answer. Choose a local model to keep that step on your PC. Without a usable model, OpenDive shows a source excerpt. Search responses cannot trigger desktop actions. Use **Ctrl + Enter** to approve a pending desktop action or **Esc** to cancel it.

## Try a conversation

Leave the microphone on between sentences. These examples use separate turns.

1. Say “Öffne YouTube”. Once it opens, say “Öffne das erste Video”. The assistant looks for visible watch links inside the page. A browser tab, bookmark or generic OCR match cannot qualify as a video.
2. Say “Such dort nach Katzenvideos”, then “Zeig mir das dritte”. The assistant points to the third visible matching video. A click dismisses the marker.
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

## Local models

Windows-only commands, accessibility lookup, OCR and speech run without a chat model. For open-ended questions, translation across unfamiliar labels and planning, install [Ollama](https://ollama.com/) and pull a model that fits your machine. For example, on an 8 GB dedicated GPU, try

```powershell
ollama pull qwen3.5:4b
.\Measure-Models.ps1
```

Restart OpenDive after benchmarking. The script compares up to five installed candidates on 12 synthetic German control-selection requests. It excludes warm-up and records hits, average server duration, prefill and generation time. It does not capture your screen. The local profile is tied to model digests. The profile measures a small task sample. Actual performance depends on screen complexity, model load time, context length, drivers and free memory.

At startup OpenDive checks the local Ollama catalog on port 11434. It uses dedicated video memory and available RAM to filter known model families. Among measured candidates, it prefers higher accuracy and then lower latency. With no suitable measurements it may suggest an unmeasured model by size. If the memory budget rules out every candidate, OpenDive checks for an already GPU-resident model with a matching local name and digest. With no suitable model it starts in Windows-only mode. Set **OPENDIVE_OFFLINE=1** to skip discovery and disable background web searches. This setting does not block explicit website requests or manually selected providers. No weights are pulled on startup.

## Speech and context

The gear lets you select Vosk, Nano, or the full model on GPU or CPU. When the full pack is installed and no preference is saved, OpenDive tries Vulkan on machines with at least 6 GiB dedicated graphics memory and adequate RAM. A failed GPU startup falls back to CPU. The full model uses a private, authenticated loopback worker with no web UI, started and stopped with the app. No microphone audio is recorded during warm-up. Vosk previews can change. Only final commands can start tasks.

Within a session, OpenDive keeps references to selected apps, the last verified small nonnegative integer and the active supported site. Local Ollama can use up to 12 recent question/answer pairs in the same window for follow-ups. Switching windows drops this text history. Context expires after 10 minutes of inactivity. Stopping a voice session clears its context. No conversation log is written to disk by OpenDive.

## Providers and privacy

Open the gear and select Windows local, Ollama, Local API, OpenAI, Gemini, Claude, OpenRouter or a custom OpenAI-compatible endpoint. Use a valid model ID for your account. The local compatible endpoint defaults to port 1234. Set OPENDIVE_PORT to change it. Custom endpoints support HTTPS and loopback HTTP. You can set OPENDIVE_BASE_URL, OPENDIVE_MODEL and OPENDIVE_API_KEY. Keep keys out of source control.

Audio stays on the PC. A model request can include the instruction, previous steps and visible text or a screenshot of the selected window, depending on the mode. Remote providers may bill requests and retain data under their own policies. Avoid sensitive windows. OCR and screenshots can include private content. Selecting Windows-only mode disables chat-model calls.

## Scope

OpenDive uses bounded task plans, Windows accessibility information, OCR and optional model inference. It can switch between uniquely identified windows, start selected applications, show suggestions, scroll, click and dictate. It checks the active window and target before acting. Automatic mode handles verified navigation and some routine actions directly. Other actions need review. Moving the mouse interrupts execution. In local automatic voice mode you can switch windows between requests. A highlighted suggestion remains available while you move toward it.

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
