//! 导入和试排共用的项目投入上限。只编辑项目限额，工序的实际投入及工效另行维护。
use crate::{
    c_ui::{field, line},
    ink::*,
    leveling::Peak,
    limits::Cap,
    materials::Options,
    plan::{Plan, s, value},
    resources::Rule,
};
use eframe::egui::*;
use std::collections::BTreeMap;

const KINDS: [&str; 3] = ["班组", "人员", "机械"];
type Key = (String, String);
pub(super) fn key(kind: &str, name: &str) -> Key {
    (kind.into(), crate::limits::normalize(name))
}

fn limit(caps: &[Cap], id: &Key) -> u32 {
    caps.iter()
        .filter(|c| c.limit > 0 && key(&c.kind, &c.name) == *id)
        .map(|c| c.limit)
        .min()
        .unwrap_or_default()
}
fn set(caps: &mut Vec<Cap>, kind: &str, name: &str, n: u32) {
    let id = key(kind, name);
    caps.retain(|c| key(&c.kind, &c.name) != id);
    if n > 0 {
        caps.push(Cap {
            kind: kind.into(),
            name: name.trim().into(),
            limit: n,
        });
    }
}

#[derive(Default)]
pub(crate) struct Report {
    pub peaks: BTreeMap<Key, Peak>,
    pub totals: [(i64, String); 3],
    pub issues: Vec<String>,
    pub ready: bool,
}
impl Report {
    pub fn new(p: &Plan) -> Self {
        // 按工作日半开区间叠加。同日交接先释放，不能直接相加各专业不同日期的峰值。
        let mut changes = BTreeMap::<i64, [i64; 3]>::new();
        for (i, row) in p.data.rows.iter().enumerate() {
            let t = p.calc.times[i];
            if t.es >= t.ef {
                continue;
            }
            for n in row["resources"].as_array().into_iter().flatten() {
                let Some(k) = KINDS.iter().position(|v| *v == s(&n["kind"])) else {
                    continue;
                };
                if s(&n["name"]).trim().is_empty() {
                    continue;
                }
                let demand = value(&n["demand"]);
                if !(1..=i64::from(u32::MAX)).contains(&demand) {
                    continue;
                }
                changes.entry(t.es).or_default()[k] += demand;
                changes.entry(t.ef).or_default()[k] -= demand;
            }
        }
        let mut totals: [(i64, String); 3] = Default::default();
        let mut load = [0; 3];
        for (day, delta) in changes {
            for i in 0..3 {
                load[i] += delta[i];
                if load[i] > totals[i].0 {
                    totals[i] = (load[i], p.calc.days[day as usize].to_string());
                }
            }
        }
        Self {
            totals,
            peaks: crate::leveling::summary(p),
            issues: crate::limits::violations(p),
            ready: true,
        }
    }
}

