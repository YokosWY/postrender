#!/usr/bin/env python3
"""本模型（DeepSeek V4.1 Flash）A/B 门槛。"""
import json
import pathlib
import sys

D = pathlib.Path(__file__).resolve().parent / "results-v4"


def load(n):
    p = D / n
    return json.loads(p.read_text(encoding="utf-8")) if p.exists() else {}


a = load("ab-deepseek.json")
b = load("ab-deepseek-200.json")
saving_100 = 1 - a.get("treat_avg_prompt_tokens", 0) / a.get("control_avg_prompt_tokens", 1)
saving_200 = 1 - b.get("treat_avg_prompt_tokens", 0) / b.get("control_avg_prompt_tokens", 1)
lat_200 = b.get("treat_avg_latency_ms", 9999) / b.get("control_avg_latency_ms", 1) - 1
checks = [
    ("100 轮 token 节省 >=70%", saving_100 >= 0.70),
    ("100 轮常态 8/8", a.get("normal_treat_correct") == 8),
    ("100 轮聚合 3/3", a.get("stress_treat_correct") == 3),
    ("100 轮 0 错误", a.get("treat_errors", 0) == 0),
    ("200 轮 token 节省 >=85%", saving_200 >= 0.85),
    ("200 轮 11/11", b.get("treat_correct") == 11),
    ("200 轮 0 错误", b.get("treat_errors", 0) == 0),
    ("200 轮延迟不高于对照", lat_200 <= 0),
]
ok = True
for name, passed in checks:
    print(("PASS " if passed else "FAIL ") + name)
    ok = ok and passed
print(f"saving100={saving_100*100:.1f}% saving200={saving_200*100:.1f}% latency200={lat_200*100:.1f}%")
sys.exit(0 if ok else 1)
