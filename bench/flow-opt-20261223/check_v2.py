#!/usr/bin/env python3
"""第二轮迭代门槛检查；退出码非 0 = 回归。"""
import json
import pathlib
import sys

D = pathlib.Path(__file__).resolve().parent / "results-v2"


def load(name):
    p = D / name
    return json.loads(p.read_text(encoding="utf-8")) if p.exists() else {}


c_fix = load("c-iterA-seal-fix.json").get("c", {})
c_rich = (load("c-final-rich.json") or load("c-iterC-rich.json")).get("c", {})
d = load("d-concurrency.json")
model = load("model-deconstruct.json")
final = load("../results/final.json") if (D / "../results/final.json").exists() else {}

checks = [
    ("C 封存后锚点不被封", c_fix.get("anchors_sealed") == 0),
    ("C 封存后仍有活跃单元 >=30", c_fix.get("units_active", 0) >= 30),
    ("C 段卡可 expand", c_fix.get("expand_ok", 0) >= 1),
    ("C rich 锚点 >=10（decision/open）", c_rich.get("anchors", 0) >= 10),
    ("C rich 保留最近消息 >=6 条", c_rich.get("out_messages", 0) >= 6),
    ("C rich tokens_after <=800", c_rich.get("tokens_after", 99999) <= 800),
    ("D 20 并发 0 错误", d.get("errors") == 0),
    ("D 20 并发 p95 <=1000ms", d.get("p95_ms", 99999) <= 1000),
    ("模型版解构产 decision/open/lesson", model.get("ok") is True),
]
a = final.get("a", {})
b = final.get("b", {})
if a:
    checks += [
        ("A 200 轮约束召回=1.0", a.get("constraint_recall", 0) >= 1.0),
        ("A 200 轮质量 8/8", a.get("quality_hits") == a.get("quality_total")),
        ("A 200 轮 ctx_p95<=1800", a.get("ctx_chars_p95", 99999) <= 1800),
        ("A 200 轮 render_p95<=120", a.get("render_ms_p95", 99999) <= 120),
    ]
if b:
    checks += [
        ("B 12k 约束召回", b.get("constraint_recall") is True),
        ("B 12k wall_p95<=150", b.get("wall_ms_p95", 99999) <= 150),
    ]

ok = True
for name, passed in checks:
    print(("PASS " if passed else "FAIL ") + name)
    ok = ok and passed
sys.exit(0 if ok else 1)
