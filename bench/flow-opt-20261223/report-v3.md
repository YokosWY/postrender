# 驿呈（postrender）第三轮迭代升级 · 段卡 / Auto-seal / 并发 / 模型解构

日期：2026-12-23 17:34–17:55（Asia/Shanghai）  
目标：按顺序完成段卡 topic、auto-seal 长跑、embedding 并发、模型版解构真实网关四项。  
约束：驿呈保持停用，不接入 DSH。

## 结论

第三轮 4 项完成，v3 门槛 **PASS**：

| 方向 | 结果 |
|---|---|
| ① 段卡 topic | 17/17 段卡 topic 含 3 条摘要 + 8 个关键词，长度 30–220 |
| ② Auto-seal 长跑 | 10k 单元 / 25 次 render：17 张段卡，每张 **500** 单元，无巨型段卡；31 个锚点 **0 被封**；首段 expand 28,779 字；ctx p50 3,935 / max 3,937 |
| ③ 并发 + Arc 缓存 | 20 线程×5：bge-m3 p50 **457→160ms**、p95 **673→252ms**；本地哈希模式 p50 **26.6ms**、p95 157.6ms |
| ④ 模型版解构 | 真实本地 `qwen2.5:3b` 接入成功；纯模型 1.29s 只出 decision+fact；模型+规则补齐 4.07s 后 decision/open/lesson 全齐 |

## ① 段卡 topic 可读性

`maybe_seal` 的 topic 由「前 3 条文本各 36 字 + top 8 关键词」组成：

```
第1轮... / 任务1完成... / 第2轮... [预算,本地,云端,...]
```

Case C rich 的段卡 topic 满足 `30<=len<=220` 且带 `[关键词]` 方括号；Auto-seal 长跑的 17 张段卡 `topic_ok=17/17`。

## ② Auto-seal 长跑（10k 单元）

10,000 个单元（1 constraint + 20 decision + 10 open + 9,969 fact），
`POSTRENDER_AUTO_SEAL=1 POSTRENDER_WINDOW_TOKENS=100000 POSTRENDER_SEG_MAX_UNITS=500`，连续 25 次 `/render`：

| 指标 | 值 |
|---|---:|
| segments | 17 |
| seg sizes | 17 × 500（max 500） |
| anchors | 31 |
| anchors sealed | **0** |
| topic_ok | 17/17 |
| expand first | 28,779 chars |
| render p50 / p95 | 270 / 293ms |
| ctx p50 / max | 3,935 / 3,937 chars |

`POSTRENDER_AUTO_SEAL_EVERY=5`（每 5 次 render 尝试一次）对比：

| 策略 | segments | max 段单元 | 锚点被封 | render p50 / p95 | ctx p50 / max |
|---|---:|---:|---:|---:|---:|
| every=1 | 17 | 500 | 0 | 270 / 293ms | 3,935 / 3,937 |
| every=5 | 5 | 500 | 0 | **20 / 275ms** | **2,947 / 3,491** |

结论：Auto-seal 每次 render 都扫 10k units，延迟从 58ms 升到 270ms；建议长跑用 `POSTRENDER_AUTO_SEAL_EVERY=5`，把稳态延迟压回 20ms，p95 仍为封存那一次的 275ms。默认关闭，不改变普通使用。

## ③ 并发 + Arc 缓存

并发 bench：12k 单元、20 线程 ×5 = 100 次 `/render`。

| 版本 | bge-m3 p50 / p95 | 本地哈希 p50 / p95 |
|---|---:|---:|
| 迭代前（Vec clone） | 457 / 673ms | 388 / 632ms |
| Arc 缓存后 | **160 / 252ms** | **26.6 / 157.6ms** |

改动：`load_units` 缓存从 `Vec<Unit>` clone 改为 `Arc<Vec<Unit>>`；读路径共享，只有 `append_units`/`sanitize_units`/`maybe_seal` 落盘时才深拷贝。A/B 单请求同步受益：B 12k wall p50 **56→28.9ms**、p95 **96→42.4ms**；A 200 轮 render p50 61→58ms。

## ④ 模型版解构（真实本地网关）

`POSTRENDER_DECONSTRUCT_URL=http://127.0.0.1:11434/v1/chat/completions`，`qwen2.5:3b`：

- 纯模型版：1,290ms，只产 `decision` + `fact`×2，`open/lesson` 未产出（小模型把“下一步待验证”改写，逐字校验降级）→ 不合格。
- 模型 + 规则补齐（当前实现）：模型结果之后，用 `deconstruct_rule` 补缺失的 `(kind,text)`；实测 4,071ms，kinds=`decision,fact×2,intent,decision,open,lesson,open,artifact`，`ok=true`。
- 结论：模型版链路可用，但 3B 模型单独不可靠；“模型抽决定/事实 + 规则补约束/未决/教训”是当前更稳的组合。7B+ 模型可进一步减少规则兜底。

Mock 路径 `decision/open/lesson` 全通过（`results-v3/model-deconstruct.json`）。

## ⑤ 第一/二轮指标未回退

- A 200 轮：ctx p50 1296 / p95 1768；render p50 58 / p95 82ms；约束 1.0；质量 8/8。
- B 12k：wall p50 28.9 / p95 42.4ms；约束召回 true。
- 一轮/二轮 gate 仍 PASS。

## ⑥ 改动文件

- `src/lib.rs`：Arc units 缓存、auto-seal 段大小上限、段卡 topic 摘要、decision/open/lesson 规则、封存窗口/量纲修复。
- `src/main.rs`：`POSTRENDER_DECONSTRUCT_URL/MODEL/KEY` 可选模型解构。
- `dsh-plugin/lib/index.js`：compaction keep_recent、renderCache、buildMessages。
- `README.md`：env 表更新。
- `bench/flow-opt-20261223/`：`bench_v3.py`、`report-v3.md`、`results-v3/*.json`。

## ⑦ 状态与回滚

- 驿呈保持停用：8138 未监听、`@local/dsh-postrender` 未进 DSH bundles；bench 全部临时 root。
- 新二进制已装 `C:\Users\Yokos\bin\postrender.exe`（0.1.0）。
- 回滚点：`src/lib.rs.bak-20261223-pre-toolreplay`、`dsh-plugin/lib/index.js.bak-20261223-pre-toolreplay`、`postrender.exe.bak-20261223-pre-toolreplay`。

## ⑧ 下一轮候选

1. Auto-seal 改为每 N 次 render 触发（`POSTRENDER_AUTO_SEAL_EVERY`），把 270ms 降到接近基线。
2. `search_units` 对 12k+ 做关键词预筛，减少全量 BM25。
3. 模型版解构换 7B+，或让模型只抽候选、规则版做逐字校验/补锚点。
4. 段卡 topic 可用首条 200 字样例 + 关键词，进一步可读。
