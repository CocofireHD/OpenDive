# How actions are chosen

Typed and final spoken requests share a bounded task queue in automatic mode. A task may name an application, a site, an arithmetic expression, a visible control, a reading request or literal text. Only the user's words can name a destination. Text read from a window does not become an executable instruction.

## Selecting controls

OpenDive tries an exact accessible name and can read a cached snapshot of enabled buttons, links, tabs, menus and list items. Ordinals use visible rows and horizontal position. A YouTube video requires a normal watch URL with an eleven-character video ID. Repeated links to the same video count once. The ranking is visual and may differ from a site's internal recommendation order.

For other requests Windows OCR supplies rendered text. Text mode limits the number and length of labels. A model can select a local ID. Image mode uses a capture of the selected window and normalized coordinates. A model may still be mistaken. Guidance requests are read-only even when a model proposes a click.

## Execution

Direct navigation needs an unambiguous supported role and name. The assistant rechecks the target before dispatch and rejects obscured or changed locations. Unverified clicks require a preview. Approve with Ctrl + Enter or a new spoken confirmation. Each confirmation applies to one proposal. Esc cancels the session.

Automatic plans allow up to ten parsed steps, or six operations for an inferred plan. A model-driven continuation can run for up to six rounds. Short answers may be inserted into Notepad when explicitly requested. Unchanged observations, ambiguous windows and missing targets can stop a task. A reported click confirms input dispatch. The final outcome can depend on the target application.

## Testing

Exercise an empty Notepad document, Calculator in standard mode and a browser test page. Repeat with moved windows, duplicate labels, different display scaling, covered targets and a missing link. Check that guidance cannot click, that moving toward a highlight preserves it and that clicking dismisses it without swallowing the input.
