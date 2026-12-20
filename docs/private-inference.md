# Private inference on Windows 11

This build targets the three goals in [Tony Chang’s post](https://x.com/tonychang430/status/2134472570070061465). It is an independent MIT-licensed desktop implementation. No account or hosted service is required to use the private assistant.

## Run a private session

Build with stable Rust MSVC and the Visual Studio C++ build tools. Open PowerShell in the repository.

```powershell
cargo build --locked --release
.\Get-Speech.ps1
.\Get-TranscribeFull.ps1 -RuntimeOnly
ollama pull qwen3.5:2b
.\Start-Opendive.ps1
```

The installers and model download need internet access during setup. Skip any packs already present. The speech installer adds English streaming recognition by default. Choose `-Language de` for German instead. When both packs are installed, set `$env:OPENDIVE_LANGUAGE = 'de'` before launching to use German speech. For a higher-accuracy second pass, run `.\Get-TranscribeFull.ps1` in place of the runtime-only command. This adds the same pinned runtime alongside the optional Cohere model. Typed Windows commands work without these downloads.

In private mode, click the gear and **Load GGUF file…** to select a trusted local text model. The selection lasts until you quit or switch models. The picker checks the file header. Model compatibility still depends on llama.cpp.

Ollama is one way to get weights. If you have a compatible local chat GGUF, you can skip Ollama completely and set `$env:OPENDIVE_GGUF = 'D:\Models\chat.gguf'` before launching. The default discovery reads only the installed Qwen 3.5 2B manifest and its local model blob under `OLLAMA_MODELS` or `%USERPROFILE%\.ollama\models`. There is no daemon request, model pull or remote fallback. With no recognized weights or runtime, OpenDive starts in Windows-only mode unless you explicitly supplied an invalid path.

1. Open a test window with harmless text. Press **F8** and say “Analyze this window”. Ask “What did you find?” while the microphone is still active.
2. Say “Scroll down” or “Show me Settings”. Guidance can highlight a location. The constrained decoder described below has no click or typing operation.
3. Press **F8** again or **Esc**. Start another session and ask for the last result. The previous answer is unavailable. Use **Ctrl + Alt + D** to type an independent task.

## What stays on the PC

| Data or operation | Private mode |
| --- | --- |
| Audio and transcript | Vosk, optional local Cohere, transient queues. No audio or transcript log. |
| Screen and browser | Windows accessibility and OCR. The private chat model receives text only. Background web research, site searches and the Browse bridge are disabled. |
| Chat inference | A managed llama.cpp process on 127.0.0.1 with a per-process key. Proxies, redirects, server logging, web UI, tools, downloads and prompt caching are disabled. Startup checks that an unauthenticated request is rejected. |
| Session memory | Typed tasks end individually. Voice context, completed analyses and window references live until the session ends or expires. Ending the session drops the model and its worker. Preloading can start a fresh process with synthetic text only. |
| UI output | Reset clears the input, undo history, target and hidden overlays. A final message can remain visible for 30 seconds. An unsent draft expires after 60 seconds of inactivity. |
| Disk writes | No OpenDive task history, captures, chat logs or Excel exports. Model files, installed software, and non-content preferences such as speech engine and voice output can persist. |

The boundary is OpenDive’s own session content. A command can still launch a named website, interact with a browser, type in another application or rename a file. Those effects remain. Browser history, website logs, cloud sync, Windows paging, crash dumps, screen recorders, and the behavior of third-party binaries are outside this guarantee. Dropping buffers does not guarantee forensic memory erasure. In-flight native work can finish after cancellation. Only use trusted local models and binaries.

For optional external integrations, close the app and run `.\Start-Opendive.ps1 -Mode Connected` or `opendive.exe --connected`. This restores the provider menu, search, Browse and explicit exports. Those services have their own retention policies. The private profile takes precedence if both flags are passed. The separate diagnostic CLI includes other tests that can deliberately call external providers or use live windows. The `private` benchmark below works entirely on synthetic inputs.

## Customize without recompiling

Save this example as a UTF-8 JSON file on a local drive.

```json
{
  "preload": true,
  "answer_seconds": 20,
  "voice_idle_seconds": 90,
  "guide_labels": {
    "my calendar": "Calendar",
    "find messages": "Search messages"
  }
}
```

```powershell
$env:OPENDIVE_CONFIG = 'D:\Models\opendive.json'
$env:OPENDIVE_DEVICE = 'auto'
.\Start-Opendive.ps1
```

Say “Show me my calendar” to point to a visible Calendar control. Aliases apply only to guidance. The mapped string must match a visible, enabled, unique Windows control. It never becomes a command. Unknown settings are rejected. The answer lifetime is 5–60 seconds. Voice idle expiry is 30–600 seconds. Setting `preload` to false defers chat loading until needed, which saves idle GPU memory. The device options are `auto`, `gpu` (Vulkan0) and `cpu`. Auto can fall back to CPU. Set `OPENDIVE_GGUF=off` for Windows-only operation. No setting can enable an external provider in the private profile.

Contributors can change the matching vocabulary in [prefill.rs](../src/prefill.rs), the local worker in [full_asr.rs](../src/full_asr.rs), the policy in [privacy.rs](../src/privacy.rs), and settings in [settings.rs](../src/settings.rs). All application code is under the [MIT license](../LICENSE). Windows, dependencies and optional weights have their own licenses.

## Reproduce the inference comparison

```powershell
cargo fmt --check
cargo test --locked --release
cargo clippy --locked --all-targets --all-features -- -D warnings
.\Start-Opendive.ps1 -Mode Smoke
$env:OPENDIVE_DEVICE = 'gpu'
.\target\release\latency.exe private 4
```

The [benchmark](../src/model/benchmark.rs) uses 36 fixed UI labels and 24 German requests, including four absent targets. It alternates which method runs first on each pair, uses one model process, and disables prompt caching for both. It records startup separately, checks each predicted ID and verifies that the worker stops after the session. No live window, microphone or user prompt is involved.

The baseline uses the previous JSON lookup prompt and candidate selection on the same local runtime. The new path reduces unrelated labels when there is a lexical match, keeps original IDs, prefills the JSON prefix and constrains decoding to supplied IDs or a missing result. A second membership check rejects unknown IDs. This only changes read-only guidance. The measurements cover model lookup including local transport, excluding speech, OCR, desktop action and user wait time. They do not measure OpenAI Skydive.

### Local results on 20 December 2026

Windows 11 x64, RTX 4060 8 GB, Vulkan, pinned llama.cpp b13504, release build. Each row compares two decoders on the same weights. The 4B run used an explicit local GGUF. Timing is in milliseconds.

| Model | Paired queries | Baseline median | New median | Baseline p95 | New p95 | Correct in each mode |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| Qwen 3.5 2B | 96 | 145.0 | 124.7 | 158.9 | 148.3 | 72/96 |
| Qwen 3.5 4B | 48 | 1,127.5 | 699.3 | 1,244.2 | 766.8 | 46/48 |

The 2B run repeated the same 24 questions four times. Median warm latency fell 14%. Preload took 19.8 s and the first subsequent lookup took 3.2 s. A new task that arrives during preload may still wait. The 4B run repeated the set twice. Its median fell 38%. It used an earlier, shorter synthetic warm-up before the timed pairs, with a 45.4 s combined cold start and first lookup. Performance depends on available VRAM and other GPU workloads.

The small model selected an unrelated label on all four missing-control cases and missed two existing targets. The larger one rejected the absent controls and missed a zoom request. The decoder limits output to valid IDs or a null result. It cannot guarantee that an ID is relevant. Check highlights before acting. Repeated trials measure timing stability on this fixture, not general accuracy across Windows apps.
