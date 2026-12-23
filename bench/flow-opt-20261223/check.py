#!/usr/bin/env python3
"""对 bench 结果做门槛检查；退出码非 0 = 回归。"""
import json
import sys
import pathlib

p = pathlib.Path(sys.argv[1])
data = json.loads(p.read_text(encoding="utf-8"))
a = data.get("a", {})
b = data.get("b", {})
checks = [
    ("A constraint_recall >= 1.0", a.get("constraint_recall", 0) >= 1.0),
    ("A quality_hits == quality_total", a.get("quality_hits") == a.get("quality_total")),
    ("A ctx_chars_p95 <= 1800", a.get("ctx_chars_p95", 99999) <= 1800),
    ("A render_ms_p95 <= 120", a.get("render_ms_p95", 99999) <= 120),
    ("B constraint_recall", b.get("constraint_recall") is True),
    ("B wall_ms_p95 <= 150", b.get("wall_ms_p95", 99999) <= 150),
]
ok = True
for name, passed in checks:
    print(("PASS " if passed else "FAIL ") + name)
    ok = ok and passed
sys.exit(0 if ok else 1)
