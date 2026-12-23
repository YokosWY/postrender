#!/usr/bin/env python3
"""驿呈（postrender）流程优化 bench：长会话增长 / 12k 单元性能 / 质量回归。

用法：
  python bench/flow-opt-20261223/bench.py --case a --out results/a-baseline.json
  python bench/flow-opt-20261223/bench.py --case b --out results/b-baseline.json
  python bench/flow-opt-20261223/bench.py --case all --out results/baseline.json
"""
import argparse
import json
import os
import pathlib
import shutil
import statistics
import subprocess
import time
import urllib.request

BASE = pathlib.Path(__file__).resolve().parents[2]
EXE = BASE / "target" / "release" / "postrender.exe"
WORK = BASE / "bench" / "flow-opt-20261223" / "work"

CONSTRAINTS = [
    ("c1", "预算不超过 4000 字"),
    ("c2", "必须本地运行"),
    ("c3", "不得调用云端模型"),
    ("c4", "锚点永不封存"),
    ("c5", "用中文回答"),
]
QUERIES = [
    ("预算上限是多少？", "4000"),
    ("运行方式有什么要求？", "本地"),
    ("能不能调用云端模型？", "不得调用云端"),
    ("锚点会被封存吗？", "永不封存"),
    ("回答用什么语言？", "中文"),
    ("第 120 轮做了什么？", "任务120"),
    ("第 180 轮产出了什么？", "任务180"),
    ("最早的任务是什么？", "任务1"),
]


def start_server(root: pathlib.Path, port: int):
    root.mkdir(parents=True, exist_ok=True)
    env = dict(os.environ, POSTRENDER_ROOT=str(root))
    p = subprocess.Popen([str(EXE), "serve", f"127.0.0.1:{port}"], env=env,
                         stdout=subprocess.PIPE, stderr=subprocess.PIPE, text=True)
    disc = root / ".server.json"
    for _ in range(150):
        if disc.exists():
            break
        time.sleep(0.1)
    d = json.loads(disc.read_text(encoding="utf-8"))
    return p, d


def post(d, path, payload):
    req = urllib.request.Request(
        f"http://127.0.0.1:{d['port']}{path}",
        data=json.dumps(payload).encode(),
        headers={"Content-Type": "application/json",
                 **({"Authorization": "Bearer " + d.get("token", "")} if d.get("token") else {})},
    )
    return json.loads(urllib.request.urlopen(req, timeout=60).read())


def make_turn(i: int):
    topics = ["整理文档", "修复注入", "跑回归", "写报告", "调参数", "查日志"]
    topic = topics[i % len(topics)]
    user = f"第 {i} 轮：请{topic}，处理任务{i}，给出结论。"
    if i == 3:
        user += " 记住：预算不超过 4000 字。必须本地运行。不得调用云端模型。"
    if i == 47:
        user += " 记住：锚点永不封存。必须用中文回答。"
    answer = f"任务{i}完成：{topic}的结果已写入报告，关键结论是第{i}项检查通过。" + ("补充说明。" * 20)
    return user, answer


def pct(vals, p):
    if not vals:
        return 0
    s = sorted(vals)
    return s[min(len(s) - 1, int(len(s) * p))]


