# Code & Content Review

日期：2026-12-23  
范围：`postrender` 仓库全部 tracked 文件 + 当前 README + GitHub 仓库元数据

## 自动化检查

| 检查 | 结果 |
|---|---|
| `cargo fmt --check` | PASS |
| `cargo test --offline` | **8 passed** |
| `node --check dsh-plugin/lib/index.js` | PASS |
| `node tmp/test_build_messages.mjs` | PASS |
| `git grep` 凭证/密钥模式（当前 tracked） | 0 命中 |
| 历史提交 blob 凭证/密钥模式扫描（36 commits） | 0 命中 |
| tracked 文件数 | 103 |
| 最大 tracked 文件 | 114 KB（bench 结果 JSON） |
| work/ 目录 / `*.bak-*` 是否被 tracked | 0 |
| `report-security.md` 三项已修复漏洞复测 | PASS |

`cargo clippy` 未执行：当前 `stable-x86_64-pc-windows-gnu` 未安装 clippy 组件；不是代码失败。

## 内容审核结论

- 当前 tracked 文件无 API key、token、密码或私钥；bench 脚本通过 `DEEPSEEK_API_KEY` 或 `$DSH_HOME/.credentials.yaml` 读取，不落明文。
- 本地绝对路径已从 tracked 脚本移除；`session046` 等真实会话标识在报告中脱敏，真实会话文件不在仓库。
- `bench/**/work*/`、`*.bak-*`、`target/`、`out/` 均被 `.gitignore` 排除，不会上传运行数据/备份。
- README 已按代码现状修正：
  - 删除“工具/技能/MCP 固定注入层已启用”的表述，标注 `src/toolcatalog.rs` 为预留未接线；
  - 删除不存在的 `digest.json` 数据文件说明；
  - 增加 costRouter、安全状态、实测限制、API/环境变量准确表。
- 仓库无 LICENSE 文件；是否需要开源许可证需仓库所有者决定，本次未擅自添加。

## 仍需关注

1. `M-2 上下文信任边界`：用户/assistant 文本仍可进入 system 前缀；不应把不可信 web/tool 内容直接写入 `ingest_user`。详见 `bench/flow-opt-20261223/report-security.md`。
2. `renderCacheKey` 32-bit hash、`token()` 非密码学随机：低风险，建议后续升级。
3. DSH 插件未加入本机 profile bundles，真实插件级 A/B 未做；README 已明确标注。
