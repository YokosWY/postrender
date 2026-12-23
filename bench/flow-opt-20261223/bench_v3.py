#!/usr/bin/env python3
"""第三轮 bench：auto-seal 长跑 + 段卡 topic 可读性。"""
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
WORK = BASE / "bench" / "flow-opt-20261223" / "work-v3"


def start(root, port, extra_env=None):
    root.mkdir(parents=True, exist_ok=True)
    disc = root / ".server.json"
    try:
        disc.unlink()
    except FileNotFoundError:
        pass
    env = dict(os.environ, POSTRENDER_ROOT=str(root), **(extra_env or {}))
    p = subprocess.Popen([str(EXE), "serve", f"127.0.0.1:{port}"], env=env,
                         stdout=subprocess.PIPE, stderr=subprocess.PIPE, text=True)
    for _ in range(200):
        if disc.exists():
            break
        time.sleep(0.1)
    return p, json.loads(disc.read_text(encoding="utf-8"))


def post(d, path, payload):
    req = urllib.request.Request(
        f"http://127.0.0.1:{d['port']}{path}",
        data=json.dumps(payload).encode(),
        headers={"Content-Type": "application/json",
                 **({"Authorization": "Bearer " + d.get("token", "")} if d.get("token") else {})})
    return json.loads(urllib.request.urlopen(req, timeout=60).read())


def write_units(root, n=10000):
    mem = root / "chain-auto" / "memory"
    shutil.rmtree(root, ignore_errors=True)
    mem.mkdir(parents=True, exist_ok=True)
    kinds = ["fact"] * (n - 31) + ["constraint"] + ["decision"] * 20 + ["open"] * 10
    with open(mem / "units.jsonl", "w", encoding="utf-8") as f:
        for i, kind in enumerate(kinds):
            if kind == "constraint":
                text = "必须本地运行"
            elif kind == "decision":
                text = f"决定采用第{i}号方案，保持接口稳定"
            elif kind == "open":
                text = f"待验证第{i}项缓存的命中率"
            else:
                text = f"第{i}条事实：项目记录编号{i}，内容是一段用于长跑压测的普通历史事实。" + "补充" * 10
            f.write(json.dumps({"id": f"u-{i}", "kind": kind, "text": text, "refs": [],
                                "importance": 1.0 if kind == "constraint" else 0.5,
                                "status": "active", "t_valid": i, "pinned": kind == "constraint",
                                "sealed": False, "keywords": [f"词{i}"], "vec": [],
                                "scope": "global" if kind == "constraint" else "session",
                                "expires_at": 0}, ensure_ascii=False) + "\n")


def case_auto(root, port, n_units=10000, renders=25):
    write_units(root, n_units)
    p, d = start(root, port, {"POSTRENDER_AUTO_SEAL": "1", "POSTRENDER_WINDOW_TOKENS": "100000",
                              "POSTRENDER_SEG_MAX_UNITS": "500"})
    rows = []
    try:
        for i in range(renders):
            t0 = time.time()
            r = post(d, "/render", {"chain": "chain-auto", "query": f"第{i}次检查"})
            rows.append({"i": i, "wall_ms": (time.time() - t0) * 1000,
                         "ctx_chars": r.get("stats", {}).get("ctx_chars"),
                         "render_ms": r.get("stats", {}).get("render_ms")})
    finally:
        p.terminate()
        try:
            p.wait(timeout=5)
        except Exception:
            p.kill()
    mem = root / "chain-auto" / "memory"
    segs = [json.loads(l) for l in (mem / "segments.jsonl").read_text(encoding="utf-8").splitlines() if l.strip()] if (mem / "segments.jsonl").exists() else []
    units = [json.loads(l) for l in (mem / "units.jsonl").read_text(encoding="utf-8").splitlines() if l.strip()]
    anchors = [u for u in units if u.get("pinned") or u.get("kind") in ("constraint", "decision", "open")]
    topic_ok = 0
    for s in segs:
        t = s.get("topic", "")
        if 30 <= len(t) <= 220 and "[" in t and "]" in t:
            topic_ok += 1
    # expand first segment
    expand_len = 0
    try:
        p2, d2 = start(root, port + 1, {})
        try:
            e = post(d2, "/expand", {"chain": "chain-auto", "id": segs[0]["seg_id"]}) if segs else {}
            expand_len = len(e.get("text", ""))
        finally:
            p2.terminate()
    except Exception:
        pass
    vals = [r["render_ms"] for r in rows if r["render_ms"] is not None]
    return {
        "case": "e-auto-seal",
        "units": n_units,
        "renders": renders,
        "segments": len(segs),
        "seg_sizes": [len(s.get("unit_ids", [])) for s in segs],
        "max_seg_units": max([len(s.get("unit_ids", [])) for s in segs] or [0]),
        "anchors": len(anchors),
        "anchors_sealed": len([u for u in anchors if u.get("sealed")]),
        "topic_ok": topic_ok,
        "expand_first_len": expand_len,
        "render_ms_p50": round(statistics.median(vals), 1) if vals else None,
        "render_ms_p95": round(sorted(vals)[int(len(vals) * 0.95) - 1], 1) if vals else None,
        "ctx_chars_p50": round(statistics.median([r["ctx_chars"] for r in rows]), 1),
        "ctx_chars_max": max(r["ctx_chars"] for r in rows),
        "rows": rows,
    }


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--out", required=True)
    ap.add_argument("--units", type=int, default=10000)
    ap.add_argument("--renders", type=int, default=25)
    args = ap.parse_args()
    out = pathlib.Path(args.out)
    out.parent.mkdir(parents=True, exist_ok=True)
    res = {"e": case_auto(WORK / "e", 18190, args.units, args.renders)}
    out.write_text(json.dumps(res, ensure_ascii=False, indent=2), encoding="utf-8")
    print(json.dumps({k: v for k, v in res["e"].items() if k != "rows"}, ensure_ascii=False, indent=2))


if __name__ == "__main__":
    main()
