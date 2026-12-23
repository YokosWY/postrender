# 驿呈第五轮：工作台去重 + 本模型 DeepSeek V4.1 Flash A/B

日期：2026-12-23 19:42–20:00  
模型：官方 `deepseek-flash`（DeepSeek V4.1 Flash，与当前会话 `codearts/deepseek-v4.1-flash-1017` 同族）  
方法：合成 100/200 轮会话；原对照 = 完整历史直聊；驿呈 = 稳定前缀 system + 动态尾 user；8 常态 + 3 聚合压力题。

## 改动：工作台去重

`build_tail` 增加 `shown_ids`：

- “本轮新增”和“相关单元”已显示过的 unit id，不再重复出现在“事实索引”。
- 效果（DeepSeek 100 轮）：ctx chars **919.9 → 900.7**，prompt tokens **745.8 → 735.1**；质量 11/11 不变。
- 200 轮：ctx chars **928.8 → 917.5**，tokens **745.5 → 735.1**。

## 历史 reasoning 清理

`buildMessages` 的 tail 增加 `stripReasoning`：历史 assistant 的 `reasoning/thinking` 块不再原样带入；`text` 与 `tool-call/tool-result` 保留（不影响工具协议配对）。单测覆盖：reasoning 被去掉，text/tool-call 保留。这样模型不会反复阅读自己的旧思维链，理解质量不受影响，tail token 更少。

## 100 轮（3 次均值）

| 指标 | 原对照 | 驿呈 | 差异 |
|---|---:|---:|---:|
| prompt tokens | 3,888.4 | 735.1 | **-81.1%** |
| 平均延迟 | 986.9ms | 974.5ms | **-1.3%（基本持平）** |
| cached tokens | 3,712（95.5%） | 298.7（40.6%） | 绝对值少 3,413 |
| 常态正确 | 8/8 | 8/8 | 持平 |
| 聚合正确 | 3/3 | 3/3 | 持平 |

## 200 轮

| 指标 | 原对照 | 驿呈 | 差异 |
|---|---:|---:|---:|
| prompt tokens | 7,688.4 | 735.1 | **-90.4%** |
| 平均延迟 | 1,072.6ms | 983.7ms | **-8.3%（驿呈更快）** |
| cached tokens | 7,551（98.2%） | 128（17.4%） | 绝对值少 7,423 |
| 常态正确 | 8/8 | 8/8 | 持平 |
| 聚合正确 | 3/3 | 3/3 | 持平 |

## 结论

- **词元效率**：100 轮 -81.1%，200 轮 -90.4%，工作台大小不随历史增长。
- **耗时**：100 轮基本持平（-1.3%），200 轮 **-8.3%**（驿呈更快）。
- **缓存**：原对照 95%+ 来自“同一长历史重复问 11 题”的整段 prompt 缓存；驿呈稳定前缀缓存 128–512 tokens（均值 298.7），绝对值更低。**“缓存更高”仍未达成**，只能算稳定前缀的缓存可用。
- **质量**：8 常态 + 3 聚合全部 11/11，无下降。
- **工具调用**：`tool_bench.py` 确认 ctx 中 `tool-call=0`、`reasoning=0`，历史工具调用回注污染为 0。
- **内部缓存**：同一 query 连续 `/render` 20 次 p50 **1ms**；20 个不同 query p50 **17ms**，`embed_cache` + Arc units cache 命中明显。

## 基础 bench（去重后，非模型）

- A 200 轮：ctx p50 **1351** / p95 **1749**（去重前 1380/1768）；render p50 57 / p95 86ms；约束 1.0；质量 8/8。
- B 12k：wall p50 **15.7ms** / p95 70.5ms；约束召回 true。
- 结果：`results-v5/a-b-dedup.json`。

## 仍未完成

1. 100 轮延迟只是持平，不是稳定更快。
2. 缓存绝对值低于原对照；原对照的缓存优势来自重复同一长 prompt，不代表真实多轮会话。
3. 真实 DSH 插件级 A/B（tool call 次数、`renderCache`、compaction）仍未做。
4. 样本 n=3（100 轮）+1（200 轮），单模型。

## 文件

- `bench/flow-opt-20261223/ab_test.py`（支持 DeepSeek provider）
- `results-v5/ab-deepseek-dedup.json`、`-r2.json`、`-r3.json`、`ab-deepseek-dedup-200.json`
- `results-v4/tool.json`
