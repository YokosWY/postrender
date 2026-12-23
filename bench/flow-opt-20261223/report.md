# 驿呈（postrender）流程优化 · 发现问题→修复→实测→迭代

日期：2026-12-23 10:37–10:55（Asia/Shanghai）  
目标：用可重复 bench 找瓶颈、改代码、再测；至少 3 轮迭代，质量/约束召回不降。  
约束：驿呈保持停用，不接入 DSH。

## 结论

3 轮迭代全部完成，最终门槛检查 6/6 PASS：

| 指标 | Baseline | Final | 变化 |
|---|---:|---:|---:|
| A 200 轮 ctx p50 / p95（字） | 1835 / 2218 | **1296 / 1768** | **-29% / -20%** |
| A 200 轮 render p50 / p95（ms） | 99 / 123 | **60 / 83** | **-39% / -33%** |
| A 400 轮 ctx p95（字） | — | 1778 | 不随轮数增长 |
| B 12k 单元 wall p50 / p95（ms） | 161 / 192 | **48 / 96** | **-70% / -50%** |
| 约束召回（约束出现后） | 1.0 | **1.0** | 不降 |
| 质量回归（8 题） | 8/8 | **8/8** | 不降 |

## Bench 设计（可复跑）

- **Case A 长会话增长**：合成 200/400 轮中文会话，每轮 ingest user+answer；第 3、47 轮注入 5 条硬约束；记录每轮 `ctx_chars`、`render_ms`、约束是否仍在 ctx、事实索引条数；每 20 轮做一次 8 连发工具循环。
- **Case B 12k 单元**：写 12,000 条 units（1 条约束 + 11,999 条 70 字事实），10 次 `/render`，测墙钟与约束召回。
- **质量回归**：8 个固定问题（预算、运行方式、云端、锚点、语言、第 120/180 轮、最早任务），检查答案关键词是否出现在 ctx。
- 门槛：`check.py` 断言 constraint=1.0、quality=8/8、A ctx_p95≤1800、A render_p95≤120、B wall_p95≤150。

复跑：

```bash
cd postrender
cargo build --release --offline
python bench/flow-opt-20261223/bench.py --case all --out bench/flow-opt-20261223/results/final.json
python bench/flow-opt-20261223/check.py bench/flow-opt-20261223/results/final.json
```

## 迭代记录

### Baseline（优化前）

- A：ctx p50 1835 / p95 2218；render p50 99 / p95 123ms；质量 8/8。
- B：12k 单元 wall p50 161 / p95 192ms；ctx 1713。
- 发现两个明确瓶颈：
  1. `search_units` 和 `search_segments` 每次 render 各调一次 `embed(query)`（bge-m3 远端），同一 query 重复两次；工具循环每一步再来一遍。
  2. `search_units` 每次对全部 units 重新 `kws(text)` 切关键词；12k 单元时是主要开销。

### 迭代 1：embedding LRU 缓存

- 改动：`lib.rs` 加 256 条 `embed_cache`，同文本直接复用；`render_json` 返回 `stats.embed_fallbacks`。
- 实测：A render p50 **99→61ms**、p95 **123→91ms**；B p50 **161→129ms**；质量 8/8、约束 1.0。
- 结果文件：`results/iter1-embed-cache.json`。

### 迭代 2：关键词复用（12k 单元）

- 改动：`search_units` 的 BM25 docs 直接用 `Unit.keywords`（建单元时已算），只有旧数据缺 keywords 才回退 `kws(text)`。
- 实测：B wall p50 **129→56ms**、p95 **171→112ms**；A p50 61→59ms；质量 8/8。
- 结果文件：`results/iter2-keyword-reuse.json`。

### 迭代 3：事实索引 20→10（参数扫描）

- 对比 `POSTRENDER_FACT_INDEX_MAX=10 / 20 / 40`（A 200 轮）：

| index max | ctx p50 | ctx p95 | 质量 |
|---:|---:|---:|---:|
| 10 | 1276 | 1724 | 8/8 |
| 20（原默认） | 1835 | 2218 | 8/8 |
| 40 | 2823 | 3207 | 8/8 |

- 结论：20→10 质量不降、ctx p50 降 30%；40 只增上下文。默认改为 **10**。
- 结果文件：`results/iter3-index10.json`、`iter3-index40.json`。

### 规模复核（400 轮）

- A 400 轮：ctx p50 1395 / p95 **1778**（与 200 轮 p95 基本持平，上下文有界）；render p50 91 / p95 133ms（随 units 线性增长但可控）；质量 8/8、约束 1.0。
- 结果文件：`results/final-400rounds.json`。

### 迭代 4：约束关键词扩展

- 发现：规则版只认“必须/不要/不得/记住…”，“不能调用云端模型”这类“不能”句不会被抽成 constraint（bench 早期因此约束召回为 0）。
- 改动：`deconstruct_rule` 关键词加 `不能 / 禁止 / 只能`；单测 `rule_deconstruct_extracts_cannot_as_constraint`。
- 实测：`cargo test` **5 passed**；bench 用“不得”口径，指标不变（质量 8/8、约束 1.0）。
- 结果文件：`results/final.json`（最新）。

### 迭代 5：事实索引改为「相关优先 + 新近」

- 发现：索引按 importance 排序；真实长会话中所有 fact 常同 importance，等于永远只列最早 10 条，越新的产出越看不到。
- 改动：`build_tail` 事实索引排序 = 相关单元命中顺序 > `t_valid` 新→旧 > importance。
- 实测：ctx p50 1276→1296、p95 1724→1768（+2.5%，可接受）；render p95 96→83ms；质量 8/8、约束 1.0。
- 结果文件：`results/final.json`。

## 发现的产品边界

1. **规则版解构只认关键词**：已补 `不能 / 禁止 / 只能`；仍建议后续接模型版 `deconstruct()` 覆盖更复杂的约束表达。
2. **事实索引是“全量页表”**：即使降到 10 条，仍是按 importance 排序，不是按当前 query 相关度。本轮质量没受影响，是因为 `相关单元` 已覆盖；长会话下建议下一轮把索引改成“相关 top N + 最近 N”。
3. **插件缓存未在真实 DSH 里跑过**：驿呈仍停用；本轮只验证了服务端 render 性能与 JS 纯函数（`buildMessages`/`assistantText`），插件级 `renderCache` 的命中率要等启用后看 `.gov.log` 的 `cache hit`。

## 改动文件

- `src/lib.rs`：embed LRU、关键词复用、`POSTRENDER_FACT_INDEX_MAX` 默认 10、事实索引注释。
- `src/main.rs`：`/render` 返回 `stats.embed_fallbacks`。
- `README.md`：环境变量默认值 20→10。
- `bench/flow-opt-20261223/bench.py`、`check.py`、`results/*.json`。

## 回滚

- `src/lib.rs.bak-20261223-pre-toolreplay`
- `dsh-plugin/lib/index.js.bak-20261223-pre-toolreplay`
- `C:\Users\Yokos\bin\postrender.exe.bak-20261223-pre-toolreplay`

驿呈保持停用：8138 未监听、`@local/dsh-postrender` 未进 DSH bundles。
