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
    if (Array.isArray(c)) return c.map((p) => (typeof p === "string" ? p : (p?.type === "text" ? p?.text ?? "" : ""))).join("");
  }
  return "";
}

/** 只取 assistant 的 text 块；reasoning / tool-call / tool-result 一律不送去解构。 */
export function assistantText(m) {
  const c = m?.content;
  if (typeof c === "string") {
    const s = c.trim();
    if (s.startsWith("[") && s.endsWith("]")) {
      try {
        const arr = JSON.parse(s);
        if (Array.isArray(arr) && arr.every((b) => b && typeof b.type === "string")) {
          return arr.filter((b) => b.type === "text" && typeof b.text === "string").map((b) => b.text).join("\n");
        }
      } catch {}
    }
    return c;
  }
  if (Array.isArray(c)) {
    return c.filter((b) => b && b.type === "text" && typeof b.text === "string").map((b) => b.text).join("\n");
  }
  return "";
}

/** 同一用户轮的缓存键：session + 最后一条 user 消息 id + 文本哈希。 */
export function renderCacheKey(options) {
  const msgs = Array.isArray(options?.messages) ? options.messages : [];
  const sid = String(options?.sessionId ?? "");
  let lastUserId = "";
  for (let i = msgs.length - 1; i >= 0; i--) {
    if (msgs[i]?.role === "user") { lastUserId = String(msgs[i]?.id ?? ""); break; }
  }
  const raw = lastUserText(msgs);
  let h = 0;
  for (let i = 0; i < raw.length; i++) h = (h * 31 + raw.charCodeAt(i)) | 0;
  return sid + "|" + lastUserId + "|" + h;
}

/** content 统一成 block 数组（DSH 消息协议要求）。 */
function textBlocks(content) {
  if (Array.isArray(content)) return content;
  if (typeof content === "string") return [{ type: "text", text: content }];
  return [];
}

/** 去掉历史 assistant 的 reasoning/thinking 块：只保留最终文本和工具协议块。 */
export function stripReasoning(blocks) {
  if (!Array.isArray(blocks)) return [];
  return blocks.filter((b) => !(b && (b.type === "reasoning" || b.type === "thinking")));
}

/** 把 /render 的 ctx 切成稳定前缀（锚点+段卡）与动态尾（相关/事实索引/段）。 */
export function splitCtx(ctx) {
  const markers = ["### 本轮新增", "### 相关单元", "### 事实索引", "### 相关段"];
  let cut = -1;
  for (const m of markers) {
    const i = String(ctx || "").indexOf(m);
    if (i >= 0 && (cut < 0 || i < cut)) cut = i;
  }
  if (cut < 0) return { prefix: "", tail: String(ctx || "") };
  return { prefix: String(ctx).slice(0, cut).trimEnd(), tail: String(ctx).slice(cut) };
}

/** 取历史消息的全部文本（user/assistant/tool），用于成本路由的长度估算。 */
function historyText(messages) {
  if (!Array.isArray(messages)) return "";
  const parts = [];
  for (const m of messages) {
    const c = m?.content;
    if (typeof c === "string") parts.push(c);
    else if (Array.isArray(c)) {
      for (const b of c) {
        if (b && typeof b.text === "string" && (b.type === "text" || b.type === "tool-result")) parts.push(b.text);
        else if (typeof b === "string") parts.push(b);
      }
    }
  }
  return parts.join("\n");
}

/** 从 DSH TokenUsage 里取输入与缓存命中。 */
function usageOf(u) {
  if (!u) return null;
  const input = Number(u.inputTokens ?? u.prompt_tokens ?? u.promptTokens ?? 0);
  const cached = Number(u.cacheReadTokens ?? u.prompt_cache_hit_tokens
    ?? (u.prompt_tokens_details && u.prompt_tokens_details.cached_tokens) ?? 0);
  if (!(input > 0)) return null;
  return { input, cached, ratio: cached / input };
}

