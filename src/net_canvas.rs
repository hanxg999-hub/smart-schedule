//! 时标和普通网络共用事件坐标。文字避让仅移动标注，不移动工序边界。
use super::{Frame, Graph, Range, s};
use crate::ink::*;
use eframe::egui::Color32;

// 使用与 fit 相同的字宽估算，为中文、长数字和窄屏留边。
fn measure(text: &str, size: f32) -> f32 {
    text.chars()
        .map(|ch| {
            if ch.is_ascii_whitespace() {
                0.32
            } else if ch.is_ascii() {
                0.61
            } else {
                1.03
            }
        })
        .sum::<f32>()
        * size
}

fn radius(n: usize) -> f32 {
    match n {
        0..=99 => 10.,
        100..=999 => 11.,
        _ => (4. + 3.2 * (n.ilog10() + 1) as f32).min(23.),
    }
}

fn event(c: &mut Ink<'_>, n: usize, x: f32, y: f32, col: Color32) {
    let r = radius(n);
    if n <= 999 {
        c.dot(x, y, r, WHITE, col);
    } else {
        c.rect(x - r, y - 10., r * 2., 20., 10., col);
        c.rect(x - r + 1.4, y - 8.6, r * 2. - 2.8, 17.2, 9., WHITE);
    }
    c.label(
        x,
        y,
        if n < 100 { 12. } else { 10. },
        0,
        INK,
        &n.to_string(),
    );
}

fn label(c: &mut Ink<'_>, text: &str, x: f32, y: f32, fs: f32, col: Color32, bg: Color32) {
    let w = measure(text, fs) + 5.;
    c.rect(x - w / 2., y - fs * 0.58, w, fs * 1.16, 2., bg);
    c.label(x, y, fs, 0, col, text);
}

