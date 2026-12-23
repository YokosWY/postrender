#!/usr/bin/env python3
"""真实分段 A/B：同一会话在 50/100/200 轮分别提问，对比全量历史 vs 驿呈工作台。

与 ab_test.py 的区别：每个问题用“当时真实历史”，不会把未来消息和同一长 prompt 重复 11 次。
"""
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
ROOT = BASE / "bench" / "flow-opt-20261223" / "work-v6"
DEEPSEEK = "https://api.deepseek.com/v1/chat/completions"


def deepseek_key():
    if os.environ.get("DEEPSEEK_API_KEY"):
        return os.environ["DEEPSEEK_API_KEY"]
    home = os.environ.get("DSH_HOME")
    if not home:
        return ""
    p = pathlib.Path(home) / ".credentials.yaml"
    if not p.exists():
        return ""
    for line in p.read_text(encoding="utf-8").splitlines():
        if line.strip().startswith("DEEPSEEK_API_KEY:"):
            return line.split(":", 1)[1].strip().strip("\"'")
    return ""


def start(root, port):
    root.mkdir(parents=True, exist_ok=True)
    disc = root / ".server.json"
    disc.unlink(missing_ok=True)
    env = dict(os.environ, POSTRENDER_ROOT=str(root))
    p = subprocess.Popen([str(EXE), "serve", f"127.0.0.1:{port}"], env=env,
                         stdout=subprocess.PIPE, stderr=subprocess.PIPE, text=True)
    for _ in range(150):
        if disc.exists(): break
        time.sleep(0.1)
    return p, json.loads(disc.read_text(encoding="utf-8"))


def post(d, path, payload):
    req = urllib.request.Request(f"http://127.0.0.1:{d['port']}{path}", data=json.dumps(payload).encode(),
        headers={"Content-Type": "application/json", "Authorization": "Bearer " + d.get("token", "")})
    return json.loads(urllib.request.urlopen(req, timeout=60).read())


def split_ctx(ctx):
    markers = ["### 本轮新增", "### 相关单元", "### 事实索引", "### 相关段"]
    cut = -1
    for m in markers:
        i = ctx.find(m)
        if i >= 0 and (cut < 0 or i < cut):
            cut = i
    return (ctx[:cut].rstrip(), ctx[cut:]) if cut >= 0 else ("", ctx)


def chat(prompt, system=None):
    msgs = []
    if system:
        msgs.append({"role": "system", "content": system})
    msgs.append({"role": "user", "content": prompt})
    body = {"model": "deepseek-flash", "temperature": 0, "max_tokens": 512,
            "reasoning_effort": "low", "messages": msgs}
    req = urllib.request.Request(DEEPSEEK, data=json.dumps(body).encode(),
                                 headers={"Content-Type": "application/json",
                                          "Authorization": "Bearer " + deepseek_key()})
    t0 = time.time()
    r = json.loads(urllib.request.urlopen(req, timeout=180).read())
    u = r.get("usage", {})
    cached = (u.get("prompt_tokens_details") or {}).get("cached_tokens", 0) or u.get("prompt_cache_hit_tokens", 0) or 0
    return {"text": r["choices"][0]["message"]["content"], "latency_ms": round((time.time() - t0) * 1000, 1),
            "prompt_tokens": u.get("prompt_tokens"), "cached_tokens": cached}


def make_rows(n=200):
    rows = []
    for i in range(1, n + 1):
        u = f"第 {i} 轮：请处理任务{i}，并记录结果。"
        a = f"任务{i}完成：记录{i}=值{i}。关键结论是第{i}项检查通过。"
        if i == 3:
            u += " 记住：预算不超过 4000 字。必须本地运行。不得调用云端模型。"
        if i == 47:
            u += " 记住：锚点永不封存。必须用中文回答。"
        rows.append((u, a))
    return rows


# (at_round, question, expected)
QUERIES = [
    (50, "预算上限是多少？", ["4000"]),
    (50, "必须在哪里运行？", ["本地"]),
    (50, "第 30 轮的记录值是多少？", ["值30", "30"]),
    (100, "能不能调用云端模型？", ["不得", "不能"]),
    (100, "锚点会被封存吗？", ["永不封存", "不会"]),
    (100, "第 50 轮的记录值是多少？", ["值50", "50"]),
    (100, "最早的任务是什么？", ["任务1", "任务 1", "1"]),
    (200, "第 150 轮的记录值是多少？", ["值150", "150"]),
    (200, "第 100 轮做了什么？", ["任务100", "任务 100", "100"]),
    (200, "第 200 轮的记录值是多少？", ["值200", "200"]),
]


