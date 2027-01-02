//! 线性 SVG 图标绘制（几何与解析器取自 PanDaPE-Maker，已裁剪到设置页用到的字形）。

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

use cpui::{Bitmap, Color, ColorStop, FillRule, GradientShape, LineCap, LineJoin, Path, Rect, StrokeStyle, Ui};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Glyph {
    Close,
    Contrast,
    Doc,
    External,
    Folder,
    Gear,
    Keyboard,
    Minimize,
    Palette,
    Panel,
    Type,
    Warn,
}

struct Entry {
    glyph: Glyph,
    grid: f32,
    body: &'static str,
}

const GLYPHS: &[Entry] = &[
    Entry { glyph: Glyph::Close, grid: 24.0, body: r##"<path d="M6 6l12 12M18 6L6 18" fill="none" stroke="{FG}" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"/>"## },
    Entry { glyph: Glyph::Contrast, grid: 24.0, body: r##"<circle cx="12" cy="12" r="8.2" fill="none" stroke="{FG}" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"/><path d="M12 3.8v16.4" fill="none" stroke="{FG}" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"/><path d="M12 6.4a5.6 5.6 0 0 1 0 11.2z" fill="{FG}" stroke="none"/>"## },
    Entry { glyph: Glyph::Doc, grid: 24.0, body: r##"<path d="M6 3.5h12v17H6z" fill="none" stroke="{FG}" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"/><path d="M9 8h6" fill="none" stroke="{FG}" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"/><path d="M9 11.6h6" fill="none" stroke="{FG}" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"/><path d="M9 15.2h3.6" fill="none" stroke="{FG}" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"/>"## },
    Entry { glyph: Glyph::External, grid: 24.0, body: r##"<path d="M13.4 5.2h5.4v5.4" fill="none" stroke="{FG}" stroke-width="1.9" stroke-linecap="round" stroke-linejoin="round"/><path d="M18.8 5.2l-7.2 7.2" fill="none" stroke="{FG}" stroke-width="1.9" stroke-linecap="round" stroke-linejoin="round"/><path d="M16 13.8v5H5.2V8h5" fill="none" stroke="{FG}" stroke-width="1.9" stroke-linecap="round" stroke-linejoin="round"/>"## },
    Entry { glyph: Glyph::Folder, grid: 24.0, body: r##"<path d="M4.5 7.4a2 2 0 0 1 2-2h3.1l1.8 2.2h6.1a2 2 0 0 1 2 2v6.9a2 2 0 0 1-2 2H6.5a2 2 0 0 1-2-2z" fill="none" stroke="{FG}" stroke-width="1.9" stroke-linecap="round" stroke-linejoin="round"/>"## },
    Entry { glyph: Glyph::Gear, grid: 24.0, body: r##"<circle cx="12" cy="12" r="3.1" fill="none" stroke="{FG}" stroke-width="1.85" stroke-linecap="round" stroke-linejoin="round"/><path d="M19.1 14.9a1.7 1.7 0 0 0 .34 1.87l.06.06a2 2 0 1 1-2.83 2.83l-.06-.06a1.7 1.7 0 0 0-1.87-.34 1.7 1.7 0 0 0-1.03 1.56V21a2 2 0 1 1-4 0v-.09A1.7 1.7 0 0 0 8.7 19.4a1.7 1.7 0 0 0-1.87.34l-.06.06a2 2 0 1 1-2.83-2.83l.06-.06a1.7 1.7 0 0 0 .34-1.87 1.7 1.7 0 0 0-1.56-1.03H2.6a2 2 0 1 1 0-4h.09A1.7 1.7 0 0 0 4.25 8.7a1.7 1.7 0 0 0-.34-1.87l-.06-.06a2 2 0 1 1 2.83-2.83l.06.06a1.7 1.7 0 0 0 1.87.34h.04A1.7 1.7 0 0 0 9.68 2.78V2.6a2 2 0 1 1 4 0v.09a1.7 1.7 0 0 0 1.03 1.56 1.7 1.7 0 0 0 1.87-.34l.06-.06a2 2 0 1 1 2.83 2.83l-.06.06a1.7 1.7 0 0 0-.34 1.87v.04a1.7 1.7 0 0 0 1.56 1.03h.09a2 2 0 1 1 0 4h-.09a1.7 1.7 0 0 0-1.56 1.03z" fill="none" stroke="{FG}" stroke-width="1.85" stroke-linecap="round" stroke-linejoin="round"/>"## },
    Entry { glyph: Glyph::Keyboard, grid: 24.0, body: r##"<rect x="2.8" y="5.5" width="18.4" height="13" rx="2.4" fill="none" stroke="{FG}" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"/><path d="M6.5 9.5v0.1M10 9.5v0.1M13.5 9.5v0.1M17 9.5v0.1M7 14.5h10" fill="none" stroke="{FG}" stroke-width="1.9" stroke-linecap="round" stroke-linejoin="round"/>"## },
    Entry { glyph: Glyph::Minimize, grid: 24.0, body: r##"<path d="M5 12h14" fill="none" stroke="{FG}" stroke-width="2" stroke-linecap="round"/>"## },
    Entry { glyph: Glyph::Palette, grid: 24.0, body: r##"<g transform="translate(12 12) scale(.84) translate(-12 -12)"><path d="M12 2C6.5 2 2 6.5 2 12s4.5 10 10 10c.926 0 1.648-.746 1.648-1.688 0-.437-.18-.835-.437-1.125-.29-.289-.438-.652-.438-1.125a1.64 1.64 0 0 1 1.668-1.668h1.996c3.051 0 5.555-2.503 5.555-5.554C21.965 6.012 17.461 2 12 2z" fill="none" stroke="{FG}" stroke-width="2.38" stroke-linecap="round" stroke-linejoin="round"/></g><circle cx="8.3" cy="9" r="1.35" fill="{FG}" stroke="none"/><circle cx="12.4" cy="7.5" r="1.35" fill="{FG}" stroke="none"/><circle cx="15.9" cy="10.2" r="1.35" fill="{FG}" stroke="none"/>"## },
    Entry { glyph: Glyph::Panel, grid: 24.0, body: r##"<rect x="3.5" y="4.5" width="17" height="15" rx="2.4" fill="none" stroke="{FG}" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"/><path d="M9.6 4.5v15" fill="none" stroke="{FG}" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"/><path d="M12.8 9.4h4.6" fill="none" stroke="{FG}" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"/><path d="M12.8 12.8h3" fill="none" stroke="{FG}" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"/>"## },
    Entry { glyph: Glyph::Type, grid: 24.0, body: r##"<path d="M5 7V4.5h14V7M12 4.5v15M9 19.5h6" fill="none" stroke="{FG}" stroke-width="1.9" stroke-linecap="round" stroke-linejoin="round"/>"## },
    Entry { glyph: Glyph::Warn, grid: 24.0, body: r##"<path d="M12 8.4v5.2" fill="none" stroke="{FG}" stroke-width="1.9" stroke-linecap="round" stroke-linejoin="round"/><circle cx="12" cy="17" r="1" fill="{FG}" stroke="none"/><path d="M12 3.6L21.4 20H2.6z" fill="none" stroke="{FG}" stroke-width="1.9" stroke-linecap="round" stroke-linejoin="round"/>"## },
];

#[derive(Clone, Copy, PartialEq)]
enum Slot {
    Fg,
    Hole,
}

enum ShapeStyle {
    Fill { slot: Slot },
    Stroke {
        width: f32,
        cap: LineCap,
        join: LineJoin,
        slot: Slot,
    },
}

struct Shape {
    style: ShapeStyle,
    path: Path,
}

thread_local! {
    static SHAPES: RefCell<HashMap<(Glyph, u32), Rc<Vec<Shape>>>> = RefCell::new(HashMap::new());
}

#[derive(Clone, Copy, Default)]
struct Affine {
    a: f32,
    b: f32,
    c: f32,
    d: f32,
    e: f32,
    f: f32,
}

impl Affine {
    const fn identity() -> Self {
        Self { a: 1.0, b: 0.0, c: 0.0, d: 1.0, e: 0.0, f: 0.0 }
    }

    const fn scale(s: f32) -> Self {
        Self { a: s, b: 0.0, c: 0.0, d: s, e: 0.0, f: 0.0 }
    }

    fn translate(x: f32, y: f32) -> Self {
        Self { a: 1.0, b: 0.0, c: 0.0, d: 1.0, e: x, f: y }
    }

    fn rotate(deg: f32, cx: f32, cy: f32) -> Self {
        let rad = deg.to_radians();
        let (s, co) = (rad.sin(), rad.cos());
        let r = Self { a: co, b: s, c: -s, d: co, e: 0.0, f: 0.0 };
        Self::translate(cx, cy).then(r).then(Self::translate(-cx, -cy))
    }

    /// Composition: applying `other` first, then `self`.
    fn then(self, other: Self) -> Self {
        Self {
            a: self.a * other.a + self.c * other.b,
            b: self.b * other.a + self.d * other.b,
            c: self.a * other.c + self.c * other.d,
            d: self.b * other.c + self.d * other.d,
            e: self.a * other.e + self.c * other.f + self.e,
            f: self.b * other.e + self.d * other.f + self.f,
        }
    }

    fn point(self, x: f32, y: f32) -> (f32, f32) {
        (self.a * x + self.c * y + self.e, self.b * x + self.d * y + self.f)
    }

    fn scale_len(self) -> f32 {
        ((self.a * self.a + self.b * self.b).sqrt() + (self.c * self.c + self.d * self.d).sqrt()) * 0.5
    }
}

fn parse_transform(value: &str, base: Affine) -> Affine {
    let mut acc = base;
    let mut rest = value.trim();
    while !rest.is_empty() {
        let Some(open) = rest.find('(') else { break };
        let Some(close) = rest[open..].find(')') else { break };
        let close = open + close;
        let name = rest[..open].trim();
        let args: Vec<f32> = number_list(&rest[open + 1..close]);
        let m = match name {
            "translate" => Affine::translate(args.first().copied().unwrap_or(0.0), args.get(1).copied().unwrap_or(0.0)),
            "scale" => {
                let sx = args.first().copied().unwrap_or(1.0);
                let sy = args.get(1).copied().unwrap_or(sx);
                Affine { a: sx, b: 0.0, c: 0.0, d: sy, e: 0.0, f: 0.0 }
            }
            "rotate" => {
                let deg = args.first().copied().unwrap_or(0.0);
                let cx = args.get(1).copied().unwrap_or(0.0);
                let cy = args.get(2).copied().unwrap_or(0.0);
                Affine::rotate(deg, cx, cy)
            }
            _ => Affine::identity(),
        };
        acc = acc.then(m);
        rest = rest[close + 1..].trim_start();
    }
    acc
}

fn number_list(s: &str) -> Vec<f32> {
    let mut out = Vec::new();
    let chars: Vec<char> = s.chars().collect();
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        if c.is_ascii_digit() || c == '.' || c == '-' || c == '+' {
            let start = i;
            if chars[i] == '-' || chars[i] == '+' { i += 1; }
            while i < chars.len() && (chars[i].is_ascii_digit() || chars[i] == '.') { i += 1; }
            if i < chars.len() && chars[i] == 'e' {
                i += 1;
                if i < chars.len() && (chars[i] == '-' || chars[i] == '+') { i += 1; }
                while i < chars.len() && chars[i].is_ascii_digit() { i += 1; }
            }
            let text: String = chars[start..i].iter().collect();
            if let Ok(v) = text.parse::<f32>() { out.push(v); }
        } else {
            i += 1;
        }
    }
    out
}

#[derive(Clone, Copy, PartialEq)]
enum PrevCmd {
    None,
    Cubic,
    Other,
}

fn svg_path(d: &str, mat: Affine) -> Path {
    let mut path = Path::default();
    let tokens = tokenize_path(d);
    let mut pos = 0usize;
    let mut cmd = '\0';
    let mut cx = 0.0f32;
    let mut cy = 0.0f32;
    let mut sx = 0.0f32;
    let mut sy = 0.0f32;
    let mut ctrl = (0.0f32, 0.0f32);
    let mut prev = PrevCmd::None;

    fn take(tokens: &[String], pos: &mut usize) -> f32 {
        let v = tokens.get(*pos).and_then(|s| s.parse::<f32>().ok()).unwrap_or(0.0);
        *pos += 1;
        v
    }

    while pos < tokens.len() {
        let tok = &tokens[pos];
        if tok.len() == 1 && tok.chars().next().is_some_and(|c| c.is_ascii_alphabetic()) {
            cmd = tok.chars().next().unwrap_or('M');
            pos += 1;
        }
        if cmd == 'Z' || cmd == 'z' {
            path.close();
            cx = sx;
            cy = sy;
            prev = PrevCmd::Other;
            cmd = '\0';
            continue;
        }
        if cmd == '\0' {
            break;
        }
        match cmd {
            'M' | 'm' => {
                let mut x = take(&tokens, &mut pos);
                let mut y = take(&tokens, &mut pos);
                if cmd == 'm' { x += cx; y += cy; }
                cx = x; cy = y; sx = x; sy = y;
                let (px, py) = mat.point(x, y);
                path.move_to(px, py);
                prev = PrevCmd::Other;
                // Subsequent implicit pairs after M/m are line-tos.
                cmd = if cmd == 'M' { 'L' } else { 'l' };
            }
            'L' | 'l' => {
                let mut x = take(&tokens, &mut pos);
                let mut y = take(&tokens, &mut pos);
                if cmd == 'l' { x += cx; y += cy; }
                cx = x; cy = y;
                let (px, py) = mat.point(x, y);
                path.line_to(px, py);
                prev = PrevCmd::Other;
            }
            'H' | 'h' => {
                let mut x = take(&tokens, &mut pos);
                if cmd == 'h' { x += cx; }
                cx = x;
                let (px, py) = mat.point(cx, cy);
                path.line_to(px, py);
                prev = PrevCmd::Other;
            }
            'V' | 'v' => {
                let mut y = take(&tokens, &mut pos);
                if cmd == 'v' { y += cy; }
                cy = y;
                let (px, py) = mat.point(cx, cy);
                path.line_to(px, py);
                prev = PrevCmd::Other;
            }
            'C' | 'c' => {
                let mut x1 = take(&tokens, &mut pos);
                let mut y1 = take(&tokens, &mut pos);
                let mut x2 = take(&tokens, &mut pos);
                let mut y2 = take(&tokens, &mut pos);
                let mut x = take(&tokens, &mut pos);
                let mut y = take(&tokens, &mut pos);
                if cmd == 'c' { x1 += cx; y1 += cy; x2 += cx; y2 += cy; x += cx; y += cy; }
                ctrl = (x2, y2);
                cx = x; cy = y;
                let p1 = mat.point(x1, y1);
                let p2 = mat.point(x2, y2);
                let p = mat.point(x, y);
                path.cubic_to(p1.0, p1.1, p2.0, p2.1, p.0, p.1);
                prev = PrevCmd::Cubic;
            }
            's' | 'S' => {
                let mut x2 = take(&tokens, &mut pos);
                let mut y2 = take(&tokens, &mut pos);
                let mut x = take(&tokens, &mut pos);
                let mut y = take(&tokens, &mut pos);
                if cmd == 's' { x2 += cx; y2 += cy; x += cx; y += cy; }
                let (x1, y1) = if prev == PrevCmd::Cubic { (2.0 * cx - ctrl.0, 2.0 * cy - ctrl.1) } else { (cx, cy) };
                ctrl = (x2, y2);
                cx = x; cy = y;
                let p1 = mat.point(x1, y1);
                let p2 = mat.point(x2, y2);
                let p = mat.point(x, y);
                path.cubic_to(p1.0, p1.1, p2.0, p2.1, p.0, p.1);
                prev = PrevCmd::Cubic;
            }
            'A' | 'a' => {
                let rx = take(&tokens, &mut pos).abs();
                let ry = take(&tokens, &mut pos).abs();
                let rot = take(&tokens, &mut pos);
                let large = take(&tokens, &mut pos) != 0.0;
                let sweep = take(&tokens, &mut pos) != 0.0;
                let mut x = take(&tokens, &mut pos);
                let mut y = take(&tokens, &mut pos);
                if cmd == 'a' { x += cx; y += cy; }
                draw_arc(&mut path, mat, cx, cy, rx, ry, rot, large, sweep, x, y);
                cx = x; cy = y;
                prev = PrevCmd::Other;
            }
            _ => {
                // Unsupported command safety break.
                pos = tokens.len();
            }
        }
    }
    path
}

fn tokenize_path(d: &str) -> Vec<String> {
    let mut out = Vec::new();
    let chars: Vec<char> = d.chars().collect();
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        if c.is_ascii_alphabetic() {
            out.push(c.to_string());
            i += 1;
        } else if c.is_ascii_digit() || c == '.' || c == '-' || c == '+' {
            let start = i;
            if c == '-' || c == '+' { i += 1; }
            while i < chars.len() && (chars[i].is_ascii_digit() || chars[i] == '.') {
                // Stop if a second '.' appears (e.g. ".8.3").
                if chars[i] == '.' && chars[start..i].contains(&'.') { break; }
                i += 1;
            }
            if i < chars.len() && (chars[i] == 'e' || chars[i] == 'E') {
                i += 1;
                if i < chars.len() && (chars[i] == '-' || chars[i] == '+') { i += 1; }
                while i < chars.len() && chars[i].is_ascii_digit() { i += 1; }
            }
            out.push(chars[start..i].iter().collect());
        } else {
            i += 1;
        }
    }
    out
}

#[allow(clippy::too_many_arguments)]
fn draw_arc(
    path: &mut Path,
    mat: Affine,
    x1: f32, y1: f32,
    mut rx: f32, mut ry: f32,
    phi_deg: f32,
    large_arc: bool, sweep: bool,
    x2: f32, y2: f32,
) {
    if (x1 - x2).abs() < 1e-6 && (y1 - y2).abs() < 1e-6 {
        return;
    }
    if rx < 1e-6 || ry < 1e-6 {
        let (px, py) = mat.point(x2, y2);
        path.line_to(px, py);
        return;
    }
    let phi = phi_deg.to_radians();
    let (sin_p, cos_p) = (phi.sin(), phi.cos());
    let dx2 = (x1 - x2) * 0.5;
    let dy2 = (y1 - y2) * 0.5;
    let x1p = cos_p * dx2 + sin_p * dy2;
    let y1p = -sin_p * dx2 + cos_p * dy2;
    let lam = (x1p * x1p) / (rx * rx) + (y1p * y1p) / (ry * ry);
    if lam > 1.0 {
        let s = lam.sqrt();
        rx *= s;
        ry *= s;
    }
    let rx2 = rx * rx;
    let ry2 = ry * ry;
    let num = (rx2 * ry2 - rx2 * y1p * y1p - ry2 * x1p * x1p).max(0.0);
    let den = (rx2 * y1p * y1p + ry2 * x1p * x1p).max(1e-12);
    let mut coef = (num / den).sqrt();
    if large_arc == sweep { coef = -coef; }
    let cxp = coef * (rx * y1p) / ry;
    let cyp = -coef * (ry * x1p) / rx;
    let cx = cos_p * cxp - sin_p * cyp + (x1 + x2) * 0.5;
    let cy = sin_p * cxp + cos_p * cyp + (y1 + y2) * 0.5;

    let angle = |ux: f32, uy: f32, vx: f32, vy: f32| -> f32 {
        let dot = ux * vx + uy * vy;
        let len = ((ux * ux + uy * uy) * (vx * vx + vy * vy)).sqrt().max(1e-12);
        let mut a = (dot / len).clamp(-1.0, 1.0).acos();
        if ux * vy - uy * vx < 0.0 { a = -a; }
        a
    };
    let th1 = angle(1.0, 0.0, (x1p - cxp) / rx, (y1p - cyp) / ry);
    let mut dth = angle((x1p - cxp) / rx, (y1p - cyp) / ry, (-x1p - cxp) / rx, (-y1p - cyp) / ry);
    if !sweep && dth > 0.0 { dth -= 2.0 * std::f32::consts::PI; }
    if sweep && dth < 0.0 { dth += 2.0 * std::f32::consts::PI; }

    let steps = ((dth.abs() / 0.12).ceil() as usize).clamp(4, 64);
    for s in 1..=steps {
        let th = th1 + dth * (s as f32 / steps as f32);
        let ex = cx + rx * th.cos() * cos_p - ry * th.sin() * sin_p;
        let ey = cy + rx * th.cos() * sin_p + ry * th.sin() * cos_p;
        let (px, py) = mat.point(ex, ey);
        path.line_to(px, py);
    }
}

fn rounded_rect_path(x: f32, y: f32, w: f32, h: f32, rx: f32, mat: Affine) -> Path {
    let r = rx.min(w * 0.5).min(h * 0.5).max(0.0);
    let mut p = Path::default();
    if r <= 0.0 {
        let (x0, y0) = mat.point(x, y);
        let (x1, y1) = mat.point(x + w, y);
        let (x2, y2) = mat.point(x + w, y + h);
        let (x3, y3) = mat.point(x, y + h);
        p.move_to(x0, y0);
        p.line_to(x1, y1);
        p.line_to(x2, y2);
        p.line_to(x3, y3);
        p.close();
        return p;
    }
    // Build in local coordinates then transform control points via a scaled
    // arc per corner: use 4 cubic segments on each rounded corner is overkill;
    // trace corners with short segments.
    let k = 8usize;
    let corners = [
        (x + w - r, y + r, -std::f32::consts::FRAC_PI_2, 0.0),
        (x + w - r, y + h - r, 0.0, std::f32::consts::FRAC_PI_2),
        (x + r, y + h - r, std::f32::consts::FRAC_PI_2, std::f32::consts::PI),
        (x + r, y + r, std::f32::consts::PI, 3.0 * std::f32::consts::FRAC_PI_2),
    ];
    for (idx, (ccx, ccy, a0, a1)) in corners.iter().enumerate() {
        for s in 0..=k {
            let t = s as f32 / k as f32;
            let a = a0 + (a1 - a0) * t;
            let px_local = ccx + r * a.cos();
            let py_local = ccy + r * a.sin();
            let (px, py) = mat.point(px_local, py_local);
            if idx == 0 && s == 0 {
                p.move_to(px, py);
            } else {
                p.line_to(px, py);
            }
        }
    }
    p.close();
    p
}

fn ellipse_path(cx: f32, cy: f32, rx: f32, ry: f32, mat: Affine) -> Path {
    const K: f32 = 0.5522847498;
    let mut p = Path::default();
    let start = mat.point(cx + rx, cy);
    p.move_to(start.0, start.1);
    let segs = [
        (cx + rx, cy + K * ry, cx + K * rx, cy + ry, cx, cy + ry),
        (cx - K * rx, cy + ry, cx - rx, cy + K * ry, cx - rx, cy),
        (cx - rx, cy - K * ry, cx - K * rx, cy - ry, cx, cy - ry),
        (cx + K * rx, cy - ry, cx + rx, cy - K * ry, cx + rx, cy),
    ];
    for (c1x, c1y, c2x, c2y, ex, ey) in segs {
        let p1 = mat.point(c1x, c1y);
        let p2 = mat.point(c2x, c2y);
        let pe = mat.point(ex, ey);
        p.cubic_to(p1.0, p1.1, p2.0, p2.1, pe.0, pe.1);
    }
    p.close();
    p
}

fn slot_of(value: &str) -> Option<Slot> {
    match value.trim() {
        "{FG}" => Some(Slot::Fg),
        "{HOLE}" => Some(Slot::Hole),
        _ => None,
    }
}

fn shapes_for(glyph: Glyph, size: f32) -> Rc<Vec<Shape>> {
    SHAPES.with(|cache| {
        let mut map = cache.borrow_mut();
        if let Some(found) = map.get(&(glyph, size.to_bits())) {
            return Rc::clone(found);
        }
        let entry = GLYPHS.iter().find(|e| e.glyph == glyph).expect("known glyph");
        let body = entry.body;
        let base = Affine::scale(size / entry.grid);
        let mut gmat = base;
        let mut out = Vec::new();

        // Walk tags: `<g ...>` / `</g>` change transform stack; shapes push a Shape.
        let bytes = body.as_bytes();
        let mut i = 0usize;
        while i < bytes.len() {
            if bytes[i] != b'<' {
                i += 1;
                continue;
            }
            if body[i..].starts_with("</g>") {
                gmat = base;
                i += 4;
                continue;
            }
            let Some(end_rel) = body[i..].find('>') else { break };
            let tag = &body[i + 1..i + end_rel];
            i += end_rel + 1;
            let tag = tag.trim_end_matches('/').trim();
            if let Some(rest) = tag.strip_prefix("g") {
                if rest.is_empty() || rest.starts_with(char::is_whitespace) {
                    if let Some(tv) = attr_value(rest, "transform") {
                        gmat = parse_transform(tv, base);
                    }
                    continue;
                }
            }
            let mut mat = gmat;
            if let Some(tv) = attr_value(tag, "transform") {
                mat = parse_transform(tv, gmat);
            }
            let path_opt: Option<Path> = match tag.split_whitespace().next().unwrap_or("") {
                "path" => attr_value(tag, "d").map(|d| svg_path(d, mat)),
                "circle" => {
                    let cx = attr_f32(tag, "cx", 0.0);
                    let cy = attr_f32(tag, "cy", 0.0);
                    let r = attr_f32(tag, "r", 0.0);
                    Some(ellipse_path(cx, cy, r, r, mat))
                }
                "ellipse" => {
                    let cx = attr_f32(tag, "cx", 0.0);
                    let cy = attr_f32(tag, "cy", 0.0);
                    let rx = attr_f32(tag, "rx", 0.0);
                    let ry = attr_f32(tag, "ry", 0.0);
                    Some(ellipse_path(cx, cy, rx, ry, mat))
                }
                "rect" => {
                    let x = attr_f32(tag, "x", 0.0);
                    let y = attr_f32(tag, "y", 0.0);
                    let w = attr_f32(tag, "width", 0.0);
                    let h = attr_f32(tag, "height", 0.0);
                    let rx = attr_f32(tag, "rx", 0.0);
                    Some(rounded_rect_path(x, y, w, h, rx, mat))
                }
                _ => None,
            };
            let Some(path) = path_opt else { continue };
            let fill_slot = attr_value(tag, "fill").and_then(slot_of);
            let stroke_slot = attr_value(tag, "stroke").and_then(slot_of);
            let width = attr_f32(tag, "stroke-width", 1.0) * mat.scale_len();
            let cap = match attr_value(tag, "stroke-linecap").unwrap_or("butt") {
                "round" => LineCap::Round,
                "square" => LineCap::Square,
                _ => LineCap::Butt,
            };
            let join = match attr_value(tag, "stroke-linejoin").unwrap_or("miter") {
                "round" => LineJoin::Round,
                "bevel" => LineJoin::Bevel,
                _ => LineJoin::Miter,
            };
            if let Some(slot) = fill_slot {
                out.push(Shape { style: ShapeStyle::Fill { slot }, path: path.clone() });
            }
            if let Some(slot) = stroke_slot {
                out.push(Shape { style: ShapeStyle::Stroke { width, cap, join, slot }, path });
            }
        }

        let rc = Rc::new(out);
        if map.len() >= 256 { map.clear(); }
        map.insert((glyph, size.to_bits()), Rc::clone(&rc));
        rc
    })
}

fn attr_value<'a>(tag: &'a str, name: &str) -> Option<&'a str> {
    let mut rest = tag;
    while let Some(pos) = rest.find(name) {
        let before_ok = pos == 0 || !rest.as_bytes()[pos - 1].is_ascii_alphanumeric() && rest.as_bytes()[pos - 1] != b'-';
        let after = &rest[pos + name.len()..];
        let trimmed = after.trim_start();
        if before_ok && trimmed.starts_with('=') {
            let after_eq = trimmed[1..].trim_start();
            if let Some(stripped) = after_eq.strip_prefix('"') {
                if let Some(end) = stripped.find('"') {
                    return Some(&stripped[..end]);
                }
            }
        }
        rest = &rest[pos + name.len()..];
    }
    None
}

fn attr_f32(tag: &str, name: &str, default: f32) -> f32 {
    attr_value(tag, name).and_then(|s| s.parse::<f32>().ok()).unwrap_or(default)
}

/// Draws a glyph in a single ink colour.
pub fn icon(ui: &mut Ui<'_>, glyph: Glyph, size: f32, color: Color) {
    icon_two_tone(ui, glyph, size, color, color);
}

/// 品牌图标（与 `hrime.svg` / `hrime.ico` 及悬浮工具栏 logo 同源）：紫渐变圆角底 + 三条白竖条。
/// `pointer_events_none` 保证在标题栏里不拦截拖动与点击。
pub fn brand_mark(ui: &mut Ui<'_>, size: f32) {
    ui.canvas(size, size).pointer_events_none().paint(move |p| {
        p.fill_gradient(
            Rect::new(0.0, 0.0, size, size),
            size * (52.0 / 256.0),
            GradientShape::Linear(180.0),
            &[
                ColorStop::new(Color::hex(0xbf_ace4), 0.0),
                ColorStop::new(Color::hex(0xa5_83df), 0.5),
                ColorStop::new(Color::hex(0x7f_56bc), 1.0),
            ],
        );
        let s = size / 256.0;
        for (bx, by, bw, bh) in [
            (54.75, 77.0, 34.0, 102.0),
            (111.0, 46.5, 34.0, 163.0),
            (167.25, 67.0, 34.0, 122.0),
        ] {
            p.rounded(
                Rect::new(bx * s, by * s, bw * s, bh * s),
                17.0 * s,
                Color::hex(0xff_ffff),
            );
        }
    });
}

/// Draws a glyph with `{FG}` and `{HOLE}` slots (brand mark and two-tone rings).
pub fn icon_two_tone(ui: &mut Ui<'_>, glyph: Glyph, size: f32, fg: Color, hole: Color) {
    let shapes = shapes_for(glyph, size);
    // pointer_events_none: icons are pure visuals and must never steal clicks
    // from the button, row or switch wrapping them.
    ui.canvas(size, size).pointer_events_none().paint(move |p| {
        for shape in shapes.iter() {
            let color = match shape.style {
                ShapeStyle::Fill { slot: Slot::Fg } | ShapeStyle::Stroke { slot: Slot::Fg, .. } => fg,
                ShapeStyle::Fill { slot: Slot::Hole } | ShapeStyle::Stroke { slot: Slot::Hole, .. } => hole,
            };
            match shape.style {
                ShapeStyle::Fill { .. } => p.fill_path(&shape.path, FillRule::NonZero, color),
                ShapeStyle::Stroke { width, cap, join, .. } => {
                    p.stroke_path(&shape.path, StrokeStyle::new(width).cap(cap).join(join), color)
                }
            }
        }
    });
}

/// 从当前 exe 内嵌图标资源取出窗口图标并转成 CPUI 需要的 RGBA 位图。
/// 用系统 `ExtractIconExW` + `DrawIconEx` 绘制到 32bpp DIB，避开 ico 内 PNG 帧解析。
pub fn brand_bitmap() -> Option<Bitmap> {
    #[cfg(windows)]
    {
        brand_bitmap_win32()
    }
    #[cfg(not(windows))]
    {
        None
    }
}

#[cfg(windows)]
fn brand_bitmap_win32() -> Option<Bitmap> {
    use windows_sys::Win32::Foundation::HWND;
    use windows_sys::Win32::Graphics::Gdi::{
        BI_RGB, BITMAPINFO, BITMAPINFOHEADER, CreateCompatibleDC, CreateDIBSection, DeleteDC,
        DeleteObject, DIB_RGB_COLORS, GetDC, ReleaseDC, SelectObject,
    };
    use windows_sys::Win32::UI::Shell::ExtractIconExW;
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        DI_NORMAL, DestroyIcon, DrawIconEx,
    };

    const SIZE: usize = 64;

    let exe = std::env::current_exe().ok()?;
    let exe_wide: Vec<u16> = exe.as_os_str().to_string_lossy().encode_utf16().chain(std::iter::once(0)).collect();
    let mut large: windows_sys::Win32::UI::WindowsAndMessaging::HICON = std::ptr::null_mut();
    let mut small: windows_sys::Win32::UI::WindowsAndMessaging::HICON = std::ptr::null_mut();
    let count = unsafe { ExtractIconExW(exe_wide.as_ptr(), 0, &mut large, &mut small, 1) };
    if count == 0 || (large.is_null() && small.is_null()) {
        return None;
    }
    let icon = if !large.is_null() { large } else { small };

    unsafe {
        let screen = GetDC(std::ptr::null_mut::<core::ffi::c_void>() as HWND);
        if screen.is_null() {
            if !large.is_null() { DestroyIcon(large); }
            if !small.is_null() && small != large { DestroyIcon(small); }
            return None;
        }
        let dc = CreateCompatibleDC(screen);
        if dc.is_null() {
            ReleaseDC(std::ptr::null_mut::<core::ffi::c_void>() as HWND, screen);
            if !large.is_null() { DestroyIcon(large); }
            if !small.is_null() && small != large { DestroyIcon(small); }
            return None;
        }

        let info = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: SIZE as i32,
                biHeight: -(SIZE as i32), // top-down
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB,
                biSizeImage: (SIZE * SIZE * 4) as u32,
                biXPelsPerMeter: 0,
                biYPelsPerMeter: 0,
                biClrUsed: 0,
                biClrImportant: 0,
            },
            bmiColors: [std::mem::zeroed()],
        };
        let mut bits: *mut core::ffi::c_void = std::ptr::null_mut();
        let bmp = CreateDIBSection(dc, &info, DIB_RGB_COLORS, &mut bits, std::ptr::null_mut(), 0);
        if bmp.is_null() || bits.is_null() {
            if !bmp.is_null() { DeleteObject(bmp); }
            DeleteDC(dc);
            ReleaseDC(std::ptr::null_mut::<core::ffi::c_void>() as HWND, screen);
            if !large.is_null() { DestroyIcon(large); }
            if !small.is_null() && small != large { DestroyIcon(small); }
            return None;
        }
        let old = SelectObject(dc, bmp);
        // 透明背景：预填全 0 BGRA，DrawIconEx 写入非透明像素并带 alpha（GDI+ 绘制路径）。
        std::ptr::write_bytes(bits as *mut u8, 0, SIZE * SIZE * 4);
        let _ = DrawIconEx(dc, 0, 0, icon, SIZE as i32, SIZE as i32, 0, std::ptr::null_mut(), DI_NORMAL);
        // 若 alpha 通道全为 0（部分 GDI 路径不写 alpha），按预乘黑色背景把非零 RGB 标为不透明。
        let raw = std::slice::from_raw_parts(bits as *const u8, SIZE * SIZE * 4);
        let mut rgba = Vec::with_capacity(SIZE * SIZE * 4);
        let any_alpha = raw.iter().skip(3).step_by(4).any(|&a| a != 0);
        for px in raw.chunks_exact(4) {
            rgba.push(px[2]);
            rgba.push(px[1]);
            rgba.push(px[0]);
            rgba.push(if any_alpha { px[3] } else if px[0] != 0 || px[1] != 0 || px[2] != 0 { 255 } else { 0 });
        }

        SelectObject(dc, old);
        DeleteObject(bmp);
        DeleteDC(dc);
        ReleaseDC(std::ptr::null_mut::<core::ffi::c_void>() as HWND, screen);
        if !large.is_null() { DestroyIcon(large); }
        if !small.is_null() && small != large { DestroyIcon(small); }

        Bitmap::from_rgba(SIZE as u32, SIZE as u32, rgba)
    }
}
