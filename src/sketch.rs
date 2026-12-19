// Window-local drawing routines. The strings are painted, never interpreted.
use super::*;
const BLUE: u32 = 0xffbd74;
const GOLD: u32 = 0x65d4ff;
const WIRE: u32 = 0x918c85;
fn line(dc: HDC, a: (i32, i32), b: (i32, i32), color: u32, w: i32) {
    unsafe {
        let pen = CreatePen(PS_SOLID, px(w), color);
        let old = SelectObject(dc, pen);
        MoveToEx(dc, px(a.0), px(a.1), null_mut());
        LineTo(dc, px(b.0), px(b.1));
        SelectObject(dc, old);
        DeleteObject(pen);
    }
}
fn arrow(dc: HDC, a: (i32, i32), b: (i32, i32), color: u32) {
    line(dc, a, b, color, 2);
    let dx = (b.0 - a.0).signum();
    let dy = (b.1 - a.1).signum();
    for i in [-5, 5] {
        line(
            dc,
            b,
            (b.0 - 7 * dx + i * dy, b.1 - 7 * dy + i * dx),
            color,
            2,
        )
    }
}
pub(super) fn paint(dc: HDC, r: RECT, d: &crate::diagram::Diagram) {
    fill(dc, r, 0x444444, 26);
    fill(dc, rect(1, 1, 510, 326), 0x1e1d1b, 26);
    label(dc, rect(23, 11, 460, 36), &d.title, (21, 610, INK), MID);
    let note = |x, y, w, name: &str, color| {
        label(
            dc,
            rect(x, y, w, 23),
            name,
            (15, 500, color),
            MID | DT_CENTER,
        )
    };
    if let Some(on) = d.circuit {
        let wire = if on { BLUE } else { WIRE };
        let path = [(104, 132), (104, 94), (220, 94), (220, 94)];
        for p in path.windows(2) {
            line(dc, p[0], p[1], wire, 3)
        }
        line(dc, (220, 94), (287, if on { 94 } else { 64 }), INK, 3);
        for (a, b) in [
            ((287, 94), (403, 94)),
            ((403, 94), (403, 204)),
            ((403, 204), (104, 204)),
            ((104, 204), (104, 150)),
        ] {
            line(dc, a, b, wire, 3)
        }
        for x in [220, 287] {
            fill(dc, rect(x - 5, 89, 10, 10), INK, 10)
        }
        note(195, 106, 118, "Schalter", INK);
        line(dc, (84, 132), (124, 132), INK, 3);
        line(dc, (94, 150), (114, 150), INK, 6);
        note(47, 113, 36, "+", GOLD);
        note(47, 142, 36, "−", INK);
        note(122, 130, 86, "Batterie", INK);
        if on {
            arrow(dc, (138, 94), (172, 94), BLUE);
            arrow(dc, (314, 204), (277, 204), BLUE);
            note(178, 171, 156, "Stromrichtung", BLUE);
            for (dx, dy) in [
                (0, 1),
                (0, -1),
                (1, 0),
                (-1, 0),
                (1, 1),
                (-1, -1),
                (1, -1),
                (-1, 1),
            ] {
                let (u, v) = if dx * dy == 0 { (28, 35) } else { (20, 25) };
                if dx != 0 {
                    line(
                        dc,
                        (403 + dx * u, 148 + dy * u),
                        (403 + dx * v, 148 + dy * v),
                        GOLD,
                        2,
                    );
                }
            }
        }
        let lamp = if on { GOLD } else { WIRE };
        fill(dc, rect(381, 126, 44, 44), lamp, 44);
        fill(
            dc,
            rect(384, 129, 38, 38),
            if on { 0x294355 } else { BG },
            38,
        );
        for i in [-1, 1] {
            line(dc, (389, 148 - 14 * i), (417, 148 + 14 * i), lamp, 2);
        }
        note(287, 134, 80, "Lampe", lamp);
    } else {
        let n = d.nodes.len();
        if !(2..=6).contains(&n) {
            return;
        }
        let cols = if n == 2 || n == 4 { 2 } else { 3 };
        let left = if cols == 2 { 98 } else { 22 };
        let pos = |i: usize| {
            let col = if i < cols { i } else { 2 * cols - i - 1 };
            (
                left + col as i32 * 160,
                if n <= 3 {
                    107
                } else if i < cols {
                    63
                } else {
                    155
                },
            )
        };
        for (i, s) in d.nodes.iter().enumerate() {
            let (x, y) = pos(i);
            fill(dc, rect(x, y, 141, 56), 0x433326, 14);
            let mut r = rect(x + 5, y + 7, 131, 43);
            if s.chars().count() < 17 {
                r.top += px(9);
            }
            label(
                dc,
                r,
                s,
                (15, 510, INK),
                DT_CENTER | DT_WORDBREAK | DT_END_ELLIPSIS,
            );
            if i + 1 < n {
                let (xx, yy) = pos(i + 1);
                if yy != y {
                    arrow(dc, (x + 70, y + 59), (x + 70, yy - 5), BLUE)
                } else if xx > x {
                    arrow(dc, (x + 144, y + 28), (xx - 4, y + 28), BLUE)
                } else {
                    arrow(dc, (x - 3, y + 28), (xx + 145, y + 28), BLUE)
                }
            }
        }
        if d.cycle {
            let (x, y) = pos(n - 1);
            let (xx, yy) = pos(0);
            if x == xx {
                arrow(dc, (x + 70, y - 4), (x + 70, yy + 61), BLUE)
            } else {
                let bend = if n <= 3 { y + 77 } else { y + 68 };
                line(dc, (x + 70, y + 58), (x + 70, bend), BLUE, 2);
                line(dc, (x + 70, bend), (xx + 35, bend), BLUE, 2);
                arrow(dc, (xx + 35, bend), (xx + 35, yy + 60), BLUE);
            }
        }
    }
    fill(dc, rect(23, 233, 466, 1), DIM, 0);
    label(
        dc,
        rect(23, 247, 466, 70),
        &d.explanation,
        (16, 420, 0xeeeeee),
        DT_WORDBREAK | DT_END_ELLIPSIS | DT_EDITCONTROL,
    );
}
