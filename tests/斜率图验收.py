"""以隔离工程核对原生窗口、旧版选择迁移和 A3 分幅。参数为 EXE 和新的结果目录。"""
from pathlib import Path
import json
import re
import sys

import fitz
from 桌面验收 import command, digest, launch


def verify(exe: Path, out: Path):
    out.mkdir(parents=True, exist_ok=False)
    tasks = [
        dict(id=str(i), wbs=str(i), name=f"节段施工{i:02}号",
             group=f"工区{(i-1)%13+1:02}号", owner=f"班组{(i-1)%11+1:02}号",
             duration=i, predecessors=[])
        for i in range(1, 47)
    ]
    tasks.append(dict(id="end", name="完工节点", duration=0, predecessors=[dict(id="46")]))
    plan = dict(version=2, name="斜率图验收样本", start="2026-12-01",
                calendar=dict(weekends=False, holidays=[]), tasks=tasks)
    result = {"exe": digest(exe), "checks": []}
    for label, group, mode, lines in [
        ("旧工程", "task", None, 12), ("手动输入", "task", 27, 27),
        ("全部工序", "task", "all", 46), ("按分区", "group", 3, 13),
        ("按班组", "owner", 3, 11), ("手动勾选", "task", "auto", 4),
    ]:
        view = dict(view="进度斜率图", group=group, scope="1")
        if mode is not None:
            view["slopeCount"] = mode
        if label == "手动勾选":
            view["slopePicked"] = ["17", "end", "41", "2", "8", "invalid", "2"]
        source = out / (label + ".json")
        source.write_text(json.dumps(dict(plan, desktopView=view), ensure_ascii=False), "utf8")
        before = digest(source)
        folder = out / label
        args = ["--inspect", source] if label != "手动输入" else ["--inspect", "--narrow", source]
        window = launch(exe, folder, args)
        info = window["screens"][2]["slope"]
        assert info == dict(group=group, mode=mode or "auto", available=46, lines=lines), info
        exported = folder / "图纸"
        assert command(exe, ["--verify", source, exported]).wait(timeout=120) == 0
        assert digest(source) == before
        marker = dict(task="节段施工", group="工区", owner="班组")[group]
        seen = []
        with fitz.open(exported / "进度斜率图.pdf") as pdf:
            assert len(pdf) == (lines + 19) // 20
            for i, page in enumerate(pdf):
                assert page.get_fonts() and not page.get_images()
                assert abs(page.rect.width - 420*72/25.4) < .1 and abs(page.rect.height - 297*72/25.4) < .1
                text = "".join(page.get_text().split())
                assert "完工节点" not in text and "进度斜率图" in text
                assert f"共{lines}条" in text and f"第{i+1}页" in text
                names = re.findall(marker + r"(\d+)号", text)
                assert len(names) == min(20, lines - i*20), (label, text)
                seen.extend(map(int, names))
                for x, y, xx, yy, *_ in page.get_text("words"):
                    assert x >= 0 and y >= 0 and xx < page.rect.width+.1 and yy < page.rect.height+.1
                page.get_pixmap().save(folder / f"斜率图第{i+1}幅.png")
            last = 46 if group == "task" else lines
            expected = [2, 8, 17, 41] if label == "手动勾选" else list(range(last-lines+1, last+1))
            assert seen == expected, (label, seen)
            result["checks"].append(dict(case=label, window=info, pages=len(pdf), legend=seen))
        print(label, lines, "条曲线，窗口与分幅核对通过", flush=True)
    (out / "斜率图验收.json").write_text(json.dumps(result, ensure_ascii=False, indent=2), "utf8")


if __name__ == "__main__":
    verify(*[Path(x).resolve() for x in sys.argv[1:3]])