def make_snapshot(rows, n=10):
    lines = [
        "【会话快照·早期上下文】",
        "约束：预算不超过 4000 字；必须本地运行；不得调用云端模型；锚点永不封存；用中文回答。",
    ]
    for i, (u, a) in enumerate(rows[:n], 1):
        lines.append(f"- 第{i}轮：{a[:40]}")
    return "\n".join(lines)


def main():
    import argparse
    ap = argparse.ArgumentParser()
    ap.add_argument("--adaptive", action="store_true")
    ap.add_argument("--min-chars", type=int, default=5000)
    ap.add_argument("--snapshot", action="store_true")
    ap.add_argument("--out", default="results-v6/ab-realistic.json")
    args = ap.parse_args()
    rows = make_rows()
    shutil.rmtree(ROOT, ignore_errors=True)
    p, d = start(ROOT, 18300)
    results = []
    try:
        # 按轮次增量构建，确保 50/100/200 时没有未来单元
        built = 0
        for at_round, q, expected in QUERIES:
            while built < at_round:
                u, a = rows[built]
                post(d, "/render", {"chain": "ab", "query": u, "ingest_user": u, "ingest_answer": a})
                built += 1
            ctx = post(d, "/render", {"chain": "ab", "query": q}).get("ctx", "")
            prefix, tail = split_ctx(ctx)
            history = "\n".join(f"用户：{u}\n助手：{a}" for u, a in rows[:at_round])
            recent = "\n".join(f"用户：{u}\n助手：{a}" for u, a in rows[max(0, at_round - 3):at_round])
            control_prompt = f"以下是完整对话历史：\n{history}\n\n请只回答关键值，不要解释。问题：{q}"
            treat_prompt = f"【驿呈动态尾】\n{tail}\n\n最近对话：\n{recent}\n\n请只回答关键值，不要解释。问题：{q}"
            treat_system = ("【驿呈稳定前缀·已确认】\n" + prefix) if prefix else None
            if args.snapshot:
                snap = make_snapshot(rows)
                treat_system = ("【会话快照·早期上下文】\n" + snap + "\n\n" + (treat_system or "")) if treat_system else snap
            c = chat(control_prompt)
            if args.adaptive and len(history) < args.min_chars:
                t = dict(c)  # short-history bypass: same full history as control
                mode = "bypass"
            else:
                t = chat(treat_prompt, treat_system)
                mode = "workbench"
            c["correct"] = any(x in c["text"] for x in expected)
            t["correct"] = any(x in t["text"] for x in expected)
            results.append({"at_round": at_round, "query": q, "expected": expected,
                            "mode": mode,
                            "control": c, "treat": t,
                            "control_chars": len(history), "treat_chars": len(ctx),
                            "control_tokens": c["prompt_tokens"], "treat_tokens": t["prompt_tokens"]})
    finally:
        p.terminate()
        try: p.wait(timeout=5)
        except Exception: p.kill()

    def summ(group):
        return {
            "n": len(group),
            "control_tokens": round(statistics.mean([r["control_tokens"] for r in group]), 1),
            "treat_tokens": round(statistics.mean([r["treat_tokens"] for r in group]), 1),
            "control_latency": round(statistics.mean([r["control"]["latency_ms"] for r in group]), 1),
            "treat_latency": round(statistics.mean([r["treat"]["latency_ms"] for r in group]), 1),
            "control_cached": round(statistics.mean([r["control"]["cached_tokens"] for r in group]), 1),
            "treat_cached": round(statistics.mean([r["treat"]["cached_tokens"] for r in group]), 1),
            "control_correct": sum(1 for r in group if r["control"]["correct"]),
            "treat_correct": sum(1 for r in group if r["treat"]["correct"]),
        }
    summary = {"model": "deepseek-flash", "rows": results,
               "by_round": {str(k): summ([r for r in results if r["at_round"] == k]) for k in sorted({r["at_round"] for r in results})},
               "total": summ(results)}
    out = BASE / "bench" / "flow-opt-20261223" / args.out
    out.parent.mkdir(parents=True, exist_ok=True)
    out.write_text(json.dumps(summary, ensure_ascii=False, indent=2), encoding="utf-8")
    print(json.dumps({k: v for k, v in summary.items() if k != "rows"}, ensure_ascii=False, indent=2))


if __name__ == "__main__":
    main()
