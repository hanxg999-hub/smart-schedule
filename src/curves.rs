//! 用工作边界的增量积分构造进度曲线。工序按占用日均匀推进，里程碑不计入权重。
use crate::project::{numeric, text};
use serde_json::{Value as V, json};
use std::{
    cmp::Reverse,
    collections::{BTreeMap, HashMap, HashSet},
};

// 只在斜率图按工序显示时筛选。先按关键性和工期排序，再优先覆盖不同的
// 上级任务、分区或 WBS 父项。最后还原计划表行序，不合并同名工作。
fn main_tasks(tasks: &mut Vec<&V>, limit: usize) {
    if limit == 0 || limit >= tasks.len() {
        return;
    }
    let mut ranked: Vec<_> = tasks.iter().copied().enumerate().collect();
    ranked.sort_by_key(|&(_, t)| {
        (
            t["critical"] != true,
            Reverse(t["duration"].as_i64().unwrap_or(0)),
        )
    });
    // 同工期的关键工作跨越截取位置时，从这一档等距选取，避免串行计划只显示开头。
    let cutoff = ranked[limit - 1].1;
    if ranked[limit].1["critical"] == true && ranked[limit].1["duration"] == cutoff["duration"] {
        let tied = |t: &V| t["critical"] == true && t["duration"] == cutoff["duration"];
        let start = ranked[..limit].partition_point(|&(_, t)| !tied(t));
        let end = limit + ranked[limit..].partition_point(|&(_, t)| tied(t));
        let slots = limit - start;
        for j in 0..slots {
            let pick = start + j * (end - start - 1) / slots.saturating_sub(1).max(1);
            ranked[start + j] = ranked[pick];
        }
    }
    let mut packages = HashSet::new();
    let mut names = HashSet::new();
    let mut chosen = Vec::with_capacity(limit);
    let mut rest = Vec::new();
    let mut repeated = Vec::new();
    for (i, t) in ranked {
        let critical = t["critical"] == true;
        if !names.insert(t["name"].as_str().unwrap_or_default().trim()) && !critical {
            repeated.push(i);
            continue;
        }
        let parent = |k: &str| {
            t.get(k)
                .and_then(V::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())
        };
        let package = parent("parentId")
            .map(|v| (0, v))
            .or_else(|| parent("group").map(|v| (1, v)))
            .or_else(|| parent("wbs")?.rsplit_once('.').map(|(v, _)| (2, v)));
        let first = packages.insert(package);
        if critical || first {
            chosen.push(i);
            if chosen.len() == limit {
                break;
            }
        } else {
            rest.push(i);
        }
    }
    chosen.extend(rest.into_iter().chain(repeated).take(limit - chosen.len()));
    chosen.sort_unstable();
    *tasks = chosen.into_iter().map(|i| tasks[i]).collect();
}

