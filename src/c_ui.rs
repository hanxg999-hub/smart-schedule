use crate::{charts::View, files::FONT, ink::*};
use eframe::egui::{self, epaint::CornerRadius, *};
pub fn configure(ctx: &Context) {
    let mut fonts = FontDefinitions::default();
    if !FONT.0.is_empty() {
        fonts.font_data.insert(
            "yahei".into(),
            Arc::new(FontData::from_static(FONT.0.as_slice())),
        );
        for family in [FontFamily::Proportional, FontFamily::Monospace] {
            fonts
                .families
                .get_mut(&family)
                .unwrap()
                .insert(0, "yahei".into());
        }
    }
    ctx.set_fonts(fonts);
    ctx.set_theme(Theme::Light);
    ctx.style_mut(|st| {
        st.animation_time = 0.12;
        st.spacing.item_spacing = vec2(8., 7.);
        st.spacing.button_padding = vec2(12., 6.);
        st.spacing.interact_size.y = 30.;
        st.spacing.combo_width = 100.;
        st.spacing.slider_width = 110.;
        for (k, n) in [
            (TextStyle::Heading, 20.),
            (TextStyle::Button, 14.),
            (TextStyle::Body, 14.),
            (TextStyle::Small, 12.5),
            (TextStyle::Monospace, 13.),
        ] {
            st.text_styles.insert(k, FontId::proportional(n));
        }
        let v = &mut st.visuals;
        v.window_fill = rgb(0xfafdff);
        v.window_corner_radius = CornerRadius::same(16);
        v.menu_corner_radius = CornerRadius::same(13);
        v.popup_shadow = epaint::Shadow {
            offset: [0, 5],
            blur: 20,
            spread: 0,
            color: crate::glass::tint(NAVY, 44),
        };
        v.window_shadow = v.popup_shadow;
        v.override_text_color = None;
        v.window_stroke = Stroke::new(1.0_f32, LINE);
        v.panel_fill = PAPER;
        v.extreme_bg_color = WHITE;
        v.faint_bg_color = PAPER;
        v.selection.bg_fill = rgb(0xcde6ff);
        v.selection.stroke = Stroke::new(1.3_f32, crate::glass::DEEP);
        v.widgets.noninteractive.bg_stroke = Stroke::new(1.0_f32, LINE);
        v.widgets.noninteractive.fg_stroke = Stroke::new(1.0_f32, INK);
        v.widgets.inactive.weak_bg_fill = WHITE;
        v.widgets.inactive.bg_fill = rgb(0xdde8ef);
        v.widgets.inactive.bg_stroke = Stroke::new(1.0_f32, rgb(0xd3e1ef));
        v.widgets.inactive.fg_stroke = Stroke::new(1.0_f32, INK);
        for w in [
            &mut v.widgets.hovered,
            &mut v.widgets.active,
            &mut v.widgets.open,
        ] {
            w.fg_stroke = Stroke::new(1.4_f32, crate::glass::DEEP);
            w.weak_bg_fill = rgb(0xe5f2ff);
            w.bg_fill = rgb(0xc6e3ff);
            w.bg_stroke = Stroke::new(1.0_f32, rgb(0x87bcf0));
            w.expansion = 0.;
        }
        for w in [
            &mut v.widgets.inactive,
            &mut v.widgets.hovered,
            &mut v.widgets.active,
            &mut v.widgets.open,
        ] {
            w.corner_radius = CornerRadius::same(10)
        }
    });
}
use std::sync::Arc;
pub fn mark(p: &Painter, o: Pos2) {
    let r = Rect::from_min_size(o, vec2(34., 34.));
    p.add(
        epaint::RectShape::filled(r.translate(vec2(0., 2.)), 10., crate::glass::tint(BLUE, 63))
            .with_blur_width(6.),
    );
    let key = Id::new("schedule-logo");
    let id = p
        .ctx()
        .data(|d| d.get_temp::<TextureHandle>(key))
        .unwrap_or_else(|| {
            let tex = p.ctx().load_texture(
                "进度计划",
                ColorImage::from_rgba_unmultiplied(
                    [64, 64],
                    include_bytes!(concat!(env!("OUT_DIR"), "/app.rgba")),
                ),
                TextureOptions::LINEAR,
            );
            p.ctx().data_mut(|d| d.insert_temp(key, tex.clone()));
            tex
        });
    p.image(
        id.id(),
        r,
        Rect::from_min_max(Pos2::ZERO, pos2(1., 1.)),
        WHITE,
    );
}
pub fn icon(p: &Painter, o: Pos2, v: View, col: Color32) {
    let mut a = Ink::Screen(p.clone(), o);
    match v {
        View::Bars => {
            for (i, (x, w)) in [(0., 10.), (5., 12.), (9., 8.)].into_iter().enumerate() {
                a.rect(x, 2. + i as f32 * 6., w, 3., 1., col)
            }
        }
        View::Net => {
            for (u, v) in [((3., 9.), (14., 3.)), ((3., 9.), (14., 15.))] {
                a.line(u.0, u.1, v.0, v.1, 1.5, col)
            }
            for (x, y) in [(3., 9.), (14., 3.), (14., 15.)] {
                a.dot(x, y, 2.6, WHITE, col)
            }
        }
        View::Slope | View::Curve => {
            a.line(0., 1., 0., 17., 1.4, col);
            a.line(0., 17., 18., 17., 1.4, col);
            if v == View::Slope {
                a.line(3., 14., 11., 2., 1.8, col);
                a.line(9., 14., 17., 6., 1.8, col)
            } else {
                for pair in [(3., 13., 7., 12.), (7., 12., 12., 4.), (12., 4., 17., 3.)] {
                    a.line(pair.0, pair.1, pair.2, pair.3, 1.8, col)
                }
            }
        }
        View::Table => {
            for i in 0..4 {
                let y = 1. + i as f32 * 5.;
                a.line(1., y, 17., y, 1.3, col)
            }
            for x in [1., 7., 17.] {
                a.line(x, 1., x, 16., 1.3, col)
            }
        }
    }
}
pub fn primary(ui: &mut Ui, t: &str) -> bool {
    ui.add(
        Button::new(RichText::new(t).color(WHITE))
            .fill(crate::glass::ACCENT)
            .corner_radius(16)
            .stroke(Stroke::NONE)
            .min_size(vec2(86., 32.)),
    )
    .on_hover_cursor(CursorIcon::PointingHand)
    .clicked()
}
pub fn subtle(ui: &mut Ui, t: &str) -> bool {
    ui.add(Button::new(RichText::new(t).color(MUTED)).frame(false))
        .on_hover_cursor(CursorIcon::PointingHand)
        .clicked()
}
pub fn choice(
    ui: &mut Ui,
    id: &str,
    key: &mut String,
    options: &[(&str, &str)],
    width: f32,
) -> bool {
    let mut changed = false;
    let label = options
        .iter()
        .find(|(k, _)| *k == key)
        .map(|(_, v)| *v)
        .unwrap_or("");
    ComboBox::from_id_salt(id)
        .width(width)
        .selected_text(label)
        .show_ui(ui, |ui| {
            for (k, v) in options {
                changed |= ui.selectable_value(key, (*k).into(), *v).changed()
            }
        });
    changed
}
pub fn line(ui: &mut Ui, t: &str, size: f32, c: Color32) {
    ui.label(RichText::new(t).size(size).color(c));
}
pub fn field(ui: &mut Ui, id: &str, v: &mut String, width: f32, hint: &str) -> egui::Response {
    ui.add(
        TextEdit::singleline(v)
            .id_salt(id)
            .desired_width(width)
            .hint_text(hint)
            .margin(Margin::symmetric(8, 5)),
    )
}
pub fn heading(ui: &mut Ui, title: &str, hint: &str) {
    ui.horizontal(|ui| {
        line(ui, title, 20., NAVY);
        ui.add_space(7.);
        line(ui, hint, 13., MUTED)
    });
    ui.add_space(2.);
    ui.separator();
    ui.add_space(3.);
}
