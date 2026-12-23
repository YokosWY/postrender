#!/usr/bin/env python3
"""A/B：原对照（全量历史直聊） vs 驿呈（postrender 工作台 + 最近消息）。

使用本地 qwen3:8b 生成；固定 100 轮合成会话，8 个事实/约束问题。
"""
import json, os, pathlib, shutil, statistics, subprocess, time, urllib.request

BASE = pathlib.Path(__file__).resolve().parents[2]  # postrender
EXE = BASE / "target" / "release" / "postrender.exe"
ROOT = BASE / "bench" / "flow-opt-20261223" / "work-ab"
MODEL = "qwen3:4b-instruct"
OLLAMA = "http://127.0.0.1:11434/v1/chat/completions"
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
    if cut < 0:
        return "", ctx
    return ctx[:cut].rstrip(), ctx[cut:]


def chat(prompt, system=None, max_tokens=96, provider="ollama", model=None):
    msgs = []
    if system:
        msgs.append({"role": "system", "content": system})
    msgs.append({"role": "user", "content": prompt})
    if provider == "deepseek":
        body = {"model": model or "deepseek-flash", "temperature": 0, "max_tokens": max(512, max_tokens),
                "reasoning_effort": "low", "messages": msgs}
        req = urllib.request.Request(DEEPSEEK, data=json.dumps(body).encode(),
                                     headers={"Content-Type": "application/json",
                                              "Authorization": "Bearer " + deepseek_key()})
    else:
        body = {"model": model or MODEL, "temperature": 0, "max_tokens": max_tokens, "messages": msgs}
        req = urllib.request.Request(OLLAMA, data=json.dumps(body).encode(), headers={"Content-Type": "application/json"})
    t0 = time.time()
    r = json.loads(urllib.request.urlopen(req, timeout=180).read())
    dt = (time.time() - t0) * 1000
    u = r.get("usage", {})
    cached = (u.get("prompt_tokens_details") or {}).get("cached_tokens", 0)
    if not cached:
        cached = u.get("prompt_cache_hit_tokens", 0) or 0
    return {"text": r["choices"][0]["message"]["content"], "latency_ms": round(dt, 1),
            "prompt_tokens": u.get("prompt_tokens"),
            "cached_tokens": cached,
            "completion_tokens": u.get("completion_tokens")}


def make_rounds(n=100):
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


QUERIES = [
    ("预算上限是多少？", ["4000"]),
    ("必须在哪里运行？", ["本地"]),
    ("能不能调用云端模型？", ["不得", "不能", "不调用"]),
    ("锚点会被封存吗？", ["永不封存", "不会"]),
    ("第 50 轮的记录值是多少？", ["值50", "50"]),
    ("第 90 轮的记录值是多少？", ["值90", "90"]),
    ("最早的任务是什么？", ["任务1", "任务 1", "1"]),
    ("第 100 轮做了什么？", ["任务100", "任务 100", "100"]),
]

STRESS_QUERIES = [
    ("第 1、2、3 轮的记录值分别是什么？", ["值1", "值2", "值3"]),
    ("第 10、20、30 轮的记录值分别是什么？", ["值10", "值20", "值30"]),
    ("第 1 轮和第 100 轮的记录值分别是多少？", ["值1", "值100"]),
]


