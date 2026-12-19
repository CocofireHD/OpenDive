//! Local, exact-name lookup. Call only from an MTA worker, never the UI thread.
use anyhow::{Context, Result, ensure};
use windows::Win32::{
    Foundation::HWND,
    System::{
        Com::{
            CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx,
            CoUninitialize,
        },
        Variant::VARIANT,
    },
    UI::Accessibility::*,
};

struct Apartment;
impl Drop for Apartment {
    fn drop(&mut self) {
        unsafe { CoUninitialize() }
    }
}

pub struct Lookup {
    pub(crate) api: IUIAutomation2,
    _apartment: Apartment,
}
impl Lookup {
    pub fn new() -> Result<Self> {
        unsafe {
            CoInitializeEx(None, COINIT_MULTITHREADED).ok()?;
            let _apartment = Apartment;
            let api: IUIAutomation2 =
                CoCreateInstance(&CUIAutomation8, None, CLSCTX_INPROC_SERVER)?;
            api.SetConnectionTimeout(900)?;
            api.SetTransactionTimeout(900)?;
            Ok(Self { api, _apartment })
        }
    }

    pub fn check_edit(&self, hwnd: isize) -> Result<()> {
        unsafe {
            let el = self.api.GetFocusedElement()?;
            ensure!(
                !el.CurrentIsPassword()?.as_bool()
                    && el.CurrentIsEnabled()?.as_bool()
                    && (el.CurrentControlType()? == UIA_EditControlTypeId
                        || (el.CurrentControlType()? == UIA_DocumentControlTypeId
                            && crate::apps::process_of(hwnd).as_deref() == Some("notepad"))),
                "Only ordinary, non-password edit fields are supported"
            );
            let root = self.api.ElementFromHandle(HWND(hwnd as _))?;
            ensure!(
                el.CurrentProcessId()? == root.CurrentProcessId()?,
                "Different field owner"
            );
        }
        Ok(())
    }
    // No contents leave the target. An existing selection must not be overwritten.
    pub fn can_dictate(&self, hwnd: isize) -> Result<()> {
        self.check_edit(hwnd)?;
        let app = crate::apps::process_of(hwnd).context("Unbekannte App")?;
        ensure!(
            matches!(
                app.as_str(),
                "notepad"
                    | "winword"
                    | "wordpad"
                    | "discord"
                    | "teams"
                    | "ms-teams"
                    | "slack"
                    | "firefox"
                    | "msedge"
                    | "chrome"
                    | "telegram"
                    | "whatsapp"
                    | "outlook"
                    | "obsidian"
            ),
            "Eingabe bitte prüfen."
        );
        unsafe {
            let el = self.api.GetFocusedElement()?;
            let pattern: IUIAutomationTextPattern = el.GetCurrentPatternAs(UIA_TextPatternId)?;
            #[cfg(feature = "desktop-test")]
            ensure!(
                app == "notepad"
                    && el.CurrentControlType()? == UIA_DocumentControlTypeId
                    && pattern
                        .DocumentRange()?
                        .GetText(8)?
                        .to_string()
                        .trim()
                        .is_empty(),
                "Test benötigt einen leeren Editor."
            );
            let ranges = pattern.GetSelection()?;
            ensure!(ranges.Length()? == 1, "Keine eindeutige Einfügemarke");
            let r = ranges.GetElement(0)?;
            ensure!(
                r.CompareEndpoints(
                    TextPatternRangeEndpoint_Start,
                    &r,
                    TextPatternRangeEndpoint_End
                )? == 0,
                "Markierter Text"
            );
        }
        Ok(())
    }
    /// Read only the small range directly before the insertion point.
    /// No text from this verification is retained or sent to a provider.
    pub fn matches_insert(&self, hwnd: isize, text: &str) -> Result<bool> {
        self.check_edit(hwnd)?;
        unsafe {
            let el = self.api.GetFocusedElement()?;
            let pattern: IUIAutomationTextPattern = el.GetCurrentPatternAs(UIA_TextPatternId)?;
            let ranges = pattern.GetSelection()?;
            ensure!(ranges.Length()? == 1, "Einfügemarke nicht eindeutig");
            let r = ranges.GetElement(0)?;
            if r.CompareEndpoints(
                TextPatternRangeEndpoint_Start,
                &r,
                TextPatternRangeEndpoint_End,
            )? != 0
            {
                return Ok(false);
            }
            let n = text.chars().count() as i32;
            let moved =
                r.MoveEndpointByUnit(TextPatternRangeEndpoint_Start, TextUnit_Character, -n)?;
            if moved != -n {
                return Ok(false);
            }
            Ok(r.GetText(162)? == text)
        }
    }
    pub fn scroll_area(&self, t: crate::target::Target, p: (i32, i32)) -> Result<(i32, i32)> {
        t.check()?;
        let mut best = None;
        unsafe {
            let root = self.api.ElementFromHandle(HWND(t.hwnd as _))?;
            let scroll = self.api.CreatePropertyCondition(
                UIA_ScrollVerticallyScrollablePropertyId,
                &VARIANT::from(true),
            )?;
            let onscreen = self
                .api
                .CreatePropertyCondition(UIA_IsOffscreenPropertyId, &VARIANT::from(false))?;
            let cache = self.api.CreateCacheRequest()?;
            cache.AddProperty(UIA_BoundingRectanglePropertyId)?;
            let nodes = root.FindAllBuildCache(
                TreeScope_Subtree,
                &self.api.CreateAndCondition(&scroll, &onscreen)?,
                &cache,
            )?;
            for i in 0..nodes.Length()?.min(64) {
                let b = nodes.GetElement(i)?.CachedBoundingRectangle()?;
                let x = b.left.max(t.bounds.x);
                let y = b.top.max(t.bounds.y);
                let right = b.right.min(t.bounds.x + t.bounds.w);
                let bottom = b.bottom.min(t.bounds.y + t.bounds.h);
                if right - x < 24 || bottom - y < 24 {
                    continue;
                }
                let inside = (x..right).contains(&p.0) && (y..bottom).contains(&p.1);
                let point = if inside {
                    p
                } else {
                    (x.midpoint(right), y.midpoint(bottom))
                };
                if t.hit(point).is_err() {
                    continue;
                }
                let score = (inside, i64::from(right - x) * i64::from(bottom - y));
                if best.is_none_or(|(s, _)| score > s) {
                    best = Some((score, point));
                }
            }
        }
        t.check()?;
        best.map(|(_, p)| p).context("Kein Scrollbereich")
    }
    pub fn find(&self, hwnd: isize, label: &str) -> Result<(i32, i32)> {
        self.locate(hwnd, label, false)
    }
    pub fn navigation(&self, hwnd: isize, label: &str) -> Result<(i32, i32)> {
        ensure!(
            crate::flow::navigation(label),
            "Manuelle Freigabe erforderlich."
        );
        self.locate(hwnd, label, true)
    }
    fn locate(&self, hwnd: isize, label: &str, navigation: bool) -> Result<(i32, i32)> {
        ensure!(!label.trim().is_empty(), "Enter a control name");
        let api = &self.api;
        // All COM references drop before the apartment. Never access values.
        unsafe {
            let root = api.ElementFromHandle(HWND(hwnd as _))?;
            let cond = api.CreatePropertyConditionEx(
                UIA_NamePropertyId,
                &VARIANT::from(label),
                PropertyConditionFlags_IgnoreCase,
            )?;
            let matches = root.FindAll(TreeScope_Descendants, &cond)?;
            let n = matches.Length()?;
            ensure!(n <= 32, "Too many matches. Choose a more specific name.");
            let mut found = None;
            for i in 0..n {
                let el = matches.GetElement(i)?;
                if el.CurrentIsOffscreen()?.as_bool()
                    || !el.CurrentIsEnabled()?.as_bool()
                    || el.CurrentIsPassword()?.as_bool()
                {
                    continue;
                }
                if navigation {
                    let role = el.CurrentControlType()?;
                    // WPF can expose both a button and its child TextBlock.
                    // Only interactive elements count towards uniqueness.
                    if role == UIA_TextControlTypeId {
                        continue;
                    }
                    ensure!(
                        [
                            UIA_ButtonControlTypeId,
                            UIA_MenuItemControlTypeId,
                            UIA_TabItemControlTypeId,
                            UIA_TreeItemControlTypeId,
                            UIA_ListItemControlTypeId,
                            UIA_HyperlinkControlTypeId
                        ]
                        .contains(&role)
                            && el.CurrentName()?.to_string().to_lowercase() == label.to_lowercase(),
                        "Navigation nicht eindeutig."
                    );
                }
                let rect = el.CurrentBoundingRectangle()?;
                if rect.right <= rect.left || rect.bottom <= rect.top {
                    continue;
                }
                let center = (
                    rect.left.midpoint(rect.right),
                    rect.top.midpoint(rect.bottom),
                );
                ensure!(
                    found.is_none() || found == Some(center),
                    "Multiple visible matches. Use a vision model."
                );
                found = Some(center);
            }
            found.context("No exact accessible name found. Try a vision model.")
        }
    }
}
