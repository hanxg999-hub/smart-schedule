//! 与同一工作区 5.0.0 逐字段对照。源码分发时跳过需要旧源码的基准。
#[cfg(feature = "compare")]
#[path = "../../澜图进度计划_Rust/src/cpm.rs"]
mod legacy;
#[cfg(feature = "compare")]
#[path = "../../澜图进度计划_Rust/src/network.rs"]
mod legacy_net;
#[cfg(feature = "compare")]
#[path = "../../澜图进度计划_Rust/src/project.rs"]
mod project;
#[cfg(feature = "compare")]
mod bench {
    use super::*;
    use serde_json::{Value as V, json};
    use std::{hint::black_box, time::Instant};
    fn measure<T>(n: usize, mut f: impl FnMut() -> T) -> f64 {
        black_box(f());
        let mut ms = Vec::new();
        for _ in 0..n {
            let start = Instant::now();
            black_box(f());
            ms.push(start.elapsed().as_secs_f64() * 1000.);
        }
        ms.sort_by(f64::total_cmp);
        ms[n / 2]
    }
    fn check(p: V, n: usize) -> V {
        let old = legacy::calculate(p.clone());
        let new = lantu::cpm::calculate(p.clone());
        assert_eq!(old, new);
        assert!(old["errors"][0].is_null());
        let a = legacy_net::network(&old, true);
        let b = lantu::network::network(&new, true);
        assert!(
            a == b,
            "图不同 {} {}",
            p["name"],
            p["tasks"].as_array().unwrap().len()
        );
        if n == 0 {
            return V::Null;
        }
        let q = lantu::project::normalize(p.clone()).project;
        let rows = q["tasks"].as_array().unwrap();
        let graph = lantu::cpm::Topology::build(&q, rows).unwrap();
        let mut d: Vec<i64> = rows
            .iter()
            .map(|t| t["duration"].as_i64().unwrap())
            .collect();
        let mut toggle = false;
        let run = measure(n * 11, || {
            toggle = !toggle;
            d[0] = if toggle { 2 } else { 3 };
            graph.run(&d).unwrap()
        });
        let old_ms = measure(n, || legacy::calculate(p.clone()));
        let new_ms = measure(n, || lantu::cpm::calculate(p.clone()));
        let old_net = measure(n, || legacy_net::network(&old, true));
        let new_net = measure(n, || lantu::network::network(&new, true));
        json!({"工程":p["name"],"次数":n,"工序":rows.len(),"工期":new["duration"],"关键":new["tasks"].as_array().unwrap().iter().filter(|t|t["critical"]==true).count(),"事件":b["nodes"].as_array().unwrap().len(),"箭线":b["edges"].as_array().unwrap().len(),"原版全量ms":old_ms,"新版全量ms":new_ms,"原版构图ms":old_net,"新版构图ms":new_net,"新版工期热算ms":run})
    }
    #[test]
    fn compare() {
        let mut seed = 42719_u64;
        let mut rng = |n: u64| {
            seed = (seed * 16807) % 2147483647;
            seed % n
        };
        let mut results = vec![];
        for k in 0..1200 {
            let mut rows = vec![];
            for i in 0..(2 + rng(38)) {
                let mut pred = vec![];
                for j in 0..i {
                    if rng(6) == 0 {
                        let (kind, lag) = if k % 3 == 0 {
                            (["FS", "SS", "FF", "SF"][rng(4) as usize], rng(9) as i64 - 4)
                        } else {
                            ("FS", 0)
                        };
                        pred.push(json!({"id":j,"type":kind,"lag":lag}));
                    }
                }
                rows.push(json!({"id":i,"name":"任务","duration":rng(if k%5==0{2}else{12}),"predecessors":pred}));
            }
            check(
                json!({"version":2,"name":k,"start":"2026-12-25","calendar":{"weekends":k%2==1,"holidays":["2027-01-01"]},"tasks":rows}),
                0,
            );
        }
        // 可选本地样本只通过环境变量引用，避免把实际工程随仓库提交。
        if let Some(path) = std::env::var_os("SMART_BENCH_PROJECT") {
            let data = std::fs::read_to_string(path).unwrap();
            results.push(check(
                serde_json::from_str(data.trim_start_matches('\u{feff}')).unwrap(),
                31,
            ));
        }
        std::fs::create_dir_all("output").unwrap();
        for n in [1000, 10000] {
            let rows:Vec<V>=(0..n).map(|i|json!({"id":i,"name":"节段施工","duration":1,"predecessors":if i==0{json!([])}else{json!([{"id":i-1}])}})).collect();
            results.push(check(
                json!({"name":format!("{n}项串行"),"version":2,"start":"2026-01-01","tasks":rows}),
                if n < 5000 { 15 } else { 7 },
            ));
        }
        // 前部存在大量不可收缩的平行关系，后部为长链。
        let mut rows = vec![];
        for i in 0..5000 {
            let pred = if i < 1000 {
                json!([])
            } else if i == 1000 {
                V::Array((0..1000).map(|j| json!({"id":j})).collect())
            } else {
                json!([{"id":i-1}])
            };
            rows.push(json!({"id":i,"name":"汇合施工","duration":1,"predecessors":pred}));
        }
        results.push(check(
            json!({"name":"5000项汇合","version":2,"start":"2026-01-01","tasks":rows}),
            9,
        ));
        let pretty = serde_json::to_string_pretty(&results).unwrap();
        println!("{pretty}");
        std::fs::write("output/性能对照.json", pretty).unwrap();
    }
}
