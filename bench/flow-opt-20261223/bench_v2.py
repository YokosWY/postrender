#!/usr/bin/env python3
"""第二轮 bench：封存链路 / 锚点保留 / 段卡 expand。

用法：
  python bench/flow-opt-20261223/bench_v2.py --case c --out results-v2/c-baseline.json
"""
import argparse
import json
import os
import pathlib
import shutil
import subprocess
import time
import urllib.request

BASE = pathlib.Path(__file__).resolve().parents[2]
EXE = BASE / "target" / "release" / "postrender.exe"
WORK = BASE / "bench" / "flow-opt-20261223" / "work-v2"


def start_server(root: pathlib.Path, port: int):
    root.mkdir(parents=True, exist_ok=True)
    disc = root / ".server.json"
    try: disc.unlink()
    except FileNotFoundError: pass
    env = dict(os.environ, POSTRENDER_ROOT=str(root))
    p = subprocess.Popen([str(EXE), "serve", f"127.0.0.1:{port}"], env=env,
                         stdout=subprocess.PIPE, stderr=subprocess.PIPE, text=True)
    for _ in range(150):
        if disc.exists():
            break
        time.sleep(0.1)
    return p, json.loads(disc.read_text(encoding="utf-8"))


def post(d, path, payload):
    req = urllib.request.Request(
        f"http://127.0.0.1:{d['port']}{path}",
        data=json.dumps(payload).encode(),
        headers={"Content-Type": "application/json",
                 **({"Authorization": "Bearer " + d.get("token", "")} if d.get("token") else {})},
    )
    return json.loads(urllib.request.urlopen(req, timeout=30).read())


def case_c(root: pathlib.Path, port: int, pairs: int = 60, keep_recent: int = 4, rich: bool = False):
    shutil.rmtree(root, ignore_errors=True)
    p, d = start_server(root, port)
    messages = []
    for i in range(1, pairs + 1):
        user = f"第{i}轮：继续处理任务{i}，请给出结论。"
        if rich and i % 10 == 0:
            user += f" 我们决定采用方案{i}。下一步待验证缓存{i}。踩坑：注意配置{i}。"
        messages.append({"role": "user", "content": user})
        messages.append({"role": "assistant", "content": f"任务{i}完成：结果已记录，关键结论是第{i}项通过。" + ("说明" * 30)})
    # 关键约束放最前，测锚点是否在折叠后保留
    messages[0]["content"] += " 记住：预算不超过 4000 字。必须本地运行。"
    try:
        r = post(d, "/fold", {"chain": "chain-c", "messages": messages, "keep_recent": keep_recent})
    finally:
        p.terminate()
        try:
            p.wait(timeout=5)
        except Exception:
            p.kill()
    mem = root / "chain-c" / "memory"
    units = [json.loads(l) for l in (mem / "units.jsonl").read_text(encoding="utf-8").splitlines() if l.strip()] if (mem / "units.jsonl").exists() else []
    segs = [json.loads(l) for l in (mem / "segments.jsonl").read_text(encoding="utf-8").splitlines() if l.strip()] if (mem / "segments.jsonl").exists() else []
    anchors = [u for u in units if u.get("pinned") or u.get("kind") in ("constraint", "decision", "open")]
    sealed = [u for u in units if u.get("sealed")]
    # 段卡 expand 校验（重新起服务）
    expands_ok = 0
    p2, d2 = start_server(root, port + 1)
    try:
        for s in segs:
            try:
                e = post(d2, "/expand", {"chain": "chain-c", "id": s["seg_id"]})
                if e.get("ok") and e.get("text"):
                    expands_ok += 1
            except Exception:
                pass
    finally:
        p2.terminate()
        try:
            p2.wait(timeout=5)
        except Exception:
            p2.kill()
    return {
        "case": "c-fold",
        "messages": len(messages),
        "segments": len(segs),
        "seg_units": [len(s.get("unit_ids", [])) for s in segs],
        "units_total": len(units),
        "units_sealed": len(sealed),
        "units_active": len([u for u in units if u.get("status") == "active" and not u.get("sealed")]),
        "anchors": len(anchors),
        "anchors_sealed": len([u for u in anchors if u.get("sealed")]),
        "tokens_before": r.get("tokens_before"),
        "tokens_after": r.get("tokens_after"),
        "expand_ok": expands_ok,
        "out_messages": len(r.get("messages", [])),
    }


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--case", default="c", choices=["c"])
    ap.add_argument("--out", required=True)
    ap.add_argument("--pairs", type=int, default=60)
    ap.add_argument("--keep", type=int, default=4)
    ap.add_argument("--rich", action="store_true")
    args = ap.parse_args()
    out = pathlib.Path(args.out)
    out.parent.mkdir(parents=True, exist_ok=True)
    res = {"c": case_c(WORK / "c", 18160, args.pairs, args.keep, args.rich)}
    out.write_text(json.dumps(res, ensure_ascii=False, indent=2), encoding="utf-8")
    print(json.dumps(res, ensure_ascii=False, indent=2))


if __name__ == "__main__":
    main()
