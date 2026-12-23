#!/usr/bin/env python3
"""A/B 门槛：省 token、常态质量不降、报告压力召回缺口。"""
import json
import pathlib
import sys

D = pathlib.Path(__file__).resolve().parent / "results-v4"


def load(n):
    p = D / n
    return json.loads(p.read_text(encoding="utf-8")) if p.exists() else {}


a = load("ab.json")
b = load("ab-200.json")
saving = 1 - (a.get("treat_avg_prompt_tokens", 0) / a.get("control_avg_prompt_tokens", 1))
checks = [
    ("100 轮 token 节省 >=70%", saving >= 0.70),
    ("100 轮驿呈无错误", a.get("treat_errors", 0) == 0),
    ("100 轮常态质量 8/8", a.get("normal_treat_correct") == 8),
    ("100 轮聚合压力 >=2/3（记录缺口）", a.get("stress_treat_correct", 0) >= 2),
    ("200 轮驿呈无错误", b.get("treat_errors", 0) == 0),
    ("200 轮驿呈正确 >=10/11", b.get("treat_correct", 0) >= 10),
]
ok = True
for name, passed in checks:
    print(("PASS " if passed else "FAIL ") + name)
    ok = ok and passed
print("token_saving_pct", round(saving * 100, 1))
sys.exit(0 if ok else 1)