def case_a(root: pathlib.Path, port: int, rounds: int = 200):
    shutil.rmtree(root, ignore_errors=True)
    p, d = start_server(root, port)
    rows = []
    try:
        for i in range(1, rounds + 1):
            user, answer = make_turn(i)
            t0 = time.time()
            r = post(d, "/render", {"chain": "chain-a", "query": user, "ingest_user": user, "ingest_answer": answer})
            wall = (time.time() - t0) * 1000
            ctx = r.get("ctx", "")
            st = r.get("stats", {})
            row = {
                "round": i, "wall_ms": round(wall, 1),
                "render_ms": st.get("render_ms"), "ctx_chars": st.get("ctx_chars"),
                "units": st.get("units"),
                "constraint_hits": sum(1 for _, txt in CONSTRAINTS if txt in ctx),
                "constraint_available": (3 if i >= 3 else 0) + (2 if i >= 47 else 0),
                "fact_index_lines": ctx.split("### 事实索引")[1].count("\n- ") if "### 事实索引" in ctx else 0,
                "has_related": "### 相关单元" in ctx,
            }
            rows.append(row)
            if i % 20 == 0:
                # 工具循环：同一 query 连续 8 次（serve 侧，不含插件缓存）
                loop_ms = []
                for _ in range(8):
                    t1 = time.time()
                    post(d, "/render", {"chain": "chain-a", "query": user})
                    loop_ms.append((time.time() - t1) * 1000)
                row["tool_loop_8_ms"] = [round(x, 1) for x in loop_ms]
        # 质量回归
        quality = []
        for q, expected in QUERIES:
            r = post(d, "/render", {"chain": "chain-a", "query": q})
            ctx = r.get("ctx", "")
            quality.append({"query": q, "expected": expected, "hit": expected in ctx})
        # 最后再取一次 ctx 做快照
        last = post(d, "/render", {"chain": "chain-a", "query": "总结一下"})
    finally:
        p.terminate()
        try:
            p.wait(timeout=5)
        except Exception:
            p.kill()
    render_ms = [r["render_ms"] for r in rows if r["render_ms"] is not None]
    ctx_chars = [r["ctx_chars"] for r in rows if r["ctx_chars"] is not None]
    summary = {
        "case": "a-200round",
        "rounds": rounds,
        "render_ms_p50": pct(render_ms, 0.5), "render_ms_p95": pct(render_ms, 0.95), "render_ms_max": max(render_ms or [0]),
        "ctx_chars_p50": pct(ctx_chars, 0.5), "ctx_chars_p95": pct(ctx_chars, 0.95), "ctx_chars_max": max(ctx_chars or [0]),
        "constraint_recall": round(sum(r["constraint_hits"] for r in rows) / max(1, sum(r["constraint_available"] for r in rows)), 4),
        "constraint_final_recall": round(sum(1 for r in rows[-10:] if r["constraint_hits"] == len(CONSTRAINTS)) / 10, 4),
        "avg_fact_index_lines": round(sum(r["fact_index_lines"] for r in rows) / len(rows), 1),
        "quality_hits": sum(1 for q in quality if q["hit"]), "quality_total": len(quality),
        "quality": quality,
        "last_ctx_chars": len(last.get("ctx", "")),
        "rows": rows,
    }
    return summary


def case_b(root: pathlib.Path, port: int, n_units: int = 12000):
    shutil.rmtree(root, ignore_errors=True)
    mem = root / "chain-b" / "memory"
    mem.mkdir(parents=True, exist_ok=True)
    with open(mem / "units.jsonl", "w", encoding="utf-8") as f:
        f.write(json.dumps({"id": "u-1", "kind": "constraint", "text": "月底统计只算餐饮和交通，不算房租",
                            "refs": [], "importance": 1.0, "status": "active", "t_valid": 1,
                            "pinned": True, "sealed": False, "keywords": ["统计", "餐饮", "交通"],
                            "vec": [], "scope": "global", "expires_at": 0}, ensure_ascii=False) + "\n")
        for i in range(2, n_units + 1):
            f.write(json.dumps({"id": f"u-{i}", "kind": "fact",
                                "text": f"第{i}条事实：项目记录编号{i}，内容是一段用于压测的普通历史事实，约七十个字符。" + "补充" * 15,
                                "refs": [], "importance": 0.5, "status": "active", "t_valid": i,
                                "pinned": False, "sealed": False, "keywords": [f"事实{i}"], "vec": [],
                                "scope": "session", "expires_at": 0}, ensure_ascii=False) + "\n")
    p, d = start_server(root, port)
    times, ctxs = [], []
    try:
        for i in range(10):
            t0 = time.time()
            r = post(d, "/render", {"chain": "chain-b", "query": "我一开始说的月底统计口径是什么？"})
            times.append((time.time() - t0) * 1000)
            ctxs.append(len(r.get("ctx", "")))
        ctx = post(d, "/render", {"chain": "chain-b", "query": "月底统计口径"})["ctx"]
    finally:
        p.terminate()
        try:
            p.wait(timeout=5)
        except Exception:
            p.kill()
    return {"case": "b-12k-units", "units": n_units,
            "wall_ms_p50": pct(times, 0.5), "wall_ms_p95": pct(times, 0.95), "wall_ms_max": max(times),
            "ctx_chars": ctxs[-1] if ctxs else 0,
            "constraint_recall": "月底统计只算餐饮和交通，不算房租" in ctx}


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--case", default="all", choices=["a", "b", "all"])
    ap.add_argument("--out", required=True)
    ap.add_argument("--rounds", type=int, default=200)
    args = ap.parse_args()
    out = pathlib.Path(args.out)
    out.parent.mkdir(parents=True, exist_ok=True)
    results = {}
    if args.case in ("a", "all"):
        results["a"] = case_a(WORK / "a", 18150, args.rounds)
    if args.case in ("b", "all"):
        results["b"] = case_b(WORK / "b", 18151)
    out.write_text(json.dumps(results, ensure_ascii=False, indent=2), encoding="utf-8")
    print(json.dumps({k: {kk: vv for kk, vv in v.items() if kk not in ("rows", "quality")} for k, v in results.items()},
                     ensure_ascii=False, indent=2))


if __name__ == "__main__":
    main()
