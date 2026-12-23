# 驿呈 A/B：用本模型（DeepSeek V4.1 Flash）实测

日期：2026-12-23 19:12–19:35  
模型：官方 `deepseek-flash`（DeepSeek V4.1 Flash，与当前会话 `codearts/deepseek-v4.1-flash-1017` 同族）  
方法：合成 100/200 轮会话；原对照 = 完整历史直聊；驿呈 = 稳定前缀 system + 动态尾 user（第四轮机制）；8 常态题 + 3 聚合压力题；`reasoning_effort=low`、`max_tokens=512`、temperature=0。

## 100 轮

| 指标 | 原对照 | 驿呈 | 差异 |
|---|---:|---:|---:|
| prompt tokens | 3,888.4 | 745.8 | **-80.8%** |
| 平均延迟 | 989.1ms | 969.7ms | **-2.0%（基本持平）** |
| cached tokens | 3,712（95.5%） | 442（59.3%） | 绝对值少 3,270 |
| 常态正确 | 8/8 | 8/8 | 持平 |
| 聚合正确 | 3/3 | 3/3 | 持平 |

## 200 轮

| 指标 | 原对照 | 驿呈 | 差异 |
|---|---:|---:|---:|
| prompt tokens | 7,688.4 | 745.5 | **-90.3%** |
| 平均延迟 | 996.1ms | 921.1ms | **-7.5%（驿呈更快）** |
| cached tokens | 7,551（98.2%） | 442（59.3%） | 绝对值少 7,109 |
| 常态正确 | 8/8 | 8/8 | 持平 |
| 聚合正确 | 3/3 | 3/3 | 持平 |

## 结论

- **词元效率**：随历史变长从 -80.8% 提升到 **-90.3%**，驿呈的 prompt 尺寸不随历史增长。
- **耗时**：100 轮约持平（-2.0%），200 轮驿呈 **快 7.5%**；这是目前第一次在“本模型”上做到更快。
- **缓存**：原对照的 95%+ 缓存来自“同一段长历史重复问 11 题”的整段 prompt 缓存；驿呈的 442 tokens 是稳定前缀的真实缓存（59.3%），绝对量小。真实会话每轮历史增长时 control 缓存会下降，驿呈稳定前缀更有价值。
- **质量**：8 常态 + 3 聚合全部 11/11，无下降。
- **工具调用**：`tool_bench.py` 验证含 reasoning/tool-call/tool-result 的 assistant 内容注入后，ctx 中 `tool-call=0`、`reasoning=0`；工具调用回注污染为 0。

## 仍然不足

1. 100 轮延迟只是持平，不是稳定更快；200 轮才 -7.5%。
2. 缓存绝对值仍低于原对照（442 vs 7,551），因为原对照重复同一长 prompt；不能宣称“缓存更高”。
3. 这是 prompt 级 A/B，不是真实 DSH 插件；插件级 `renderCache`、compaction、tool call 次数未测。
4. n=1 per size（11 题），非多会话统计。

## 文件

- `bench/flow-opt-20261223/ab_test.py`（支持 `--provider deepseek --model deepseek-flash`）
- `results-v4/ab-deepseek.json`（100 轮）
- `results-v4/ab-deepseek-200.json`（200 轮）
- `results-v4/ab-deepseek-user.json`（user-prefix 对照，缓存 0，不采用）
- `results-v4/tool.json`（工具污染检查）
