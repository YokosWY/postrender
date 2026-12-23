#!/usr/bin/env python3
"""按 DeepSeek V4.1 Flash 官方价计算 A/B 的输入成本（元/次）。

官方 idle：cache hit 0.02 元/M，miss 1 元/M，output 4 元/M
官方 peak：cache hit 0.04 元/M，miss 2 元/M，output 8 元/M
输出成本两边相同，本表先只算输入成本。
"""
import json
import pathlib

BASE = pathlib.Path(__file__).resolve().parents[2]
D = BASE / "bench" / "flow-opt-20261223" / "results-v6"


def cost(prompt, cached, cache_price, miss_price):
    miss = prompt - cached
    return miss * miss_price / 1_000_000 + cached * cache_price / 1_000_000


def main():
    cases = {
        "100_control": (3888.4, 3712.0),
        "100_workbench": (735.1, 298.7),
        "100_adaptive": (1107.2, 810.7),
        "100_snapshot": (1027.1, 482.1),
        "200_control": (7688.4, 7551.4),
        "200_workbench": (735.1, 128.0),
        "200_adaptive": (1107.2, 810.7),
        "200_snapshot": (1027.1, 482.1),
    }
    out = {"pricing": {"idle": {"cache_hit": 0.02, "cache_miss": 1.0, "output": 4.0},
                        "peak": {"cache_hit": 0.04, "cache_miss": 2.0, "output": 8.0}},
           "cases": {}}
    for name, (p, c) in cases.items():
        out["cases"][name] = {
            "prompt_tokens": p, "cached_tokens": c, "cache_ratio": round(c / p, 3),
            "idle_input_yuan": round(cost(p, c, 0.02, 1.0), 8),
            "peak_input_yuan": round(cost(p, c, 0.04, 2.0), 8),
        }
    # break-even cache hit price fraction for workbench vs control
    for label, w, ctl in [("100", (735.1, 298.7), (3888.4, 3712.0)),
                          ("200", (735.1, 128.0), (7688.4, 7551.4))]:
        mw = w[0] - w[1]
        mc = ctl[0] - ctl[1]
        out[f"break_even_cache_price_fraction_{label}"] = round((mw - mc) / (ctl[1] - w[1]), 4)
    (BASE / "bench" / "flow-opt-20261223" / "results-v6" / "cost.json").write_text(
        json.dumps(out, ensure_ascii=False, indent=2), encoding="utf-8")
    print(json.dumps(out, ensure_ascii=False, indent=2))


if __name__ == "__main__":
    main()
