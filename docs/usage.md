# Using OpenDive on Windows

[Quick start](../README.md) · [Privacy and local benchmarks](private-inference.md) · [Contributing](../CONTRIBUTING.md)

## Choose a speech engine

Run the installers from the checkout in PowerShell. Install each pack once. A portable build looks for the same `speech` folder next to the executable.

| Command | What it installs |
| --- | --- |
| `.\Get-Speech.ps1` | Vosk and the small English streaming model |
| `.\Get-Speech.ps1 -Language de` | Optional German streaming model with the same Vosk libraries |
| `.\Get-Transcribe.ps1` | Optional Cohere Transcribe 2 Nano final pass with ONNX Runtime |
| `.\Get-TranscribeFull.ps1` | Optional [Cohere Transcribe 2 2B](https://huggingface.co/ggml-org/cohere-transcribe-2.0-GGUF) final pass and llama.cpp runtime, about 2.4 GB |
| `.\Get-TranscribeFull.ps1 -RuntimeOnly` | Pinned llama.cpp runtime for GGUF chat without the extra speech model |

Install Vosk before either optional final pass. If you installed the full pack you already have the runtime. English is preferred when both streaming packs exist. Set `$env:OPENDIVE_LANGUAGE = 'de'` before launch for German. A German-only installation keeps working. Change the speech engine and enable optional voice replies under the gear. Vosk partial transcripts can change as you finish speaking. The first request may take longer while models load.

## Control a window

Press **F8** with the target app in front, or press **Ctrl + Alt + D** to type an instruction. Select **Guide** when you want to locate a control. Select **Auto** for direct actions. A pointer movement interrupts automation. A Windows focus change can stop the task.

- In a browser, try “Open a new tab”, “Next tab” or “Previous tab”. “Open YouTube” launches the site and may use your normal signed-in browser.
- For playback, say “Pause the video” or “Resume”. OpenDive looks for an unambiguous player or a matching Windows media session. Hidden controls or multiple sessions can prevent a match.
- For a drawing, try “Draw the water cycle”. The circuit and water cycle are built in. Other diagrams require a suitable model.
- A screen question such as “Describe my screen” can capture an entire visible monitor, including other apps. OCR works locally. A local text model can summarize the extracted text. Windows may omit protected content.
- For desktop operations, “Show the desktop” changes focus. File renames are limited to a directly named item on the active desktop. Hidden items, system entries and reparse points are excluded. OpenDive does not overwrite existing files.

## Review a window

In **Auto**, press **F8**, then speak each request separately. Use non-sensitive test data.

1. “Analyze this window” starts a reading of visible text.
2. After the first capture finishes, “Add this page” adds another source. Keep the microphone session open.
3. Ask “What did you find?” or “More details”. A local model can analyze the data. Without one you may see a source excerpt or a summary of comparable metrics.
4. “Cancel analysis” stops the selected job. “Task one” and “Task two” select between active analyses.

In connected mode, “Export to Excel” requests a workbook for the active analysis. The file goes to the Windows Documents folder, which Windows may sync. Source rows, a summary and at least two comparable measurements are needed for a meaningful chart. Abbreviated values may be rounded. Missing values are left blank. This does not create Google Sheets.

## Connected services

Launch with `.\Start-Opendive.ps1 -Mode Connected`. External providers can receive your command and the selected window’s text or image. Keep unrelated windows and credentials out of captures.

The **Web** menu offers **Auto**, **On request** and **Off**. Click the magnifying glass to look up field text. DuckDuckGo receives a text query and may return an excerpt or search results. The background search path does not open a visible browser or visit result links. A selected model may receive short evidence snippets and the question. Explicit website instructions can still open a browser when search is off.

Optional [OpenCode Browse](https://opencode.ai/product/browse) uses a paired browser and the local Browse service. Install the extension, run `browse pair` if needed and check `browse status`. Share a tab using the extension before asking OpenDive to scroll or pause playback there. The default executable is `%USERPROFILE%\.local\bin\browse.exe`. Set `OPENDIVE_BROWSE` to an absolute path or `off`. The browser may already be signed in. Detach or close a tab to end its access.

## Local Ollama in connected mode

Run `ollama pull qwen3.5:4b` if it fits your hardware, then optionally run `.\Measure-Models.ps1` and restart OpenDive. The script compares up to five installed models on 12 synthetic German control requests. It excludes warm-up and records hits, server time, prefill and generation time. The resulting profile is tied to model digests. It does not capture your screen.

OpenDive checks Ollama on port 11434, uses available RAM and dedicated video memory to filter candidates, then ranks measured models by accuracy and latency. It can suggest an unmeasured model by size. If there is no suitable choice, it can fall back to Windows only. Set `OPENDIVE_OFFLINE=1` to disable discovery and background web searches. Explicit website commands and manually selected providers are separate. Use private mode to prevent external model calls.

## Earlier measurements

Historical notes on [speech](live-0.4.md), [automation](automation-0.5.md) and [desktop integration](desktop-0.6.md) describe their test conditions. Their timings and example vocabulary apply to the versions tested.
