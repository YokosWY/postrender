# 真实大会话注入级 A/B：04632603

日期：2026-12-23  
数据源：`tmp/session046.jsonl`（真实 DSH 会话，324 个真实 user/assistant 轮次，文本 362,928 字符）  
模型：DeepSeek V4.1 Flash（`deepseek-flash`，reasoning_effort=low，max_tokens=2048）  
方法：在 100/200/323 轮处，用**当时真实历史**做 Control；Workbench 用 postrender 当前工作台（稳定前缀 system + 动态尾 user）。

## 结果

| 轮次 | Control tokens | Workbench tokens | Control 延迟 | Workbench 延迟 | Control 缓存 | Workbench 缓存 |
|---:|---:|---:|---:|---:|---:|---:|
| 100 | 80,497 | 4,599 | 2,073ms | 1,994ms | 80,256 | 1,280 |
| 200 | 147,303 | 4,516 | 5,141ms | 2,897ms | 147,072 | 1,280 |
| 323 | 199,862 | 2,550 | 2,974ms | 1,889ms | 199,680 | 1,408 |
| **均值** | **142,554** | **3,888** | **3,396ms** | **2,260ms** | **142,336** | **1,323** |

- prompt tokens：**-97.3%**
- 延迟：**-33.5%**
- 质量：本次只测 token/延迟；**未做质量判定**（见下方限制）。

## 金额（DeepSeek 官方空闲价：命中 0.02、未命中 1 元/M）

| 轮次 | Control 输入成本 | Workbench 输入成本 | 更便宜 |
|---:|---:|---:|---|
| 100 | 0.001846 元 | 0.003345 元 | Control（缓存 99.7%） |
| 200 | 0.003172 元 | 0.003262 元 | 基本持平 |
| 323 | 0.004176 元 | 0.001170 元 | **Workbench（省 3.57×）** |
| 均值 | 0.003065 元 | 0.002592 元 | Workbench 省 15.4% |

**成本路由后的总成本**：100/200 选 Control、323 选 Workbench → **0.006188 元**，比全用 Control **-32.7%**，比全用 Workbench **-20.4%**。

## 结论

1. **大会话确实能省**：真实 324 轮会话，Workbench 平均 prompt 从 142.5k 降到 3.9k（-97.3%），延迟 -33.5%。
2. **但不是每个阶段都省钱**：100 轮时 Control 缓存几乎全命中，Control 更便宜；323 轮时 Control 历史太大，Workbench 省 3.57×。
3. **全局最优是路由**：Control 在缓存热/短历史，Workbench 在长历史/缓存冷；这组真实数据下路由比任一单一策略便宜 20%–33%。
4. **小体量测试确实低估了 Workbench 的 token 优势**；2k–4k token 的合成会话不足以体现 100k+ 真实历史下的收益。

## 限制

- 本次是 **user/assistant 文本级模拟**，没有加入 DSH 原始 system prompt 和完整 tool schema；因此 200 轮 treatment 出现“没有文件/命令工具”的答案，不能作质量结论。
- 真正 DSH 插件级 A/B 仍要等 `@local/dsh-postrender` 启用后测；当前驿呈保持停用。
- 样例点只取 3 个（100/200/323），不是全 324 轮逐一调用；成本结论是这 3 个点的均值。

## 文件

- `bench/flow-opt-20261223/ab_real_session.py`
- `results-v6/ab-real-session.json`
