#!/usr/bin/env python3
"""第五轮门槛：去重后本模型 A/B。"""
import json
import pathlib
import statistics
import sys

D = pathlib.Path(__file__).resolve().parent / "results-v5"


def load(n):
    p = D / n
    return json.loads(p.read_text(encoding="utf-8")) if p.exists() else {}


runs = [load(n) for n in ("ab-deepseek-dedup.json", "ab-deepseek-dedup-r2.json", "ab-deepseek-dedup-r3.json")]
b = load("ab-deepseek-dedup-200.json")
saving100 = 1 - statistics.mean([r.get("treat_avg_prompt_tokens", 1) for r in runs]) / statistics.mean([r.get("control_avg_prompt_tokens", 1) for r in runs])
saving200 = 1 - b.get("treat_avg_prompt_tokens", 1) / b.get("control_avg_prompt_tokens", 1)
lat100 = statistics.mean([r.get("treat_avg_latency_ms", 1) for r in runs]) / statistics.mean([r.get("control_avg_latency_ms", 1) for r in runs]) - 1
lat200 = b.get("treat_avg_latency_ms", 1) / b.get("control_avg_latency_ms", 1) - 1
checks = [
    ("100 轮 token 节省 >=80%", saving100 >= 0.80),
    ("100 轮 3 次常态 8/8", all(r.get("normal_treat_correct") == 8 for r in runs)),
    ("100 轮 3 次聚合 3/3", all(r.get("stress_treat_correct") == 3 for r in runs)),
    ("100 轮延迟 <=+2%", lat100 <= 0.02),
    ("200 轮 token 节省 >=90%", saving200 >= 0.90),
    ("200 轮 11/11", b.get("treat_correct") == 11),
    ("200 轮延迟 <=0", lat200 <= 0),
    ("200 轮 0 错误", b.get("treat_errors", 0) == 0),
]
ok = True
for name, passed in checks:
    print(("PASS " if passed else "FAIL ") + name)
    ok = ok and passed
print(f"saving100={saving100*100:.1f}% saving200={saving200*100:.1f}% lat100={lat100*100:.1f}% lat200={lat200*100:.1f}%")
sys.exit(0 if ok else 1)
