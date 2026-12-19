# OpenDive

A voice and text assistant for Windows 11 x64. Press **Ctrl + Alt + M** while working in an app, say what you want in German, and watch the result on screen. Use **Ctrl + Alt + D** to type instead. OpenDive is an independent open-source project. It does not use a ChatGPT subscription, Codex session or private OpenAI APIs.

## Get started

Install Rust stable with the MSVC toolchain and Visual Studio Build Tools with **Desktop development with C++**. In PowerShell, from the checkout, run

```powershell
cargo build --release --locked
.\Get-Speech.ps1
.\Get-Transcribe.ps1
.\target\release\opendive.exe
```

You can skip both downloads for typed input. The first script installs Vosk and a German model for live partial transcripts. The second adds [Cohere Transcribe 2 Nano INT8](https://huggingface.co/gn64/cohere-transcribe-2-nano-onnx-int8) and ONNX Runtime for a local second pass. Both scripts verify pinned downloads with SHA-256. The speech assets live in the speech directory beside the portable executable or at the root of a source checkout. Keep them together.

The interface and voice commands currently target German. The assistant can also locate English labels. The gear opens settings. Text replies are the default. Spoken replies are optional. Press **Esc** during a task to stop. If Windows has reserved a shortcut, check the actual binding in settings. OpenDive tries adding Shift.

## Try it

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

At startup OpenDive checks the local Ollama catalog on port 11434. It uses dedicated video memory and available RAM to filter known model families. Among measured candidates, it prefers higher accuracy and then lower latency. With no suitable measurements it may suggest an unmeasured model by size. With no suitable model it starts in Windows-only mode. Set **OPENDIVE_OFFLINE=1** to skip discovery. This setting does not block explicit website requests or manually selected providers. No weights are pulled on startup.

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
