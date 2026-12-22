# @local/dsh-postrender

驿呈（postrender）的 DSH 插件：上下文治理。

- **注入改写**：每次 LLM 请求前调用 postrender `/render`（工作台：锚点 + 段卡 + 相关单元），替换出站消息中的历史。
- **窗口折叠**：DSH compaction 时调用 `/fold`，用「锚点 + 段卡」作为摘要写回，真正压小会话窗口。
- 独立运行：`postrender serve 127.0.0.1:8138`（插件会按 `exec` 自动拉起）。
- 会话链 id 直接用 sessionId，不依赖其他项目。

配置（`cordis.patch.yml`）：`contextGovernor`（总开关，默认 true）、`endpoint`（默认 http://127.0.0.1:8138）、`exec`（postrender 可执行文件，可在 PATH）。
