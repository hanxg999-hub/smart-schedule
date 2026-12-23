//! 用工作边界的增量积分构造进度曲线。工序按占用日均匀推进，里程碑不计入权重。
use crate::project::{numeric, text};
use serde_json::{Value as V, json};
use std::collections::{BTreeMap, HashMap};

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
    let tasks: Vec<_> = data["tasks"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|t| numeric(&t["duration"]).unwrap_or_default() > 0.)
        .collect();
    if raw {
        return cumulative(&tasks, basis, horizon);
    }
    let grouping = data["grouping"].as_str().unwrap_or("owner");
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
    let mut model = json!({"basis":basis,"label":label,"groups":menu,"scope":null,"series":[],"issues":[],"horizon":horizon,"unit":""});
    if tasks.is_empty() || horizon <= 0 {
        model["issues"] = json!(["需要至少一项具有工期的工作。"]);
        return model;
    }
    let all = data["allowAll"] == true;
    if data["view"] != "slope" {
        groups = vec![Group {
            key: String::new(),
            name: "全项目计划完成率".into(),
            tasks,
        }];
    } else if let Some(idx) = groups
        .iter()
        .position(|g| data["scope"] == g.key)
        .or_else(|| (!all && groups.len() > 8).then_some(0))
    {
        let g = groups.swap_remove(idx);
        model["scope"] = g.key.clone().into();
        groups = vec![g];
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
            "所选工作包含不同计量单位（{}），请按同单位筛选或选用其他权重。",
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
                    if all && !g.key.is_empty() {
                        line["key"] = g.key.clone().into()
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
