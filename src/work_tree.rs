//! 树形工作清单只生成可见行。汇总基于完整子树，筛选和折叠不写入实际工程。
use super::*;
use crate::mobilization::parts;
use std::collections::{BTreeMap, HashSet};
type Path = (String, Option<String>);
#[derive(Default)]
pub struct WorkTree {
    opened: HashSet<Path>,
    dirty: bool,
    counts: (usize, usize, usize),
}
impl WorkTree {
    pub fn clear(&mut self) {
        self.opened.clear();
        self.dirty = true;
    }
    pub fn open_all(&mut self, p: &Plan) {
        self.clear();
        for row in &p.data.rows {
            let (a, b) = parts(row);
            self.opened.insert((a.into(), None));
            if !b.is_empty() {
                self.opened.insert((a.into(), Some(b.into())));
            }
        }
    }
    pub fn open_areas(&mut self, p: &Plan) {
        self.clear();
        for row in &p.data.rows {
            self.opened.insert((parts(row).0.to_owned(), None));
        }
    }
    pub fn counts(&self) -> (usize, usize, usize) {
        self.counts
    }
    fn toggle(&mut self, key: Path) {
        if !self.opened.remove(&key) {
            self.opened.insert(key);
        }
        self.dirty = true;
    }
}
impl Zone {
    fn collect(p: &Plan, rows: &[usize], elapsed: i64) -> Self {
        let mut z = Self {
            start: i64::MAX,
            ..Default::default()
        };
        for &i in rows {
            let t = p.calc.times[i];
            let d = t.ef - t.es;
            z.count += 1;
            z.critical += usize::from(t.critical());
            z.start = z.start.min(t.es);
            z.end = z.end.max(t.end());
            z.finish = z.finish.max(t.ef);
            z.weight += d;
            z.plan += (elapsed - t.es).clamp(0, d) as f64 * 100.;
            z.actual += numeric(&p.row(i)["progress"]).unwrap_or_default() * d as f64;
            let base = &p.row(i)["baseline"];
            if let (Some(a), Some(b)) = (date(s(&base["start"])), date(s(&base["finish"])))
                && b >= a
            {
                z.baseline = Some(z.baseline.map_or((a, b), |(x, y)| (x.min(a), y.max(b))));
            }
        }
        if z.weight > 0 {
            z.plan /= z.weight as f64;
            z.actual /= z.weight as f64;
        }
        z
    }
}
impl ZoneOverview {
    // 桌面验收优先定位可单独折叠的施工单体，旧工程仍核对第一个分区。
    pub fn inspect_branch(&self) -> usize {
        self.rows
            .iter()
            .position(|z| z.level == 1 && z.path.is_some())
            .unwrap_or(0)
    }

