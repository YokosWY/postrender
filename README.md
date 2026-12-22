# postrender（驿呈）

**上下文治理引擎** — 让模型在长会话里只看到该看的东西。

驿呈把对话拆成有类型的意义单元（锚点 / 决策 / 事实 / 产出 / 未决），按当前请求重构出「工作台」注入给模型；窗口过大时把旧消息折叠成锚点 + 段卡，原文留在链库可按需取回。注入与压缩，由同一套机制完成。

## 它解决什么

- 长会话上下文越滚越大 → 每轮只注入锚点 + 段卡 + 相关单元（工作台），token 大幅下降
- 摘要式压缩会丢约束、会漂移 → 硬约束/决策逐字保留（锚点永不封存），可展开取回原文
- 各家 agent 各自为战 → 独立服务（HTTP / MCP / DSH 插件），不依赖任何宿主

## 核心机制

- **解构**：把一轮对话拆成 `intent / constraint / decision / fact / artifact / open / lesson` 七类意义单元；锚点类单元（constraint/decision/open）逐字校验，原文找不到即降级为 fact。
- **重构「工作台」**：按当前请求组装上下文 —— 锚点层 + 段卡 + 相关单元 + 新单元。分成**稳定前缀**（锚点/段卡，只追加不重排，利于前缀缓存）与**动态尾**，按窗口阈值触发重建。
- **窗口折叠**：窗口占用到阈值时把最老的非锚点消息折叠成「锚点块 + 段卡块 + 最近消息」，原文进链库（blob/unit_ids），可 `expand` 取回；锚点永不封存，超容量时旧锚点归档成段。
- **检索**：BM25（中文 bigram）+ 向量（bge-m3）混合打分；`search` / `expand` 按需回取原文。
- **会话链**：段卡有序成链，带 `unit_ids` 与向量；同一约束/决策语义相近时新替代旧（旧标 invalid），锚点带 TTL。
- **固定注入层**：工具 / 技能 / MCP 目录（名 + 一行描述 + 标签），完整 schema 按需 `load_tool`；目录瘦身与结果结构化。

## 快速开始（独立运行）

```bash
# 构建（或下载 Release 单文件）
cargo build --release

# HTTP 服务（默认 127.0.0.1:8138）
postrender serve 127.0.0.1:8138

# MCP stdio（Claude Code / Cursor / Codex 等接入）
postrender mcp

# 打印数据根与用法
postrender init
```

MCP 配置示例：

```json
{ "mcpServers": { "postrender": { "command": "postrender", "args": ["mcp"] } } }
```

MCP 工具：`postrender_context`（注入工作台）、`postrender_fold`（窗口折叠）、`postrender_search`、`postrender_expand`。

### DSH 插件

`dsh-plugin/` 是 DSH 宿主插件（`@local/dsh-postrender`）：

- **注入**：每次 `llm/stream` 调用 `/render`，用工作台替换出站历史（保留 system 与最后一条用户消息）；
- **窗口折叠**：DSH 发起 compaction 时调用 `/fold`，用「锚点 + 段卡」当摘要写回，让会话真正变小；
- 独立于任何编排器；`cordis.patch.yml` 里 `contextGovernor` 为总开关；服务地址通过数据根的 `.server.json` 发现（动态端口 + 随机 token），端口占用时自动退回随机空闲端口。

## API

| 方法 | 路径 | 说明 |
|---|---|---|
| GET | `/health` | 健康检查 |
| POST | `/render` | `{chain, query, ingest_user?, ingest_answer?}` → 工作台上下文 |
| POST | `/fold` | `{chain, messages, keep_recent?}` → 折叠后的 messages + 前后 token 估算 |
| POST | `/search` | `{chain, query, k?}` → 单元与段卡命中 |
| POST | `/expand` | `{chain, id}` → 按段 id 取回原文 |

## 环境变量

| 变量 | 默认 | 说明 |
|---|---|---|
| `POSTRENDER_ROOT` | `out/render` | 数据根目录 |
| `POSTRENDER_EMBED_URL` | `http://127.0.0.1:11434` | embedding 服务（Ollama 兼容） |
| `POSTRENDER_EMBED_MODEL` | `bge-m3` | embedding 模型 |
| `POSTRENDER_EMBED` | 未设 | 设 `0` 禁用远程 embedding，用本地哈希向量 |
| `POSTRENDER_SEAL_RATIO` / `POSTRENDER_SEAL_TARGET` | 按窗口分档 / `0.35` | 封存触发与目标 |
| `POSTRENDER_ANCHOR_CAP` | `40` | 锚点容量上限 |
| `POSTRENDER_CTX_REBUILD_ROUNDS` | `10` | 增量前缀强制重建间隔 |
| `POSTRENDER_DECISION_TTL_SECS` / `POSTRENDER_OPEN_TTL_SECS` | 7 天 / 1 天 | 锚点 TTL |

## 数据布局

```
<POSTRENDER_ROOT>/<chain_id>/memory/
  units.jsonl       # 意义单元
  segments.jsonl    # 段卡（会话链）
  ctx-state.json    # 增量前缀状态
  digest.json       # 最近摘要
```

## 设计取向

- **默认无需额外依赖**：无 LLM 也能用规则解构；embedding 可选，不配则本地哈希向量；
- **可逆**：折叠/封存都保留原文引用，可 expand；
- **缓存友好**：稳定前缀只追加不重排，变动内容只在动态尾；
- **锚点优先**：约束逐字保留，永不封存。

## 状态

v0.1.0（上下文治理核心 + 独立 HTTP/MCP + DSH 插件）。
