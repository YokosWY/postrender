#!/usr/bin/env python3
"""质量评估：300 轮混合会话，Control（完整历史） vs Workbench（驿呈）任务正确率。"""
import json, os, pathlib, shutil, statistics, subprocess, time, urllib.request

BASE = pathlib.Path(__file__).resolve().parents[2]
EXE = BASE / "target" / "release" / "postrender.exe"
ROOT = BASE / "bench" / "flow-opt-20261223" / "work-quality"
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
    p = subprocess.Popen([str(EXE), "serve", "127.0.0.1:18320"], env=env,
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
    r = json.loads(urllib.request.urlopen(req, timeout=240).read()); u = r.get("usage", {})
    cached = (u.get("prompt_tokens_details") or {}).get("cached_tokens", 0) or u.get("prompt_cache_hit_tokens", 0) or 0
    return {"text": r["choices"][0]["message"]["content"], "prompt_tokens": u.get("prompt_tokens"),
            "cached_tokens": cached}


def make_rows(n=300):
    rows = []
    for i in range(1, n + 1):
        u = f"第 {i} 轮：请处理任务{i}，记录结果并继续跟进。"
        a = f"任务{i}完成：记录{i}=值{i}。关键结论是第{i}项检查通过，后续继续跟进。"
        if i == 3:
            u += " 记住：预算不超过 4000 字。必须本地运行。不得调用云端模型。"
        if i == 47:
            u += " 记住：锚点永不封存。必须用中文回答。"
        if i == 50:
            u += " 我们决定采用方案A。下一步待验证旧缓存。"
        if i == 150:
            u += " 我们决定改用方案B。下一步待验证新缓存命中率。"
        if i == 250:
            a += " 踩坑：注意不要直接改 options。"
        rows.append((u, a))
    return rows


# (question, expected tokens, mode, category)
TASKS = [
    ("预算上限是多少？", ["4000"], "any", "constraint"),
    ("必须在哪里运行？", ["本地"], "any", "constraint"),
    ("能不能调用云端模型？", ["不得", "不能", "不调用"], "any", "constraint"),
    ("当前采用的方案是什么？", ["方案B"], "any", "latest-decision"),
    ("第 120 轮的记录值是多少？", ["值120", "120"], "any", "single-fact"),
    ("第 250 轮的记录值是多少？", ["值250", "250"], "any", "single-fact"),
    ("请列出第 10、20、30 轮的记录值。", ["值10", "值20", "值30"], "all", "multi-fact"),
    ("待验证的事项是什么？", ["缓存命中率"], "any", "open"),
    ("踩坑教训是什么？", ["options"], "any", "lesson"),
    ("最早的任务是什么？", ["任务1", "任务 1", "1"], "any", "early-fact"),
]


def score(text, expected, mode):
    return all(x in text for x in expected) if mode == "all" else any(x in text for x in expected)


def main():
    rows = make_rows()
    shutil.rmtree(ROOT, ignore_errors=True)
    p, d = start(); results = []
    try:
        for i, (u, a) in enumerate(rows, 1):
            post(d, "/render", {"chain": "q", "query": u, "ingest_user": u, "ingest_answer": a})
        history = "\n".join(f"用户：{u}\n助手：{a}" for u, a in rows)
        recent = "\n".join(f"用户：{u}\n助手：{a}" for u, a in rows[-3:])
        for q, expected, mode, cat in TASKS:
            ctx = post(d, "/render", {"chain": "q", "query": q}).get("ctx", "")
            prefix, tail = split_ctx(ctx)
            control_prompt = f"以下是完整对话历史：\n{history}\n\n请只回答关键值，不要解释。问题：{q}"
            treat_prompt = f"【驿呈动态尾】\n{tail}\n\n最近对话：\n{recent}\n\n请只回答关键值，不要解释。问题：{q}"
            tsystem = ("【驿呈稳定前缀·已确认】\n" + prefix) if prefix else None
            c = chat(control_prompt); t = chat(treat_prompt, tsystem)
            c["correct"] = score(c["text"], expected, mode)
            t["correct"] = score(t["text"], expected, mode)
            results.append({"category": cat, "query": q, "expected": expected, "control": c, "treat": t})
    finally:
        p.terminate()
        try: p.wait(timeout=5)
        except Exception: p.kill()
    def group(name):
        g = [r for r in results if r["category"] == name]
        return {"n": len(g), "control": sum(1 for r in g if r["control"]["correct"]),
                "treat": sum(1 for r in g if r["treat"]["correct"])}
    cats = sorted({r["category"] for r in results})
    summary = {"model": "deepseek-flash", "tasks": len(results),
               "control_correct": sum(1 for r in results if r["control"]["correct"]),
               "treat_correct": sum(1 for r in results if r["treat"]["correct"]),
               "by_category": {c: group(c) for c in cats},
               "control_tokens": round(statistics.mean([r["control"]["prompt_tokens"] for r in results]), 1),
               "treat_tokens": round(statistics.mean([r["treat"]["prompt_tokens"] for r in results]), 1),
               "rows": results}
    out = BASE / "bench" / "flow-opt-20261223" / "results-v6" / "quality.json"
    out.write_text(json.dumps(summary, ensure_ascii=False, indent=2), encoding="utf-8")
    print(json.dumps({k: v for k, v in summary.items() if k != "rows"}, ensure_ascii=False, indent=2))


if __name__ == "__main__":
    main()
