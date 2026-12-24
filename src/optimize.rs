//! 只调整试排时的暂列天数和程序建议的错峰。独立副本试算，校验通过才提交。
use crate::{
    Result,
    materials::Draft,
    plan::{Plan, day, s},
};
use std::collections::HashMap;
pub(crate) fn check(p: &Plan) -> Result<()> {
    let mut issues = Vec::new();
    if let Ok(due) = day(s(&p.data.head["deadline"]))
        && p.calc.finish > due
    {
        issues.push(format!("总工期晚 {} 天", (p.calc.finish - due).num_days()))
    }
    for (i, r) in p.data.rows.iter().enumerate() {
        let finish = p.calc.days[p.calc.times[i].end() as usize];
        if let Ok(date) = day(s(&r["source"]["deadline"]))
            && finish > date
        {
            issues.push(format!(
                "{} 要求 {date}，晚 {} 天",
                s(&r["id"]),
                (finish - date).num_days()
            ))
        }
        if let (Some(q), Some(rate)) = (r["quantity"].as_f64(), r["dailyCapacity"].as_f64())
            && rate > 0.
            && q > 0.
            && (q / rate).ceil() > p.data.durations[i] as f64
        {
            issues.push(format!(
                "{} 工期少于产能所需 {} 天",
                s(&r["id"]),
                (q / rate).ceil()
            ))
        }
    }
    if !issues.is_empty() {
        return Err(format!(
            "{}。请复核移交条件、资源或固定工期",
            issues[..issues.len().min(3)].join("，")
        )
        .into());
    }
    Ok(())
}
fn crews(d: &mut Draft, p: &Plan) -> Result<usize> {
    let mut workers = HashMap::<String, Vec<(i64, i64, usize)>>::new();
    for (i, r) in d
        .rows
        .iter()
        .enumerate()
        .filter(|(_, r)| r.include && !r.owner.trim().is_empty())
    {
        let t = p.calc.times[p.ids[&r.id]];
        if t.ef > t.es {
            workers
                .entry(r.owner.trim().to_owned())
                .or_default()
                .push((t.es, t.ef, i))
        }
    }
    let mut n = 0;
    for list in workers.values_mut() {
        list.sort_unstable();
        for pair in list.windows(2) {
            let (_, finish, a) = pair[0];
            let (begin, _, b) = pair[1];
            let earlier = d.rows[a].id.clone();
            let later = &mut d.rows[b];
            if begin >= finish || later.manual || !later.link.is_empty() {
                continue;
            }
            if crate::plan::relations(&later.pre)?
                .as_array()
                .unwrap()
                .iter()
                .any(|v| s(&v["id"]) == earlier)
            {
                continue;
            }
            if !later.pre.is_empty() {
                later.pre.push(',')
            }
            later.pre.push_str(&earlier);
            later.logic.push_str("，同班组顺延");
            n += 1
        }
    }
    Ok(n)
}
fn attempt(d: &mut Draft) -> Result<(usize, usize)> {
    let temp = d
        .rows
        .iter()
        .filter(|r| r.include && r.basis.starts_with("暂列"))
        .count();
    let due = d.deadline()?;
    let fit = |d: &mut Draft| -> Result<()> {
        if temp > 0 && !due.is_empty() {
            d.fit_pending()?
        }
        Ok(())
    };
    let resources = !d.resources.is_empty() || !d.caps.is_empty();
    if resources {
        crate::resources::clear_order(d);
    }
    fit(d)?;
    let mut p = Plan::open(d.project()?, true)?.0;
    check(&p)?;
    let mut count = 0;
    if resources {
        for _ in 0..4 {
            let n = crate::leveling::arrange(d, &p)?;
            if n == 0 {
                break;
            }
            count += n;
            fit(d)?;
            p = Plan::open(d.project()?, true)?.0;
            check(&p)?;
            if crate::leveling::warnings(&p).is_empty() {
                break;
            }
        }
        if let Some(issue) = crate::leveling::warnings(&p).first() {
            return Err(issue.clone().into());
        }
    } else if d
        .rows
        .iter()
        .any(|r| r.include && !r.owner.trim().is_empty())
    {
        for _ in 0..3 {
            let n = crews(d, &p)?;
            if n == 0 {
                break;
            }
            count += n;
            fit(d)?;
            p = Plan::open(d.project()?, true)?.0;
            check(&p)?;
        }
        let mut used = HashMap::<&str, Vec<(i64, i64, &str)>>::new();
        for r in d
            .rows
            .iter()
            .filter(|r| r.include && !r.owner.trim().is_empty())
        {
            let t = p.calc.times[p.ids[&r.id]];
            if t.ef > t.es {
                used.entry(r.owner.trim())
                    .or_default()
                    .push((t.es, t.ef, &r.id))
            }
        }
        for (owner, list) in used.iter_mut() {
            list.sort_unstable();
            if let Some(pair) = list.windows(2).find(|a| a[0].1 > a[1].0) {
                return Err(format!(
                    "{owner} 的 {}、{} 占用重叠，请核对班组或明示关系",
                    pair[0].2, pair[1].2
                )
                .into());
            }
        }
    }
    Ok((if d.deadline()?.is_empty() { 0 } else { temp }, count))
}
pub fn run(d: &mut Draft) -> Result<()> {
    let mut trial = d.clone();
    let mut removed = 0;
    let (temp, n) = match attempt(&mut trial) {
        Ok(result) => result,
        Err(first) => {
            trial = d.clone();
            if d.interfaces && d.mode == 2 {
                removed = crate::flow::relax(&mut trial)
            }
            if removed == 0 {
                return Err(first);
            }
            attempt(&mut trial)?
        }
    };
    let changed = trial
        .rows
        .iter()
        .zip(&d.rows)
        .filter(|(a, b)| a.days != b.days)
        .count();
    let mut msg = format!("已校核工期与移交，试配 {temp} 项，调整 {changed} 项天数");
    if removed > 0 {
        msg.push_str(&format!("，取消 {removed} 处建议错峰，须增配资源复核"))
    }
    if n > 0 {
        msg.push_str(&if trial.resources.is_empty() {
            format!("，同班组顺延 {n} 处")
        } else {
            format!("，资源错峰 {n} 处")
        })
    }
    if !trial.resources.is_empty() {
        let computed = trial
            .rows
            .iter()
            .filter(|r| r.include && r.assignment.generated && r.by_rate)
            .count();
        msg.push_str(&format!("，工效换算 {computed} 项"))
    }
    msg.push_str("。暂列工效及关联范围待核。");
    trial.optimization = msg.clone();
    trial.notice = msg;
    *d = trial;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::materials::Row;
    #[test]
    fn crew_move_only_if_feasible() {
        let mut d = Draft {
            title: "班组".into(),
            start: "2027-01-01".into(),
            due: "2027-01-05".into(),
            ..Default::default()
        };
        for i in 0..2 {
            let mut r = Row::empty(i);
            r.name = format!("分段{i}");
            r.days = "3".into();
            r.set_days();
            r.owner = "同一班组".into();
            d.rows.push(r)
        }
        assert!(run(&mut d).is_err());
        assert!(d.rows[1].pre.is_empty());
        d.due = "2027-01-07".into();
        run(&mut d).unwrap();
        assert_eq!(d.rows[1].pre, "A001");
        assert_eq!(d.preview().unwrap().1.calc.duration, 6);
        d.rows[1].pre.clear();
        d.rows[1].manual = true;
        assert!(run(&mut d).is_err());
        assert!(d.rows[1].pre.is_empty())
    }

    #[test]
    fn relieve_only_suggested_rotation_when_fixed_days_do_not_fit() {
        let mut d = Draft {
            title: "工作面复核".into(),
            start: "2027-04-01".into(),
            due: "2027-04-08".into(),
            mode: 2,
            interfaces: true,
            organized: true,
            ..Default::default()
        };
        for i in 0..3 {
            let mut r = Row::empty(i);
            r.name = format!("区段{i}");
            r.boq.push(crate::json!({"file":"明细"}));
            r.days = if i == 0 { "2" } else { "6" }.into();
            r.set_days();
            d.rows.push(r)
        }
        d.rows[1].manual = true;
        d.rows[1].pre = "A001".into();
        d.rows[2].pre = "A001,A002".into();
        d.rows[2].soft_pre = Some("A001".into());
        let before = d.preview().unwrap().1;
        assert_eq!(before.calc.duration, 14);
        run(&mut d).unwrap();
        assert_eq!(d.preview().unwrap().1.calc.duration, 8);
        assert_eq!(d.rows[1].pre, "A001");
        assert_eq!(d.rows[2].pre, "A001");
        assert_eq!(d.rows[2].days, "6");
        assert!(d.optimization.contains("取消 1"));
        d.due = "2027-04-07".into();
        assert!(run(&mut d).is_err());
        assert_eq!(d.rows[1].pre, "A001");
        assert_eq!(d.rows[2].days, "6");
    }
}
