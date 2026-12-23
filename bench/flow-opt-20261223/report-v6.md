# 驿呈第六轮：真实分段 A/B 与整体最优机制

日期：2026-12-23 20:19–20:45  
模型：官方 `deepseek-flash`（DeepSeek V4.1 Flash）  
方法：同一会话在 **50 / 100 / 200 轮**分别提问，每个问题只使用“当时真实历史”，不再重复同一长 prompt。10 个问题、3 次重复。

## 候选机制

1. **Control**：完整历史直聊（原对照）
2. **Workbench**：稳定前缀进 system + 动态尾进 user（当前机制，含工作台去重、无 reasoning tail）
3. **Adaptive**：历史字符 < 5000 时旁路（直接全量历史），≥5000 才注入工作台
4. **Snapshot Card**：在 system 中额外放一张固定“早期会话快照”（前 10 轮摘要 + 5 条约束），增加可缓存前缀

## 结果（3 次重复均值）

| 机制 | prompt tokens/题 | 平均延迟 | 质量 | cached tokens |
|---|---:|---:|---:|---:|
| Control | 4,456.7 | 995.6ms | 10/10 | 4,288 |
| **Workbench** | **733.4（-83.5%）** | **880.6ms（-11.6%）** | **10/10** | 247.5 |
| Adaptive | 1,107.2（-75.2%） | 996.8ms（-0.0%） | 10/10 | 810.7 |
| Snapshot Card | 1,027.1（-77.0%） | 873.2ms（-9.1%） | 10/10 | 482.1 |

**Workbench 在三个轮次全部更快：**

| 轮次 | Control 延迟 | Workbench 延迟 | 差异 |
|---|---:|---:|---:|
| 50 轮 | 918.6ms | 835.7ms | -9.0% |
| 100 轮 | 986.8ms | 893.7ms | -9.4% |
| 200 轮 | 1,084.4ms | 908.1ms | -16.3% |

## 结论

- **整体最优是当前 Workbench（稳定前缀 system + 动态尾 user）**：token -83.5%、延迟 -11.6%、质量 10/10。
- **Snapshot Card 被实测否决**：缓存升到 482（比 Workbench 247 高），但 token 升到 1,027（+40%），延迟 873ms 只比 Workbench 快 7ms；整体 token 效率明显更差，不采用。
- **Adaptive 旁路被实测否决**：它把 50 轮变回全量历史，token 升到 1,107（比 Workbench 多 51%），延迟没有收益（+0.0%），200 轮反而更慢。
- **缓存绝对值不是决定因素**：Control 缓存 4,288 tokens，Workbench 只有 247.5，但 Workbench 的 prompt 小 6 倍，延迟仍低 11.6%。继续追“cache tokens 绝对值”会为了一个指标牺牲 token/延迟，不应作为主目标。
- **内部缓存**：同一 query `/render` p50 1ms vs 不同 query 17ms；插件 `renderCache` 同轮工具循环复用。
- **工具调用**：ctx 中 `tool-call=0`、`reasoning=0`；tail 不再带旧思维链，工具回注污染为 0。

## 剩余

1. 真实 DSH 插件级 A/B（tool call 次数、插件 `renderCache` 实际命中率）仍未做；当前结论是 prompt/API 级。
2. Workbench 仍依赖 DeepSeek V4.1 Flash；其他模型未测。
3. 200 轮以后（400/1000）只做了合成 bench，没有真实多轮模型对照。

## 文件

- `bench/flow-opt-20261223/ab_realistic.py`：分段 A/B
- `results-v6/ab-realistic.json`、`-r2.json`、`-r3.json`（Workbench）
- `results-v6/ab-realistic-adaptive.json`、`-r2.json`、`-r3.json`（Adaptive）
- `results-v6/ab-realistic-snapshot.json`、`-r2.json`、`-r3.json`（Snapshot Card）
- `report-v5.md`：上一轮去重 + 重复长 prompt A/B
- `tool_bench.py` / `results-v4/tool.json`：工具污染检查
