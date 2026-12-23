#!/usr/bin/env python3
"""质量门槛：Workbench 正确率不低于 Control，且 token 明显更低。"""
import json
import pathlib
import sys

p = pathlib.Path(__file__).resolve().parent / "results-v6" / "quality.json"
d = json.loads(p.read_text(encoding="utf-8"))
checks = [
    ("Control 10/10", d.get("control_correct") == 10),
    ("Workbench 10/10", d.get("treat_correct") == 10),
    ("Workbench 不超过 Control", d.get("treat_correct") >= d.get("control_correct")),
    ("Workbench tokens < Control 的 20%", d.get("treat_tokens", 1) < d.get("control_tokens", 0) * 0.2),
]
ok = True
for name, passed in checks:
    print(("PASS " if passed else "FAIL ") + name)
    ok = ok and passed
print(f"control_tokens={d.get('control_tokens')} treat_tokens={d.get('treat_tokens')}")
sys.exit(0 if ok else 1)
