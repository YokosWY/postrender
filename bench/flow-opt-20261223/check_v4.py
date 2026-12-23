#!/usr/bin/env python3
"""第四轮门槛：split 注入质量/节省/延迟差。"""
import json
import pathlib
import statistics
import sys

D = pathlib.Path(__file__).resolve().parent / "results-v4"


def load(n):
    p = D / n
    return json.loads(p.read_text(encoding="utf-8")) if p.exists() else {}


runs = [load(n) for n in ("ab-split.json", "ab-split-r2.json", "ab-split-r3.json")]
b = load("ab-200.json")
tool = load("tool.json")
saving = 1 - statistics.mean([r.get("treat_avg_prompt_tokens", 1) for r in runs]) / statistics.mean([r.get("control_avg_prompt_tokens", 1) for r in runs])
lat_delta = statistics.mean([r.get("treat_avg_latency_ms", 1) for r in runs]) / statistics.mean([r.get("control_avg_latency_ms", 1) for r in runs]) - 1
checks = [
    ("split token 节省 >=70%", saving >= 0.70),
    ("split 延迟差 <=15%", lat_delta <= 0.15),
    ("split 3 次常态 8/8", all(r.get("normal_treat_correct") == 8 for r in runs)),
    ("split 3 次聚合 3/3", all(r.get("stress_treat_correct") == 3 for r in runs)),
    ("split 3 次 0 错误", all(r.get("treat_errors", 0) == 0 for r in runs)),
    ("200 轮 11/11", b.get("treat_correct") == 11),
    ("200 轮 0 错误", b.get("treat_errors", 0) == 0),
    ("工具调用/推理片段 0 回注", tool.get("ok") is True),
]
ok = True
for name, passed in checks:
    print(("PASS " if passed else "FAIL ") + name)
    ok = ok and passed
print(f"token_saving={saving*100:.1f}% latency_delta={lat_delta*100:.1f}%")
sys.exit(0 if ok else 1)
