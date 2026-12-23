//! 模型输出按源行回查。只有一一对应时才沿用输入编号、工期及前置。
use crate::Result;
use serde_json::Value as V;
use std::collections::{HashMap, HashSet};

fn refs(item: &V) -> Result<Vec<&str>> {
    let mut ids = item["sourceIds"]
        .as_array()
        .ok_or("模型工序缺少来源")?
        .iter()
        .map(|v| v.as_str().ok_or("来源编号无效"))
        .collect::<std::result::Result<Vec<_>, _>>()?;
    ids.sort_unstable();
    ids.dedup();
    if ids.is_empty() {
        return Err("来源不能为空".into());
    }
    Ok(ids)
}
pub fn check(p: &V, v: &mut V) -> Result<()> {
    let rows = p["input"]["items"].as_array().ok_or("缺少工序资料")?;
    let tasks = v["result"]["tasks"]
        .as_array_mut()
        .ok_or("缺少模型返回的工序")?;
    let mut unique = HashMap::new();
    let mut used = HashSet::new();
    let mut notes = vec![];
    for row in rows {
        let key = refs(row)?;
        if unique.insert(key, Some(row)).is_some() {
            // 同一段文字可列举多个工序，按来源和原编号共同判断。
            unique.insert(refs(row)?, None);
        }
    }
    for t in tasks {
        let sources = refs(t)?;
        let source = match unique.get(&sources) {
            Some(Some(row)) => *row,
            Some(None) => rows
                .iter()
                .find(|r| r["id"] == t["id"] && refs(r).ok().as_ref() == Some(&sources))
                .ok_or("同一段来源中工序无法对应，请在原草案人工拆分。")?,
            None => return Err("模型合并或拆分了清单来源，请在原草案人工核对。".into()),
        };
        let id = source["id"]
            .as_str()
            .filter(|s| !s.is_empty())
            .ok_or("输入工作编号无效")?;
        if !used.insert(id) {
            return Err("模型重复使用同一工序来源，请核对原草案。".into());
        }
        if ["id", "predecessors", "duration"]
            .iter()
            .any(|k| t[*k] != source[*k])
        {
            notes.push(id.to_string());
        }
        for key in [
            "id",
            "sourceIds",
            "predecessors",
            "duration",
            "owner",
            "group",
        ] {
            t[key] = source[key].clone();
        }
        if !source["duration"].is_number() {
            t["duration"] = V::Null
        }
    }
    if used.len() != rows.len() {
        return Err("模型漏掉清单来源，已保留原草案。".into());
    }
    v["sourceCorrections"] = notes.into();
    Ok(())
}
#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    #[test]
    fn source_is_authoritative() {
        let p = json!({"input":{"items":[{"id":"A06","sourceIds":["r6"],"duration":null,"predecessors":[{"id":"A05","type":"FS","lag":0}]}]}});
        let mut v = json!({"result":{"tasks":[{"id":"A05","sourceIds":["r6"],"duration":2,"predecessors":[]}]}});
        check(&p, &mut v).unwrap();
        assert_eq!(v["result"]["tasks"][0]["id"], "A06");
        assert_eq!(v["result"]["tasks"][0]["predecessors"][0]["id"], "A05");
        assert!(v["result"]["tasks"][0]["duration"].is_null());
        v["result"]["tasks"][0]["sourceIds"] = json!(["missing"]);
        assert!(check(&p, &mut v).is_err());
    }
}