impl Frame<'_> {
    // 短工作在左右空白较宽的一边补注。远离可视区域时不把标注移入视口。
    pub(super) fn side_note(
        &self,
        c: &mut Ink<'_>,
        span: (f32, f32),
        yc: f32,
        name: &str,
        detail: &str,
        col: Color32,
    ) {
        let (a, b) = span;
        if b < self.left || a > self.width {
            return;
        }
        let fs = 12.;
        let space_right = self.width - b - 16.;
        let space_left = a - self.left - 16.;
        let min = measure(detail, fs);
        let right =
            space_right >= (min + measure(name, fs) + 12.).min(255.) || space_right >= space_left;
        let available = (if right { space_right } else { space_left }).min(320.);
        if available < min {
            return;
        }
        let text = if !name.is_empty() && available > min + 45. {
            format!("{}   {detail}", fit(name, available - min - 15., fs))
        } else {
            detail.to_owned()
        };
        let half = measure(&text, fs) / 2.;
        let mid = if right { b + half + 9. } else { a - half - 9. };
        label(c, &text, mid, yc, fs, col, WHITE);
    }

    pub(super) fn bar_caption(&self, c: &mut Ink<'_>, i: usize, yc: f32, col: Color32) {
        let t = self.p.calc.times[i];
        let (a, b) = self.pair(i);
        let name = s(&self.p.row(i)["name"]);
        if t.es == t.ef {
            self.side_note(c, (a - 6., b + 6.), yc, name, "里程碑", col);
            return;
        }
        let left = a.max(self.left);
        let right = b.min(self.width);
        let w = right - left;
        let days = format!("{} 天", t.ef - t.es);
        let need = measure(&days, 12.);
        if w > need + 59. {
            let caption = format!("{}  ·  {days}", fit(name, w - need - 34., 12.));
            c.label((left + right) / 2., yc, 12., 0, WHITE, &caption)
        } else if w > need + 10. {
            c.label((left + right) / 2., yc, 12., 0, WHITE, &days);
            self.side_note(c, (a, b), yc, "", name, col)
        } else {
            self.side_note(c, (a, b), yc, name, &days, col)
        }
    }

    pub(super) fn network_body(&self, c: &mut Ink<'_>, g: &Graph, range: Range<usize>, y0: f32) {
        let rh = self.style.height;
        let bottom = y0 + range.len() as f32 * rh;
        let y = |pos: usize| y0 + (pos as isize - range.start as isize) as f32 * rh + rh * 0.5;
        let lane = |event: usize| self.order[g.lanes[event]];
        let focus = self
            .selected
            .filter(|&i| self.order.get(i).is_some_and(|&j| j != usize::MAX))
            .or(self.highlight);
        let focus_ends = focus.map(|i| g.ends[i]);
        let connected = |event| focus_ends.is_some_and(|(a, b)| event == a || event == b);
        // 虚工作走行间通道。与实工作共用事件的竖线在实箭线和标注下方。
        let mut labels: Vec<(f32, f32, f32, &str, Color32)> = Vec::new();
        for pos in range.clone() {
            let i = self.rows[pos];
            for &idx in &g.routes[i] {
                let (u, v, critical, ref name) = g.dummies[idx];
                let (from, to) = (lane(u), lane(v));
                if from == usize::MAX || to == usize::MAX || (from != pos && range.contains(&from))
                {
                    continue;
                }
                let (x1, x2) = (self.node(u), self.node(v));
                if x1.max(x2) < self.left - 15. || x1.min(x2) > self.width + 15. {
                    continue;
                }
                let (y1, y2) = (
                    y(from).clamp(y0 - 20., bottom + 20.),
                    y(to).clamp(y0 - 20., bottom + 20.),
                );
                let sign = if from <= to { 1. } else { -1. };
                let channel = y2 - sign * (rh * 0.5 - 1.);
                let hot = connected(u) || connected(v);
                let col = if critical {
                    RED
                } else if hot {
                    BLUE
                } else {
                    rgb(0x8da4b5)
                };
                let stroke = if hot { 1.8 } else { 1. };
                c.dash(x1, y1, x1, channel, stroke, col);
                c.dash(x1, channel, x2, channel, stroke, col);
                c.dash(x2, channel, x2, y2, stroke, col);
                if range.contains(&to) {
                    if (x1 - x2).abs() > 18. {
                        let dir = (x2 - x1).signum();
                        c.arrow(x2 - dir * 3., channel, dir, 0., col)
                    } else if from != to {
                        c.arrow(x2, y2 - sign * 11., 0., sign, col)
                    }
                    if !name.is_empty() && (x1 - x2).abs() > measure(name, 10.) + 25. && rh >= 42. {
                        let mid = (x1 + x2) / 2.;
                        let pad = measure(name, 10.) / 2. + 5.;
                        if mid - pad > self.left
                            && mid + pad < self.width
                            && channel > y0 + 6.
                            && channel < bottom - 6.
                            && !labels.iter().any(|&(x, y, w, _, _)| {
                                (y - channel).abs() < 12. && (mid - x).abs() < pad + w
                            })
                        {
                            labels.push((mid, channel, pad, name.as_str(), col))
                        }
                    }
                }
            }
            let (u, v) = g.ends[i];
            for n in [u, v] {
                let anchor = lane(n);
                if anchor != usize::MAX && anchor != pos {
                    let x = self.node(n);
                    let col = if self.p.calc.times[i].critical() {
                        RED
                    } else if connected(n) {
                        TEAL
                    } else {
                        rgb(0x7baaaa)
                    };
                    c.line(
                        x,
                        y(anchor).clamp(y0, bottom),
                        x,
                        y(pos),
                        if connected(n) { 2. } else { 1.1 },
                        col,
                    );
                }
            }
        }
        for (mid, channel, _, name, col) in labels {
            label(c, name, mid, channel, 10., col, WHITE);
        }
        // 只检查可见工作的直接邻接关系；筛选、聚焦、缩放均不改变工序和事件号。
        let before: std::collections::HashSet<_> = focus
            .into_iter()
            .flat_map(|i| {
                self.p.row(i)["predecessors"]
                    .as_array()
                    .into_iter()
                    .flatten()
            })
            .map(|r| s(&r["id"]))
            .collect();
        for pos in range.clone() {
            let i = self.rows[pos];
            let row = self.p.row(i);
            let (a, b) = self.pair(i);
            if b < self.left - 24. || a > self.width + 24. {
                continue;
            }
            let (u, v) = g.ends[i];
            let (ru, rv) = (radius(u), radius(v));
            let t = self.p.calc.times[i];
            let yc = y(pos);
            let tag = if before.contains(s(&row["id"])) {
                "紧前 · "
            } else if focus.is_some_and(|k| {
                row["predecessors"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .any(|r| r["id"] == self.p.row(k)["id"])
            }) {
                "紧后 · "
            } else {
                ""
            };
            let focused = focus == Some(i);
            let col = if t.critical() {
                RED
            } else if !tag.is_empty() {
                BLUE
            } else {
                TEAL
            };
            let weight = if focused {
                3.2
            } else if !tag.is_empty() {
                2.5
            } else {
                1.8
            };
            let name = format!("{tag}{}", s(&row["name"]));
            let days = if t.es == t.ef {
                "里程碑".to_owned()
            } else {
                format!("{} 天", t.ef - t.es)
            };
            if b - a < ru + rv + 10. {
                if t.es == t.ef {
                    c.diamond(a, yc, col)
                } else {
                    // 工期很短时仍画工作线。显示宽度不足不能把正工期工作改画成里程碑。
                    c.line(a, yc, b.max(a + 1.5), yc, weight + 1., col);
                    if b - a >= 9. {
                        c.dot(a, yc, 2., WHITE, col);
                        c.arrow(b, yc, 1., 0., col);
                    }
                }
                self.side_note(
                    c,
                    (a - 3., b + 3.),
                    yc,
                    &name,
                    &format!("{days}   {u}→{v}"),
                    col,
                );
                continue;
            }
            c.line(a + ru, yc, b - rv, yc, weight + 3., WHITE);
            c.line(a + ru, yc, b - rv, yc, weight, col);
            c.arrow(b - rv, yc, 1., 0., col);
            if t.es == t.ef {
                c.diamond((a + b) / 2., yc, col);
            }
            event(c, u, a, yc, col);
            event(c, v, b, yc, col);
            let (lo, hi) = (
                (a + ru + 4.).max(self.left + 5.),
                (b - rv - 5.).min(self.width - 5.),
            );
            let w = hi - lo;
            let fs = if rh <= 42. { 11. } else { 12. };
            if w >= measure(&days, fs).max(55.) {
                let mid = (lo + hi) * 0.5;
                let dy = if rh >= 42. {
                    (rh * 0.5 - 12.5).clamp(9., 14.)
                } else {
                    rh * 0.25
                };
                let bg = if self.selected == Some(i) {
                    SELECT
                } else {
                    WHITE
                };
                label(
                    c,
                    &fit(&name, w - 5., fs),
                    mid,
                    yc - dy,
                    fs,
                    if focused { NAVY } else { col },
                    bg,
                );
                label(c, &days, mid, yc + dy, fs, col, bg);
            } else {
                self.side_note(c, (a - ru, b + rv), yc, &name, &days, col);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        charts::{Style, View},
        json,
        plan::Plan,
    };

    #[test]
    fn network_neighbors_short_work_and_milestones() {
        let (p, _) = Plan::open(
            json!({"version":2,"name":"施工试排","start":"2027-01-01",
            "tasks":[
              {"id":"A","name":"测量放样","duration":1},
              {"id":"B","name":"主体施工","duration":900,"predecessors":[{"id":"A"}]},
              {"id":"C","name":"竣工移交","duration":0,"predecessors":[{"id":"B"}]}
            ]}),
            true,
        )
        .unwrap();
        let rows = [0, 1, 2];
        for (view, ranked) in [(View::Net, false), (View::Net, true), (View::Bars, false)] {
            let style = Style {
                view,
                ranked,
                ..Default::default()
            };
            let frame = Frame {
                p: &p,
                style: &style,
                width: 1230.,
                left: 475.,
                rows: &rows,
                order: &rows,
                net: (view == View::Net).then(|| p.graph().unwrap()),
                selected: Some(1),
                highlight: None,
                print: false,
            };
            let mut svg = String::new();
            frame.body(&mut Ink::Svg(&mut svg), 0..3, 0.);
            // 在时标图中首项小于一个像素，仍然是正工期工作，只有末项才是里程碑。
            assert_eq!(svg.matches("m-6 0 l6 -6 6 6 -6 6 Z").count(), 1);
            assert!(svg.contains("900 天") && svg.contains("里程碑"));
            if view == View::Net {
                assert!(svg.contains("紧前 · 测量放样") && svg.contains("紧后 · 竣工移交"));
            } else {
                assert!(svg.contains("主体施工  ·  900 天"));
            }
            roxmltree::Document::parse(&format!("<svg>{svg}</svg>")).unwrap();
        }
    }
}
