# postrender（驿呈）

**长会话上下文治理引擎：稳定前缀 + 动态尾 + 可展开原文。**

驿呈把对话拆成有类型的意义单元，按当前请求重构一份「工作台」注入模型；窗口过大时把旧消息折叠成锚点 + 段卡，原文留在链库按需取回。目标不是“摘要”，而是让模型在长会话里只看到该看的东西，同时保留可追溯的原文。

> 当前版本：v0.1.0。独立 HTTP/MCP 服务可用；`dsh-plugin/` 是 DSH 宿主插件，默认不启用，不会自动接管真实会话。

## 为什么需要它

- 长会话上下文越来越大，每轮都重读全部历史，token 和延迟一起涨；
- 纯摘要压缩会丢约束、产生漂移，关键决策经常被“总结掉”；
- 不同 agent 各有一套上下文方案，难以复用。

驿呈的取舍：

- **锚点优先**：`constraint / decision / open` 逐字保留，永不封存；
- **工作台按需**：稳定前缀 + 动态尾，模型只读相关单元；
- **可逆**：折叠/封存保留 `unit_ids`，`expand` 可取回原文；
- **可独立部署**：HTTP、MCP、DSH 插件三种接入。

## 核心机制

- **解构**：把一轮对话拆成 `intent / constraint / decision / fact / artifact / open / lesson` 七类意义单元。锚点类单元做逐字校验，原文找不到就降级为 `fact`。
- **工作台重构**：按当前请求组装「锚点层 + 段卡 + 相关单元 + 新单元」。其中锚点/段卡是**稳定前缀**，相关单元/事实索引是**动态尾**；稳定前缀只追加不重排，优先命中 provider 前缀缓存。
- **窗口折叠**：窗口占用到阈值时，把最老的非锚点消息折成「锚点块 + 段卡块 + 最近消息」，原文按 `unit_ids` 保留，可 `expand` 取回；锚点永不封存。
- **检索**：BM25（中文 bigram）+ 向量（默认 bge-m3）混合；`search` / `expand` 按需回取。数字实体（`第N轮 / 记录N / 任务N`）有直查优先，避免多事实枚举漏项。
- **成本感知路由**：插件读取上一轮 `usage` 的缓存命中；按绝对输入成本估算选择「全量历史」或「Workbench」，避免只省 token 却多花钱。
- **工具调用清理**：只把 assistant 最终 `text` 落为意义单元，`reasoning` / `tool-call` / `tool-result` 不进入工作台；历史 `reasoning` 也会从 tail 清理，减少重复工具调用。

## 实测摘要

数据来自 `bench/flow-opt-20261223/` 的可重复 bench；不是营销数字，报告里有完整方法和限制。

| 场景 | 结果 |
|---|---|
| 500K 级大会话（648 轮 / 733,632 字符） | prompt tokens **-98.9%**、延迟 **-70.4%**、输入成本约 **57.7×** 更低 |
| 真实 324 轮会话（362,928 字符） | prompt tokens **-97.3%**、延迟 **-33.5%** |
| 300 轮混合质量题（10 题） | Control **10/10** vs Workbench **10/10**，Workbench prompt **-87.5%** |
| 20 并发 / 12k 单元 | 0 错误；`/render` p50 约 15.7ms（本地缓存态） |
| 成本路由 | cache-hot 选全量历史；cache-cold 选 Workbench；真实分段测试总成本比全量历史低 32.7% |

重要结论：**缓存热的短会话，全量历史可能更便宜**；驿呈不是无条件压缩，而是按成本路由。

## 快速开始

```bash
cargo build --release

# HTTP 服务（默认 127.0.0.1:8138；端口占用自动随机）
postrender serve 127.0.0.1:8138

# MCP stdio
postrender mcp

# 清理历史内部块 artifact
postrender sanitize all
```

MCP 配置：

```json
{ "mcpServers": { "postrender": { "command": "postrender", "args": ["mcp"] } } }
```

MCP 工具：`postrender_context`（工作台）、`postrender_fold`（窗口折叠）、`postrender_search`、`postrender_expand`。

## HTTP API

| 方法 | 路径 | 说明 |
|---|---|---|
| GET | `/health` | 健康检查 |
| POST | `/render` | `{chain, query, ingest_user?, ingest_answer?}` → `{ctx, stats}` |
| POST | `/fold` | `{chain, messages, keep_recent?}` → 折叠后的 messages 与 token 估算 |
| POST | `/search` | `{chain, query, k?}` → 单元/段卡命中 |
| POST | `/expand` | `{chain, id}` → 按段 id 取回原文 |

