/**
 * @local/dsh-postrender — 驿呈（postrender）DSH 插件。
 * 上下文治理：① 注入改写（工作台） ② 窗口折叠（compaction 接管）。不依赖任何编排器。
 *
 * DSH 的 llm/stream options 是 deep-frozen 的，不能就地改 messages；
 * 注入通过包装 llm 服务（cordis inject ["llm"]）构造新 options 对象完成；
 * compaction 用 llm/stream 钩子返回 fold 流。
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
  const stateDir = String(config.stateDir ?? path.join(config.cwd || process.cwd(), "out", "render"));
  const govLog = (m) => {
    try { fs.mkdirSync(stateDir, { recursive: true }); fs.appendFileSync(path.join(stateDir, ".gov.log"), new Date().toISOString() + " " + m + "\n"); } catch {}
  };
  const discPath = path.join(stateDir, ".server.json");
  const readDisc = () => {
    try { const j = JSON.parse(fs.readFileSync(discPath, "utf8")); if (j && j.port) return j; } catch {}
    return null;
  };
  const endpointNow = () => {
    const d = readDisc();
    if (d) return { ep: "http://127.0.0.1:" + d.port, tok: String(d.token || "") };
    if (config.endpoint) return { ep: String(config.endpoint).replace(/\/+$/, ""), tok: "" };
    return null;
  };
  function spawnServe() {
    if (!config.exec) return;
    try { const c = spawn(String(config.exec), ["serve"], { cwd: config.cwd || undefined, detached: true, stdio: "ignore" }); c.unref(); } catch {}
  }
  function waitDisc() {
    const sab = new Int32Array(new SharedArrayBuffer(4));
    let e = endpointNow();
    for (let k = 0; k < 60 && !e; k++) { Atomics.wait(sab, 0, 0, 50); e = endpointNow(); }
    return e;
  }
  function callApi(apiPath, payload, timeoutMs) {
    for (let attempt = 0; attempt < 2; attempt++) {
      let e = endpointNow();
      if (!e) { spawnServe(); e = waitDisc(); if (!e) { const sb = new Int32Array(new SharedArrayBuffer(4)); Atomics.wait(sb, 0, 0, 600); e = endpointNow(); } }
      if (!e) return "";
      const args = ["-s", "-m", String(Math.max(1, Math.round(timeoutMs / 1000))), "-H", "content-type: application/json"];
      if (e.tok) args.push("-H", "Authorization: Bearer " + e.tok);
      args.push("--noproxy", "*", "--data-binary", "@-", e.ep + apiPath);
      const r = spawnSync("curl", args, { encoding: "utf8", input: JSON.stringify(payload), timeout: timeoutMs });
      const out = r.stdout || "";
      if (out.trim()) return out;
      if (attempt === 0) { spawnServe(); const sb2 = new Int32Array(new SharedArrayBuffer(4)); Atomics.wait(sb2, 0, 0, 800); }
    }
    return "";
  }

  /** 取会话当前 messages 的工作台上下文（失败返回空串）。 */
  function buildContextFor(options) {
    const raw = lastUserText(options?.messages);
    if (!raw.trim()) return "";
    const sid = String(options?.sessionId ?? "");
    if (!sid) return "";
    const msgs = Array.isArray(options.messages) ? options.messages : [];
    let iu = "", ia = "";
    for (let i = msgs.length - 1; i >= 0; i--) {
      if (msgs[i]?.role === "assistant") {
        ia = typeof msgs[i].content === "string" ? msgs[i].content : JSON.stringify(msgs[i].content ?? "");
        for (let k = i - 1; k >= 0; k--) { if (msgs[k]?.role === "user") { iu = lastUserText([msgs[k]]); break; } }
        break;
      }
    }
    const out = callApi("/render", { chain: sid, query: raw, ingest_user: iu, ingest_answer: ia }, 25000);
    let ctxText = JSON.parse(out || "{}")?.ctx || "";
    if (!ctxText) return "";
    const probeCall = (ctx) => {
      try { const pj = JSON.parse(callApi("/probe", { chain: sid, ctx, query: raw }, 8000) || "{}"); return pj.ok !== false; } catch { return true; }
    };
    if (!probeCall(ctxText)) {
      govLog("probe fail -> retry budget 4000");
      const out2 = callApi("/render", { chain: sid, query: raw, budget: 4000 }, 25000);
      const c2 = JSON.parse(out2 || "{}")?.ctx || "";
      if (c2 && probeCall(c2)) { ctxText = c2; govLog("probe relax ok"); }
      else { govLog("probe fail twice -> fallback raw"); return ""; }
    }
    return ctxText;
  }

  /** 由 ctx 构造新 messages：system 保留 + 工作台 + 最近 keepRecent 条原文。 */
  function buildMessages(options, ctxText) {
    const msgs = Array.isArray(options.messages) ? options.messages : [];
    const sys = msgs.filter((m) => m?.role === "system");
    const keepRecent = Math.max(0, Number(config.keepRecent ?? 6));
    let tail = msgs.slice(Math.max(0, msgs.length - keepRecent)).filter((m) => m?.role !== "system");
    const raw = lastUserText(options?.messages);
    if (!tail.length) tail = [{ role: "user", content: raw }];
    return [...sys, { role: "user", content: "【驿呈上下文】\n" + ctxText }, ...tail];
  }

  // ---- 注入：包装 llm 服务的 stream（需 cordis inject ["llm"]）----
  let wrapped = false;
  function installWrap(target) {
    try {
      const llm = target?.llm;
      if (!llm || typeof llm.stream !== "function") return;
      if (llm.__postrenderWrapped) { wrapped = true; return; }
      // 实例 + 原型都打补丁（ctx.llm 可能每次返回不同的绑定代理，实例属性会丢）
      const proto = Object.getPrototypeOf(llm);
      const targets = [llm];
      if (proto && typeof proto.stream === "function") targets.push(proto);
      let patched = 0;
      for (const t of targets) {
        if (!t || typeof t.stream !== "function") continue;
        if (t.__postrenderWrapped) continue;
        const orig = t.stream;
        t.stream = function (options, ...rest) {
          try {
            const purpose = options?.purpose;
            if (purpose !== "compaction" && purpose !== "session-title" && options?.__postrenderRewritten !== true) {
              const ctxText = buildContextFor(options);
              if (ctxText) {
                const newOpts = { ...options, messages: buildMessages(options, ctxText), __postrenderRewritten: true };
                govLog("wrap chain=" + String(options?.sessionId ?? "") + " ctxlen=" + ctxText.length);
                return orig.call(this, newOpts, ...rest);
              }
            }
          } catch (e) { govLog("wrap error " + String(e).slice(0, 160)); }
          return orig.call(this, options, ...rest);
        };
        try { Object.defineProperty(t, "__postrenderWrapped", { value: true, configurable: true }); } catch {}
        patched++;
      }
      let patchedPrep = 0;
      for (const t of targets) {
        if (!t || typeof t.prepareCall !== "function" || t.__postrenderPrepWrapped) continue;
        const origPrep = t.prepareCall;
        t.prepareCall = async function (config, signal, configure) {
          const res = await origPrep.call(this, config, signal, configure);
          try {
            if (res && typeof res.stream === "function") {
              const origPreparedStream = res.stream;
              return { ...res, stream: (options) => {
                try {
                  const purpose = options?.purpose;
                  if (purpose !== "compaction" && purpose !== "session-title" && options?.__postrenderRewritten !== true) {
                    const ctxText = buildContextFor(options);
                    if (ctxText) {
                      const newOpts = { ...options, messages: buildMessages(options, ctxText), __postrenderRewritten: true };
                      govLog("wrap chain=" + String(options?.sessionId ?? "") + " ctxlen=" + ctxText.length);
                      return origPreparedStream(newOpts);
                    }
                  }
                } catch (e) { govLog("wrap error " + String(e).slice(0, 160)); }
                return origPreparedStream(options);
              }};
            }
          } catch (e) { govLog("prepare wrap error " + String(e).slice(0, 160)); }
          return res;
        };
        try { Object.defineProperty(t, "__postrenderPrepWrapped", { value: true, configurable: true }); } catch {}
        patchedPrep++;
      }
      wrapped = patched > 0 || patchedPrep > 0;
      govLog("llm wrapped stream=" + patched + " prepareCall=" + patchedPrep + " hasProto=" + !!(proto && proto.stream));
    } catch (e) { govLog("wrap install error " + String(e).slice(0, 160)); }
  }
  try {
    if (typeof ctx.inject === "function") ctx.inject(["llm"], (inner) => installWrap(inner));
    else installWrap(ctx);
  } catch (e) { govLog("inject llm error " + String(e).slice(0, 160)); }

  const dispose = ctx.on("llm/stream", (options, next) => {
    try {
      if (options?.purpose === "session-title") return next();
      if (options?.__postrenderRewritten === true) return next();
      const sid = String(options?.sessionId ?? "");
      if (!sid) return next();

      if (options?.purpose === "compaction") {
        const msgs = Array.isArray(options.messages) ? options.messages : [];
        const out = callApi("/fold", { chain: sid, messages: msgs, keep_recent: 0 }, 35000);
        let txt = "";
        try {
          const j = JSON.parse(out || "{}");
          for (const m of (j.messages || [])) if (m.role === "user" && typeof m.content === "string") txt += m.content + "\n";
        } catch {}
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
    } catch (e) { govLog("error " + String(e).slice(0, 160)); }
    return next();
  });

  return { dispose };
}
