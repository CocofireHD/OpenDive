<p align="center">
  <img src="site/opendive.png" width="104" alt="">
</p>
<h1 align="center">OpenDive</h1>
<p align="center"><strong>Voice and text control for Windows 11</strong></p>
<p align="center">
  <a href="https://cocofirehd.github.io/OpenDive/">Website</a> ·
  <a href="https://cocofirehd.github.io/OpenDive/#film">48-second demo</a> ·
  <a href="docs/private-inference.md">Privacy and benchmarks</a> ·
  <a href="CONTRIBUTING.md">Contribute</a>
</p>

OpenDive is an independent, MIT-licensed Windows assistant. Press **F8** to speak or **Ctrl + Alt + D** to type. Switch apps, scroll, find a button or ask about a window. Basic controls work without a chat model or an account.

<p align="center">
  <a href="https://cocofirehd.github.io/OpenDive/#film"><img src="site/poster.jpg" width="800" alt="Watch the OpenDive video with English narration and captions"></a>
</p>

## Try it on Windows 11 x64

Install [Git](https://git-scm.com/download/win), [Rust stable](https://rustup.rs/) with the MSVC toolchain and Visual Studio Build Tools with **Desktop development with C++**. Open PowerShell in a folder where you keep projects. This preview lives on [PR #1](https://github.com/CocofireHD/OpenDive/pull/1).

```powershell
git clone --branch feat/private-local-inference https://github.com/CocofireHD/OpenDive.git
cd OpenDive
cargo build --release --locked
.\Get-Speech.ps1
.\Get-TranscribeFull.ps1 -RuntimeOnly
.\target\release\opendive.exe
```

- **Typing only** — Skip both installers for Windows controls. For local chat, keep the runtime installer.
- **Voice** — The first script installs Vosk with English streaming recognition. Allow desktop microphone access in Windows. Wait for **Listening** before speaking.
- **Local models** — The second script installs the pinned llama.cpp runtime. Supply your own compatible GGUF weights. No model is downloaded when you launch OpenDive.

Skip packs you already installed. Setup needs internet access. Downloads are checked against pinned SHA-256 digests. Keep the `speech` folder in the checkout or beside a portable executable. To start again, run `.\Start-Opendive.ps1`.

## A first voice session

Focus a harmless test window, press **F8** once and say **“Draw a circuit.”** When the drawing appears, say **“Open the switch.”** The lamp goes out. Both drawings are built in. Keep the same voice session open for the follow-up.

| Draw a circuit | Open the switch |
| --- | --- |
| ![Current flowing through a lit lamp](site/circuit.png) | ![The circuit with the switch open and lamp off](site/switch.png) |

Press **F8** again or **Esc** to end the session. A typed request has its own context. The panel’s gear shows the registered shortcuts, speech engine and reply settings. **Ctrl + Alt + M** is an alternate microphone shortcut. Windows may require **Shift** if another app has claimed it.

| Try saying | What to expect |
| --- | --- |
| “Open Notepad and type hello world” | Switch to Notepad and enter the dictated text in a focused editable area. |
| “Show me Settings” | Highlight a matching visible control in the active app. |
| “Click Settings” | In Auto, click a verified, unambiguous target. |
| “Scroll down” | Move the scrollable region beneath the pointer. |
| “Pause the video” | Look for a matching player control or Windows media session. |
| “Open a new tab” | Send Ctrl + T in a supported browser. |
| “Analyze this window” | Read the active window. Ask “What did you find?” in the same voice session. |

**Guide** highlights controls without clicking. **Auto** performs supported actions directly. Keep the desktop supervised. Move the pointer to interrupt automation, or press **Esc** to stop. Some apps hide controls, block focus changes or expose ambiguous labels. An early step in a multi-step command may already have taken effect when you cancel. Avoid sensitive windows, payments, security prompts and unattended high-impact tasks.

## Pick a model

<p align="center"><img src="site/settings.png" width="620" alt="Private settings showing Qwen3.5 2B, Load GGUF file and the speech and reply controls"></p>

### Private mode is the default

1. Install the runtime as shown above. Open the gear and choose **Load GGUF file…**.
2. Select a trusted local chat model ending in `.gguf`. The button checks the file header. llama.cpp checks model compatibility when it loads. The first request can take longer while the model warms up.
3. Choose **Windows only** from the model menu to stop using the model. The file selection lasts for the current app run.

You can also set `$env:OPENDIVE_GGUF = 'D:\Models\chat.gguf'` before launch. If you have Ollama, `ollama pull qwen3.5:2b` installs a model OpenDive can discover directly on disk without calling the daemon. Use `$env:OPENDIVE_DEVICE = 'cpu'` to force CPU inference. See [settings, model discovery and measured latency](docs/private-inference.md).

OpenDive keeps private session data in memory and clears context at reset. It does not write a task history of your audio, prompts, screen contents or answers. Private mode blocks remote providers, background research, Browse, site-search URLs and workbook exports. Commands that open a website, type into an app or change files still affect the destination. Windows and other apps may keep their own records. An explicit screen question can include other visible apps, so hide sensitive information first.

### Connected mode is optional

Close OpenDive, run `.\Start-Opendive.ps1 -Mode Connected` and open the gear. Select a provider and enter an available model ID. Names shown in screenshots are examples. Hosted providers may require a separate account, key and payment.

| Provider | Configuration |
| --- | --- |
| Ollama | Run the local service on port 11434. Choose an installed model. |
| Local API / LM Studio | Start a compatible server on port 1234 or set `OPENDIVE_PORT`. |
| OpenAI | Enter a session key or set `OPENAI_API_KEY`. |
| Gemini | Enter a session key or set `GEMINI_API_KEY`. |
| Claude | Enter a session key or set `ANTHROPIC_API_KEY`. |
| OpenRouter | Enter a session key or set `OPENROUTER_API_KEY`. |
| Custom API | Set a compatible base URL and model ID in Settings or use `OPENDIVE_BASE_URL`, `OPENDIVE_MODEL` and `OPENDIVE_API_KEY`. HTTP is limited to loopback. |

Microphone audio stays on the PC. A connected provider may receive your request, prior steps and window text or a window image, depending on settings. Enter keys only in the key field or your process environment. Never commit credentials. A ChatGPT subscription or Codex session does not provide API access.

## More options

- [Speech engines, provider selection, search, Browse and analysis](docs/usage.md)
- [Privacy boundaries, custom labels and reproducible inference measurements](docs/private-inference.md)
- [Contributor setup, tests and screenshots](CONTRIBUTING.md)

The [MIT license](LICENSE) covers OpenDive source. Third-party binaries, fonts and model weights have their own licenses. The demo uses captured Windows app states, synthetic English narration and an original score. It illustrates the interaction and does not measure elapsed response time.