#[derive(Default)]
pub(crate) struct Editor {
    pub expanded: bool,
    kind: usize,
    name: String,
    count: u32,
    find: String,
}
fn quantity(ui: &mut Ui, n: &mut u32) -> bool {
    ui.add_sized([60., 24.], DragValue::new(n).range(0..=u32::MAX))
        .on_hover_text("点击输入或拖动调整，0 表示不另设上限")
        .changed()
}
impl Editor {
    pub fn import(&mut self, ui: &mut Ui, opts: &mut Options) {
        ui.push_id("import-caps", |ui| {
            self.totals(ui, &mut opts.caps, &mut opts.balance, true);
            if self.expanded {
                self.names(ui, &mut opts.caps, &[], None, 132.);
            }
            if opts.balance && !opts.fit {
                line(
                    ui,
                    "已关闭自动优化工期。试排后点击「自动优化」执行资源均衡。",
                    12.5,
                    GOLD,
                );
            }
        });
    }
    fn totals(
        &mut self,
        ui: &mut Ui,
        caps: &mut Vec<Cap>,
        balance: &mut bool,
        import: bool,
    ) -> bool {
        let mut touched = false;
        ui.horizontal_wrapped(|ui| {
            touched |= ui
                .checkbox(balance, "资源均衡")
                .on_hover_text(
                    "自动优化时，在工期和节点允许范围内调整资源占用。关闭均衡仍须满足投入上限。",
                )
                .changed();
            line(ui, "项目合计上限", 13., NAVY);
            for (k, kind) in KINDS.iter().enumerate() {
                let mut n = limit(caps, &key(kind, ""));
                ui.label(*kind);
                if ui.push_id(k, |ui| quantity(ui, &mut n)).inner {
                    set(caps, kind, "", n);
                    touched = true;
                }
            }
            if import {
                let count = caps
                    .iter()
                    .filter(|c| c.limit > 0 && !c.name.trim().is_empty())
                    .count();
                if ui
                    .selectable_label(
                        self.expanded,
                        format!(
                            "同名上限  {count}  {}",
                            if self.expanded { "收起" } else { "展开" }
                        ),
                    )
                    .clicked()
                {
                    self.expanded = !self.expanded
                }
                line(ui, "0 不另设限", 12., MUTED);
            }
        });
        touched
    }
    pub fn trial(
        &mut self,
        ui: &mut Ui,
        caps: &mut Vec<Cap>,
        balance: &mut bool,
        resources: &[Rule],
        report: &Report,
        dirty: bool,
    ) -> bool {
        let mut touched = self.totals(ui, caps, balance, false);
        if dirty || touched {
            line(
                ui,
                "上限或工序已改，点击「自动优化」复算峰值与冲突。",
                13.,
                GOLD,
            );
        } else if report.ready {
            ui.horizontal_wrapped(|ui| {
                for (i, kind) in KINDS.iter().enumerate() {
                    let (count, date) = &report.totals[i];
                    let n = limit(caps, &key(kind, ""));
                    let over = n > 0 && *count > i64::from(n);
                    let text = if *count == 0 {
                        format!("{kind}  未登记占用")
                    } else {
                        format!("{kind}合计峰值 {count}{}  {date}", ["组", "人", "台"][i])
                    };
                    line(
                        ui,
                        &text,
                        13.,
                        if over {
                            RED
                        } else if *count == 0 {
                            MUTED
                        } else {
                            TEAL
                        },
                    );
                    ui.add_space(8.);
                }
            });
        }
        let height = (ui.ctx().screen_rect().height() - 583.).clamp(95., 295.);
        touched |= self.names(
            ui,
            caps,
            resources,
            (!dirty && !touched && report.ready).then_some(report),
            height,
        );
        touched
    }
    fn names(
        &mut self,
        ui: &mut Ui,
        caps: &mut Vec<Cap>,
        resources: &[Rule],
        report: Option<&Report>,
        height: f32,
    ) -> bool {
        let mut touched = false;
        let mut names = BTreeMap::<Key, String>::new();
        for n in resources.iter().flat_map(|r| &r.needs) {
            if !n.name.trim().is_empty() {
                names
                    .entry(key(&n.kind, &n.name))
                    .or_insert_with(|| n.name.clone());
            }
        }
        if let Some(r) = report {
            for k in r.peaks.keys() {
                names.entry(k.clone()).or_insert_with(|| k.1.clone());
            }
        }
        for c in caps
            .iter()
            .filter(|c| c.limit > 0 && !c.name.trim().is_empty())
        {
            names
                .entry(key(&c.kind, &c.name))
                .or_insert_with(|| c.name.clone());
        }
        line(
            ui,
            "合计按全项目同日投入统计。同类同名资源跨区共享，手填上限与资料限额取较小值。填 0 取消手填上限。",
            12.5,
            MUTED,
        );
        ui.horizontal_wrapped(|ui| {
            ui.label("同名上限");
            ComboBox::from_id_salt("new-kind")
                .width(76.)
                .selected_text(KINDS[self.kind])
                .show_ui(ui, |ui| {
                    for (k, kind) in KINDS.iter().enumerate() {
                        ui.selectable_value(&mut self.kind, k, *kind);
                    }
                });
            field(ui, "cap-name", &mut self.name, 149., "输入资源名称");
            if !names.is_empty() {
                ComboBox::from_id_salt("named-resource")
                    .width(85.)
                    .selected_text("选资源")
                    .show_ui(ui, |ui| {
                        for (id, name) in &names {
                            let Some(i) = KINDS.iter().position(|kind| *kind == id.0) else {
                                continue;
                            };
                            if ui
                                .selectable_label(
                                    self.kind == i && self.name == *name,
                                    format!("{}  {name}", id.0),
                                )
                                .clicked()
                            {
                                self.kind = i;
                                self.name = name.clone();
                                self.count = limit(caps, id);
                            }
                        }
                    });
            }
            quantity(ui, &mut self.count);
            let kind = KINDS[self.kind];
            let clear = self.count == 0
                && !self.name.trim().is_empty()
                && limit(caps, &key(kind, &self.name)) > 0;
            let valid = clear || (!self.name.trim().is_empty() && self.count > 0);
            if ui
                .add_enabled(
                    valid,
                    Button::new(if clear {
                        "取消上限"
                    } else {
                        "添加 / 更新"
                    }),
                )
                .on_hover_text("点击后保存，也可直接在下表修改上限。")
                .clicked()
            {
                set(caps, kind, &self.name, self.count);
                self.name.clear();
                self.find.clear();
                self.count = 0;
                touched = true;
            }
            if !names.is_empty() {
                field(ui, "limit-filter", &mut self.find, 114., "筛选资源");
            }
        });
        if names.is_empty() {
            return touched;
        }
        let needle = crate::limits::normalize(&self.find);
        let active = crate::limits::map(caps);
        let entries: Vec<_> = names
            .iter()
            .filter(|((kind, k), _)| {
                needle.is_empty() || kind.contains(&needle) || k.contains(&needle)
            })
            .collect();
        if entries.is_empty() {
            line(ui, "没有匹配的资源，请调整筛选条件。", 12.5, MUTED);
            return touched;
        }
        let width = ui.available_width() - 22.;
        let name_w = (width * 0.24).clamp(110., 256.);
        ui.horizontal(|ui| {
            for (w, t) in [(57., "类别"), (name_w, "资源名称"), (77., "同名上限")] {
                ui.add_sized(
                    [w, 20.],
                    Label::new(RichText::new(t).size(12.5).color(MUTED)),
                );
            }
            if report.is_some() {
                for (w, t) in [(102., "峰值 / 可用"), (108., "峰值日期")] {
                    ui.add_sized(
                        [w, 20.],
                        Label::new(RichText::new(t).size(12.5).color(MUTED)),
                    );
                }
                line(ui, "峰值占用工序", 12.5, MUTED);
            }
        });
        ScrollArea::vertical()
            .id_salt(("caps-list", &self.find))
            .max_height(height)
            .auto_shrink([false, true])
            .show_rows(ui, 26., entries.len(), |ui, range| {
                for i in range {
                    let (k, name) = entries[i];
                    let mut n = active.get(k).copied().unwrap_or_default();
                    ui.push_id(k, |ui| {
                        ui.horizontal(|ui| {
                            ui.add_sized([57., 24.], Label::new(&k.0));
                            ui.add_sized([name_w, 24.], Label::new(name).truncate())
                                .on_hover_text(name);
                            ui.allocate_ui_with_layout(
                                vec2(77., 24.),
                                Layout::left_to_right(Align::Center),
                                |ui| {
                                    if quantity(ui, &mut n) {
                                        set(caps, &k.0, name, n);
                                        touched = true;
                                    }
                                },
                            );
                            let Some(report) = report.filter(|_| !touched) else {
                                return;
                            };
                            let Some(peak) = report.peaks.get(k) else {
                                line(ui, "未匹配占用", 12.5, GOLD);
                                return;
                            };
                            let available = if n == 0 {
                                peak.limit
                            } else {
                                peak.limit.min(i64::from(n))
                            };
                            let text = format!("{} / {}", peak.count, available);
                            let color = if peak.count > available { RED } else { TEAL };
                            ui.add_sized([102., 24.], Label::new(RichText::new(text).color(color)));
                            ui.add_sized([108., 24.], Label::new(&peak.date));
                            ui.add(Label::new(&peak.ids).truncate())
                                .on_hover_text(&peak.ids);
                        });
                    });
                }
            });
        touched
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::json;
    #[test]
    fn normalized_limits_and_concurrent_peaks() {
        let mut caps = vec![];
        set(&mut caps, "机械", "塔吊 ＃A", 3);
        set(&mut caps, "机械", "塔吊#a", 1);
        set(&mut caps, "人员", "", 9);
        assert_eq!(caps.len(), 2);
        assert_eq!(limit(&caps, &key("机械", "塔吊 #A")), 1);
        set(&mut caps, "机械", "塔吊 ＃a", 0);
        assert_eq!(caps.len(), 1);
        let (p,_)=Plan::open(json!({
            "version":2,"name":"限额与交接","start":"2027-02-01",
            "resourceCaps":[{"kind":"人员","name":"","limit":9},{"kind":"机械","name":"塔吊#a","limit":1}],
            "tasks":[
                {"id":"A","name":"钢筋","duration":2,"resources":[
                    {"kind":"人员","name":"钢筋工","demand":6,"limit":6},
                    {"kind":"机械","name":"塔吊 ＃A","demand":2,"limit":2}]},
                {"id":"B","name":"拆模","duration":4,"predecessors":[{"id":"A"}],
                    "resources":[{"kind":"人员","name":"木工","demand":8,"limit":8}]},
                {"id":"C","name":"涂装","duration":2,
                    "resources":[{"kind":"人员","name":"油漆工","demand":4,"limit":4}]},
                {"id":"D","name":"节点","duration":0,
                    "resources":[{"kind":"人员","name":"不计","demand":100,"limit":100}]}
            ]}),true).unwrap();
        let report = Report::new(&p);
        assert_eq!(report.totals[1], (10, "2027-02-01".into()));
        assert_eq!(report.peaks[&key("机械", "塔吊＃a")].count, 2);
        assert_eq!(report.issues.len(), 2);
    }
}
