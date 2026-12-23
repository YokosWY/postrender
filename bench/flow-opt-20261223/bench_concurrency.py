#!/usr/bin/env python3
"""并发稳定性 bench：N 线程同时对 12k 单链发 /render，统计错误率与延迟。"""
import argparse
import concurrent.futures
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
WORK = BASE / "bench" / "flow-opt-20261223" / "work-v2"


def start_server(root, port):
    root.mkdir(parents=True, exist_ok=True)
    disc = root / ".server.json"
    try:
        disc.unlink()
    except FileNotFoundError:
        pass
    env = dict(os.environ, POSTRENDER_ROOT=str(root))
    p = subprocess.Popen([str(EXE), "serve", f"127.0.0.1:{port}"], env=env,
                         stdout=subprocess.PIPE, stderr=subprocess.PIPE, text=True)
    for _ in range(150):
        if disc.exists():
            break
        time.sleep(0.1)
    return p, json.loads(disc.read_text(encoding="utf-8"))


def make_units(root, n=12000):
    mem = root / "chain-d" / "memory"
    shutil.rmtree(root, ignore_errors=True)
    mem.mkdir(parents=True, exist_ok=True)
    with open(mem / "units.jsonl", "w", encoding="utf-8") as f:
        f.write(json.dumps({"id": "u-0", "kind": "constraint", "text": "必须本地运行，不能调用云端模型",
                            "refs": [], "importance": 1.0, "status": "active", "t_valid": 1, "pinned": True,
                            "sealed": False, "keywords": ["本地", "云端"], "vec": [], "scope": "global", "expires_at": 0},
                           ensure_ascii=False) + "\n")
        for i in range(1, n):
            f.write(json.dumps({"id": f"u-{i}", "kind": "fact",
                                "text": f"第{i}条事实：并发压测记录{i}，内容为普通历史事实。" + "补充" * 12,
                                "refs": [], "importance": 0.5, "status": "active", "t_valid": i,
                                "pinned": False, "sealed": False, "keywords": [f"事实{i}"], "vec": [],
                                "scope": "session", "expires_at": 0}, ensure_ascii=False) + "\n")


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--out", required=True)
    ap.add_argument("--threads", type=int, default=20)
    ap.add_argument("--reps", type=int, default=5)
    args = ap.parse_args()
    root = WORK / "d"
    make_units(root)
    p, d = start_server(root, 18170)
    lat, errors = [], 0
    lock = None

    def one(i):
        nonlocal errors
        t0 = time.time()
        try:
            req = urllib.request.Request(
                f"http://127.0.0.1:{d['port']}/render",
                data=json.dumps({"chain": "chain-d", "query": f"并发查询 {i}"}).encode(),
                headers={"Content-Type": "application/json",
                         "Authorization": "Bearer " + d.get("token", "")})
            urllib.request.urlopen(req, timeout=20).read()
        except Exception:
            errors += 1
        return (time.time() - t0) * 1000

    try:
        with concurrent.futures.ThreadPoolExecutor(max_workers=args.threads) as ex:
            futs = [ex.submit(one, i) for i in range(args.threads * args.reps)]
            lat = [f.result() for f in futs]
    finally:
        p.terminate()
        try:
            p.wait(timeout=5)
        except Exception:
            p.kill()
    res = {"case": "d-concurrency", "threads": args.threads, "requests": len(lat), "errors": errors,
           "p50_ms": round(statistics.median(lat), 1),
           "p95_ms": round(sorted(lat)[int(len(lat) * 0.95) - 1], 1),
           "max_ms": round(max(lat), 1)}
    pathlib.Path(args.out).parent.mkdir(parents=True, exist_ok=True)
    pathlib.Path(args.out).write_text(json.dumps(res, ensure_ascii=False, indent=2), encoding="utf-8")
    print(json.dumps(res, ensure_ascii=False, indent=2))


if __name__ == "__main__":
    main()
