//! Parse simple arithmetic without evaluating arbitrary code. Operate the
//! named Windows Calculator using its language-independent control IDs.
use crate::{
    apps,
    lookup::Lookup,
    target::{Target, cursor},
};
use anyhow::{Context, Result, bail, ensure};
use std::time::{Duration, Instant};
use windows::Win32::{Foundation::HWND, System::Variant::VARIANT, UI::Accessibility::*};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Expression {
    a: u32,
    b: u32,
    op: char,
}
fn number(s: &str) -> Option<u32> {
    let raw = s.trim();
    if !raw.is_empty() && raw.len() <= 8 && raw.chars().all(|c| c.is_ascii_digit()) {
        return raw.parse().ok();
    }
    let units = [
        "null",
        "eins",
        "zwei",
        "drei",
        "vier",
        "fünf",
        "sechs",
        "sieben",
        "acht",
        "neun",
        "zehn",
        "elf",
        "zwölf",
        "dreizehn",
        "vierzehn",
        "fünfzehn",
        "sechzehn",
        "siebzehn",
        "achtzehn",
        "neunzehn",
    ];
    if let Some(i) = units.iter().position(|u| *u == raw) {
        return Some(i as u32);
    }
    if raw == "ein" {
        return Some(1);
    }
    let tens = [
        "zwanzig", "dreißig", "vierzig", "fünfzig", "sechzig", "siebzig", "achtzig", "neunzig",
    ];
    for (i, t) in tens.iter().enumerate() {
        if let Some(prefix) = raw.strip_suffix(t) {
            let n = if prefix.is_empty() {
                0
            } else {
                let x = prefix.strip_suffix("und")?;
                if x == "ein" {
                    1
                } else {
                    units[1..10].iter().position(|u| *u == x)? as u32 + 1
                }
            };
            return Some((i as u32 + 2) * 10 + n);
        }
    }
    None
}
pub fn parse(s: &str) -> Option<Expression> {
    let mut t = s
        .trim()
        .trim_end_matches(['.', '?', '!'])
        .trim_start_matches("bitte ");
    for prefix in [
        "rechne mir ",
        "rechne ",
        "rechnen ",
        "rechnet ",
        "berechne ",
        "kalkuliere ",
        "was ist ",
        "wieviel ist ",
        "wie viel ist ",
        "was ergibt ",
        "wie viel sind ",
        "rechen ",
    ] {
        if let Some(rest) = t.strip_prefix(prefix) {
            t = rest;
            break;
        }
    }
    t = t.strip_suffix(" aus").unwrap_or(t);
    let t = t
        .replace("geteilt durch", "/")
        .replace("geteilt", "/")
        .replace("plus", "+")
        .replace("minus", "-")
        .replace("mal", "*")
        .replace('×', "*")
        .replace('÷', "/")
        .replace('−', "-");
    let (i, op) = t
        .char_indices()
        .find(|(_, c)| matches!(c, '+' | '-' | '*' | '/'))?;
    Some(Expression {
        a: number(&t[..i])?,
        op,
        b: number(&t[i + 1..])?,
    })
}
impl Expression {
    pub fn label(&self) -> String {
        format!("{} {} {}", self.a, self.op, self.b)
    }
    pub fn run(
        &self,
        target: Target,
        origin: (i32, i32),
        cancel: &tokio::sync::oneshot::Sender<Result<String>>,
    ) -> Result<String> {
        let a = f64::from(self.a);
        let b = f64::from(self.b);
        let (op, expected) = match self.op {
            '+' => ("plusButton", a + b),
            '-' => ("minusButton", a - b),
            '*' => ("multiplyButton", a * b),
            '/' => {
                ensure!(self.b != 0, "Division durch null ist nicht definiert.");
                ("divideButton", a / b)
            }
            _ => bail!("Unbekannte Rechenart."),
        };
        let guard = || -> Result<()> {
            ensure!(
                !cancel.is_closed() && cursor()? == origin,
                "Berechnung abgebrochen."
            );
            ensure!(
                Target::foreground().is_ok_and(|t| t.same_window(target)),
                "Rechner nicht mehr aktiv."
            );
            Ok(())
        };
        guard()?;
        ensure!(
            apps::candidates("calculator")
                .iter()
                .any(|w| w.hwnd == target.hwnd && target.owns_process(w.pid)),
            "Kein Windows-Rechner."
        );
        let lookup = Lookup::new()?;
        unsafe {
            let api = &lookup.api;
            let root = api.ElementFromHandle(HWND(target.hwnd as _))?;
            let get = |id: &str| -> Result<IUIAutomationElement> {
                let cond =
                    api.CreatePropertyCondition(UIA_AutomationIdPropertyId, &VARIANT::from(id))?;
                let el = root
                    .FindFirst(TreeScope_Descendants, &cond)
                    .with_context(|| format!("Rechner im Standardmodus öffnen ({id})."))?;
                ensure!(
                    !el.CurrentIsOffscreen()?.as_bool() && el.CurrentIsEnabled()?.as_bool(),
                    "Taste nicht verfügbar."
                );
                Ok(el)
            };
            let display = get("CalculatorResults")?;
            let digits = |n: u32| {
                n.to_string()
                    .chars()
                    .map(|c| format!("num{c}Button"))
                    .collect::<Vec<_>>()
            };
            let mut buttons = vec!["clearButton".to_owned()];
            buttons.extend(digits(self.a));
            buttons.push(op.into());
            buttons.extend(digits(self.b));
            buttons.push("equalButton".into());
            let buttons = buttons
                .iter()
                .map(|id| -> Result<IUIAutomationInvokePattern> {
                    let e = get(id)?;
                    Ok(e.GetCurrentPatternAs(UIA_InvokePatternId)?)
                })
                .collect::<Result<Vec<_>>>()?;
            for b in buttons {
                guard()?;
                b.Invoke()?;
                std::thread::sleep(Duration::from_millis(32));
            }
            let until = Instant::now() + Duration::from_secs(2);
            while Instant::now() < until {
                guard()?;
                let text = display.CurrentName()?.to_string();
                let v: String = text
                    .chars()
                    .filter(|c| c.is_ascii_digit() || matches!(c, ',' | '.' | '-' | '−'))
                    .collect::<String>()
                    .replace('−', "-");
                for base in [v.replace(',', ""), v.replace('.', "").replace(',', ".")] {
                    if base
                        .parse::<f64>()
                        .is_ok_and(|x| (x - expected).abs() <= 1e-10 * expected.abs().max(1.0))
                    {
                        return Ok(format!("{} = {}", self.label(), v));
                    }
                }
                std::thread::sleep(Duration::from_millis(45));
            }
            bail!("Konnte das Ergebnis im Rechner nicht bestätigen.")
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn expressions() {
        for (input, expected) in [
            ("wie viel ist drei plus vier?", "3 + 4"),
            ("rechne einundzwanzig geteilt durch sieben", "21 / 7"),
            ("achtmal sieben", "8 * 7"),
            ("123-6", "123 - 6"),
        ] {
            assert_eq!(parse(input).unwrap().label(), expected)
        }
        for t in [
            "schreibe 3 plus 4",
            "-",
            "öffne die datei 1/2",
            "3 + 4 und speichern",
            "3+4+5",
        ] {
            assert!(parse(t).is_none())
        }
    }
}