/** 成本路由判定：缓存命中率高且历史不太长 → 走全量历史。 */
export function shouldBypassUsage(usage, historyChars, config = {}) {
  if (!usage) return false;
  const input = Number(usage.inputTokens ?? usage.input ?? usage.prompt_tokens ?? 0);
  const cached = Number(usage.cacheReadTokens ?? usage.cached ?? usage.prompt_cache_hit_tokens
    ?? (usage.prompt_tokens_details && usage.prompt_tokens_details.cached_tokens) ?? 0);
  if (!(input > 0)) return false;
  const maxChars = Number(config.bypassHistoryChars ?? 20000);
  const minRatio = Number(config.cacheHotRatio ?? 0.85);
  return historyChars <= maxChars && cached / input >= minRatio;
}

/** 由 ctx 构造新 messages：稳定前缀进 system（缓存友好），动态尾并入当前 user。 */
export function buildMessages(options, ctxText, keepRecentArg = 6) {
  const msgs = Array.isArray(options.messages) ? options.messages : [];
  const sys = msgs.filter((m) => m?.role === "system").map((m) => ({ ...m, content: textBlocks(m.content) }));
  const keepRecent = Math.max(0, Number(keepRecentArg ?? 6));
  let lastUserIdx = -1;
  for (let i = msgs.length - 1; i >= 0; i--) { if (msgs[i]?.role === "user") { lastUserIdx = i; break; } }
  let start = Math.max(0, msgs.length - keepRecent);
  // 当前用户消息必须始终在 tail 里：否则工作台会被当成新的 user 指令重新注入
  if (lastUserIdx >= 0 && lastUserIdx < start) start = lastUserIdx;
  let tail = msgs.slice(start).filter((m) => m?.role !== "system");
  // 切片起点不能落在 tool 结果上：其 assistant tool-call 已被切掉会触发 "tool result has no matching call"
  while (tail.length && tail[0]?.role === "tool") tail.shift();
  tail = tail.map((m) => ({ ...m, content: stripReasoning(textBlocks(m.content)) }));
  const raw = lastUserText(options?.messages);
  const parts = splitCtx(ctxText);
  // 稳定前缀放 system：跨轮不变时 provider 可命中前缀缓存；动态尾放当前 user。
  if (parts.prefix) {
    sys.push({ role: "system", content: [{ type: "text", text: "【驿呈稳定前缀·已确认】\n" + parts.prefix }] });
  }
  const ctxBlock = {
    type: "text",
    text: "【驿呈上下文·动态尾】已列事实/决策视为已确认，不要重复检查；需要原文用 id expand。\n" + parts.tail,
  };
  let injected = false;
  for (let i = tail.length - 1; i >= 0; i--) {
    if (tail[i]?.role === "user" && lastUserText([tail[i]]) === raw) {
      tail[i] = { ...tail[i], content: [ctxBlock, ...textBlocks(tail[i].content)] };
      injected = true;
      break;
    }
  }
  if (!injected) tail.push({ role: "user", content: [ctxBlock, { type: "text", text: raw }] });
  return [...sys, ...tail];
}