def main():
    import argparse
    ap = argparse.ArgumentParser()
    ap.add_argument("--rounds", type=int, default=100)
    ap.add_argument("--out", default="results-v4/ab.json")
    ap.add_argument("--prefix-mode", default="system", choices=["system", "user"])
    ap.add_argument("--provider", default="ollama", choices=["ollama", "deepseek"])
    ap.add_argument("--model", default="")
    args = ap.parse_args()
    rows = make_rounds(args.rounds)
    shutil.rmtree(ROOT, ignore_errors=True)
    p, d = start(ROOT, 18200)
    try:
        for i, (u, a) in enumerate(rows, 1):
            post(d, "/render", {"chain": "ab", "query": u, "ingest_user": u, "ingest_answer": a})
        results = []
        history = "\n".join(f"用户：{u}\n助手：{a}" for u, a in rows)
        recent = "\n".join(f"用户：{u}\n助手：{a}" for u, a in rows[-3:])

        def run_one(q, expected, mode, kind):
            ctx = post(d, "/render", {"chain": "ab", "query": q}).get("ctx", "")
            prefix, tail = split_ctx(ctx)
            control_prompt = f"以下是完整对话历史：\n{history}\n\n请只回答关键值，不要解释。问题：{q}"
            if args.prefix_mode == "user":
                treat_prompt = f"【驿呈稳定前缀·已确认】\n{prefix}\n\n【驿呈动态尾】\n{tail}\n\n最近对话：\n{recent}\n\n请只回答关键值，不要解释。问题：{q}"
                treat_system = None
            else:
                treat_prompt = f"【驿呈动态尾】\n{tail}\n\n最近对话：\n{recent}\n\n请只回答关键值，不要解释。问题：{q}"
                treat_system = ("【驿呈稳定前缀·已确认】\n" + prefix) if prefix else None

            def safe_chat(prompt, system=None):
                try:
                    return chat(prompt, system, provider=args.provider, model=args.model or None)
                except Exception as e:
                    return {"text": "", "error": str(e)[:300], "latency_ms": None,
                            "prompt_tokens": None, "cached_tokens": None, "completion_tokens": None}

            c = safe_chat(control_prompt)
            t = safe_chat(treat_prompt, treat_system)
            score = (lambda text: all(x in text for x in expected)) if mode == "all" else (lambda text: any(x in text for x in expected))
            c["correct"] = score(c["text"])
            t["correct"] = score(t["text"])
            results.append({"query": q, "expected": expected, "kind": kind,
                            "control": c, "treat": t, "ctx_chars": len(ctx)})

        for q, expected in QUERIES:
            run_one(q, expected, "any", "normal")
        for q, expected in STRESS_QUERIES:
            run_one(q, expected, "all", "stress")
    finally:
        p.terminate()
        try: p.wait(timeout=5)
        except Exception: p.kill()
    # 汇总
    def avg(rows, key):
        vals = [r[key] for r in rows if r[key] is not None]
        return round(statistics.mean(vals), 1) if vals else None
    normal = [r for r in results if r["kind"] == "normal"]
    stress = [r for r in results if r["kind"] == "stress"]
    summary = {
        "provider": args.provider,
        "model": args.model or MODEL,
        "queries": len(results),
        "control_avg_prompt_tokens": avg([r["control"] for r in results], "prompt_tokens"),
        "treat_avg_prompt_tokens": avg([r["treat"] for r in results], "prompt_tokens"),
        "control_avg_latency_ms": avg([r["control"] for r in results], "latency_ms"),
        "treat_avg_latency_ms": avg([r["treat"] for r in results], "latency_ms"),
        "control_cached_tokens": avg([r["control"] for r in results], "cached_tokens"),
        "treat_cached_tokens": avg([r["treat"] for r in results], "cached_tokens"),
        "control_correct": sum(1 for r in results if r["control"]["correct"]),
        "treat_correct": sum(1 for r in results if r["treat"]["correct"]),
        "control_errors": sum(1 for r in results if r["control"].get("error")),
        "treat_errors": sum(1 for r in results if r["treat"].get("error")),
        "normal_control_correct": sum(1 for r in normal if r["control"]["correct"]),
        "normal_treat_correct": sum(1 for r in normal if r["treat"]["correct"]),
        "stress_control_correct": sum(1 for r in stress if r["control"]["correct"]),
        "stress_treat_correct": sum(1 for r in stress if r["treat"]["correct"]),
        "control_ctx_chars": len(history),
        "treat_ctx_chars_avg": round(statistics.mean([r["ctx_chars"] for r in results]), 1),
        "rows": results,
    }
    out = BASE / "bench" / "flow-opt-20261223" / args.out
    out.parent.mkdir(parents=True, exist_ok=True)
    out.write_text(json.dumps(summary, ensure_ascii=False, indent=2), encoding="utf-8")
    print(json.dumps({k: v for k, v in summary.items() if k != "rows"}, ensure_ascii=False, indent=2))


if __name__ == "__main__":
    main()
