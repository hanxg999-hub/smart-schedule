//! 施工工作面的识别结果与原清单分组并存，切换归并方式不改原始分组。
use super::{AREA, Entry, LazyLock, Regex, SITE_WORK, V, location, s};

#[derive(Clone, Default)]
pub struct Face {
    pub area: String,
    pub building: String,
    pub part: String,
    pub spec: String,
    pub original_area: String,
    pub original_building: String,
    chapter_area: bool,
    method: String,
}

#[derive(Hash, PartialEq, Eq)]
pub(super) struct Key<'a> {
    building: &'a str,
    part: &'a str,
    spec: &'a str,
    method: &'a str,
}

static BUILDING: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"^.{0,42}(?:楼|栋|房|所|站|场|棚|廊道|仓库|车间|工具间|暂存间|厂房|车库|水池|水塔|地磅|洗车槽|旗台|围墙|围网|涵洞|桥梁|大桥|中桥|小桥|隧道|泊位|栈桥|码头|水闸|箱涵|闸室|船闸|堤防|堤段|涵闸|单体)$").unwrap()
});
static TRADE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"^(?:生活给水|生产给水|消防给水|消火栓给水|给水|给排水|排水|污水|废水|雨水|冷凝水|消防|消火栓|自动灭火|自动喷水灭火|分隔水幕|电气|弱电|强电|照明|应急照明|应急照明及消防电|消防电|防雷接地|暖通|空调|通风)(?:系统|工程)?$").unwrap()
});
static DETAIL: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)(?:施工部位|使用部位|工程部位|安装部位|浇筑部位|施工工艺|施工方法|成孔方式|敷设方式|安装方式|施工工效|日产量|日产能|日工效)\s*[:：]\s*([^\n\r;；。]+)").unwrap()
});
static SPEC: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)(?:DN|HRB|HPB|C|Φ|φ|Ø|D|PN|JDG|SC)\s*\d+(?:\.\d+)?(?:[×x*]\d+)*[A-Za-z]?|(?:地下|地上|第)?[一二三四五六七八九十百0-9]+(?:层|号墩|号台|#墩|#台)|(?:人工|机械|水下|陆上|水上|预制|现浇|顶管|直埋|非开挖|明挖|暗挖|旋挖|冲击钻|反循环|正循环)").unwrap()
});