export function apply(ctx, config = {}) {
  const stateDir = String(config.stateDir ?? path.join(config.cwd || process.cwd(), "out", "render"));
  const renderCache = new Map(); // sid + last user id/text hash -> {ctx, at}；同一用户轮的工具循环复用
  const lastUsage = new Map(); // sid -> {input, cached, ratio}
  const recordUsage = (sid, usage) => {
    const u = usageOf(usage);
    if (!sid || !u) return;
    lastUsage.set(sid, u);
    govLog("usage input=" + u.input + " cached=" + u.cached + " ratio=" + u.ratio.toFixed(3));
  };
  const watchUsage = (sid, result) => {
    if (!result) return result;
    if (typeof result[Symbol.asyncIterator] === "function") {
      return (async function* () {
        for await (const chunk of result) {
          if (chunk?.type === "usage") recordUsage(sid, chunk.usage);
          yield chunk;
        }
      })();
    }
    if (typeof result.then === "function") return result.then((r) => watchUsage(sid, r));
    return result;
  };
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

  /** 成本路由：估算 control 全历史 vs workbench ctx 的实际输入成本，选小的。 */
  function shouldUseWorkbenchByCost(msgs, ctxText, sid) {
    if (config.costRouter === false || config.costRouter === "off") return true;
    const u = lastUsage.get(sid);
    if (!u) return true;
    const hChars = historyText(msgs).length;
    // 中文约 0.55 token/char；workbench 缓存率按 30% 保守估计
    const hTok = hChars * 0.55;
    const wTok = String(ctxText || "").length * 0.55;
    const r = Math.max(0, Math.min(1, u.ratio || 0));
    const controlCost = hTok * (1 - r) + hTok * r * 0.02;
    const workCost = wTok * 0.7 + wTok * 0.3 * 0.02;
    return workCost < controlCost;
  }

  /** 取会话当前 messages 的工作台上下文（失败返回空串）。同一用户轮只 render 一次。 */
  function buildContextFor(options) {
    const raw = lastUserText(options?.messages);
    if (!raw.trim()) return "";
    const sid = String(options?.sessionId ?? "");
    if (!sid) return "";
    const msgs = Array.isArray(options.messages) ? options.messages : [];
    const cacheKey = renderCacheKey(options);
    const cached = renderCache.get(cacheKey);
    if (cached && Date.now() - cached.at < 300000) {
      govLog("cache hit chain=" + sid + " ctxlen=" + cached.ctx.length);
      return cached.ctx;
    }
    let iu = "", ia = "";
    for (let i = msgs.length - 1; i >= 0; i--) {
      if (msgs[i]?.role === "assistant") {
        ia = assistantText(msgs[i]);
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
    try {
      const st = JSON.parse(out || "{}")?.stats;
      if (st) govLog("render ms=" + st.render_ms + " chars=" + st.ctx_chars + " units=" + st.units);
    } catch {}
    if (!shouldUseWorkbenchByCost(msgs, ctxText, sid)) {
      const u = lastUsage.get(sid);
      govLog("cost pick=control chain=" + sid + " cacheRatio=" + (u ? u.ratio.toFixed(3) : "?") + " histChars=" + historyText(msgs).length + " ctxChars=" + ctxText.length);
      return "";
    }
    govLog("cost pick=workbench chain=" + sid + " histChars=" + historyText(msgs).length + " ctxChars=" + ctxText.length);
    renderCache.set(cacheKey, { ctx: ctxText, at: Date.now() });
    if (renderCache.size > 50) { const k = renderCache.keys().next().value; if (k) renderCache.delete(k); }
    return ctxText;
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
          const sid = String(options?.sessionId ?? "");
          try {
            const purpose = options?.purpose;
            if (purpose !== "compaction" && purpose !== "session-title" && options?.__postrenderRewritten !== true) {
              const ctxText = buildContextFor(options);
              if (ctxText) {
                const newOpts = { ...options, messages: buildMessages(options, ctxText, config.keepRecent), __postrenderRewritten: true };
                govLog("wrap chain=" + sid + " ctxlen=" + ctxText.length);
                return watchUsage(sid, orig.call(this, newOpts, ...rest));
              }
            }
          } catch (e) { govLog("wrap error " + String(e).slice(0, 160)); }
          return watchUsage(sid, orig.call(this, options, ...rest));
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
                const sid = String(options?.sessionId ?? "");
                try {
                  const purpose = options?.purpose;
                  if (purpose !== "compaction" && purpose !== "session-title" && options?.__postrenderRewritten !== true) {
                    const ctxText = buildContextFor(options);
                    if (ctxText) {
                      const newOpts = { ...options, messages: buildMessages(options, ctxText, config.keepRecent), __postrenderRewritten: true };
                      govLog("wrap chain=" + sid + " ctxlen=" + ctxText.length);
                      return watchUsage(sid, origPreparedStream(newOpts));
                    }
                  }
                } catch (e) { govLog("wrap error " + String(e).slice(0, 160)); }
                return watchUsage(sid, origPreparedStream(options));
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
        // 折叠必须保留最近消息：keep_recent=0 会把当前轮也折进段卡，模型下一轮无从接续
        const keepRecent = Math.max(1, Number(config.keepRecent ?? 6));
        const out = callApi("/fold", { chain: sid, messages: msgs, keep_recent: keepRecent }, 35000);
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
