# Contributing to OpenDive

OpenDive is an independent open-source Windows project. A reproducible bug report, a better example command or a small accessibility fix is a good first contribution. Please use English for issues, pull requests, UI text and documentation. Recognition tests can include other languages.

## Set up a checkout

Use Windows 11 x64, Git, Rust stable with the MSVC toolchain and Visual Studio Build Tools with **Desktop development with C++**. Fork [CocofireHD/OpenDive](https://github.com/CocofireHD/OpenDive) and clone your fork. Run the following in PowerShell, replacing `YOUR-USERNAME` with your handle.

```powershell
git clone https://github.com/YOUR-USERNAME/OpenDive.git
cd OpenDive
git remote add upstream https://github.com/CocofireHD/OpenDive.git
git fetch upstream
git switch -c fix/describe-the-change upstream/main
cargo build --locked --release
.\target\release\opendive.exe
```

For changes specific to the [0.9 preview](https://github.com/CocofireHD/OpenDive/pull/1) before it lands, branch from `upstream/feat/private-local-inference` instead. Target the matching base when you open your PR. The app runs typed Windows commands without model downloads. Follow the [setup guide](README.md#try-it-on-windows-11-x64) to add voice or GGUF support.

## Find the right code

| Area | Start here | Check |
| --- | --- | --- |
| Native panel and drawing | [ui.rs](src/ui.rs), [sketch.rs](src/sketch.rs), [diagram.rs](src/diagram.rs) | Keyboard access, high DPI and long labels |
| Voice and command routing | [speech.rs](src/speech.rs), [live.rs](src/live.rs), [flow.rs](src/flow.rs) | Interim vs final text, negation, dictation and follow-ups |
| Windows actions | [session.rs](src/session.rs), [target.rs](src/target.rs), [controls.rs](src/controls.rs) | Focus changes, ambiguous targets and cancellation |
| Providers and inference | [model.rs](src/model.rs), [privacy.rs](src/privacy.rs), [full_asr.rs](src/full_asr.rs) | Private mode, model failure, timeouts and worker cleanup |
| Website | [site](site/) | Mobile layout, keyboard access, reduced motion and local asset paths |

## Test a change

Run the following checks from the repository root. Close any running copy before rebuilding on Windows.

```powershell
cargo fmt --check
cargo test --release --locked
cargo clippy --locked --all-targets --all-features -- -D warnings
cargo build --release --locked
.\target\release\opendive.exe --smoke | Out-Null
if ($LASTEXITCODE -ne 0) { throw 'Private smoke test failed' }
.\target\release\opendive.exe --connected --smoke | Out-Null
if ($LASTEXITCODE -ne 0) { throw 'Connected smoke test failed' }
```

- **Voice changes** — Use short, synthetic 16 kHz mono signed 16-bit little-endian PCM with trailing silence. The existing `tests\voice\order.pcm` is German. Install `.\Get-Speech.ps1 -Language de` once, then run `$env:OPENDIVE_LANGUAGE = 'de'` and `.\target\release\latency.exe replay .\tests\voice\order.pcm`. Set the variable back to `'en'` for English audio.
- **Model changes** — See the [synthetic benchmark and its limits](docs/private-inference.md#reproduce-the-inference-comparison). Report hardware, model, cold start and warm timing separately. Include misses and false matches.
- **UI changes** — Run `$env:OPENDIVE_LAYOUT_TEST = '1'` followed by `cargo test --locked --release --lib panel_profiles_and_layout` in a fresh PowerShell window. Inspect the resulting PNGs under `target`. Set `OPENDIVE_LAYOUT_SCALE` to `2` for a 200% rendering. Use an isolated test process for `OPENDIVE_PRIVATE_LAYOUT=1`. The renderer uses the real Win32 controls and sample text. Review captures for private data before sharing.
- **Site changes** — Run `python -m http.server 8080 --bind 127.0.0.1 --directory site` if Python is installed. Visit [localhost](http://127.0.0.1:8080/), switch the lamp and provider previews, play the film and check the install block. The published branch contains the contents of `site/` at its root. Keep changes in the source PR for review.

## Protect users during testing

Use a disposable document with harmless text. Keep the desktop supervised during action tests. Verify that **Guide** never sends input and that a changed target or a canceled task cannot execute a pending action. Treat page content, model output and OCR text as untrusted data. Keep external requests out of private mode.

Do not upload real microphone recordings, screen contents, credentials, personal paths, local configurations, model weights, downloaded runtimes or build outputs. Check `git diff --cached` before pushing. If you discover a privacy or security issue, use the repository’s private reporting option when available. Keep sensitive reproduction details out of public issues.

## Submit a pull request

1. Describe the observable problem and include the smallest relevant fix. Add a regression test when behavior changes.
2. Run `git diff --check`. Commit only the intended files and push the branch to your fork.
3. Explain how to reproduce the original behavior and how you tested the fix. Include the Windows version, selected mode and relevant model or speech engine. Note any checks you skipped.
4. For visual changes, add sanitized before and after screenshots. For new dependencies, explain their purpose and licensing.

Contributions are distributed under the project’s [MIT license](LICENSE). Keep third-party notices with their assets.
