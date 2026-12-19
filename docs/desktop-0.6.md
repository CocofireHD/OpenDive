# Windows desktop integration

OpenDive uses native Win32 windows, system hotkeys, UI Automation and Windows OCR. It runs in the current interactive desktop at the user's normal integrity level. An administrator session is unnecessary.

## Controls

| Shortcut | Purpose |
| --- | --- |
| Ctrl + Alt + D | Bring up the input bar with the current app selected |
| Ctrl + Alt + M | Start or stop the microphone |
| Ctrl + Alt + Space | Select the focused window during manual targeting |
| F8 | Start or stop the microphone |
| Ctrl + Enter | Approve a pending action |
| Escape | Cancel an active task or minimize the idle bar |

The first two shortcuts try an additional Shift modifier when occupied. Settings show the registered combinations. Avoid running multiple copies.

The bar follows the foreground monitor during a task. In automatic local voice mode, switching windows between requests clears the previous target and cached text. A request that began before the switch cannot be applied to the new window. Active actions and remote providers keep the original window boundary. A click-through marker and caption leave the app underneath interactive. A temporary mouse hook detects clicks and scrolling only while a read-only marker is shown. It passes input through and stores no coordinates or click history. The marker also times out after one minute.

## Windows and applications

Running applications are matched by executable name and known aliases. Windows Calculator, Paint and Notepad have built-in launch paths. Other applications can be launched by a matching machine-wide App Paths registration under Program Files. Arbitrary command lines and user-provided executable paths are rejected. Some Store apps, launchers and multi-window apps need manual activation.

Explicit searches send the requested query to YouTube, GitHub or Google. Website requests use fixed HTTPS destinations and the Windows default browser. A foreground browser and stable title are required for follow-up actions. A title alone does not authenticate a website. Do not rely on this mechanism for security decisions.

## Performance

Measure recognition, control lookup, OCR, warm and cold inference and action verification separately. Prefill measures processing of input tokens. It excludes audio endpoint detection, model loading, output generation and the application response. For routine actions the shortest route is often a verified accessible control without a model call.