所有非 `/health` 请求必须带 `.server.json` 中的 `token`：

```bash
curl -H "Authorization: Bearer <token>" ...
```

## 环境变量

| 变量 | 默认 | 说明 |
|---|---|---|
| `POSTRENDER_ROOT` | `out/render` | 数据根目录 |
| `POSTRENDER_EMBED_URL` | `http://127.0.0.1:11434` | embedding 服务（Ollama 兼容） |
| `POSTRENDER_EMBED_MODEL` | `bge-m3` | embedding 模型 |
| `POSTRENDER_EMBED` | 未设 | 设 `0` 禁用远程 embedding，用本地哈希向量 |
| `POSTRENDER_SEAL_RATIO` / `_TARGET` | 按窗口分档 / `0.35` | 封存触发/目标 |
| `POSTRENDER_ANCHOR_CAP` | `40` | 锚点容量上限 |
| `POSTRENDER_CTX_REBUILD_ROUNDS` | `10` | 前缀强制重建间隔 |
| `POSTRENDER_FACT_INDEX_MAX` | `10` | 事实索引条数 |
| `POSTRENDER_AUTO_SEAL` / `_EVERY` | 未设 / `1` | 可选定期封存 |
| `POSTRENDER_WINDOW_TOKENS` | `100000` | auto-seal 窗口 |
| `POSTRENDER_SEG_MAX_UNITS` | `500` | 单段卡最大单元数 |
| `POSTRENDER_MAX_REQUEST` | `67108864` | HTTP 请求体上限（字节） |
| `POSTRENDER_DECONSTRUCT_URL` / `_MODEL` / `_KEY` | 未设 | 可选模型版解构 |

## DSH 插件

`dsh-plugin/` 提供 `@local/dsh-postrender`：

- 每次 `llm/stream` 调用 `/render`，用工作台替换出站历史；
- DSH compaction 时调用 `/fold`，把折叠结果写回；
- `contextGovernor` 为插件总开关；
- 通过数据根 `.server.json` 发现端口和 token；
- `costRouter` 默认开启，按缓存成本选全量历史或工作台。

**当前状态**：插件代码在仓库中，但本机 profile 没有把 `@local/dsh-postrender` 加入 bundles；驿呈默认停用，不会影响真实 DSH 会话。

## 安全状态

已修复并回归：

- `chain` 路径穿越：`chain_id_ok` 限制安全字符，越界请求返回 `invalid chain`；
- 并发 ingest 丢更新/JSONL 截断：写锁 + 临时文件原子替换；
- HTTP 大请求/慢请求：15s 读超时 + `POSTRENDER_MAX_REQUEST`。

仍未解决：

- **上下文信任边界**：用户/assistant 文本可能被提升为 system 前缀（prompt injection 风险）。需要给 unit 增加来源标记，只让真实用户 constraint 进入 system。
- `renderCacheKey` 是 32-bit JS hash；
- `token()` 不是密码学随机。

详见 [SECURITY.md](SECURITY.md)、[CODE-REVIEW.md](CODE-REVIEW.md) 和 [report-security.md](bench/flow-opt-20261223/report-security.md)。

## 目录结构

```
src/                  Rust 引擎（HTTP/MCP + 解构/折叠/检索）
dsh-plugin/           DSH 宿主插件
bench/flow-opt-20261223/  可重复 bench、成本/质量/安全报告
```

数据布局：

```
<POSTRENDER_ROOT>/<chain_id>/memory/
  units.jsonl
  segments.jsonl
  ctx-state.json
```

## 开发与验证

```bash
cargo test --offline          # 8 tests
cargo fmt --check
cargo build --release
```

bench 入口：

```bash
python bench/flow-opt-20261223/bench.py --case all
python bench/flow-opt-20261223/check_v6.py
python bench/flow-opt-20261223/check_quality.py
```

## 限制

- 真实 DSH 插件级 A/B（tool call 次数、compaction、provider 缓存）尚未完成；当前数据主要是 prompt/API 级。
- 大会话测试包含真实文本复制扩展，未包含完整 system prompt / tool schema，质量结论只适用于受控任务。
- `src/toolcatalog.rs` 是预留模块，当前 server/plugin 未接线。
- 没有发布 crates.io 包；没有 License 文件（如需要请先确定许可证）。

## 状态

v0.1.0：上下文治理核心 + HTTP/MCP + DSH 插件代码。驿呈默认停用，按需接入。
