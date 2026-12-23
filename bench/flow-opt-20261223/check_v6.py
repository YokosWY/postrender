#!/usr/bin/env python3
"""第六轮门槛：真实分段 A/B，确认 Workbench 优于 Control/Adaptive。"""
import json
import pathlib
import statistics
import sys

D = pathlib.Path(__file__).resolve().parent / "results-v6"


def load(n):
    p = D / n
    return json.loads(p.read_text(encoding="utf-8")) if p.exists() else {}


w = [load(n) for n in ("ab-realistic.json", "ab-realistic-r2.json", "ab-realistic-r3.json")]
a = [load(n) for n in ("ab-realistic-adaptive.json", "ab-realistic-adaptive-r2.json", "ab-realistic-adaptive-r3.json")]
snap = [load(n) for n in ("ab-realistic-snapshot.json", "ab-realistic-snapshot-r2.json", "ab-realistic-snapshot-r3.json")]
tool = load("tool.json")
if not tool:
    tool = json.loads((pathlib.Path(__file__).resolve().parent / "results-v4" / "tool.json").read_text(encoding="utf-8"))
saving = 1 - statistics.mean([r["total"]["treat_tokens"] for r in w]) / statistics.mean([r["total"]["control_tokens"] for r in w])
lat_delta = statistics.mean([r["total"]["treat_latency"] for r in w]) / statistics.mean([r["total"]["control_latency"] for r in w]) - 1
adaptive_lat = statistics.mean([r["total"]["treat_latency"] for r in a])
adaptive_tok = statistics.mean([r["total"]["treat_tokens"] for r in a])
checks = [
    ("Workbench token 节省 >=80%", saving >= 0.80),
    ("Workbench 延迟 <= -5%", lat_delta <= -0.05),
    ("Workbench 质量 10/10", all(r["total"]["treat_correct"] == 10 for r in w)),
    ("Workbench 三轮均快于 Control", all(
        statistics.mean([r["by_round"][k]["treat_latency"] for r in w]) < statistics.mean([r["by_round"][k]["control_latency"] for r in w])
        for k in ("50", "100", "200"))),
    ("Adaptive 不比 Workbench 更省 token", adaptive_tok > statistics.mean([r["total"]["treat_tokens"] for r in w])),
    ("Adaptive 不比 Workbench 更快", adaptive_lat >= statistics.mean([r["total"]["treat_latency"] for r in w])),
    ("Workbench 比 Snapshot 更省 token", statistics.mean([r["total"]["treat_tokens"] for r in w]) < statistics.mean([r["total"]["treat_tokens"] for r in snap])),
    ("工具/推理片段 0 回注", tool.get("ok") is True),
]
ok = True
for name, passed in checks:
    print(("PASS " if passed else "FAIL ") + name)
    ok = ok and passed
print(f"saving={saving*100:.1f}% latency_delta={lat_delta*100:.1f}% adaptive_tok={adaptive_tok:.1f} adaptive_lat={adaptive_lat:.1f}")
sys.exit(0 if ok else 1)
