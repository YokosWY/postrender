#!/usr/bin/env python3
"""第三轮门槛检查；退出码非 0 = 回归。"""
import json
import pathlib
import sys

D = pathlib.Path(__file__).resolve().parent / "results-v3"


def load(name):
    p = D / name
    return json.loads(p.read_text(encoding="utf-8")) if p.exists() else {}


ab = load("a-b-arc.json")
a = ab.get("a", {})
b = ab.get("b", {})
auto = load("e-autoseal-arc.json").get("e", {})
dc = load("d-concurrency-arc.json")
dl = load("d-concurrency-arc-local.json")
mr = load("model-real.json")
mm = load("model-deconstruct.json")

checks = [
    ("A 约束召回=1.0", a.get("constraint_recall", 0) >= 1.0),
    ("A 质量 8/8", a.get("quality_hits") == a.get("quality_total")),
    ("A ctx_p95<=1800", a.get("ctx_chars_p95", 99999) <= 1800),
    ("A render_p95<=120", a.get("render_ms_p95", 99999) <= 120),
    ("B 12k 约束召回", b.get("constraint_recall") is True),
    ("B 12k wall_p95<=150", b.get("wall_ms_p95", 99999) <= 150),
    ("Auto-seal 每段<=500", auto.get("max_seg_units", 99999) <= 500),
    ("Auto-seal 锚点 0 被封", auto.get("anchors_sealed") == 0),
    ("Auto-seal topic 全通过", auto.get("topic_ok") == auto.get("segments")),
    ("Auto-seal ctx_max<=4500", auto.get("ctx_chars_max", 99999) <= 4500),
    ("Auto-seal render_p50<=400", auto.get("render_ms_p50", 99999) <= 400),
    ("D bge 20 并发 0 错误", dc.get("errors") == 0),
    ("D bge p95<=300", dc.get("p95_ms", 99999) <= 300),
    ("D local 20 并发 0 错误", dl.get("errors") == 0),
    ("D local p95<=200", dl.get("p95_ms", 99999) <= 200),
    ("模型版 mock 全类型", mm.get("ok") is True),
    ("模型版真实网关已连通（有 units）", bool(mr.get("kinds"))),
]
ok = True
for name, passed in checks:
    print(("PASS " if passed else "FAIL ") + name)
    ok = ok and passed
sys.exit(0 if ok else 1)
