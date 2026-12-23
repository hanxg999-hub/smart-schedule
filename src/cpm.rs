//! 统一工作日历。工序按 [ES, EF) 占用工作日，零工期在边界发生。
use crate::project::{LIMIT, date, normalize};
use chrono::{Datelike, NaiveDate};
use serde_json::{Value as V, json};
use std::collections::{HashMap, HashSet};

#[derive(Clone)]
pub struct Calendar {
    weekends: bool,
    holidays: HashSet<NaiveDate>,
    days: Vec<NaiveDate>,
}
impl Calendar {
    pub fn new(cal: &V, start: NaiveDate) -> Result<Self, String> {
        let mut c = Self {
            weekends: cal["weekends"].as_bool().ok_or("工作日历无效")?,
            holidays: cal["holidays"]
                .as_array()
                .ok_or("节假日数组无效")?
                .iter()
                .map(|x| x.as_str().and_then(date).ok_or("非工作日无效"))
                .collect::<Result<_, _>>()?,
            days: vec![],
        };
        c.days.push(c.next_work(start)?);
        Ok(c)
    }
    pub fn works(&self, day: NaiveDate) -> bool {
        (!self.weekends || day.weekday().number_from_monday() <= 5)
            && (self.holidays.is_empty() || !self.holidays.contains(&day))
    }
    fn next_work(&self, mut day: NaiveDate) -> Result<NaiveDate, String> {
        for _ in 0..=LIMIT {
            if day.year() > 9999 {
                return Err("排程日期超出 9999 年。".into());
            }
            if self.works(day) {
                return Ok(day);
            }
            day = day.succ_opt().ok_or("日期溢出")?;
        }
        Err("连续非工作日超出支持范围。".into())
    }
    fn extend(&mut self) -> Result<(), String> {
        if self.days.len() > LIMIT as usize {
            return Err(format!("排程超过支持范围（{LIMIT} 个工作日）。"));
        }
        let next = self.days.last().unwrap().succ_opt().ok_or("日期溢出")?;
        self.days.push(self.next_work(next)?);
        Ok(())
    }
    fn offset(&mut self, d: NaiveDate) -> Result<i64, String> {
        while self.days.last().unwrap() < &d {
            self.extend()?
        }
        Ok(self.days.partition_point(|day| *day < d) as i64)
    }
    fn day(&mut self, i: i64) -> Result<NaiveDate, String> {
        while self.days.len() <= i as usize {
            self.extend()?
        }
        Ok(self.days[i as usize])
    }
}