fn plain(v: &str) -> &str {
    v.split("〔第").next().unwrap_or_default().trim()
}
fn stem(v: &str) -> &str {
    let v = plain(v);
    for suffix in [
        "土建工程",
        "安装工程",
        "土建部分",
        "安装部分",
        "建筑工程",
        "土建",
        "安装",
    ] {
        if let Some(head) = v.strip_suffix(suffix) {
            return head.trim_end_matches(['-', '—', ' ', '、', '－']);
        }
    }
    v
}
fn area(v: &str) -> Option<&str> {
    let found = location(plain(v))?;
    (AREA.is_match(found) || v.contains(['：', ':'])).then_some(found)
}
fn building(v: &str) -> Option<&str> {
    let n = stem(v);
    if let Some((label, name)) = n.split_once(['：', ':'])
        && matches!(label.trim(), "施工单体" | "单体" | "单位工程" | "建筑单体")
        && !name.trim().is_empty()
    {
        return Some(name.trim());
    }
    (BUILDING.is_match(n) && !matches!(n, "工作面" | "施工现场" | "施工场" | "施工单体"))
        .then_some(n)
}
impl Face {
    pub(super) fn recognize(v: &V, stack: &[(usize, String)], zone: &str) -> Self {
        let field = |k: &str| s(&v[k]).trim();
        let sheet = field("sheet");
        let chapter = stack.first().map(|(_, x)| plain(x)).unwrap_or_default();
        let mut part = field("sitePart").to_owned();
        let mut explicit = field("siteArea");
        if explicit.is_empty() && !field("group").is_empty() && field("group") != part {
            explicit = field("group");
        }
        let mut b = field("siteBuilding");
        if b.is_empty() {
            b = stack
                .iter()
                .rev()
                .find_map(|(_, h)| building(h))
                .or_else(|| building(sheet))
                .or_else(|| building(zone))
                .unwrap_or_default();
        }
        let mut a = if explicit.is_empty() {
            stack
                .iter()
                .rev()
                .find_map(|(_, h)| area(h))
                .or_else(|| area(sheet))
                .or_else(|| area(zone))
                .unwrap_or_default()
        } else {
            explicit
        };
        if let Some(rest) = b.strip_prefix(a)
            && !a.is_empty()
            && !rest.is_empty()
        {
            b = rest.trim_start_matches(['-', '—', ' ', '－']);
        }
        // 没有明确地理区域时只引用上级清单章名，保留标志供复核，不猜测物理分区。
        let chapter_area = a.is_empty() && !chapter.is_empty() && stem(chapter) != b;
        if chapter_area {
            a = chapter;
        }
        if part.is_empty()
            && let Some((_, name)) = stack.get(1)
            && !b.is_empty()
            && building(name).is_none()
            && plain(name) != b
            && plain(name) != a
        {
            part = plain(name).to_owned();
        }
        let mut method = SPEC
            .find_iter(field("name"))
            .map(|m| m.as_str().to_ascii_uppercase())
            .collect::<Vec<_>>();
        method.extend(
            DETAIL
                .find_iter(field("note"))
                .map(|m| m.as_str().trim().to_owned()),
        );
        Self {
            area: a.into(),
            building: b.into(),
            part,
            spec: field("spec").into(),
            original_area: a.into(),
            original_building: b.into(),
            chapter_area,
            method: method.join(" / "),
        }
    }
    fn inferred_area(&self) -> bool {
        self.chapter_area && self.original_area == self.area.trim()
    }
    pub(super) fn group(&self, e: &Entry) -> String {
        let a = self.area.trim();
        let b = self.building.trim();
        if b.is_empty() {
            let fallback = e.site(SITE_WORK).trim();
            return if a.is_empty() || self.inferred_area() && !fallback.is_empty() {
                fallback
            } else {
                a
            }
            .to_owned();
        }
        if a.is_empty() || a == b || self.inferred_area() {
            b.into()
        } else {
            format!("{a} / {b}")
        }
    }
    pub(super) fn division<'a>(&self, e: &'a Entry) -> &'a str {
        let division = plain(e.site(SITE_WORK));
        if division == self.original_area || e.path.is_empty() && division == e.source_zone {
            ""
        } else if !self.building.trim().is_empty() && stem(division) == self.original_building {
            if division.contains("安装") {
                "安装"
            } else if division.contains("土建") {
                "土建"
            } else {
                ""
            }
        } else {
            division
        }
    }
    pub(super) fn scope<'a>(&self, e: &'a Entry) -> &'a str {
        let part = e.part.trim();
        // 系统标题不是空间部位。只归并同单体同工艺，保留基础、楼层、桩型等实体分项。
        if !self.building.trim().is_empty() && TRADE.is_match(plain(part)) && e.rank < 800 {
            ""
        } else if !self.building.trim().is_empty() && !part.contains(" / ") {
            plain(part)
        } else {
            part
        }
    }
    pub(super) fn key(&self) -> Key<'_> {
        Key {
            building: self.building.trim(),
            part: self.part.trim(),
            spec: self.spec.trim(),
            method: &self.method,
        }
    }
    pub(super) fn label(&self, e: &Entry, title: &str) -> String {
        let group = self.group(e);
        let mut pieces = Vec::new();
        let division = if self.division(e).is_empty() {
            ""
        } else {
            plain(e.site(SITE_WORK))
        };
        for field in [division, self.part.trim(), self.scope(e), self.spec.trim()] {
            if !field.is_empty()
                && field != group
                && field != self.building.trim()
                && field != self.area.trim()
                && !title.starts_with(field)
                && !pieces.contains(&field)
            {
                pieces.push(field);
            }
        }
        pieces.push(title);
        pieces.join(" · ")
    }
    pub(super) fn audit(&self, out: &mut V, v: &V) {
        out["siteArea"] = self.area.trim().into();
        out["siteBuilding"] = self.building.trim().into();
        out["sitePart"] = self.part.trim().into();
        out["sourceSiteArea"] = self.original_area.as_str().into();
        out["sourceSiteBuilding"] = self.original_building.as_str().into();
        out["sourceSitePart"] = v["sitePart"].clone();
        out["siteAreaFromChapter"] = self.inferred_area().into();
        out["spec"] = self.spec.trim().into();
        out["note"] = v["note"].clone();
        if !self.inferred_area() && !self.area.trim().is_empty() {
            out["zone"] = self.area.trim().into();
        }
    }
}

// 只有同一文件下唯一的土建章能作为安装专业的归属提示。显式区域不参与推断。
pub(super) fn reconcile(lines: &mut [Entry]) {
    let mut civil = std::collections::HashMap::new();
    for e in lines.iter().filter(|e| {
        e.enabled
            && e.face.inferred_area()
            && !e.face.building.is_empty()
            && e.site(SITE_WORK).contains("土建")
    }) {
        civil
            .entry((e.doc, e.face.building.clone()))
            .and_modify(|a: &mut String| {
                if *a != e.face.area {
                    a.clear();
                }
            })
            .or_insert_with(|| e.face.area.clone());
    }
    for e in lines {
        if e.face.inferred_area()
            && !e.face.building.is_empty()
            && ["供电", "照明", "机电", "暖通", "安装", "给排水"]
                .iter()
                .any(|word| e.face.area.contains(word))
            && let Some(target) = civil.get(&(e.doc, e.face.building.clone()))
            && !target.is_empty()
        {
            e.face.area.clone_from(target);
            e.face.original_area.clone_from(target);
        }
    }
}
