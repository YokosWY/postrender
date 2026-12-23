# 全局词元与金额：为什么当前驿呈还没赢，怎么进化

日期：2026-12-23  
价格来源：[DeepSeek 官方定价](https://api-docs.deepseek.com/zh-cn/quick_start/pricing/)（DeepSeek V4.1 Flash，空闲时段：缓存命中 0.02 元/M、未命中 1 元/M、输出 4 元/M；高峰时段翻倍，比例相同）

## 结论

**按官方缓存价，当前 Workbench 在金额上输给原对照，虽然原始 token 省 83.5%。**

| 场景 | 原对照输入成本 | Workbench 输入成本 | 倍数 |
|---|---:|---:|---:|
| 100 轮 | 0.0002506 元 | 0.0004424 元 | **1.77×** |
| 200 轮 | 0.0002880 元 | 0.0006097 元 | **2.12×** |

原因：原对照的 95%–98% prompt 命中缓存，缓存价只有未命中的 **2%**；Workbench prompt 小，但大部分是未命中（100 轮 40.6% 命中，200 轮 17.4% 命中）。

**盈亏平衡点**：Workbench 要赢，缓存命中价必须高于 **6.3%–7.6%** 的未命中价；官方实际是 **2%**，所以当前机制在金额上不划算。

## 要赶超，必须从“省 token”改成“省元”

### 1. 目标函数改为 `元/轮`

```text
cost = miss_tokens × 1 + cached_tokens × 0.02 + output_tokens × 4   # 空闲，元/M
```

每次请求记录 `prompt_cache_hit_tokens` / `prompt_cache_miss_tokens` / `completion_tokens`，再算钱；不再用 raw token 当 KPI。

### 2. Cache-aware Router（最优先）

原对照在缓存热的时候更便宜，所以不要无条件使用工作台：

- 记录上轮 `cache_hit / prompt`；
- 若 `cache_ratio >= 0.85` 且历史仍能装进窗口：**走原对照全量历史**；
- 若 `cache_ratio < 0.7` 或历史超过窗口：**走 Workbench**；
- 估算 `cost_control` 与 `cost_workbench`，选小的。

这是“全局总金额”最优的第一机制：**缓存热时用全量历史，缓存冷/超窗时才压缩**。

### 2.1 已落地：插件 `costRouter`

`dsh-plugin/lib/index.js` 已实现：

- 从 `llm.stream` 的 `usage` chunk 读取 `inputTokens` / `cacheReadTokens`（兼容 `prompt_cache_hit_tokens`）。
- 每次 render 出 ctx 后，按最近一次 usage 的缓存率估算 `control` 与 `workbench` 的输入成本（中文约 0.55 token/char，workbench 缓存率按 30% 保守估计），选成本低的一侧；选 control 时直接返回空 ctx，不注入工作台。
- `costRouter:false` 可关闭。

两种缓存状态下的实际成本：

| 场景 | Control | Workbench | Router 选择 |
|---|---:|---:|---|
| 100 轮 cache-hot | 0.0002506 元 | 0.0004424 元 | **Control** |
| 100 轮 cache-cold | 0.0038884 元 | 0.0007351 元 | **Workbench（省 5.29×）** |
| 200 轮 cache-hot | 0.0002880 元 | 0.0006097 元 | **Control** |
| 200 轮 cache-cold | 0.0076884 元 | 0.0007351 元 | **Workbench（省 10.46×）** |

即：**全局最优不是固定用哪一个，而是按 cache heat 路由**；cache-hot 时原对照更便宜，cache-cold/超窗时 Workbench 才真正省钱。

真实 04632603 大会话验证（324 轮、362,928 字符）见 `report-real-session.md`：Workbench token -97.3%、延迟 -33.5%；按路由选 Control/Workbench 后总输入成本比全用 Control 低 32.7%。500K 级（648 轮 / 733,632 字符）验证见 `report-mega-session.md`：token -98.9%、延迟 -70.4%、输入成本约 57.7× 更低。

### 3. Checkpoint Snapshot（缓存冷时用）

当前 Workbench 缓存率只有 17%–41%，要赢需要 ≥62%–67% 的缓存率。做法：

- 每 10–20 轮冻结一张 **1–2k token 会话快照**（目标+硬约束+已确认决策+最近事实摘要）；
- 快照 **字节不变**，只把“新事实/本轮 query”放动态尾；
- 快照更新只在 checkpoint，接受一次 cache miss；
- 目标缓存率 ≥75%，此时成本约 `0.25×prompt + 0.02×cached`，可比原对照低。

**注意**：当前 1,027 token 的 Snapshot Card 只有 47% 缓存、成本 0.00055 元，仍输给 0.00025 元；必须做成“大而稳定的快照 + 极短动态尾”，不是简单多塞一段摘要。

### 4. 缓存友好的顺序

- 固定系统提示 → 固定快照 → 最近消息 → 本轮 query；任何动态内容都放最后；
- 不要每轮重写快照；不要重排锚点；
- 同一 provider/endpoint 内复用，跨 provider 缓存不通用。

### 5. 工具调用的钱也要算

每次工具调用会带来：
- 工具结果 tokens（输入，可能未命中）；
- 下一轮重复上下文；
- 工具本身的费用/延迟。

需要 `tool_call_count`、`tool_result_tokens`、`duplicate_tool_calls` 进入成本表；用“已完成工具账本”减少重复调用。

## 推荐的进化顺序

1. **Cost-aware Router**：先用真实 DSH 的 cache usage 决定 full-history vs workbench；这是最快提升全局金额的机制。
2. **Checkpoint Snapshot**：给 cache-cold/long 场景提供高缓存率版本。
3. **Tool ledger**：把重复工具调用成本降下来。
4. **价格档位**：空闲/高峰切换时自动重算（同一比例，但预算不同）。

## 参考数据

- `results-v6/cost.json`：本表计算。
- `results-v6/ab-realistic.json`：Workbench 3 次 A/B。
- `results-v6/ab-realistic-adaptive.json`、`ab-realistic-snapshot.json`：对照机制。
- 官方价格页：https://api-docs.deepseek.com/zh-cn/quick_start/pricing/