// 工序逻辑编译一次。时距随四种关系端点换算，改变工期时只重跑两次线性扫描。
use std::borrow::Borrow;
#[derive(Clone, Copy)]
struct Link {
    target: usize,
    lag: i64,
    from_end: bool,
    to_end: bool,
}
pub struct Topology {
    order: Vec<usize>,
    offsets: Vec<usize>,
    links: Vec<Link>,
    lower: Vec<i64>,
    calendar: Calendar,
    pub start: NaiveDate,
}
#[derive(Default, Clone, Copy, Debug)]
pub struct Time {
    pub es: i64,
    pub ef: i64,
    pub ls: i64,
    pub free: i64,
}
impl Time {
    pub fn critical(self) -> bool {
        self.es == self.ls
    }
    pub fn end(self) -> i64 {
        (self.ef - 1).max(self.es)
    }
}
pub struct Schedule {
    pub times: Vec<Time>,
    pub days: Vec<NaiveDate>,
    pub duration: i64,
    pub finish: NaiveDate,
    pub critical: usize,
    pub warnings: Vec<String>,
}
impl Schedule {
    pub fn write(&self, i: usize, t: &mut V) {
        let z = self.times[i];
        t["es"] = z.es.into();
        t["ef"] = z.ef.into();
        t["ls"] = z.ls.into();
        t["lf"] = (z.ls + z.ef - z.es).into();
        t["freeFloat"] = z.free.into();
        t["totalFloat"] = (z.ls - z.es).into();
        t["critical"] = z.critical().into();
        t["start"] = self.days[z.es as usize].to_string().into();
        t["finish"] = self.days[z.end() as usize].to_string().into();
    }
}
impl Topology {
    pub fn build<T: Borrow<V>>(p: &V, tasks: &[T]) -> Result<Self, String> {
        let start = p["start"].as_str().and_then(date).ok_or("工程起点无效")?;
        let mut calendar = Calendar::new(&p["calendar"], start)?;
        let n = tasks.len();
        let mut lower = Vec::with_capacity(n);
        let mut ids = HashMap::with_capacity(n);
        let mut degree = Vec::with_capacity(n);
        for (i, t) in tasks.iter().enumerate() {
            let t = t.borrow();
            let id = t["id"].as_str().ok_or("编号无效")?;
            if id.trim().is_empty() || ids.insert(id, i).is_some() {
                return Err(format!("工序编号为空或重复 {id}"));
            }
            lower.push(
                match t["constraintStart"].as_str().filter(|s| !s.is_empty()) {
                    Some(s) => calendar.offset(date(s).ok_or("最早开工日期无效")?)?,
                    None => 0,
                },
            );
            degree.push(t["predecessors"].as_array().ok_or("紧前关系无效")?.len());
        }
        // 稠密索引和连续边表使大工程正推、逆推不需要字符串查找。
        let mut offsets = vec![0; n + 1];
        let mut rows = Vec::with_capacity(degree.iter().sum());
        for (j, t) in tasks.iter().enumerate() {
            let t = t.borrow();
            for r in t["predecessors"].as_array().unwrap() {
                let name = r["id"].as_str().ok_or("缺少紧前工作编号")?;
                let &i = ids
                    .get(name)
                    .ok_or_else(|| format!("{} 的紧前工作 {name} 不存在", t["name"]))?;
                let kind = r["type"].as_str().ok_or("工作关系无效")?;
                if !matches!(kind, "FS" | "FF" | "SS" | "SF") {
                    return Err("关系限 FS、SS、FF 或 SF".into());
                }
                let lag = r["lag"]
                    .as_i64()
                    .filter(|l| (-LIMIT..=LIMIT).contains(l))
                    .ok_or("时距无效")?;
                rows.push((
                    i,
                    Link {
                        target: j,
                        lag,
                        from_end: kind.starts_with('F'),
                        to_end: kind.ends_with('F'),
                    },
                ));
                offsets[i + 1] += 1;
            }
        }
        for i in 1..=n {
            offsets[i] += offsets[i - 1]
        }
        let mut links = vec![
            Link {
                target: 0,
                lag: 0,
                from_end: false,
                to_end: false
            };
            rows.len()
        ];
        let mut cursor = offsets.clone();
        for (i, l) in rows {
            links[cursor[i]] = l;
            cursor[i] += 1
        }
        let mut order = Vec::with_capacity(n);
        order.extend((0..n).filter(|&i| degree[i] == 0));
        let mut k = 0;
        while k < order.len() {
            let i = order[k];
            k += 1;
            for l in &links[offsets[i]..offsets[i + 1]] {
                degree[l.target] -= 1;
                if degree[l.target] == 0 {
                    order.push(l.target)
                }
            }
        }
        if order.len() != n {
            let names = tasks
                .iter()
                .zip(&degree)
                .filter(|(_, d)| **d > 0)
                .take(24)
                .map(|(t, _)| {
                    let t: &V = t.borrow();
                    format!(
                        "{}（{}）",
                        t["name"].as_str().unwrap_or(""),
                        t["id"].as_str().unwrap_or("")
                    )
                })
                .collect::<Vec<_>>()
                .join("、");
            return Err(format!(
                "前置关系存在循环，涉及 {} 项工作，含 {names}",
                n - order.len()
            ));
        }
        Ok(Self {
            order,
            offsets,
            links,
            lower,
            calendar,
            start,
        })
    }
    pub fn run(&self, d: &[i64]) -> Result<Schedule, String> {
        if d.len() != self.order.len() || d.iter().any(|&v| !(0..=LIMIT).contains(&v)) {
            return Err("工期须为 0 至 100000 的整数".into());
        }
        let mut t: Vec<Time> = self
            .lower
            .iter()
            .map(|&es| Time {
                es,
                ..Default::default()
            })
            .collect();
        let mut duration = 0;
        let mut end = 0;
        for &i in &self.order {
            let es = t[i].es;
            let ef = es + d[i];
            t[i].ef = ef;
            duration = duration.max(ef);
            end = end.max(t[i].end());
            for l in &self.links[self.offsets[i]..self.offsets[i + 1]] {
                let j = l.target;
                let need =
                    if l.from_end { ef } else { es } + l.lag - if l.to_end { d[j] } else { 0 };
                t[j].es = t[j].es.max(need)
            }
        }
        if duration > LIMIT {
            return Err(format!("总排程超过支持范围（{LIMIT} 个工作日）。"));
        }
        let mut critical = 0;
        for &i in self.order.iter().rev() {
            let mut ls = duration - d[i];
            let mut free = ls - t[i].es;
            for l in &self.links[self.offsets[i]..self.offsets[i + 1]] {
                let j = l.target;
                let w = l.lag + if l.from_end { d[i] } else { 0 } - if l.to_end { d[j] } else { 0 };
                ls = ls.min(t[j].ls - w);
                free = free.min(t[j].es - t[i].es - w);
            }
            t[i].ls = ls;
            t[i].free = free;
            critical += usize::from(t[i].critical());
        }
        let mut calendar = self.calendar.clone();
        let finish = calendar.day(end)?;
        let mut warnings = vec![];
        let anchor = calendar.days[0];
        if anchor != self.start {
            warnings.push(format!("项目开始日期为非工作日，已顺延至 {anchor}。"))
        }
        Ok(Schedule {
            times: t,
            days: calendar.days,
            duration,
            finish,
            critical,
            warnings,
        })
    }
}

pub fn calculate(input: V) -> V {
    let mut n = normalize(input);
    if n.errors.is_empty() {
        let p = &mut n.project;
        let rows = p["tasks"].as_array().unwrap();
        let d = rows
            .iter()
            .map(|x| x["duration"].as_i64().unwrap())
            .collect::<Vec<_>>();
        match Topology::build(p, rows).and_then(|g| g.run(&d)) {
            Ok(mut s) => {
                for (i, t) in p["tasks"].as_array_mut().unwrap().iter_mut().enumerate() {
                    s.write(i, t)
                }
                n.warnings.append(&mut s.warnings);
                let mut out = json!({"duration":s.duration,"finish":s.finish.to_string(),"start":s.days[0].to_string(),"errors":[],"warnings":n.warnings});
                out["tasks"] = p["tasks"].take();
                return out;
            }
            Err(e) => n.errors.push(e),
        }
    }
    json!({"tasks":[],"duration":null,"finish":null,"errors":n.errors,"warnings":n.warnings})
}