fn weight(t: &V, basis: &str) -> Option<f64> {
    match basis {
        "equal" => Some(1.),
        "quantity" => numeric(&t["quantity"]),
        "weight" => numeric(&t["curveWeight"]),
        "amount" => numeric(&t["contractAmount"]),
        _ => numeric(&t["duration"]),
    }
}
fn cumulative(tasks: &[&V], basis: &str, horizon: i64) -> V {
    let mut slopes = BTreeMap::from([(0, 0.), (horizon, 0.)]);
    let mut total = 0.;
    for t in tasks {
        let w = weight(t, basis).unwrap_or_default();
        let d = numeric(&t["duration"]).unwrap_or_default();
        if d <= 0. {
            continue;
        }
        let rate = w / d;
        *slopes.entry(t["es"].as_i64().unwrap_or(0)).or_default() += rate;
        *slopes.entry(t["ef"].as_i64().unwrap_or(0)).or_default() -= rate;
        total += w;
    }
    let mut rate = 0.;
    let mut amount = 0.;
    let mut previous = 0;
    let points: Vec<_> = slopes
        .into_iter()
        .map(|(day, delta)| {
            amount += rate * (day - previous) as f64;
            let percent = if day == horizon {
                100.
            } else if total > 0. {
                (100. * amount / total).clamp(0., 100.)
            } else {
                0.
            };
            rate += delta;
            previous = day;
            json!({"day":day,"percent":percent})
        })
        .collect();
    json!({"totalWeight":total,"points":points})
}
#[derive(Default)]
struct Group<'a> {
    key: String,
    name: String,
    tasks: Vec<&'a V>,
}
pub fn compute(data: &V, raw: bool) -> V {
    let basis = data["basis"].as_str().unwrap_or("duration");
    let (basis, label) = match basis {
        "amount" => (basis, "合同金额（元）"),
        "equal" => (basis, "工作等权"),
        "quantity" => (basis, "同单位工程量"),
        "weight" => (basis, "核定权重"),
        _ => ("duration", "工期加权"),
    };
    let horizon = data["horizon"].as_i64().unwrap_or(0);
    let mut tasks: Vec<_> = data["tasks"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|t| numeric(&t["duration"]).unwrap_or_default() > 0.)
        .collect();
    if raw {
        return cumulative(&tasks, basis, horizon);
    }
    let slope = data["view"] == "slope";
    let grouping = data["grouping"].as_str().unwrap_or("task");
    if slope
        && grouping == "task"
        && let Some(limit) = data["taskCount"].as_u64().filter(|&n| n > 0)
    {
        main_tasks(&mut tasks, limit as usize);
    }
    let mut indices = HashMap::new();
    let mut groups: Vec<Group> = vec![];
    for &t in &tasks {
        let name = match grouping {
            "task" => format!("{} {}", text(&t["wbs"]), text(&t["name"])),
            "group" => t["group"]
                .as_str()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .unwrap_or("未分区")
                .to_owned(),
            _ => t["owner"]
                .as_str()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .unwrap_or("未分配班组")
                .to_owned(),
        };
        let key = if grouping == "task" {
            text(&t["id"])
        } else {
            name.clone()
        };
        let idx = *indices.entry(key.clone()).or_insert_with(|| {
            groups.push(Group {
                key,
                name,
                ..Default::default()
            });
            groups.len() - 1
        });
        groups[idx].tasks.push(t);
    }
    let menu: Vec<_> = groups
        .iter()
        .map(|g| json!({"key":g.key,"name":g.name}))
        .collect();
    let mut model = json!({"basis":basis,"label":label,"groups":menu,"series":[],"issues":[],"horizon":horizon,"unit":""});
    if tasks.is_empty() || horizon <= 0 {
        model["issues"] = json!(["需要至少一项具有工期的工作。"]);
        return model;
    }
    if !slope {
        groups = vec![Group {
            key: String::new(),
            name: "全项目计划完成率".into(),
            tasks,
        }];
    }
    let mut missing = vec![];
    let mut units = vec![];
    for g in &groups {
        let mut sum = 0.;
        for &t in &g.tasks {
            let unit = t["unit"].as_str().unwrap_or("").trim();
            let w = weight(t, basis).unwrap_or_default();
            if w <= 0. || (basis == "quantity" && unit.is_empty()) {
                missing.push(text(&t["name"]))
            }
            if basis == "quantity" && !unit.is_empty() && !units.contains(&unit) {
                units.push(unit)
            }
            sum += w;
        }
        if !sum.is_finite() || !(sum * 100.).is_finite() {
            model["issues"] = json!(["权重合计超出范围，请核对数据。"]);
            return model;
        }
    }
    let mut issues = vec![];
    if !missing.is_empty() {
        let what = if basis == "quantity" {
            "正工程量和单位".to_owned()
        } else {
            format!("{label}的正值")
        };
        issues.push(format!(
            "请在任务编辑中补全{what}，共 {} 项：{}{}。",
            missing.len(),
            missing[..missing.len().min(6)].join("、"),
            if missing.len() > 6 { "等" } else { "" }
        ));
    }
    if units.len() > 1 {
        issues.push(format!(
            "所选工作包含不同计量单位（{}），请核对单位或选用其他权重。",
            units[..units.len().min(6)].join("、")
        ))
    } else if units.len() == 1 {
        model["unit"] = units[0].into()
    }
    if issues.is_empty() {
        model["series"] = V::Array(
            groups
                .iter()
                .map(|g| {
                    let mut line = cumulative(&g.tasks, basis, horizon);
                    line["name"] = g.name.clone().into();
                    if slope {
                        line["key"] = g.key.clone().into();
                        line["taskCount"] = g.tasks.len().into();
                        if grouping == "task" {
                            let t = g.tasks[0];
                            line["duration"] = t["duration"].clone();
                            line["critical"] = (t["critical"] == true).into();
                        }
                    }
                    line
                })
                .collect(),
        )
    } else {
        model["issues"] = issues.into()
    }
    model
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn slope_equal_critical_tasks_cover_the_plan() {
        let rows: Vec<_> = (1..=100)
            .map(|i| json!({"id":i,"name":"节段","duration":1,"critical":true}))
            .collect();
        let mut tasks = rows.iter().collect();
        main_tasks(&mut tasks, 4);
        assert_eq!(
            tasks
                .iter()
                .map(|t| t["id"].as_i64().unwrap())
                .collect::<Vec<_>>(),
            [1, 34, 67, 100]
        );
    }
    #[test]
    fn slope_groups_do_not_restore_old_single_scope() {
        let tasks: Vec<_> = (1..=15).map(|i| json!({
            "id":i, "name":format!("工序{i}"), "group":format!("区{i}"), "owner":format!("队{i}"),
            "wbs":i, "duration":1, "es":i-1, "ef":i
        })).collect();
        for group in ["task", "owner", "group"] {
            let m = compute(
                &json!({"tasks":tasks, "horizon":15, "view":"slope",
                "grouping":group, "scope":"1"}),
                false,
            );
            let lines = m["series"].as_array().unwrap();
            assert_eq!(lines.len(), 15);
            assert!(
                lines
                    .iter()
                    .all(|l| l["points"].as_array().unwrap().last().unwrap()["percent"] == 100.0)
            );
        }
    }
    #[test]
    fn slope_ranks_then_restores_plan_order() {
        let mut data = json!({"view":"slope","horizon":30,"tasks":[
            {"id":"a","name":"面层","group":"一区","duration":10,"es":0,"ef":10},
            {"id":"b","name":"开挖","group":"二区","duration":15,"es":0,"ef":15},
            {"id":"c","name":"开挖","group":"三区","duration":12,"es":0,"ef":12},
            {"id":"d","name":"垫层","group":"二区","duration":14,"es":0,"ef":14},
            {"id":"e","name":"关键工作","group":"四区","duration":2,"es":28,"ef":30,"critical":true},
            {"id":"f","name":"里程碑","duration":0,"es":30,"ef":30,"critical":true}
        ]});
        for (n, keys) in [
            (1, "e"),
            (2, "be"),
            (3, "abe"),
            (4, "abde"),
            (5, "abcde"),
            (100, "abcde"),
        ] {
            data["taskCount"] = n.into();
            let m = compute(&data, false);
            assert_eq!(
                m["series"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .map(|l| text(&l["key"]))
                    .collect::<String>(),
                keys
            );
        }
        data["view"] = "curve".into();
        data["taskCount"] = 1.into();
        let m = compute(&data, false);
        assert_eq!(m["series"][0]["totalWeight"], 53.0);
    }
    #[test]
    fn slope_checks_only_selected_weights_and_requires_work() {
        let mut data = json!({"view":"slope", "basis":"amount", "taskCount":1, "horizon":5, "tasks":[
            {"id":1,"name":"施工","duration":5,"es":0,"ef":5,"contractAmount":50},
            {"id":2,"name":"准备","duration":2,"es":0,"ef":2}
        ]});
        assert_eq!(compute(&data, false)["series"][0]["totalWeight"], 50.0);
        data["taskCount"] = 2.into();
        assert!(
            compute(&data, false)["issues"][0]
                .as_str()
                .unwrap()
                .contains("准备")
        );
        data["tasks"] = json!([{"id":1,"duration":0}]);
        assert!(compute(&data, false)["issues"][0].is_string());
    }
    #[test]
    fn curve_integral() {
        let m = compute(
            &json!({"basis":"duration","horizon":6,"tasks":[{"es":0,"ef":4,"duration":4},{"es":2,"ef":6,"duration":4}]}),
            false,
        );
        let points = m["series"][0]["points"].as_array().unwrap();
        assert_eq!(
            points
                .iter()
                .map(|p| p["percent"].as_f64().unwrap())
                .collect::<Vec<_>>(),
            [0., 25., 75., 100.]
        )
    }
}
