# 驿呈（postrender）第二轮迭代升级 · 封存 / 锚点 / 缓存 / 并发

日期：2026-12-23 17:02–17:20（Asia/Shanghai）  
目标：在第一轮 bench（长会话/12k/质量）之后，继续升级封存链路、decision/open/lesson 单元、插件缓存与并发稳定性。  
约束：驿呈保持停用，不接入 DSH。

## 结论

第二轮 4 个方向完成，v2 门槛 **15/15 PASS**：

| 方向 | 结果 |
|---|---|
| 封存链路 | 修复「window_tokens=1」误用：单段卡从 106 个单元降到 75，活跃单元 12→43，锚点 0 被封 |
| 折叠保留 | 修复插件 compaction `keep_recent=0`：折叠后消息 2→8 条、tokens 198→498，当前轮可接续 |
| 规则解构 | 补 decision/open/lesson；rich 序列锚点 12 条（decision/open 在内），0 被封 |
| 模型解构 | `POSTRENDER_DECONSTRUCT_URL` 可选接入 OpenAI 兼容 chat；mock 实测产 decision/open/lesson |
| 并发 | 20 线程 ×5 = 100 请求，0 错误；p50 457ms / p95 673ms（瓶颈为 bge-m3 串行） |

## 1. 封存链路（Case C）

Bench：120 条消息（60 对 user/assistant），`/fold` keep_recent=4，检查段卡/锚点/expand。

| 版本 | segments | seg_units | active units | anchors | anchors sealed | tokens_after | expand |
|---|---:|---:|---:|---:|---:|---:|---:|
| 修复前（`maybe_seal(chain,1)`） | 1 | 106 | 12 | 2 | 0 | 306 | — |
| 修复后（用真实 before tokens） | 1 | **75** | **43** | 2 | 0 | 306 | 1 |

发现两个实现问题：

1. `fold_messages` 调 `maybe_seal(chain_id, 1)`，把“窗口 1 token”当真实窗口 → trigger/target 全部按 1 算，几乎把所有非锚点单元封进一张段卡（106/118）。修复为 `before.max(1)`（本条消息集的估算 token）。
2. `maybe_seal` 用 `picked_chars`（字符）去减 `rest`（token），量纲不一致；改为 `estimate_tokens` 累加。

修复后：段卡只封 75 个旧单元，active 43 个；锚点（constraint）全部保留；`/expand seg-1` 可取回原文。

## 2. 插件 compaction 保留当前轮（Case C rich）

`index.js` 的 compaction 原来固定 `keep_recent: 0`，会把当前轮也折进段卡。用 rich 序列（每 10 轮含 decision/open/lesson）验证：

| keep_recent | out_messages | tokens_after | anchors | anchors sealed |
|---:|---:|---:|---:|---:|
| 0 | 2 | 198 | 14 | 0 |
| 6（修复后） | **8** | **524** | 12 | 0 |

修复：`Math.max(1, Number(config.keepRecent ?? 6))`。折叠后仍保留最近 6 条消息，模型下一轮能接续。

## 3. 规则版 decision / open / lesson

`deconstruct_rule` 原来只产 intent / constraint / artifact。新增线索词：

- decision：决定 / 采用 / 选择 / 定为 / 最终用 / 方案是
- open：待办 / 待验证 / 待确认 / 下一步 / 还需要 / 未完成 / 后续 / 继续跟进 / TODO
- lesson：教训 / 踩坑 / 注意 / 以后 / 下次 / 经验

单测：`rule_deconstruct_extracts_decision_open_lesson`、`rule_deconstruct_extracts_cannot_as_constraint`，`cargo test` **6 passed**。

Rich fold：`anchors=12`（含 decision/open），`anchors_sealed=0`，说明锚点层真正参与了折叠保护。

## 4. 可选模型版解构

新增环境变量：

- `POSTRENDER_DECONSTRUCT_URL`：OpenAI 兼容 `chat/completions` 地址；不设则走规则版。
- `POSTRENDER_DECONSTRUCT_MODEL`：模型名（默认 `default`）。

实现：`main.rs::chat_openai` 发 system+user 两段消息，取 `choices[0].message.content`，交给已有的 `postrender::deconstruct` 解析。

