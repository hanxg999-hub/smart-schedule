//! 客户端玻璃材质。仅取样自身绘制的柔光底图，不捕获屏幕或工程内容。
use crate::ink::*;
use eframe::egui::{epaint::RectShape, *};

pub fn set_reduced(c: &Context, on: bool) {
    c.data_mut(|d| d.insert_temp(Id::new("glass-reduced"), on));
}
pub fn reduced(c: &Context) -> bool {
    c.data(|d| d.get_temp::<bool>(Id::new("glass-reduced")))
        .unwrap_or(false)
}
pub fn tint(c: Color32, alpha: u8) -> Color32 {
    Color32::from_rgba_unmultiplied(c.r(), c.g(), c.b(), alpha)
}
fn blend(a: Color32, b: Color32, t: f32) -> Color32 {
    let mix = |a: u8, b: u8| (a as f32 + (b as f32 - a as f32) * t.clamp(0., 1.)).round() as u8;
    Color32::from_rgb(mix(a.r(), b.r()), mix(a.g(), b.g()), mix(a.b(), b.b()))
}
// 首次显示时绘制一次，随应用上下文释放。使用归一化坐标，缩放窗口时无需重算。
fn surface(c: &Context) -> TextureId {
    let key = Id::new("glass-sky");
    if let Some(id) = c.data(|d| d.get_temp::<TextureHandle>(key).map(|t| t.id())) {
        return id;
    }
    let (w, h) = (448, 256);
    let mut pixels = Vec::with_capacity(w * h);
    for j in 0..h {
        let y = j as f32 / (h - 1) as f32;
        for i in 0..w {
            let x = i as f32 / (w - 1) as f32;
            let glow = |u: f32, v: f32, a: f32, b: f32| {
                (-((x - u) / a).powi(2) - ((y - v) / b).powi(2)).exp()
            };
            let mut col = blend(rgb(0xc9e7ff), rgb(0xe8f2f9), y);
            for (color, t) in [
                (0x8aaeff, glow(0.51, -0.10, 0.38, 0.36)),
                (0x93e6eb, glow(0.15, 0.10, 0.23, 0.33)),
                (0xd0b5fc, glow(0.94, 0.08, 0.29, 0.42)),
                (0xb5e2ff, glow(0.90, 0.88, 0.32, 0.43)),
                (0xc5d1ff, glow(0., 0.86, 0.33, 0.40)),
            ] {
                col = blend(col, rgb(color), t)
            }
            let band = y - 0.12 - 0.18 * (6.1 * x - 1.05).sin();
            col = blend(col, WHITE, 0.32 * (-(band / 0.108).powi(2)).exp());
            col = blend(col, WHITE, 0.16 * (-((band + 0.045) / 0.011).powi(2)).exp());
            pixels.push(col);
        }
    }
    let tex = c.load_texture(
        "柔光",
        ColorImage::new([w, h], pixels),
        TextureOptions::LINEAR,
    );
    let id = tex.id();
    c.data_mut(|d| d.insert_temp(key, tex));
    id
}
pub fn backdrop(c: &Context) {
    let p = c.layer_painter(LayerId::background());
    let r = c.screen_rect();
    if reduced(c) {
        p.rect_filled(r, 0., rgb(0xe9f0f7));
    } else {
        p.image(
            surface(c),
            r,
            Rect::from_min_max(Pos2::ZERO, pos2(1., 1.)),
            WHITE,
        );
    }
}
fn shade(p: &Painter, r: Rect, rad: u8, alpha: u8) {
    p.add(
        RectShape::filled(
            r.translate(vec2(0., 3.)).shrink(1.),
            rad,
            tint(rgb(0x20426c), alpha),
        )
        .with_blur_width(11.),
    );
}
fn edge(p: &Painter, r: Rect, rad: u8) {
    p.rect_stroke(
        r,
        rad,
        Stroke::new(1.0_f32, tint(WHITE, 222)),
        StrokeKind::Inside,
    );
    let u = rad as f32;
    p.hline(
        (r.left() + u)..=(r.right() - u),
        r.top() + 1.5,
        Stroke::new(1.0_f32, tint(WHITE, 92)),
    );
}
pub fn panel(p: &Painter, r: Rect, rad: u8, alpha: u8) {
    if reduced(p.ctx()) {
        p.rect_filled(r, rad, WHITE);
        p.rect_stroke(r, rad, Stroke::new(1.0_f32, LINE), StrokeKind::Inside);
        return;
    }
    shade(p, r, rad, 29);
    // 轻微放大本窗口底图，搭配反光边缘，使玻璃内外有层次。
    let screen = p.ctx().screen_rect();
    let uv = |v: Pos2| ((v - screen.min) / screen.size()).to_pos2();
    let inner = r.shrink2(r.size() * 0.034);
    p.add(RectShape::filled(r, rad, WHITE).with_texture(
        surface(p.ctx()),
        Rect::from_min_max(uv(inner.min), uv(inner.max)),
    ));
    p.rect_filled(r, rad, tint(WHITE, alpha));
    edge(p, r, rad);
}
pub fn dialog(c: &Context) -> Frame {
    let low = reduced(c);
    Frame::new()
        .fill(if low { WHITE } else { rgb(0xf7faff) })
        .corner_radius(21)
        .inner_margin(20)
        .stroke(Stroke::new(1.0_f32, WHITE))
        .shadow(epaint::Shadow {
            offset: [0, 10],
            blur: 32,
            spread: 0,
            color: tint(NAVY, 58),
        })
}
pub fn sheet(p: &Painter, r: Rect) {
    if reduced(p.ctx()) {
        return;
    }
    // 使用同色系柔光渐变在标题处生成磨砂色带，淡出至实色表单，遮住后方文字。
    let key = Id::new("sheet-highlight");
    let tex = p
        .ctx()
        .data(|d| d.get_temp::<TextureHandle>(key))
        .unwrap_or_else(|| {
            let mut pixels = Vec::with_capacity(192 * 56);
            for y in 0..56 {
                for x in 0..192 {
                    let u = x as f32 / 191.;
                    let tone = if u < 0.5 {
                        blend(rgb(0x9fdef0), rgb(0xc4e2ff), u * 2.)
                    } else {
                        blend(rgb(0xc4e2ff), rgb(0xd1c7ff), 2. * u - 1.)
                    };
                    let fade = 1. - y as f32 / 55.;
                    pixels.push(tint(tone, (99. * fade * fade) as u8));
                }
            }
            let tex = p.ctx().load_texture(
                "磨砂标题",
                ColorImage::new([192, 56], pixels),
                TextureOptions::LINEAR,
            );
            p.ctx().data_mut(|d| d.insert_temp(key, tex.clone()));
            tex
        });
    p.add(
        RectShape::filled(r, 20., WHITE)
            .with_texture(tex.id(), Rect::from_min_max(Pos2::ZERO, pos2(1., 1.))),
    );
}
pub const ACCENT: Color32 = rgb(0x0069cf);
pub const DEEP: Color32 = rgb(0x0e4b92);
// 用圆角矩形的裁切绘制高光，避免渐变像素溢出圆角。
pub fn capsule(p: &Painter, r: Rect, fill: Color32, solid: bool) {
    let rad = (r.height() * 0.5).round() as u8;
    if reduced(p.ctx()) {
        p.rect_filled(r, rad, if solid { fill } else { WHITE });
        if !solid {
            p.rect_stroke(r, rad, Stroke::new(1.0_f32, LINE), StrokeKind::Inside);
        }
        return;
    }
    shade(p, r, rad, if solid { 41 } else { 21 });
    p.rect_filled(r, rad, fill);
    let top = Rect::from_min_max(r.min, r.right_center());
    p.with_clip_rect(top.intersect(p.clip_rect())).rect_filled(
        r.shrink(1.),
        rad,
        tint(WHITE, if solid { 17 } else { 39 }),
    );
    p.rect_stroke(
        r,
        rad,
        Stroke::new(1.0_f32, tint(WHITE, if solid { 71 } else { 217 })),
        StrokeKind::Inside,
    );
}
#[derive(Clone, Copy)]
pub enum Symbol {
    Library,
    New,
    Folder,
    List,
    Sparkle,
    Settings,
    Help,
    Bell,
    Save,
    Export,
    Clock,
    Critical,
    Progress,
}
pub fn glyph(p: &Painter, o: Pos2, k: Symbol, col: Color32) {
    let pen = Stroke::new(1.55_f32, col);
    let pt = |x, y| o + vec2(x, y);
    let path =
        |v: &[(f32, f32)]| p.add(Shape::line(v.iter().map(|&(x, y)| pt(x, y)).collect(), pen));
    let box_at = |x, y, w, h| {
        p.rect_stroke(
            Rect::from_min_size(pt(x, y), vec2(w, h)),
            2.,
            pen,
            StrokeKind::Middle,
        )
    };
    let dot = |x, y| p.circle_filled(pt(x, y), 1.16, col);
    match k {
        Symbol::Library => {
            box_at(1.5, 3., 15., 13.);
            path(&[(6.5, 3.), (6.5, 16.)]);
            path(&[(9.5, 7.), (13.5, 7.)]);
            path(&[(9.5, 11.), (12., 11.)]);
        }
        Symbol::New => {
            path(&[(2.5, 9.), (15.5, 9.)]);
            path(&[(9., 2.5), (9., 15.5)]);
        }
        Symbol::Folder => {
            path(&[
                (1.5, 14.5),
                (1.5, 4.),
                (2.5, 3.),
                (7., 3.),
                (9., 5.),
                (15., 5.),
                (16., 6.),
                (16., 14.),
                (15., 15.),
                (2., 15.),
                (1.5, 14.5),
            ]);
            path(&[(2., 7.5), (16., 7.5)]);
        }
        Symbol::List => {
            for y in [4., 9., 14.] {
                dot(2., y);
                path(&[(5.5, y), (16., y)]);
            }
        }
        Symbol::Sparkle => {
            for (x, y, d) in [(7.5, 10.5, 7.), (14.6, 3.5, 3.2)] {
                let pts = (0..8)
                    .map(|i| {
                        let r = if i % 2 == 0 { d } else { d * 0.39 };
                        let a = std::f32::consts::FRAC_PI_4 * i as f32;
                        pt(x + r * a.cos(), y + r * a.sin())
                    })
                    .collect();
                p.add(Shape::convex_polygon(pts, col, Stroke::new(0.6_f32, col)));
            }
        }
        Symbol::Settings => {
            p.circle_stroke(pt(9., 9.), 6., pen);
            p.circle_stroke(pt(9., 9.), 2.35, pen);
            for i in 0..8 {
                let a = std::f32::consts::FRAC_PI_4 * i as f32;
                let d = vec2(a.cos(), a.sin());
                p.line_segment(
                    [pt(9., 9.) + d * 6., pt(9., 9.) + d * 7.55],
                    Stroke::new(2.4_f32, col),
                );
            }
        }
        Symbol::Help => {
            p.circle_stroke(pt(9., 9.), 7.35, pen);
            path(&[
                (6.9, 6.4),
                (7.6, 5.4),
                (9., 5.),
                (10.5, 5.4),
                (11.1, 6.5),
                (10.8, 7.7),
                (9., 9.3),
                (9., 10.),
            ]);
            dot(9., 12.7);
        }
        Symbol::Bell => {
            path(&[
                (2., 13.),
                (3.6, 10.8),
                (4., 6.3),
                (5., 4.1),
                (7., 2.8),
                (9., 2.5),
                (11., 2.8),
                (13., 4.1),
                (14., 6.3),
                (14.4, 10.8),
                (16., 13.),
                (2., 13.),
            ]);
            path(&[(7.2, 15.2), (8.1, 16.1), (9.9, 16.1), (10.8, 15.2)]);
        }
        Symbol::Save => {
            box_at(2., 2., 14., 14.);
            path(&[(6., 2.), (6., 6.), (12., 6.), (12., 2.)]);
            path(&[(5., 16.), (5., 10.), (13., 10.), (13., 16.)]);
        }
        Symbol::Export => {
            path(&[
                (2., 8.),
                (2., 15.),
                (3., 16.),
                (15., 16.),
                (16., 15.),
                (16., 8.),
            ]);
            path(&[(9., 11.), (9., 1.5)]);
            path(&[(5., 5.5), (9., 1.5), (13., 5.5)]);
        }
        Symbol::Clock => {
            p.circle_stroke(pt(9., 9.), 7.25, pen);
            path(&[(9., 4.5), (9., 9.), (12., 11.)]);
        }
        Symbol::Critical => {
            path(&[(9., 1.), (17., 9.), (9., 17.), (1., 9.), (9., 1.)]);
            path(&[(9., 5.5), (9., 9.5)]);
            dot(9., 12.5);
        }
        Symbol::Progress => {
            p.circle_stroke(pt(9., 9.), 7.25, pen);
            path(&[(5.5, 9.), (8., 11.6), (12.3, 6.7)]);
        }
    }
}
