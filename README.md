# postrender（驿呈）

驿（post-next）的上下文层：**解构 → 重构 → 锚定段封存 → 会话链 → 检索 / 展开**。

- 驿 = post-next（编排器：规划、选源、DAG、验收、重试）
- 驿呈 = postrender（上下文引擎：意义单元 / 锚点 / 工作台 / 会话链）

## 设计要点

- 依赖方向单向：`post-next` → `postrender`；本库不认识规划、选源、验收。
- 接口：`ContextEngine` trait（`ingest` / `context` / `verify` / `search` / `expand` / `seal`）。
- 后续从 `post-rs/post-next/src/brief2.rs` 迁出具体实现。

## 状态

骨架（v0.1.0）。
