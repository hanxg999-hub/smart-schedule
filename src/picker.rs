//! 勾选基于当前图中的任务 ID，与行号、同名工序和屏幕排序无关。
use crate::{
    c_ui::*,
    charts::{Curves, Style},
    ink::*,
    plan::{Plan, s},
};
use eframe::egui::*;
use std::{collections::BTreeSet, sync::Arc};

#[derive(Default)]
pub struct Picker {
    pub open: bool,
    pub query: String,
    only: bool,
    rows: Vec<usize>,
    cached: Option<(u64, String, bool)>,
}
impl Picker {
    pub fn invalidate(&mut self) {
        self.cached = None;
    }
    pub fn draw(
        &mut self,
        ui: &mut Ui,
        rect: Rect,
        p: &Plan,
        style: &Style,
        chart: &Curves,
        revision: u64,
    ) -> Option<BTreeSet<String>> {
        let groups = chart.model["groups"].as_array().unwrap();
        let by_id: std::collections::HashMap<_, _> = groups
            .iter()
            .enumerate()
            .map(|(i, g)| (s(&g["key"]), i))
            .collect();
        let mut list = rect;
        list.max.x = list.left() + (rect.width() * 0.32).clamp(300., 410.);
        let mut plot = rect;
        plot.min.x = list.right();
        let mut pane = ui.new_child(
            UiBuilder::new()
                .max_rect(list.shrink2(vec2(10., 0.)))
                .layout(Layout::top_down(Align::Min)),
        );
        pane.set_clip_rect(list.intersect(ui.clip_rect()));
        let mut next = None;
        let mut highlight = None;
        pane.horizontal(|ui| {
            let space = ui.available_width() - 96.;
            field(
                ui,
                "pick-search",
                &mut self.query,
                space,
                "搜索编号、工序、分区",
            );
            ui.checkbox(&mut self.only, "仅已选");
        });
        let key = (revision, self.query.trim().to_lowercase(), self.only);
        if self.cached.as_ref() != Some(&key) {
            self.rows.clear();
            for (i, t) in p.data.rows.iter().enumerate() {
                if p.data.durations[i] <= 0 || (self.only && !by_id.contains_key(s(&t["id"]))) {
                    continue;
                }
                if key.1.is_empty()
                    || ["id", "wbs", "name", "group", "owner"]
                        .iter()
                        .any(|k| s(&t[*k]).to_lowercase().contains(&key.1))
                {
                    self.rows.push(i);
                }
            }
            self.cached = Some(key);
        }
        let current = || by_id.keys().map(|v| v.to_string()).collect::<BTreeSet<_>>();
        pane.horizontal(|ui| {
            line(ui, &format!("匹配 {} 项", self.rows.len()), 12.5, MUTED);
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                for (name, on) in [("取消匹配", false), ("勾选匹配", true)] {
                    if ui
                        .add_enabled(
                            !self.rows.is_empty(),
                            Button::new(RichText::new(name).size(12.5)),
                        )
                        .clicked()
                    {
                        let mut ids = current();
                        for &i in &self.rows {
                            let id = s(&p.row(i)["id"]);
                            if on {
                                ids.insert(id.into());
                            } else {
                                ids.remove(id);
                            }
                        }
                        next = Some(ids);
                    }
                }
            });
        });
        pane.add_space(4.);
        if self.rows.is_empty() {
            line(
                &mut pane,
                "没有匹配项，请调整搜索或取消仅已选。",
                12.5,
                MUTED,
            );
        }
        ScrollArea::vertical()
            .id_salt(("pick", &self.query, self.only))
            .auto_shrink([false, false])
            .show_rows(&mut pane, 32., self.rows.len(), |ui, range| {
                for j in range {
                    let i = self.rows[j];
                    let t = p.row(i);
                    let (id, name) = (s(&t["id"]), format!("{} {}", s(&t["wbs"]), s(&t["name"])));
                    let idx = by_id.get(id).copied();
                    let mut checked = idx.is_some();
                    let (r, res) =
                        ui.allocate_exact_size(vec2(ui.available_width(), 32.), Sense::click());
                    let painter = ui.painter();
                    if res.hovered() {
                        highlight = idx;
                        painter.rect_filled(r, 4., SELECT);
                    }
                    let xy = r.left_center();
                    let sq = Rect::from_center_size(xy + vec2(12., 0.), vec2(16., 16.));
                    painter.rect(
                        sq,
                        3.,
                        if checked { TEAL } else { WHITE },
                        Stroke::new(1_f32, if checked { TEAL } else { MUTED }),
                        StrokeKind::Inside,
                    );
                    if checked {
                        painter.add(Shape::line(
                            vec![
                                sq.min + vec2(3., 8.),
                                sq.min + vec2(7., 12.),
                                sq.min + vec2(13., 4.),
                            ],
                            Stroke::new(1.8_f32, WHITE),
                        ));
                    }
                    if let Some(k) = idx {
                        painter.hline(
                            (xy.x + 26.)..=(xy.x + 41.),
                            xy.y,
                            Stroke::new(3_f32, curve_color(k)),
                        );
                    }
                    painter.text(
                        xy + vec2(47., 0.),
                        Align2::LEFT_CENTER,
                        fit(&name, r.width() - 112., 13.5).as_ref(),
                        FontId::proportional(13.5),
                        if p.calc.times[i].critical() { RED } else { INK },
                    );
                    painter.text(
                        r.right_center() - vec2(10., 0.),
                        Align2::RIGHT_CENTER,
                        format!("{} 天", p.data.durations[i]),
                        FontId::proportional(12.),
                        MUTED,
                    );
                    if res.clicked() {
                        checked = !checked;
                        let mut ids = current();
                        if checked {
                            ids.insert(id.into());
                        } else {
                            ids.remove(id);
                        }
                        next = Some(ids);
                    }
                    res.on_hover_cursor(CursorIcon::PointingHand)
                        .on_hover_text(format!(
                            "{name}\n编号 {id}    {}    {}",
                            s(&t["group"]),
                            s(&t["owner"])
                        ));
                }
            });
        ui.painter()
            .vline(list.right(), list.y_range(), Stroke::new(1_f32, LINE));
        chart.draw(
            &mut Ink::Screen(ui.painter_at(plot), plot.min),
            plot.width(),
            plot.height(),
            None,
            highlight,
        );
        next.filter(|set| style.picked.as_deref() != Some(set))
    }
}

impl Style {
    pub fn map_renamed(&mut self, previous: &Plan, next: &Plan) {
        if previous.len() != next.len() || Arc::ptr_eq(&previous.ids, &next.ids) {
            return;
        }
        let Some(ids) = self.picked.as_mut() else {
            return;
        };
        for (old, new) in previous.data.rows.iter().zip(&next.data.rows) {
            let (from, to) = (s(&old["id"]), s(&new["id"]));
            if from != to
                && !next.ids.contains_key(from)
                && !previous.ids.contains_key(to)
                && ids.contains(from)
            {
                let picked = Arc::make_mut(ids);
                picked.remove(from);
                picked.insert(to.to_owned());
            }
        }
    }
    pub fn set_picked(&mut self, ids: BTreeSet<String>) {
        self.picked = Some(Arc::new(ids));
    }
}
