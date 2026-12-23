#!/usr/bin/env python3
"""成本路由：在 cache-hot / cache-cold 两种真实情况下选 control 或 workbench。"""
import json
import pathlib

BASE = pathlib.Path(__file__).resolve().parents[2]
OUT = BASE / "bench" / "flow-opt-20261223" / "results-v6" / "cost-router.json"
IDLE = {"hit": 0.02, "miss": 1.0, "out": 4.0}


def cost(prompt, cached):
    miss = prompt - cached
    return miss * IDLE["miss"] / 1e6 + cached * IDLE["hit"] / 1e6


def main():
    # 100/200 轮实测 prompt/cached
    cases = {
        "100": {"control": (3888.4, 3712.0), "workbench": (735.1, 298.7)},
        "200": {"control": (7688.4, 7551.4), "workbench": (735.1, 128.0)},
    }
    result = {}
    for label, c in cases.items():
        hot = {
            "control": cost(*c["control"]),
            "workbench": cost(*c["workbench"]),
            "choose": "control",
        }
        # cache-cold：同一 prompt 全部未命中
        cold = {
            "control": cost(c["control"][0], 0),
            "workbench": cost(c["workbench"][0], 0),
            "choose": "workbench",
        }
        result[label] = {"cache_hot": hot, "cache_cold": cold,
                         "cold_saving_x": round(cold["control"] / cold["workbench"], 2)}
    OUT.write_text(json.dumps(result, ensure_ascii=False, indent=2), encoding="utf-8")
    print(json.dumps(result, ensure_ascii=False, indent=2))


if __name__ == "__main__":
    main()
