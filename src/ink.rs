//! 同一套绘图命令送至原生 GPU 画布或矢量导出。仅生成当前窗口可见的行和列。
use eframe::egui::{self, Align2, Color32 as C, FontId, Pos2, Rect, Stroke, pos2, vec2};
use std::fmt::Write;
pub const fn rgb(c: u32) -> C {
    C::from_rgb((c >> 16) as u8, (c >> 8) as u8, c as u8)
}
pub const NAVY: C = rgb(0x102c46);
pub const INK: C = rgb(0x18364b);
pub const MUTED: C = rgb(0x5b7387);
pub const TEAL: C = rgb(0x007e81);
pub const SEA: C = rgb(0x0a9d96);
pub const RED: C = rgb(0xcf4737);
pub const GOLD: C = rgb(0xb96d12);
pub const BLUE: C = rgb(0x296cb7);
pub const LINE: C = rgb(0xdbe5ed);
pub const PAPER: C = rgb(0xf4f8fb);
pub const WHITE: C = C::WHITE;
pub const SELECT: C = rgb(0xe1f5f3);
const PALETTE: [C; 20] = [
    TEAL,
    BLUE,
    rgb(0xc57514),
    rgb(0x8552b8),
    rgb(0xb83965),
    rgb(0x54882a),
    rgb(0x546486),
    rgb(0x158bbe),
    rgb(0xcc4c33),
    rgb(0x377353),
    rgb(0xa67704),
    rgb(0x554bc1),
    rgb(0x9b543a),
    rgb(0x08718e),
    rgb(0xb54899),
    rgb(0x7a8416),
    rgb(0x0864dc),
    rgb(0x974256),
    rgb(0x149c76),
    rgb(0x6e48a2),
];
pub fn curve_color(i: usize) -> C {
    PALETTE.get(i).copied().unwrap_or_else(|| {
        let hue = (i as f32 * 0.618_034).fract();
        egui::ecolor::Hsva::new(hue, 0.94, 0.36, 1.).into()
    })
}
pub fn hex(c: C) -> String {
    format!("#{:02x}{:02x}{:02x}", c.r(), c.g(), c.b())
}
pub fn tidy(v: &str) -> String {
    v.chars()
        .filter(|&c| !c.is_control())
        .collect::<String>()
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}
pub fn fit(s: &str, w: f32, size: f32) -> std::borrow::Cow<'_, str> {
    let mut left = w;
    let mut last = 0;
    for (idx, c) in s.char_indices() {
        left -= if c.is_ascii_whitespace() {
            0.31
        } else if c.is_ascii() {
            0.59
        } else {
            1.02
        } * size;
        if left < 0. {
            return format!("{}…", &s[..last]).into();
        }
        last = idx;
    }
    s.into()
}
/// 归并工作完整名称保留在悬浮提示和编辑器中。窄列优先保留末级工序。
pub fn fit_work(s: &str, w: f32, size: f32) -> std::borrow::Cow<'_, str> {
    let whole = fit(s, w, size);
    if matches!(whole, std::borrow::Cow::Owned(_))
        && let Some((_, task)) = s.rsplit_once(" · ")
        && !task.trim().is_empty()
    {
        return fit(task.trim(), w, size);
    }
    whole
}
pub enum Ink<'a> {
    Screen(egui::Painter, Pos2),
    Svg(&'a mut String),
}
impl Ink<'_> {
    pub fn rect(&mut self, x: f32, y: f32, w: f32, h: f32, r: f32, c: C) {
        if w <= 0. || h <= 0. {
            return;
        }
        match self {
            Self::Screen(p, o) => {
                let rect = Rect::from_min_size(*o + vec2(x, y), vec2(w, h));
                // 仅装饰屏幕表头和工期横条。矢量打印沿用原始配色及宽度。
                if c == rgb(0xecf2f7) || c == rgb(0xeaf3f8) {
                    let low = crate::glass::reduced(p.ctx());
                    p.rect_filled(
                        rect,
                        r,
                        if low {
                            c
                        } else {
                            crate::glass::tint(rgb(0xddebf8), 172)
                        },
                    );
                    p.hline(
                        rect.x_range(),
                        rect.top() + 0.5,
                        Stroke::new(1.0_f32, WHITE),
                    );
                    p.hline(
                        rect.x_range(),
                        rect.bottom() - 0.5,
                        Stroke::new(1.0_f32, LINE),
                    );
                } else if r >= 2.
                    && (11.0..=23.).contains(&h)
                    && w >= 9.
                    && (c == TEAL || c == RED || c == rgb(0xb1e4df))
                {
                    let low = crate::glass::reduced(p.ctx());
                    p.rect_filled(rect, if low { r } else { 5. }, c);
                    if !low {
                        p.hline(
                            (rect.left() + 3.)..=(rect.right() - 3.),
                            rect.top() + 1.5,
                            Stroke::new(1.0_f32, crate::glass::tint(WHITE, 97)),
                        );
                    }
                } else {
                    p.rect_filled(rect, r, c);
                }
            }
            Self::Svg(v) => {
                let _ = write!(
                    v,
                    "<rect x='{x:.2}' y='{y:.2}' width='{w:.2}' height='{h:.2}' rx='{r}' fill='{}'/>",
                    hex(c)
                );
            }
        }
    }
    pub fn line(&mut self, x: f32, y: f32, xx: f32, yy: f32, w: f32, c: C) {
        match self {
            Self::Screen(p, o) => {
                p.line_segment([*o + vec2(x, y), *o + vec2(xx, yy)], Stroke::new(w, c));
            }
            Self::Svg(v) => {
                let _ = write!(
                    v,
                    "<path d='M{x:.2} {y:.2}L{xx:.2} {yy:.2}' stroke='{}' stroke-width='{w}'/>",
                    hex(c)
                );
            }
        }
    }
    pub fn dash(&mut self, x: f32, y: f32, xx: f32, yy: f32, w: f32, c: C) {
        match self {
            Self::Screen(p, o) => {
                let mut a = *o + vec2(x, y);
                let mut b = *o + vec2(xx, yy);
                let clip = p.clip_rect();
                if x == xx {
                    a.y = a.y.clamp(clip.top(), clip.bottom().max(clip.top()));
                    b.y = b.y.clamp(clip.top(), clip.bottom().max(clip.top()))
                }
                if y == yy {
                    a.x = a.x.clamp(clip.left(), clip.right().max(clip.left()));
                    b.x = b.x.clamp(clip.left(), clip.right().max(clip.left()))
                }
                if a.distance(b) > 0.5 {
                    p.extend(egui::Shape::dashed_line(&[a, b], Stroke::new(w, c), 4., 3.));
                }
            }
            Self::Svg(v) => {
                let _ = write!(
                    v,
                    "<path d='M{x:.2} {y:.2}L{xx:.2} {yy:.2}' stroke='{}' stroke-width='{w}' stroke-dasharray='4 3'/>",
                    hex(c)
                );
            }
        }
    }
    pub fn dot(&mut self, x: f32, y: f32, r: f32, fill: C, border: C) {
        match self {
            Self::Screen(p, o) => {
                p.circle(*o + vec2(x, y), r, fill, Stroke::new(1.4_f32, border));
            }
            Self::Svg(v) => {
                let _ = write!(
                    v,
                    "<circle cx='{x:.2}' cy='{y:.2}' r='{r}' fill='{}' stroke='{}' stroke-width='1.4'/>",
                    hex(fill),
                    hex(border)
                );
            }
        }
    }
    pub fn arrow(&mut self, x: f32, y: f32, dx: f32, dy: f32, c: C) {
        for a in [-1., 1.] {
            self.line(
                x - 6. * dx + 3. * dy * a,
                y - 6. * dy - 3. * dx * a,
                x,
                y,
                1.5,
                c,
            )
        }
    }
    pub fn label(&mut self, x: f32, y: f32, size: f32, align: i8, c: C, s: &str) {
        if s.is_empty() {
            return;
        }
        match self {
            Self::Screen(p, o) => {
                let xy = *o + vec2(x, y);
                if xy.y + size < p.clip_rect().min.y || xy.y - size > p.clip_rect().max.y {
                    return;
                }
                let a = match align {
                    1 => Align2::RIGHT_CENTER,
                    0 => Align2::CENTER_CENTER,
                    _ => Align2::LEFT_CENTER,
                };
                p.text(xy, a, s, FontId::proportional(size), c);
            }
            Self::Svg(v) => {
                let anchor = match align {
                    1 => "end",
                    0 => "middle",
                    _ => "start",
                };
                let y = y + size * 0.35;
                let _ = write!(
                    v,
                    "<text x='{x:.2}' y='{y:.2}' font-size='{size}' text-anchor='{anchor}' fill='{}'>{}</text>",
                    hex(c),
                    tidy(s)
                );
            }
        }
    }
    pub fn clip(&mut self, x: f32, y: f32, w: f32, h: f32, id: &str, f: impl FnOnce(&mut Ink<'_>)) {
        match self {
            Self::Screen(p, o) => {
                let mut ink = Ink::Screen(
                    p.with_clip_rect(
                        p.clip_rect()
                            .intersect(Rect::from_min_size(*o + vec2(x, y), vec2(w, h))),
                    ),
                    *o,
                );
                f(&mut ink);
            }
            Self::Svg(v) => {
                let _ = write!(
                    v,
                    "<defs><clipPath id='{id}'><rect x='{x}' y='{y}' width='{w}' height='{h}'/></clipPath></defs><g clip-path='url(#{id})'>"
                );
                f(&mut Ink::Svg(v));
                v.push_str("</g>");
            }
        }
    }
    pub fn diamond(&mut self, x: f32, y: f32, c: C) {
        match self {
            Self::Screen(p, o) => {
                p.add(egui::Shape::convex_polygon(
                    [
                        pos2(x - 6., y),
                        pos2(x, y - 6.),
                        pos2(x + 6., y),
                        pos2(x, y + 6.),
                    ]
                    .map(|v| *o + v.to_vec2())
                    .to_vec(),
                    c,
                    Stroke::NONE,
                ));
            }
            Self::Svg(v) => {
                let _ = write!(
                    v,
                    "<path d='M{x} {y}m-6 0 l6 -6 6 6 -6 6 Z' fill='{}'/>",
                    hex(c)
                );
            }
        }
    }
}
