# postrender（驿呈）

上下文治理引擎：**解构 → 重构 → 锚定段封存 → 会话链 → 检索 / 展开**，以及固定注入层（工具 / 技能 / MCP 目录）。

## 能力

- **解构**：把一轮对话拆成意义单元（intent / constraint / decision / fact / artifact / open / lesson）；锚点类单元逐字校验，找不到原文即降级。
- **重构**：按当前请求组装「工作台」——锚点层 + 段卡 + 相关单元；支持**稳定前缀 + 动态尾**的增量重构（利于前缀缓存）。
- **锚定段封存**：窗口占用到阈值时，把最老的非锚点单元封成段卡；锚点永不封存，超容量时旧锚点归档。
- **会话链**：段卡有序成链，保留 `unit_ids`，可 `expand` 取回原文。
- **检索**：BM25（中文 bigram）+ 向量（bge-m3）混合；按需 `search` / `expand`。
- **固定注入层**：工具 / 技能 / MCP 目录（名 + 一行描述 + 标签），完整 schema 按需 `load`；目录瘦身与结果结构化。

## 环境变量

| 变量 | 默认 | 说明 |
|---|---|---|
| `POSTRENDER_ROOT` | `out/render` | 数据根目录 |
| `POSTRENDER_EMBED_URL` | `http://127.0.0.1:11434` | embedding 服务（Ollama 兼容） |
| `POSTRENDER_EMBED_MODEL` | `bge-m3` | embedding 模型 |
| `POSTRENDER_EMBED` | 未设 | 设 `0` 时禁用远程 embedding，用本地哈希向量 |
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

## 状态

v0.1.0（骨架 + 上下文治理实现）。

## 快速开始（独立运行，无宿主依赖）

```bash
# 构建（或下载 Release 单文件）
cargo build --release
# HTTP 服务（默认 127.0.0.1:8138）
postrender serve 127.0.0.1:8138
# MCP stdio（Claude Code / Cursor / Codex 等直接接入）
postrender mcp
# 初始化提示（打印数据根与命令）
postrender init
```

MCP 配置（如 Claude Code）：

```json
{ "mcpServers": { "postrender": { "command": "postrender", "args": ["mcp"] } } }
```

- 本地默认运行：无 LLM 也能用规则解构；可接任意 OpenAI 兼容模型做解构；
- embedding 可选（`POSTRENDER_EMBED_URL` 指向 Ollama 等）；不配则本地哈希向量；
- 数据根：`POSTRENDER_ROOT`（默认 `./out/render`）。

## API

- `GET /health`
- `POST /render` `{chain, query, ingest_user?, ingest_answer?}` → 工作台上下文
- `POST /fold` `{chain, messages, keep_recent?}` → 折叠后的消息 + 前后 token
- `POST /search` `{chain, query, k?}` / `POST /expand` `{chain, id}`
