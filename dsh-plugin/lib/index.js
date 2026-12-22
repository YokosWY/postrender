/**
 * @local/dsh-postrender — 驿呈（postrender）DSH 插件。
 * 上下文治理：① 注入改写（工作台） ② 窗口折叠（compaction 接管）。不依赖任何编排器。
 */
import fs from "node:fs";
import path from "node:path";
import { spawn, spawnSync } from "node:child_process";

export const name = "@local/dsh-postrender";
export const inject = [];

function lastUserText(messages) {
  if (!Array.isArray(messages)) return "";
  for (let i = messages.length - 1; i >= 0; i--) {
    const m = messages[i];
    if (m?.role !== "user") continue;
    const c = m.content;
    if (typeof c === "string") return c;
    if (Array.isArray(c)) return c.map((p) => (typeof p === "string" ? p : p?.text ?? "")).join("");
  }
  return "";
}

export function apply(ctx, config = {}) {
  const endpoint = String(config.endpoint ?? "http://127.0.0.1:8138").replace(/\/+$/, "");
  const govOn = () => config.contextGovernor !== false;
  const stateDir = String(config.stateDir ?? path.join(config.cwd || process.cwd(), "out", "render"));
  const govLog = (m) => {
    try { fs.mkdirSync(stateDir, { recursive: true }); fs.appendFileSync(path.join(stateDir, ".gov.log"), new Date().toISOString() + " " + m + "\n"); } catch {}
  };
  // 服务不在则拉起（fail-open）
  try {
    fetch(endpoint + "/health").catch(() => {
      if (!config.exec) return;
      try {
        const u = new URL(endpoint);
        const child = spawn(String(config.exec), ["serve", u.host], { cwd: config.cwd || undefined, detached: true, stdio: "ignore" });
        child.unref();
      } catch {}
    });
  } catch {}

  const dispose = ctx.on("llm/stream", (options, next) => {
    try {
      if (!govOn()) return next();
      if (options?.purpose === "session-title") return next();
      const sid = String(options?.sessionId ?? "");
      if (!sid) return next();

      if (options?.purpose === "compaction") {
        const msgs = Array.isArray(options.messages) ? options.messages : [];
        const rr = spawnSync("curl", ["-s", "-m", "30", "-H", "content-type: application/json", "--data-binary", "@-", endpoint + "/fold"],
          { encoding: "utf8", input: JSON.stringify({ chain: sid, messages: msgs, keep_recent: 0 }), timeout: 35000 });
        let txt = "";
        try { const j = JSON.parse(rr.stdout || "{}"); for (const m of (j.messages || [])) if (m.role === "user" && typeof m.content === "string") txt += m.content + "\n"; } catch {}
        if (txt.trim()) {
          govLog("compaction fold chain=" + sid + " len=" + txt.length);
          return (async function* () {
            yield { type: "block-start", index: 0, blockType: "text" };
            yield { type: "text-delta", index: 0, text: txt };
            yield { type: "block-end", index: 0, block: { type: "text", text: txt } };
            yield { type: "finish", reason: { kind: "stop" } };
          })();
        }
        return next();
      }

      const raw = lastUserText(options?.messages);
      if (!raw.trim()) return next();
      const msgs = Array.isArray(options.messages) ? options.messages : [];
      let iu = "", ia = "";
      for (let i = msgs.length - 1; i >= 0; i--) {
        if (msgs[i]?.role === "assistant") {
          ia = typeof msgs[i].content === "string" ? msgs[i].content : JSON.stringify(msgs[i].content ?? "");
          for (let k = i - 1; k >= 0; k--) { if (msgs[k]?.role === "user") { iu = lastUserText([msgs[k]]); break; } }
          break;
        }
      }
      const r = spawnSync("curl", ["-s", "-m", "20", "-H", "content-type: application/json", "--data-binary", "@-", endpoint + "/render"],
        { encoding: "utf8", input: JSON.stringify({ chain: sid, query: raw, ingest_user: iu, ingest_answer: ia }), timeout: 25000 });
      const ctxText = JSON.parse(r.stdout || "{}")?.ctx || "";
      if (ctxText) {
        const sys = msgs.filter((m) => m?.role === "system");
        const lastUser = msgs[msgs.length - 1];
        options.messages = [...sys,
          { role: "user", content: "【驿呈上下文】\n" + ctxText },
          lastUser?.role === "user" ? lastUser : { role: "user", content: raw }];
      }
      govLog("call chain=" + sid + " ctxlen=" + ctxText.length);
    } catch (e) { govLog("error " + String(e).slice(0, 160)); }
    return next();
  });

  return { dispose };
}
