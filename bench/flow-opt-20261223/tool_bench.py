#!/usr/bin/env python3
"""工具调用污染检查：assistant block 中的 reasoning/tool-call 不应进入 /render ctx。"""
import json, os, pathlib, shutil, subprocess, time, urllib.request

BASE = pathlib.Path(__file__).resolve().parents[2]
EXE = BASE / "target" / "release" / "postrender.exe"
ROOT = BASE / "bench" / "flow-opt-20261223" / "work-v4" / "tool"


def main():
    shutil.rmtree(ROOT, ignore_errors=True)
    (ROOT / "chain" / "memory").mkdir(parents=True, exist_ok=True)
    env = dict(os.environ, POSTRENDER_ROOT=str(ROOT))
    disc = ROOT / ".server.json"
    p = subprocess.Popen([str(EXE), "serve", "127.0.0.1:18209"], env=env,
                         stdout=subprocess.PIPE, stderr=subprocess.PIPE, text=True)
    try:
        for _ in range(100):
            if disc.exists(): break
            time.sleep(0.1)
        d = json.loads(disc.read_text())
        raw = ('[{"type":"reasoning","text":"should call tool"},'
               '{"type":"tool-call","id":"call_1","name":"ops_bash","arguments":"{}"},'
               '{"type":"text","text":"检查完成：记录50=值50"}]')
        req = urllib.request.Request(f"http://127.0.0.1:{d['port']}/render",
            data=json.dumps({"chain": "chain", "query": "第 50 轮的记录值？",
                             "ingest_user": "检查任务", "ingest_answer": raw}).encode(),
            headers={"Content-Type": "application/json", "Authorization": "Bearer " + d.get("token", "")})
        r = json.loads(urllib.request.urlopen(req, timeout=20).read())
        ctx = r.get("ctx", "")
        out = {"ok": ctx.count("tool-call") == 0 and ctx.count("reasoning") == 0,
               "ctx_chars": len(ctx), "tool_call_fragments": ctx.count("tool-call"),
               "reasoning_fragments": ctx.count("reasoning"),
               "has_answer": "记录50=值50" in ctx}
        (BASE / "bench" / "flow-opt-20261223" / "results-v4").mkdir(parents=True, exist_ok=True)
        (BASE / "bench" / "flow-opt-20261223" / "results-v4" / "tool.json").write_text(
            json.dumps(out, ensure_ascii=False, indent=2), encoding="utf-8")
        print(json.dumps(out, ensure_ascii=False, indent=2))
    finally:
        p.terminate()
        try: p.wait(timeout=5)
        except Exception: p.kill()


if __name__ == "__main__":
    main()