    pub fn tree_rows(&mut self, p: &Plan, matched: &[usize], state: &mut WorkTree) {
        let today = Local::now().date_naive();
        if self.as_of == Some(today) && self.tree_mode && !state.dirty {
            return;
        }
        let elapsed = p.calc.days.partition_point(|day| *day <= today) as i64;
        let mut areas = BTreeMap::<&str, Vec<usize>>::new();
        let mut show = vec![false; p.len()];
        for &i in matched {
            show[i] = true;
        }
        for i in 0..p.len() {
            areas.entry(parts(p.row(i)).0).or_default().push(i);
        }
        let mut areas: Vec<_> = areas.into_iter().collect();
        let start = |items: &[usize]| items.iter().map(|&i| (p.calc.times[i].es, i)).min();
        areas.sort_by_key(|(_, rows)| start(rows));
        self.rows.clear();
        self.tasks = 0;
        self.network = None;
        self.tree_mode = true;
        self.as_of = Some(today);
        let mut opened = 0;
        let mut leaves = 0;
        for (area, items) in areas {
            if !items.iter().any(|&i| show[i]) {
                continue;
            }
            self.tasks += items.len();
            let key = (area.into(), None);
            let mut parent = Zone::collect(p, &items, elapsed);
            parent.name = area.into();
            parent.expanded = state.opened.contains(&key);
            parent.path = Some(key);
            let expanded = parent.expanded;
            parent.layered = items.iter().any(|&i| {
                !parts(p.row(i)).1.is_empty() || p.row(i)["source"]["siteArea"].is_string()
            });
            self.rows.push(parent);
            if !expanded {
                continue;
            }
            opened += 1;
            let mut buildings = BTreeMap::<&str, Vec<usize>>::new();
            for i in items {
                buildings.entry(parts(p.row(i)).1).or_default().push(i);
            }
            let mut buildings: Vec<_> = buildings.into_iter().collect();
            buildings.sort_by_key(|(_, rows)| start(rows));
            for (building, ids) in buildings {
                if !ids.iter().any(|&i| show[i]) {
                    continue;
                }
                if !building.is_empty() {
                    let key = (area.into(), Some(building.into()));
                    let mut sub = Zone::collect(p, &ids, elapsed);
                    sub.level = 1;
                    sub.name = building.into();
                    sub.layered = true;
                    sub.expanded = state.opened.contains(&key);
                    sub.path = Some(key);
                    let expanded = sub.expanded;
                    self.rows.push(sub);
                    if !expanded {
                        continue;
                    }
                    opened += 1;
                }
                for i in ids.into_iter().filter(|&i| show[i]) {
                    let mut leaf = Zone::collect(p, &[i], elapsed);
                    leaf.level = if building.is_empty() { 1 } else { 2 };
                    leaf.task = Some(i);
                    leaf.name = s(&p.row(i)["name"]).into();
                    self.rows.push(leaf);
                    leaves += 1;
                }
            }
        }
        state.counts = (self.rows.len(), opened, leaves);
        state.dirty = false;
        if self.focus.is_some_and(|j| j >= self.rows.len()) {
            self.focus = None;
        }
    }
}
impl App {
    pub fn open_tree_row(&mut self, index: usize, toggle: bool) {
        let Some(z) = self.zones.rows.get(index) else {
            return;
        };
        if let Some(i) = z.task {
            self.zones.focus = Some(index);
            self.task = crate::forms::Task::new(&self.plan, Some(i), false);
            self.modal = crate::editor::Popup::Editor;
        } else if let Some(path) = z.path.clone()
            && (toggle || z.layered)
        {
            self.tree.toggle(path);
            self.zones.focus = Some(index);
        } else {
            self.open_zone(z.name.clone());
        }
        self.ctx.request_repaint();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::json;
    #[test]
    fn independent_parents_keep_summary_and_filtered_leaves() {
        let (p,_)=Plan::open(json!({"name":"层级","start":"2027-01-01","tasks":[
            {"id":"1","group":"甲区","name":"开挖","duration":3,"source":{"siteArea":"甲区","siteBuilding":"主楼"}},
            {"id":"2","group":"甲区","name":"浇筑","duration":2,"source":{"siteArea":"甲区","siteBuilding":"主楼"},"predecessors":[{"id":"1"}]},
            {"id":"3","group":"甲区","name":"回填","duration":2,"source":{"siteArea":"甲区","siteBuilding":"副楼"}},
            {"id":"4","group":"乙区","name":"回填","duration":1,"source":{"siteArea":"乙区","siteBuilding":"主楼"}}
        ]}),true).unwrap();
        let before = p.data.raw();
        let mut tree = WorkTree::default();
        let mut view = ZoneOverview::default();
        let all = [0, 1, 2, 3];
        view.tree_rows(&p, &all, &mut tree);
        assert_eq!(tree.counts(), (2, 0, 0));
        assert_eq!(view.rows[0].duration(), 5);
        tree.open_all(&p);
        view.tree_rows(&p, &all, &mut tree);
        assert_eq!(tree.counts(), (9, 5, 4));
        tree.toggle(("甲区".into(), Some("主楼".into())));
        view.tree_rows(&p, &all, &mut tree);
        assert_eq!(tree.counts(), (7, 4, 2));
        assert_eq!(view.rows[1].duration(), 5);
        tree.toggle(("甲区".into(), None));
        view.tree_rows(&p, &all, &mut tree);
        assert_eq!(tree.counts(), (4, 2, 1));
        tree.open_all(&p);
        view.tree_rows(&p, &[1], &mut tree);
        assert_eq!(tree.counts(), (3, 2, 1));
        assert_eq!(view.rows[0].duration(), 5);
        assert_eq!(view.rows[2].task, Some(1));
        tree.open_areas(&p);
        view.tree_rows(&p, &all, &mut tree);
        assert_eq!(tree.counts(), (5, 2, 0));
        tree.toggle(("乙区".into(), Some("主楼".into())));
        view.tree_rows(&p, &all, &mut tree);
        assert_eq!(tree.counts(), (6, 3, 1));
        assert_eq!(view.rows[5].task, Some(3));
        tree.toggle(("乙区".into(), None));
        view.tree_rows(&p, &all, &mut tree);
        assert_eq!(tree.counts(), (4, 1, 0));
        tree.toggle(("乙区".into(), None));
        view.tree_rows(&p, &all, &mut tree);
        assert_eq!(tree.counts(), (6, 3, 1));
        assert_eq!(before, p.data.raw());
    }
}

#[test]
fn manual_site_roundtrip_keeps_independent_group_and_work() {
    use crate::{forms::Task, json};
    let (p,_) = Plan::open(json!({"name":"工作分级","start":"2027-02-16","tasks":[{"id":"1","name":"基础","group":"结构组","duration":3}]}),true).unwrap();
    let mut t = Task::new(&p, Some(0), false);
    t.area = "东区".into();
    t.building = "主楼".into();
    let q = Plan::open(t.apply(&p).unwrap().raw(), true).unwrap().0;
    assert_eq!(parts(q.row(0)), ("东区", "主楼"));
    assert_eq!(q.row(0)["group"], "结构组");
    let mut add = Task::new(&q, None, true);
    add.name = "试桩".into();
    add.area = "西区".into();
    add.building = "主楼".into();
    let added = Plan::open(add.apply(&q).unwrap().raw(), true).unwrap().0;
    assert_eq!(added.row(1)["group"], "西区 / 主楼");
    let mut t = Task::new(&added, Some(1), false);
    t.area.clear();
    t.building.clear();
    let restored = Plan::open(t.apply(&added).unwrap().raw(), true).unwrap().0;
    assert_eq!(parts(restored.row(1)), ("", ""));
    assert_eq!(restored.row(0)["duration"], 3);
    assert_eq!(fit_work("码头土建 · 桩基 · 试桩", 88., 14.), "试桩");
}
