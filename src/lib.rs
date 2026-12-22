//! postrender（驿呈）：驿的上下文层——解构 / 重构 / 锚点 / 锚定段封存 / 会话链 / 检索 / 展开。
//!
//! 依赖方向：编排器（post-next）→ postrender；本库不依赖任何编排/选源/验收逻辑。

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Unit {
    pub id: String,
    pub kind: String,
    pub text: String,
    #[serde(default)]
    pub scope: String,
    #[serde(default)]
    pub status: String,
    #[serde(default)]
    pub scope_ttl: u64,
}

/// 编排器通过这个接口使用驿呈（进程内实现或远程实现）。
pub trait ContextEngine {
    fn ingest(&mut self, chain_id: &str, round: u64, user: &str, answer: &str) -> Vec<Unit>;
    fn context(&self, chain_id: &str, query: &str, round: u64) -> String;
    fn verify(&self, chain_id: &str, ctx: &str) -> Vec<String>;
    fn search(&self, chain_id: &str, query: &str, k: usize) -> Vec<(String, String, f32)>;
    fn expand(&self, chain_id: &str, seg_or_ref: &str) -> Option<String>;
    fn seal(&mut self, chain_id: &str, window_tokens: u64) -> bool;
}
