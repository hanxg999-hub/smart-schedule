use lantu::{cpm::calculate, network::network, project::normalize};
use serde_json::{Value, json};

#[test]
fn branches_and_calendar() {
    let r = calculate(
        json!({"version":2,"start":"2026-10-09","calendar":{"weekends":true,"holidays":["2026-10-12"]},
      "tasks":[{"id":"A","name":"测量","duration":2},
               {"id":"B","name":"材料","duration":1,"predecessors":[{"id":"A"}]},
               {"id":"C","name":"施工","duration":4,"predecessors":[{"id":"A"}]},
               {"id":"M","name":"移交","duration":0,"predecessors":[{"id":"B"},{"id":"C"}]}]}),
    );
    assert_eq!(r["duration"], 6);
    assert_eq!(r["tasks"][0]["finish"], "2026-10-13");
    assert_eq!(r["tasks"][1]["freeFloat"], 3);
    assert_eq!(r["tasks"][1]["totalFloat"], 3);
    assert_eq!(r["tasks"][2]["finish"], "2026-10-19");
    assert_eq!(r["finish"], "2026-10-20");
    let g = network(&r, true);
    for edge in g["edges"].as_array().unwrap() {
        assert!(edge["from"].as_i64() < edge["to"].as_i64());
    }
}

#[test]
fn four_relationships() {
    let mut tasks = vec![json!({"id":"A","name":"起点","duration":5})];
    for (kind, lag) in [("SS", 2), ("FF", 1), ("SF", 3), ("FS", -2)] {
        tasks.push(json!({"id":kind,"name":kind,"duration":2,"predecessors":[{"id":"A","type":kind,"lag":lag}]}));
    }
    let r = calculate(json!({"version":2,"start":"2028-02-28","tasks":tasks}));
    let es = r["tasks"]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| t["es"].as_i64().unwrap())
        .collect::<Vec<_>>();
    assert_eq!(es, [0, 2, 4, 1, 3]);
    assert_eq!(r["duration"], 6);
    assert_eq!(network(&r, false)["edges"], json!([]));
    let g = network(&r, true);
    assert_eq!(g["mode"], "generalized");
    assert_eq!(
        g["edges"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|e| e["relation"] == true)
            .count(),
        4
    );
}

#[test]
fn invalid_data_is_not_a_plan() {
    let t = json!({"id":"1","name":"施工","duration":1});
    let mut p = json!({"version":2,"start":"2027-02-29","tasks":[t]});
    assert!(calculate(p.clone())["duration"].is_null());
    p["start"] = "2027-03-01".into();
    for id in ["1", "2"] {
        p["tasks"][0]["predecessors"] = json!([{"id":id}]);
        assert!(calculate(p.clone())["duration"].is_null());
    }
    p["tasks"][0]["predecessors"] = json!([]);
    for duration in [
        json!(true),
        json!(1.2),
        json!(-2),
        json!(""),
        Value::Null,
        json!(100001),
    ] {
        p["tasks"][0]["duration"] = duration;
        assert_eq!(calculate(p.clone())["tasks"], json!([]));
    }
}

#[test]
fn migration_retains_metadata_and_no_double_links() {
    let p = json!({"version":1,"sitePlan":{"keep":1},"tasks":[
        {"id":1,"name":"A","start":"2026-12-01","duration":"2"},
        {"id":2,"name":"B","level":1,"duration":2,"dependencies":[{"id":1}],"predecessors":[{"id":1,"lag":0}]}]});
    let q = normalize(p).project;
    assert_eq!(q["start"], "2026-12-01");
    assert_eq!(q["sitePlan"]["keep"], 1);
    assert_eq!(q["tasks"][1]["wbs"], "1.1");
    assert_eq!(q["tasks"][1]["predecessors"].as_array().unwrap().len(), 1);
    assert_eq!(normalize(q.clone()).project, q);
}

#[test]
fn iterative_long_chain() {
    let tasks: Vec<_> = (0..5000)
        .map(|i| {
            json!({"name":"标准节段","id":i,"duration":1,
        "predecessors":if i==0{json!([])}else{json!([{"id":i-1}])}})
        })
        .collect();
    let r = calculate(json!({"version":2,"start":"2026-01-01","tasks":tasks}));
    assert_eq!(r["duration"], 5000);
    let g = network(&r, true);
    assert_eq!(g["nodes"].as_array().unwrap().len(), 5001);
    assert_eq!(g["edges"].as_array().unwrap().len(), 5000);
}