Mock 实测（`tmp/test_model_deconstruct.py`）：返回 3 个 units，`kinds=['decision','open','lesson']`，`ok=true`。真实接入只需把 URL 指到本地/远端 OpenAI 兼容网关。

## 5. 并发稳定性（Case D）

12k 单元单链，20 线程 ×5 = 100 次 `/render`：

| 指标 | 值 |
|---|---:|
| 错误 | 0 |
| p50 | 457ms |
| p95 | 673ms |
| max | 740ms |

无 panic、无 5xx、无超时。主要延迟来自 20 个**不同 query** 的 bge-m3 远端 embedding 串行；同一 query/工具循环会命中 `embed_cache`，不是并发缺陷。若要压到 100ms 级，需要 embedding batch 或本地 `POSTRENDER_EMBED=0`。

## 6. 性能模式对照：本地哈希 embedding（`POSTRENDER_EMBED=0`）

同一 Case A/B，仅关闭 bge-m3、走本地 32 维哈希：

| 指标 | bge-m3（默认） | 本地哈希 |
|---|---:|---:|
| A render p50 / p95 | 61 / 89ms | **11 / 16ms** |
| A ctx p50 / p95 | 1296 / 1768 | 1226 / 1618 |
| A 质量 | 8/8 | **8/8** |
| B wall p50 / p95 | 56 / 96ms | **47 / 89ms** |

结论：延迟敏感场景可设 `POSTRENDER_EMBED=0` 换 5× 首包速度；代价是语义召回从向量退化为词法（bench 是关键词型问题，语义改写场景需另行评测）。
结果文件：`results-v2/e-embed-off.json`。

### 6.1 Auto-seal（可选，默认关）

- 新增 `POSTRENDER_AUTO_SEAL=1`、`POSTRENDER_WINDOW_TOKENS`（默认 100000）、`POSTRENDER_SEG_MAX_UNITS`（默认 500），在每次 render 前按窗口封存，不依赖 compaction。
- 2,000 单元 / 10k 窗口实测：连续 3 次 render 得到 `seg-1`/`seg-2`/`seg-3` 各 500 个单元，没有出现单张 11k 单元的巨型段卡；ctx 1.7–2.2k。
- 默认关闭，适合“长会话但不常 compaction”的部署。

## 7. 第一轮指标未回退

最新 `results/final.json`（Case A/B）仍满足：

- A 200 轮：ctx p50 1296 / p95 1768；render p50 61 / p95 89ms；约束 1.0；质量 8/8。
- B 12k：wall p50 56 / p95 96ms；约束召回 true。

## 8. 改动文件

- `src/lib.rs`：`maybe_seal` 窗口/量纲修复、`deconstruct_rule` 补 decision/open/lesson、约束关键词补 不能/禁止/只能、嵌入 LRU、事实索引相关优先。
- `src/main.rs`：`chat_openai` + `POSTRENDER_DECONSTRUCT_URL` 可选模型解构；`/render` stats。
- `dsh-plugin/lib/index.js`：compaction `keep_recent` 修复、renderCache、assistantText、buildMessages 工作台并入 user。
- `README.md`：环境变量与注入安全说明。
- `bench/flow-opt-20261223/`：`bench.py`、`bench_v2.py`、`bench_concurrency.py`、`check.py`、`check_v2.py`、`report.md`、`report-v2.md`、`results/`、`results-v2/`。

## 9. 状态与回滚

- 驿呈保持停用：8138 未监听、`@local/dsh-postrender` 未进 DSH bundles；本报告所有测试均为临时 root，不写真实链。
- 新二进制已装 `C:\Users\Yokos\bin\postrender.exe`（0.1.0，含 `sanitize`、模型解构开关）。
- 回滚点：`src/lib.rs.bak-20261223-pre-toolreplay`、`dsh-plugin/lib/index.js.bak-20261223-pre-toolreplay`、`postrender.exe.bak-20261223-pre-toolreplay`。

## 10. 下一轮候选

1. 段卡 topic 目前是「前两条文本」，长段不可读；改成关键词 + 首条摘要。
2. `maybe_seal` 只在 compaction 触发；长会话不 compaction 时锚点会无限增长（prefix 只 take 40），建议 `POSTRENDER_AUTO_SEAL` 定期封存。
3. embedding batch / 本地 hash 并发路径，压 Case D p95。
4. 模型版解构的真实网关接入与成本/质量对照（当前仅 mock）。
