# 驿呈第四轮：缓存友好注入（稳定前缀进 system）

日期：2026-12-23 18:36–18:50  
背景：A/B 发现驿呈 token 省 82%，但延迟反而 +21.8%（3 次 100 轮均值），主要因为工作台每次作为 user 消息变化，provider 无法复用前缀缓存。

## 机制

旧：`/render` 返回整段 `ctx`，`buildMessages` 把它全部塞进当前 user 消息 → 每轮 user 内容变化，长前缀无法缓存。

新：

1. `splitCtx(ctx)` 按 `### 本轮新增 / ### 相关单元 / ### 事实索引 / ### 相关段` 切分：
   - `prefix` = `## 稳定前缀` + 锚点 + 段卡（同 session 多数轮不变）
   - `tail` = 相关单元/事实索引/相关段（每 query 变）
2. `buildMessages`：
   - `prefix` 放进一条 **system** 消息（`【驿呈稳定前缀·已确认】`）
   - `tail` 放进当前 user 消息（`【驿呈上下文·动态尾】`）
   - 原 system 保留，当前 user 消息始终保留在 tail
3. 效果：同一 session 的 system 前缀跨轮稳定，provider 可命中前缀缓存；动态内容只在 user 尾。

## A/B 结果（3 次 100 轮均值，qwen3:4b-instruct）

| 注入方式 | prompt tokens | 延迟（原对照 vs 驿呈） | 常态正确 | 聚合正确 |
|---|---:|---:|---:|---:|
| 旧：全 ctx 进 user | 4,424.5 vs 778.8（-82.4%） | 478.9 vs 583.1（**+21.8%**） | 8/8 | 3/3 |
| 新：稳定前缀 system + 动态尾 user | 4,424.5 vs 791.1（-82.1%） | 461.1 vs 495.1（**+7.4%**） | 8/8 | 3/3 |

- 延迟差从 **+21.8% 压到 +7.4%**（改善 14.4 个百分点），但仍未绝对快于原对照。
- 第 4 次 `ab-cache`：原对照 861.8ms vs 驿呈 739.8ms（驿呈快 14.1%）；4 次均值 **561.3 vs 556.2（-0.9%，基本持平）**。单次波动大，不能宣称稳定更快。
- token/质量不变；200 轮原对照仍因上下文超限 11/11 HTTP 400，驿呈 11/11 正确。
- `POSTRENDER_EMBED=0`（本地哈希）变体：延迟没降、质量 7/8，不采用。

### 缓存与工具实测

- **内部缓存**：同一 query 连续 `/render` 20 次 p50 **1ms**；20 个不同 query p50 **17ms** —— `embed_cache` + Arc units cache 有效。
- **模型级 `cached_tokens`**：原对照 4,009/4,424（90.6%，因 11 个 query 复用同一长历史），驿呈 40.5/791（5.1%，每 query 的动态尾不同）。Ollama 缓存的是整段 prompt，不是 system 前缀；这组数据不能证明驿呈模型缓存更高，反而暴露本地模型缓存机制不匹配。
- **工具调用污染**：构造含 reasoning/tool-call/tool-result 的 assistant 内容，`/render` 后的 ctx 中 `tool-call` 出现 **0 次**、`reasoning` **0 次**；原始 04632603 链的 37 条内部 artifact 已标 invalid。即“历史工具调用被回注”这条已消除。

## 实体召回（第四轮附带修复）

`search_units` 增加 `query_numbers` + `has_entity`：`第N轮/记录N/任务N` 实体命中直接置顶，并且**允许检索已封存单元**（跨段兜底）。

- 100 轮 A/B 压力题从 2/3 → **3/3**；200 轮 treatment 11/11。
- 独立 2,000 单元 / 3 段封存测试：查「第 1500 轮记录」返回 `u-1500`，score 1.0。

## 仍未解决

1. **渲染开销**：`/render` 本机 p50 ~57ms；A/B 的模型请求 ~400ms，render 约占 10–15%。要进一步压，需要把 render 变成异步/预计算，或 DSH 侧缓存命中。
2. **真实 DSH 未验证**：`@local/dsh-postrender` 仍停用；插件多 system 消息是否被 DSH 正确传递、provider 前缀缓存实际命中率，必须真实会话测。
3. **n=3 小样本**：延迟波动仍大（原对照 339–702ms），需 n≥10 或真实 provider 统计。

## 文件

- `src/lib.rs`：`query_numbers`/`has_entity` 实体召回修复、已封存单元实体直查
- `dsh-plugin/lib/index.js`：`splitCtx` + system/user 分层注入
- `bench/flow-opt-20261223/ab_test.py`：split 注入版 A/B
- `bench/flow-opt-20261223/tool_bench.py`：工具调用/推理片段污染检查
- `results-v4/ab-split.json`、`ab-split-r2.json`、`ab-split-r3.json`、`ab-cache.json`、`ab-200.json`、`tool.json`
- 报告：`report-ab.md`（原始 A/B）、本文件

## 结论

**这是目前最有效的延迟优化：不增加 token、质量不变，4 次 A/B 均值约持平（-0.9%），把 3 次均值的延迟差从 +21.8% 降到 +7.4%。** 但还没有稳定做到“驿呈比原对照更快”；模型级缓存也未提升（Ollama 只缓存整段重复 prompt）。真实 DSH 的 provider 前缀缓存和插件级 `renderCache` 仍未验证，因此不能宣称全部优化完。
