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
