#!/usr/bin/env python3
"""真实大会话注入级 A/B：取 04632603 会话的真实 user/assistant 文本，在 100/200/329 轮处
对比“完整历史”和“驿呈工作台”。控制组是真实历史，不是合成对话。"""
import json, os, pathlib, shutil, statistics, subprocess, time, urllib.request

BASE = pathlib.Path(__file__).resolve().parents[2]
EXE = BASE / "target" / "release" / "postrender.exe"
ROOT = BASE / "bench" / "flow-opt-20261223" / "work-real"
SRC = pathlib.Path(os.environ.get("DSH_SESSION_FILE", str(BASE.parent / "tmp" / "session.jsonl")))
DEEPSEEK = "https://api.deepseek.com/v1/chat/completions"


def key():
    if os.environ.get("DEEPSEEK_API_KEY"): return os.environ["DEEPSEEK_API_KEY"]
    home = os.environ.get("DSH_HOME")
    if not home: return ""
    p = pathlib.Path(home) / ".credentials.yaml"
    if not p.exists(): return ""
    for line in p.read_text(encoding="utf-8").splitlines():
        if line.strip().startswith("DEEPSEEK_API_KEY:"):
            return line.split(":", 1)[1].strip().strip("\"'")
    return ""


def start():
    ROOT.mkdir(parents=True, exist_ok=True)
    disc = ROOT / ".server.json"; disc.unlink(missing_ok=True)
    env = dict(os.environ, POSTRENDER_ROOT=str(ROOT))
    p = subprocess.Popen([str(EXE), "serve", "127.0.0.1:18310"], env=env,
                         stdout=subprocess.PIPE, stderr=subprocess.PIPE, text=True)
    for _ in range(200):
        if disc.exists(): break
        time.sleep(0.1)
    return p, json.loads(disc.read_text(encoding="utf-8"))


def post(d, path, payload):
    req = urllib.request.Request(f"http://127.0.0.1:{d['port']}{path}", data=json.dumps(payload).encode(),
        headers={"Content-Type": "application/json", "Authorization": "Bearer " + d.get("token", "")})
    return json.loads(urllib.request.urlopen(req, timeout=120).read())


def split_ctx(ctx):
    for m in ["### 本轮新增", "### 相关单元", "### 事实索引", "### 相关段"]:
        i = ctx.find(m)
        if i >= 0: return ctx[:i].rstrip(), ctx[i:]
    return "", ctx


def chat(prompt, system=None):
    msgs = []
    if system: msgs.append({"role": "system", "content": system})
    msgs.append({"role": "user", "content": prompt})
    body = {"model": "deepseek-flash", "temperature": 0, "max_tokens": 2048,
            "reasoning_effort": "low", "messages": msgs}
    req = urllib.request.Request(DEEPSEEK, data=json.dumps(body).encode(),
        headers={"Content-Type": "application/json", "Authorization": "Bearer " + key()})
    t0 = time.time(); r = json.loads(urllib.request.urlopen(req, timeout=240).read()); u = r.get("usage", {})
    cached = (u.get("prompt_tokens_details") or {}).get("cached_tokens", 0) or u.get("prompt_cache_hit_tokens", 0) or 0
    return {"text": r["choices"][0]["message"]["content"], "latency_ms": round((time.time() - t0) * 1000, 1),
            "prompt_tokens": u.get("prompt_tokens"), "cached_tokens": cached}


def rows_from_session(path):
    users, rows, cur = [], [], None
    for line in path.open(encoding="utf-8", errors="ignore"):
        try: e = json.loads(line)
        except Exception: continue
        t = e.get("type")
        if t == "user/message":
            src = e["data"].get("source", {}).get("kind")
            if src != "user": continue
            txt = "".join(b.get("text", "") for b in e["data"].get("content", []) if b.get("type") == "text").strip()
            if not txt: continue
            cur = {"user": txt, "answers": []}; rows.append(cur)
        elif t == "assistant/message" and cur is not None:
            txt = "".join(b.get("text", "") for b in e["data"].get("message", {}).get("content", []) if b.get("type") == "text").strip()
            if txt: cur["answers"].append(txt)
    return [{"user": r["user"], "assistant": "\n".join(r["answers"])} for r in rows]


def main():
    import argparse
    ap = argparse.ArgumentParser()
    ap.add_argument("--scale", type=int, default=1)
    ap.add_argument("--points", default="")
    ap.add_argument("--out", default="results-v6/ab-real-session.json")
    args = ap.parse_args()
    base_rows = rows_from_session(SRC)
    rows = []
    for k in range(max(1, args.scale)):
        for r in base_rows:
            rows.append({"user": f"[副本{k}] {r['user']}", "assistant": f"[副本{k}] {r['assistant']}"})
    print("real rows", len(rows), "chars", sum(len(r["user"]) + len(r["assistant"]) for r in rows), flush=True)
    if args.points:
        points = [int(x) for x in args.points.split(",") if x.strip()]
    else:
        points = [100, 200, len(rows) - 1]
    p, d = start(); results = []
    try:
        built = 0
        for idx in points:
            # idx = number of prior rows; query is rows[idx] (if exists), otherwise last
            while built < idx:
                r = rows[built]; post(d, "/render", {"chain": "real", "query": r["user"], "ingest_user": r["user"], "ingest_answer": r["assistant"]}); built += 1
            q = rows[idx]["user"] if idx < len(rows) else rows[-1]["user"]
            ctx = post(d, "/render", {"chain": "real", "query": q}).get("ctx", "")
            prefix, tail = split_ctx(ctx)
            history = "\n".join(f"用户：{x['user']}\n助手：{x['assistant']}" for x in rows[:idx])
            recent = "\n".join(f"用户：{x['user']}\n助手：{x['assistant']}" for x in rows[max(0, idx - 3):idx])
            control_prompt = f"以下是完整对话历史：\n{history}\n\n请只回答关键值，不要解释。问题：{q}"
            treat_prompt = f"【驿呈动态尾】\n{tail}\n\n最近对话：\n{recent}\n\n请只回答关键值，不要解释。问题：{q}"
            tsystem = ("【驿呈稳定前缀·已确认】\n" + prefix) if prefix else None
            c = chat(control_prompt); t = chat(treat_prompt, tsystem)
            results.append({"round": idx, "query": q, "control": c, "treat": t,
                            "control_chars": len(history), "treat_chars": len(ctx)})
            print("done", idx, "control_tokens", c["prompt_tokens"], "treat_tokens", t["prompt_tokens"], flush=True)
    finally:
        p.terminate()
        try: p.wait(timeout=5)
        except Exception: p.kill()

    def mean(g, k): return round(statistics.mean([r[k] for r in g]), 1)
    summary = {"rows": len(rows), "points": points,
               "control_tokens": mean([r["control"] for r in results], "prompt_tokens"),
               "treat_tokens": mean([r["treat"] for r in results], "prompt_tokens"),
               "control_latency": mean([r["control"] for r in results], "latency_ms"),
               "treat_latency": mean([r["treat"] for r in results], "latency_ms"),
               "control_cached": mean([r["control"] for r in results], "cached_tokens"),
               "treat_cached": mean([r["treat"] for r in results], "cached_tokens"),
               "rows_out": results}
    out = BASE / "bench" / "flow-opt-20261223" / args.out
    out.parent.mkdir(parents=True, exist_ok=True)
    out.write_text(json.dumps(summary, ensure_ascii=False, indent=2), encoding="utf-8")
    print(json.dumps({k: v for k, v in summary.items() if k != "rows_out"}, ensure_ascii=False, indent=2))


if __name__ == "__main__":
    main()
