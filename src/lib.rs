//! postrender（驿呈）：上下文治理——解构 / 重构 / 锚点 / 锚定段封存 / 检索 / 展开 / 不变量。
//! 不依赖任何编排、选源、验收逻辑；可被任意 agent 使用。

//! 驿呈 v2：解构（意义单元）→ 重构（工作台上下文）→ 锚定段封存（会话链）
//! 文件：memory/units.jsonl、memory/segments.jsonl（只追加 / 封存时改 sealed 标记）
use serde::{Deserialize, Serialize};
pub mod toolcatalog;
use std::io::Write;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Unit {
    pub id: String,
    pub kind: String,
    pub text: String,
    #[serde(default)]
    pub refs: Vec<String>,
    #[serde(default = "half")]
    pub importance: f64,
    #[serde(default)]
    pub status: String,
    #[serde(default)]
    pub t_valid: u64,
    #[serde(default)]
    pub pinned: bool,
    #[serde(default)]
    pub sealed: bool,
    #[serde(default)]
    pub keywords: Vec<String>,
    #[serde(default)]
    pub vec: Vec<f32>,
    /// 作用域：global | session | task
    #[serde(default)]
    pub scope: String,
    /// 过期时间（unix 秒；0=永不过期）
    #[serde(default)]
    pub expires_at: u64,
}
fn ttl_for(kind: &str) -> u64 {
    match kind {
        "decision" => std::env::var("POSTRENDER_DECISION_TTL_SECS")
            .ok()
            .and_then(|x| x.parse().ok())
            .unwrap_or(7 * 86400),
        "open" => std::env::var("POSTRENDER_OPEN_TTL_SECS")
            .ok()
            .and_then(|x| x.parse().ok())
            .unwrap_or(86400),
        _ => 0,
    }
}

fn half() -> f64 {
    0.5
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SegmentCard {
    pub seg_id: String,
    pub from_round: u64,
    pub to_round: u64,
    pub topic: String,
    #[serde(default)]
    pub anchors: Vec<String>,
    #[serde(default)]
    pub keywords: Vec<String>,
    #[serde(default)]
    pub vec: Vec<f32>,
    #[serde(default)]
    pub refs: Vec<String>,
    #[serde(default)]
    pub unit_ids: Vec<String>,
    #[serde(default)]
    pub created_at: u64,
}

/// 驿呈自己的数据根：POSTRENDER_ROOT 或 out/render。
pub fn root() -> std::path::PathBuf {
    std::env::var("POSTRENDER_ROOT")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|_| std::path::PathBuf::from("out/render"))
}

/// 链 ID 只允许安全 ASCII 字符，禁止路径分隔符和 `..`，防止跨目录读写。
pub fn chain_id_ok(chain_id: &str) -> bool {
    !chain_id.is_empty()
        && chain_id.len() <= 128
        && chain_id != "."
        && chain_id != ".."
        && chain_id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_' || c == '.')
}

fn mem_path(chain_id: &str, name: &str) -> std::path::PathBuf {
    // 双保险：即使调用方忘了校验，也不能把 chain_id 拼成 ../..
    let safe = if chain_id_ok(chain_id) {
        chain_id
    } else {
        "__invalid_chain__"
    };
    root().join(safe).join("memory").join(name)
}

pub fn now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

/// 近似 token 估算：CJK 字 ≈1 token；ASCII 词 ≈1.3 token。
pub fn estimate_tokens(s: &str) -> usize {
    let mut cjk = 0usize;
    let mut wlen = 0usize;
    let mut toks = 0usize;
    let flush = |wlen: &mut usize, toks: &mut usize| {
        if *wlen > 0 {
            *toks += ((*wlen as f64) / 4.0).ceil() as usize;
            *wlen = 0;
        }
    };
    for ch in s.chars() {
        if is_cjk(ch) {
            flush(&mut wlen, &mut toks);
            cjk += 1;
        } else if ch.is_alphanumeric() || ch == '_' {
            wlen += 1;
        } else {
            flush(&mut wlen, &mut toks);
        }
    }
    flush(&mut wlen, &mut toks);
    cjk + toks
}

/// BM25（k1=1.2, b=0.75）。
fn bm25(query_terms: &[String], docs: &[Vec<String>]) -> Vec<f64> {
    let n = docs.len() as f64;
    let avgdl = docs.iter().map(|d| d.len() as f64).sum::<f64>() / n.max(1.0);
    let mut df: std::collections::HashMap<&str, usize> = std::collections::HashMap::new();
    for d in docs {
        let mut seen: Vec<&str> = Vec::new();
        for t in d {
            if !seen.contains(&t.as_str()) {
                seen.push(t.as_str());
            }
        }
        for t in seen {
            *df.entry(t).or_insert(0) += 1;
        }
    }
    docs.iter()
        .map(|d| {
            let dl = d.len() as f64;
            let mut sc = 0.0;
            for q in query_terms {
                let f = d.iter().filter(|t| *t == q).count() as f64;
                if f == 0.0 {
                    continue;
                }
                let nq = *df.get(q.as_str()).unwrap_or(&0) as f64;
                let idf = ((n - nq + 0.5) / (nq + 0.5) + 1.0).ln();
                sc += idf * (f * 2.2) / (f + 1.2 * (1.0 - 0.75 + 0.75 * dl / avgdl.max(1.0)));
            }
            sc
        })
        .collect()
}

fn is_cjk(c: char) -> bool {
    matches!(c as u32, 0x4E00..=0x9FFF | 0x3400..=0x4DBF)
}

fn push_word(out: &mut Vec<String>, w: &str) {
    let w = w.trim();
    if w.chars().count() >= 2 && out.len() < 40 && !out.iter().any(|x| x == w) {
        out.push(w.to_string());
    }
}
fn flush_cjk(cnan: &mut Vec<char>, out: &mut Vec<String>) {
    if cnan.is_empty() {
        return;
    }
    for w in cnan.windows(2) {
        let t: String = w.iter().collect();
        if out.len() < 40 && !out.iter().any(|x| x == &t) {
            out.push(t);
        }
    }
    if cnan.len() == 1 {
        push_word(out, &cnan.iter().collect::<String>());
    }
    cnan.clear();
}
fn flush_ascii(ascii: &mut String, out: &mut Vec<String>) {
    if !ascii.is_empty() {
        push_word(out, ascii);
        ascii.clear();
    }
}

/// 关键词：CJK 取字符二元组（bigram）+ ASCII 词（>=2 字符）。
fn kws(s: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let mut ascii = String::new();
    let mut cnan: Vec<char> = Vec::new();
    for ch in s.chars() {
        if is_cjk(ch) {
            flush_ascii(&mut ascii, &mut out);
            cnan.push(ch);
        } else if ch.is_alphanumeric() || ch == '_' {
            flush_cjk(&mut cnan, &mut out);
            ascii.push(ch);
        } else {
            flush_ascii(&mut ascii, &mut out);
            flush_cjk(&mut cnan, &mut out);
        }
    }
    flush_ascii(&mut ascii, &mut out);
    flush_cjk(&mut cnan, &mut out);
    out
}

fn embed_remote(s: &str) -> Result<Vec<f32>, String> {
    let base =
        std::env::var("POSTRENDER_EMBED_URL").unwrap_or_else(|_| "http://127.0.0.1:11434".into());
    let model = std::env::var("POSTRENDER_EMBED_MODEL").unwrap_or_else(|_| "bge-m3".into());
    let input: String = s.chars().take(4000).collect();
    let body = serde_json::json!({"model": model, "input": input});
    let agent = ureq::AgentBuilder::new()
        .timeout_connect(std::time::Duration::from_millis(500))
        .timeout(std::time::Duration::from_secs(20))
        .build();
    let resp = agent
        .post(&format!("{}/api/embed", base.trim_end_matches('/')))
        .set("content-type", "application/json")
        .send_string(&body.to_string())
        .map_err(|e| e.to_string())?;
    let v: serde_json::Value =
        serde_json::from_str(&resp.into_string().map_err(|e| e.to_string())?)
            .map_err(|e| e.to_string())?;
    let arr = v["embeddings"]
        .as_array()
        .and_then(|a| a.get(0))
        .and_then(|x| x.as_array())
        .ok_or("no embedding")?;
    let mut out: Vec<f32> = arr
        .iter()
        .map(|x| x.as_f64().unwrap_or(0.0) as f32)
        .collect();
    let n = out.iter().map(|x| x * x).sum::<f32>().sqrt();
    if n > 0.0 {
        for x in out.iter_mut() {
            *x /= n;
        }
    }
    Ok(out)
}

pub fn embed_vec(s: &str) -> Vec<f32> {
    embed(s)
}

static EMBED_FALLBACKS: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
static AUTO_SEAL_TICK: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

fn embed_cache() -> &'static std::sync::Mutex<std::collections::HashMap<String, Vec<f32>>> {
    static C: std::sync::OnceLock<std::sync::Mutex<std::collections::HashMap<String, Vec<f32>>>> =
        std::sync::OnceLock::new();
    C.get_or_init(|| std::sync::Mutex::new(std::collections::HashMap::new()))
}

/// 远程 embedding 失败（退回本地哈希）的累计次数——用于发现静默降级。
pub fn embed_fallbacks() -> usize {
    EMBED_FALLBACKS.load(std::sync::atomic::Ordering::Relaxed)
}

fn embed(s: &str) -> Vec<f32> {
    let key: String = s.chars().take(4000).collect();
    if let Ok(m) = embed_cache().lock() {
        if let Some(v) = m.get(&key) {
            return v.clone();
        }
    }
    let v = if std::env::var("POSTRENDER_EMBED").ok().as_deref() == Some("0") {
        embed_local(&key)
    } else {
        match embed_remote(&key) {
            Ok(v) => v,
            Err(_) => {
                EMBED_FALLBACKS.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                embed_local(&key)
            }
        }
    };
    if let Ok(mut m) = embed_cache().lock() {
        if m.len() >= 256 {
            if let Some(k) = m.keys().next().cloned() {
                m.remove(&k);
            }
        }
        m.insert(key, v.clone());
    }
    v
}

fn embed_local(s: &str) -> Vec<f32> {
    use std::hash::{Hash, Hasher};
    const DIM: usize = 32;
    let mut v = vec![0f32; DIM];
    let cs: Vec<char> = s.chars().flat_map(|c| c.to_lowercase()).collect();
    for w in cs.windows(2) {
        let t: String = w.iter().collect();
        if t.trim().is_empty() {
            continue;
        }
        let mut h = std::collections::hash_map::DefaultHasher::new();
        t.hash(&mut h);
        v[(h.finish() as usize) % DIM] += 1.0;
    }
    let n = v.iter().map(|x| x * x).sum::<f32>().sqrt();
    if n > 0.0 {
        for x in v.iter_mut() {
            *x /= n;
        }
    }
    v
}

fn cosine(a: &[f32], b: &[f32]) -> f32 {
    let n = a.len().min(b.len());
    let mut d = 0.0f32;
    for i in 0..n {
        d += a[i] * b[i];
    }
    d
}

/// 清洗 assistant 输出：DSH 的 content 可能是 block 数组（含 reasoning / tool-call / tool-result）。
/// 只保留 text 块，避免把历史推理和待执行工具片段当成“结果”解构、回注后诱发重复工具调用。
pub fn sanitize_answer(raw: &str) -> String {
    let s = raw.trim();
    if !(s.starts_with('[') && s.ends_with(']')) {
        return s.to_string();
    }
    if let Ok(v) = serde_json::from_str::<serde_json::Value>(s) {
        if let Some(arr) = v.as_array() {
            // 只有“每个元素都带 type”的数组才按 block 处理，避免误删普通 JSON 文本
            if !arr
                .iter()
                .all(|b| b.get("type").and_then(|x| x.as_str()).is_some())
            {
                return s.to_string();
            }
            let mut parts: Vec<String> = Vec::new();
            for b in arr {
                match b.get("type").and_then(|x| x.as_str()).unwrap_or("") {
                    "text" => {
                        if let Some(t) = b.get("text").and_then(|x| x.as_str()) {
                            if !t.trim().is_empty() {
                                parts.push(t.to_string());
                            }
                        }
                    }
                    // 内部块一律不进入意义单元：推理、工具调用、工具结果
                    "reasoning" | "thinking" | "tool-call" | "tool_call" | "tool-result"
                    | "tool_result" | "tool_use" | "tool-output" | "tool_output" => {}
                    _ => {
                        if let Some(t) = b.get("text").and_then(|x| x.as_str()) {
                            if !t.trim().is_empty() {
                                parts.push(t.to_string());
                            }
                        }
                    }
                }
            }
            return parts.join("\n").trim().to_string();
        }
    }
    s.to_string()
}

/// 判断一个 artifact 是否是“内部块原文”（旧数据兼容：修复前已落盘的 reasoning / tool-call）。
fn is_internal_artifact(u: &Unit) -> bool {
    if u.kind != "artifact" {
        return false;
    }
    let t = u.text.trim_start();
    if !t.starts_with('[') {
        return false;
    }
    if let Ok(v) = serde_json::from_str::<serde_json::Value>(t) {
        if let Some(arr) = v.as_array() {
            return arr.iter().any(|b| {
                matches!(
                    b.get("type").and_then(|x| x.as_str()).unwrap_or(""),
                    "reasoning"
                        | "thinking"
                        | "tool-call"
                        | "tool_call"
                        | "tool-result"
                        | "tool_result"
                        | "tool_use"
                        | "tool-output"
                        | "tool_output"
                )
            });
        }
    }
    // 旧数据可能被截断（例如 take(300)），JSON 不完整：按 block 类型特征判断
    [
        "reasoning",
        "thinking",
        "tool-call",
        "tool_call",
        "tool-result",
        "tool_result",
        "tool_use",
        "tool-output",
        "tool_output",
    ]
    .iter()
    .any(|k| t.contains(&format!("\"type\":\"{k}\"")) || t.contains(&format!("\"type\": \"{k}\"")))
}

/// 短对话用的规则版解构（不调用模型）：intent + 关键词命中的 constraint + artifact。
pub fn deconstruct_rule(round: u64, user: &str, answer: &str) -> Vec<Unit> {
    let answer = sanitize_answer(answer);
    let ts = now();
    let mut out: Vec<Unit> = Vec::new();
    let mk = |kind: &str, text: String, importance: f64, pinned: bool| -> Unit {
        let u = Unit {
            id: String::new(),
            kind: kind.to_string(),
            text: text.clone(),
            refs: vec![],
            importance,
            status: "active".into(),
            t_valid: ts,
            pinned,
            sealed: false,
            keywords: kws(&text),
            vec: embed(&text),
            scope: String::new(),
            expires_at: 0,
        };
        u
    };
    out.push(mk("intent", user.chars().take(200).collect(), 0.9, false));
    for s in user.split(['。', '\n', '；', ';']) {
        let s = s.trim();
        if s.chars().count() >= 2
            && (s.contains("不要")
                || s.contains("不准")
                || s.contains("必须")
                || s.contains("不得")
                || s.contains("不能")
                || s.contains("禁止")
                || s.contains("只能")
                || s.contains("记住")
                || s.contains("不含")
                || s.contains("不算"))
        {
            out.push(mk("constraint", s.to_string(), 0.9, true));
        }
    }
    // 规则版补 decision / open / lesson：从用户与结果里按线索词抽，避免只有 intent+artifact 的扁平工作台
    let mut seen: std::collections::HashSet<(String, String)> = out
        .iter()
        .map(|u| (u.kind.clone(), u.text.clone()))
        .collect();
    let mut add_kind = |kind: &str, text: &str, importance: f64| {
        let t = text.trim().to_string();
        let key = (kind.to_string(), t.clone());
        if t.chars().count() >= 4 && t.chars().count() <= 200 && !seen.contains(&key) {
            seen.insert(key);
            out.push(mk(kind, t, importance, false));
        }
    };
    for src in [user, answer.as_str()] {
        for s in src.split(['。', '\n', '；', ';']) {
            let s = s.trim();
            if s.chars().count() < 4 {
                continue;
            }
            if s.contains("决定")
                || s.contains("采用")
                || s.contains("选择")
                || s.contains("定为")
                || s.contains("最终用")
                || s.contains("方案是")
            {
                add_kind("decision", s, 0.85);
            } else if s.contains("待办")
                || s.contains("待验证")
                || s.contains("待确认")
                || s.contains("下一步")
                || s.contains("还需要")
                || s.contains("未完成")
                || s.contains("后续")
                || s.contains("继续跟进")
                || s.contains("TODO")
            {
                add_kind("open", s, 0.85);
            } else if s.contains("教训")
                || s.contains("踩坑")
                || s.contains("注意")
                || s.contains("以后")
                || s.contains("下次")
                || s.contains("经验")
            {
                add_kind("lesson", s, 0.7);
            }
        }
    }
    if !answer.trim().is_empty() {
        out.push(mk(
            "artifact",
            answer.chars().take(300).collect(),
            0.5,
            false,
        ));
    }
    for (i, u) in out.iter_mut().enumerate() {
        u.id = format!("u-{round}-r{i}");
        u.scope = if u.kind == "constraint" {
            "global".into()
        } else {
            "session".into()
        };
        u.expires_at = {
            let t = ttl_for(&u.kind);
            if t > 0 {
                ts + t
            } else {
                0
            }
        };
    }
    out
}

fn file_stamp(p: &std::path::Path) -> (u64, u64) {
    match std::fs::metadata(p) {
        Ok(m) => {
            let t = m
                .modified()
                .ok()
                .and_then(|x| x.duration_since(std::time::UNIX_EPOCH).ok())
                .map(|d| d.as_nanos() as u64)
                .unwrap_or(0);
            (t, m.len())
        }
        Err(_) => (0, 0),
    }
}
fn units_cache() -> &'static std::sync::Mutex<
    std::collections::HashMap<String, ((u64, u64), std::sync::Arc<Vec<Unit>>)>,
> {
    static C: std::sync::OnceLock<
        std::sync::Mutex<
            std::collections::HashMap<String, ((u64, u64), std::sync::Arc<Vec<Unit>>)>,
        >,
    > = std::sync::OnceLock::new();
    C.get_or_init(|| std::sync::Mutex::new(std::collections::HashMap::new()))
}
fn segments_cache(
) -> &'static std::sync::Mutex<std::collections::HashMap<String, ((u64, u64), Vec<SegmentCard>)>> {
    static C: std::sync::OnceLock<
        std::sync::Mutex<std::collections::HashMap<String, ((u64, u64), Vec<SegmentCard>)>>,
    > = std::sync::OnceLock::new();
    C.get_or_init(|| std::sync::Mutex::new(std::collections::HashMap::new()))
}

/// 带 mtime+size 缓存的读取（同一文件未变时不重读/重解析）。
pub fn load_units(chain_id: &str) -> std::sync::Arc<Vec<Unit>> {
    let p = mem_path(chain_id, "units.jsonl");
    let st = file_stamp(&p);
    if st.1 > 0 {
        if let Ok(m) = units_cache().lock() {
            if let Some((s0, v)) = m.get(chain_id) {
                if *s0 == st {
                    return v.clone();
                }
            }
        }
    }
    let s = std::fs::read_to_string(&p).unwrap_or_default();
    let v: Vec<Unit> = s
        .lines()
        .filter_map(|l| serde_json::from_str::<Unit>(l).ok())
        .collect();
    let arc = std::sync::Arc::new(v);
    if let Ok(mut m) = units_cache().lock() {
        m.insert(chain_id.to_string(), (st, arc.clone()));
    }
    arc
}

fn store_lock() -> &'static std::sync::Mutex<()> {
    static L: std::sync::OnceLock<std::sync::Mutex<()>> = std::sync::OnceLock::new();
    L.get_or_init(|| std::sync::Mutex::new(()))
}

fn save_units(chain_id: &str, units: &[Unit]) {
    let p = mem_path(chain_id, "units.jsonl");
    if let Some(d) = p.parent() {
        let _ = std::fs::create_dir_all(d);
    }
    // 原子替换：先写临时文件再 rename，避免并发/崩溃留下半行 JSON。
    let tmp = p.with_extension("jsonl.tmp");
    let mut f = match std::fs::File::create(&tmp) {
        Ok(f) => f,
        Err(_) => return,
    };
    for u in units {
        let _ = writeln!(f, "{}", serde_json::to_string(u).unwrap_or_default());
    }
    let _ = f.flush();
    drop(f);
    if std::fs::rename(&tmp, &p).is_err() {
        let _ = std::fs::remove_file(&p);
        let _ = std::fs::rename(&tmp, &p);
    }
}

/// 把链内已落盘的“内部块 artifact”（reasoning / tool-call）标记为 invalid。
/// 返回清理条数。用于修复前产生的脏数据，避免它们继续被注入。
pub fn sanitize_units(chain_id: &str) -> usize {
    let _guard = store_lock().lock().unwrap();
    let mut units = (*load_units(chain_id)).clone();
    let mut n = 0usize;
    for u in units.iter_mut() {
        if u.status != "invalid" && is_internal_artifact(u) {
            u.status = "invalid".into();
            n += 1;
        }
    }
    if n > 0 {
        save_units(chain_id, &units);
    }
    n
}

pub fn append_units(chain_id: &str, new_units: &[Unit]) {
    let _guard = store_lock().lock().unwrap();
    let mut all = (*load_units(chain_id)).clone();
    for nu in new_units {
        // 精确重复的（同 kind+text、active）跳过
        if all
            .iter()
            .any(|u| u.status != "invalid" && u.kind == nu.kind && u.text == nu.text)
        {
            continue;
        }
        // 语义冲突/取代：新的 constraint/decision 与旧的同 kind 余弦 > 0.9 → 旧标 invalid
        if (nu.kind == "constraint" || nu.kind == "decision") && !nu.vec.is_empty() {
            for old in all.iter_mut() {
                if old.status != "invalid"
                    && old.kind == nu.kind
                    && !old.vec.is_empty()
                    && cosine(&old.vec, &nu.vec) > 0.9
                    && old.text != nu.text
                {
                    old.status = "invalid".into();
                }
            }
        }
        all.push(nu.clone());
    }
    save_units(chain_id, &all);
}

pub fn load_segments(chain_id: &str) -> Vec<SegmentCard> {
    let p = mem_path(chain_id, "segments.jsonl");
    let st = file_stamp(&p);
    if st.1 > 0 {
        if let Ok(m) = segments_cache().lock() {
            if let Some((s0, v)) = m.get(chain_id) {
                if *s0 == st {
                    return v.clone();
                }
            }
        }
    }
    let s = std::fs::read_to_string(&p).unwrap_or_default();
    let v: Vec<SegmentCard> = s
        .lines()
        .filter_map(|l| serde_json::from_str::<SegmentCard>(l).ok())
        .collect();
    if let Ok(mut m) = segments_cache().lock() {
        m.insert(chain_id.to_string(), (st, v.clone()));
    }
    v
}

fn append_segment(chain_id: &str, card: &SegmentCard) {
    let p = mem_path(chain_id, "segments.jsonl");
    if let Some(d) = p.parent() {
        let _ = std::fs::create_dir_all(d);
    }
    if let Ok(mut f) = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(&p)
    {
        let _ = writeln!(f, "{}", serde_json::to_string(card).unwrap_or_default());
    }
}

/// 解构：模型把本轮请求+结果拆成意义单元；失败时退化（intent + artifact）。
pub fn deconstruct(
    chat: &dyn Fn(&str, &str, &str) -> Result<String, String>,
    chief: &str,
    round: u64,
    user: &str,
    answer: &str,
) -> Vec<Unit> {
    let answer = sanitize_answer(answer);
    let sys = "你是上下文解构器，做本轮结束的上下文解构：把本轮请求与本轮结果拆成意义单元，输出严格 JSON：{\"units\":[{\"kind\":\"intent|constraint|decision|fact|artifact|open|lesson\",\"text\":\"...\",\"importance\":0.0-1.0,\"pinned\":true|false,\"refs\":[]}]}。constraint 必须逐字摘录用户原文（不重写）；不要编造；没有就给空数组。";
    let msg = format!(
        "本轮用户请求：\n{}\n\n本轮结果：\n{}",
        user,
        answer.chars().take(6000).collect::<String>()
    );
    let mut units: Vec<Unit> = Vec::new();
    if let Ok(t) = chat(chief, sys, &msg) {
        if let (Some(a), Some(b)) = (t.find('{'), t.rfind('}')) {
            if let Ok(v) = serde_json::from_str::<serde_json::Value>(&t[a..=b]) {
                if let Some(arr) = v.get("units").and_then(|x| x.as_array()) {
                    for x in arr {
                        let text = x["text"].as_str().unwrap_or("").trim().to_string();
                        if text.is_empty() {
                            continue;
                        }
                        units.push(Unit {
                            id: String::new(),
                            kind: x["kind"].as_str().unwrap_or("fact").to_string(),
                            text,
                            refs: x["refs"]
                                .as_array()
                                .map(|a| {
                                    a.iter()
                                        .filter_map(|s| s.as_str().map(|s| s.to_string()))
                                        .collect()
                                })
                                .unwrap_or_default(),
                            importance: x["importance"].as_f64().unwrap_or(0.5),
                            status: "active".into(),
                            t_valid: 0,
                            pinned: x["pinned"].as_bool().unwrap_or(false),
                            sealed: false,
                            keywords: vec![],
                            vec: vec![],
                            scope: String::new(),
                            expires_at: 0,
                        });
                    }
                }
            }
        }
    }
    if units.is_empty() {
        units.push(Unit {
            id: String::new(),
            kind: "intent".into(),
            text: user.to_string(),
            refs: vec![],
            importance: 0.9,
            status: "active".into(),
            t_valid: 0,
            pinned: false,
            sealed: false,
            keywords: vec![],
            vec: vec![],
            scope: String::new(),
            expires_at: 0,
        });
        if !answer.trim().is_empty() {
            units.push(Unit {
                id: String::new(),
                kind: "artifact".into(),
                text: answer.chars().take(400).collect(),
                refs: vec![],
                importance: 0.5,
                status: "active".into(),
                t_valid: 0,
                pinned: false,
                sealed: false,
                keywords: vec![],
                vec: vec![],
                scope: String::new(),
                expires_at: 0,
            });
        }
    }
    // 逐字校验：constraint 必须能在本轮原文里找到；找不到就降级为 fact（不编造）
    let source = format!(
        "{user}
{answer}"
    );
    for u in units.iter_mut() {
        // 逐字校验：所有锚点类（constraint/decision/open）必须在原文中逐字出现，否则降级为 fact
        if (u.kind == "constraint" || u.kind == "decision" || u.kind == "open")
            && !source.contains(u.text.trim())
        {
            u.kind = "fact".into();
            u.pinned = false;
        }
    }
    let ts = now();
    for (i, u) in units.iter_mut().enumerate() {
        u.id = format!("u-{round}-{i}");
        u.t_valid = ts;
        if u.kind == "constraint" {
            u.pinned = true;
        }
        u.scope = if u.kind == "constraint" {
            "global".into()
        } else {
            "session".into()
        };
        u.expires_at = {
            let t = ttl_for(&u.kind);
            if t > 0 {
                ts + t
            } else {
                0
            }
        };
        u.keywords = kws(&u.text);
        u.vec = embed(&u.text);
    }
    units
}

/// 有效（未失效/未封存/未过期）单元。
pub fn alive(u: &Unit) -> bool {
    u.status != "invalid" && !u.sealed && (u.expires_at == 0 || u.expires_at > now())
}

fn is_anchor(u: &Unit) -> bool {
    u.pinned || matches!(u.kind.as_str(), "constraint" | "decision" | "open")
}

/// 重构：按本次请求从意义图谱组装「工作台」上下文（不是摘要段）。
pub fn reconstruct(chain_id: &str, user: &str) -> String {
    let units = load_units(chain_id);
    let segs = load_segments(chain_id);
    if units.is_empty() && segs.is_empty() {
        return String::new();
    }
    let qv = embed(user);
    let qk = kws(user);
    let mut seen = std::collections::HashSet::new();
    let anchors: Vec<Unit> = units
        .iter()
        .filter(|u| alive(u) && is_anchor(u))
        .filter(|u| seen.insert(u.text.clone()))
        .cloned()
        .collect();
    let mut anchors = anchors;
    anchors.sort_by_key(|u| {
        if u.kind == "constraint" || u.kind == "open" {
            0
        } else {
            1
        }
    });
    let is_ack = |t: &str| -> bool {
        matches!(
            t.trim(),
            "好的"
                | "嗯"
                | "嗯嗯"
                | "继续"
                | "ok"
                | "OK"
                | "谢谢"
                | "收到"
                | "明白"
                | "可以"
                | "行"
        )
    };
    let mut active: Vec<Unit> = units
        .iter()
        .filter(|u| alive(u) && !is_anchor(u) && !is_ack(&u.text) && !is_internal_artifact(u))
        .cloned()
        .collect();
    active.sort_by(|a, b| {
        let sa = cosine(&qv, &a.vec) * 2.0
            + a.keywords
                .iter()
                .filter(|k| qk.iter().any(|q| q == *k))
                .count() as f32
            + a.importance as f32 * 0.1;
        let sb = cosine(&qv, &b.vec) * 2.0
            + b.keywords
                .iter()
                .filter(|k| qk.iter().any(|q| q == *k))
                .count() as f32
            + b.importance as f32 * 0.1;
        sb.partial_cmp(&sa).unwrap_or(std::cmp::Ordering::Equal)
    });
    let mut s = String::from("## 工作台（解构-重构）\n");
    if !anchors.is_empty() {
        s.push_str("### 全局锚点（硬约束/决策/未决）\n");
        for u in anchors.iter().take(20) {
            s.push_str(&format!(
                "- [{}] {}\n",
                u.kind,
                u.text.chars().take(300).collect::<String>()
            ));
        }
    }
    if !active.is_empty() {
        s.push_str("### 活动单元（按相关性）\n");
        for u in active.iter().take(12) {
            s.push_str(&format!(
                "- [{}] {} (id={})\n",
                u.kind,
                u.text.chars().take(300).collect::<String>(),
                u.id
            ));
        }
    }
    if !segs.is_empty() {
        s.push_str("### 历史段（会话链）\n");
        for c in segs.iter().rev().take(10) {
            s.push_str(&format!(
                "- {} (round {}-{}): {} [{}]\n",
                c.seg_id,
                c.from_round,
                c.to_round,
                c.topic.chars().take(120).collect::<String>(),
                c.keywords
                    .iter()
                    .take(6)
                    .cloned()
                    .collect::<Vec<_>>()
                    .join(",")
            ));
        }
    }
    let relu = search_units(chain_id, user, 10);
    let mut srel = String::new();
    let mut added = 0usize;
    for (id, text, sc) in &relu {
        if *sc <= 0.0 {
            continue;
        }
        srel.push_str(&format!(
            "- [{}] {}
",
            id,
            text.chars().take(160).collect::<String>()
        ));
        added += 1;
        if added >= 6 {
            break;
        }
    }
    if !srel.is_empty() {
        s.push_str(
            "### 相关单元
",
        );
        s.push_str(&srel);
    }
    let rel = search_segments(chain_id, user, 3);
    if !rel.is_empty() {
        s.push_str(
            "### 相关段（可 expand）
",
        );
        for (id, topic, sc) in &rel {
            s.push_str(&format!(
                "- {} score={:.2} {}
",
                id,
                sc,
                topic.chars().take(80).collect::<String>()
            ));
        }
    }
    s
}

/// 注入前不变量校验：未封存的 constraint/open 必须在渲染出的上下文里（逐字子串）。
pub fn verify_context(chain_id: &str, ctx: &str) -> Vec<String> {
    let units = load_units(chain_id);
    let mut missing = Vec::new();
    for u in units
        .iter()
        .filter(|u| alive(u) && (u.kind == "constraint" || u.kind == "open"))
    {
        if !ctx.contains(u.text.trim()) {
            missing.push(u.text.clone());
        }
    }
    missing
}

/// 从 query 里收集数字编号（第N轮 / 记录N / 任务N 的 N）。
fn query_numbers(s: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let mut cur = String::new();
    for ch in s.chars() {
        if ch.is_ascii_digit() {
            cur.push(ch);
        } else if !cur.is_empty() {
            if !out.contains(&cur) {
                out.push(cur.clone());
            }
            cur.clear();
        }
    }
    if !cur.is_empty() && !out.contains(&cur) {
        out.push(cur);
    }
    out
}

/// 文本里是否出现“第N轮 / 记录N= / 任务N”且 N 后面不是数字（避免 1 命中 13）。
fn has_entity(text: &str, n: &str) -> bool {
    let keys = [
        format!("第{}轮", n),
        format!("第 {} 轮", n),
        format!("记录{}=", n),
        format!("任务{}", n),
        format!("任务 {} ", n),
    ];
    for key in &keys {
        let mut start = 0usize;
        while let Some(pos) = text[start..].find(key) {
            let end = start + pos + key.len();
            let next = text[end..].chars().next();
            if next.map_or(true, |c| !c.is_ascii_digit()) {
                return true;
            }
            start = end;
        }
    }
    false
}

/// 单元检索：按 vec 余弦 + 关键词重合（用于窗口外检索，不把全量灌进上下文）。
pub fn search_units(chain_id: &str, query: &str, k: usize) -> Vec<(String, String, f32)> {
    let qv = embed(query);
    let qk = kws(query);
    let units = load_units(chain_id);
    let nums = query_numbers(query);
    // 普通检索只取 active；带数字实体时允许把已封存单元拉回来直接命中（跨段 expand 的兜底）
    let cands: Vec<&Unit> = units
        .iter()
        .filter(|u| {
            (alive(u) || (!nums.is_empty() && nums.iter().any(|n| has_entity(&u.text, n))))
                && !is_internal_artifact(u)
        })
        .collect();
    // 关键词在建单元时已算好；旧数据缺关键词才回退重算，避免每次检索把所有 unit 再切一遍
    let docs: Vec<Vec<String>> = cands
        .iter()
        .map(|u| {
            if u.keywords.is_empty() {
                kws(&u.text)
            } else {
                u.keywords.clone()
            }
        })
        .collect();
    let bm = bm25(&qk, &docs);
    let bmax = bm.iter().cloned().fold(0.0f64, |a, b| a.max(b)).max(1e-6);
    // query 里的数字/编号 token（第 50 轮 / 记录50 / 任务1）作为 exact 命中特征
    let qtok: Vec<String> = query
        .split(|c: char| !c.is_ascii_alphanumeric() && c != '-')
        .filter(|s| !s.is_empty())
        .map(|s| s.to_ascii_lowercase())
        .collect();
    // 多路召回：BM25 归一 + 余弦 + 关键词 + exact（数字/编号）
    let mut scored: Vec<(f32, usize)> = cands
        .iter()
        .enumerate()
        .map(|(i, u)| {
            let cos = cosine(&qv, &u.vec).max(0.0);
            let kw = u
                .keywords
                .iter()
                .filter(|x| qk.iter().any(|q| *q == **x))
                .count() as f32;
            let b = ((bm.get(i).copied().unwrap_or(0.0)) / bmax) as f32;
            let lower = u.text.to_ascii_lowercase();
            let exact_n = qtok
                .iter()
                .filter(|n| {
                    lower.contains(&format!("第{}轮", n))
                        || lower.contains(&format!("第 {} 轮", n))
                        || lower.contains(&format!("任务{}", n))
                        || lower.contains(&format!("记录{}=", n))
                })
                .count();
            let exact = if exact_n > 0 { 1.0 } else { 0.0 };
            let sc = 0.30 * b + 0.25 * cos + 0.10 * (kw / (1.0 + kw)) + 0.35 * exact;
            (sc, i)
        })
        .filter(|(sc, _)| *sc > 0.0)
        .collect();
    scored.sort_by(|a, b| b.0.partial_cmp(&a.0).unwrap_or(std::cmp::Ordering::Equal));
    // 数字实体直查优先：第N轮/记录N/任务N 精确命中必须进结果，不受 BM25/余弦排序截断影响
    let mut entity_hits: Vec<(f32, usize)> = Vec::new();
    if !nums.is_empty() {
        for (i, u) in cands.iter().enumerate() {
            if nums.iter().any(|n| has_entity(&u.text, n)) {
                entity_hits.push((1.0, i));
            }
        }
    }
    for (sc, i) in scored {
        if !entity_hits.iter().any(|(_, j)| *j == i) {
            entity_hits.push((sc, i));
        }
    }
    entity_hits.truncate(k);
    entity_hits
        .into_iter()
        .map(|(sc, i)| (cands[i].id.clone(), cands[i].text.clone(), sc))
        .collect()
}

/// 段卡检索：vec 余弦 + 关键词重合。
pub fn search_segments(chain_id: &str, query: &str, k: usize) -> Vec<(String, String, f32)> {
    let qv = embed(query);
    let qk = kws(query);
    let segs = load_segments(chain_id);
    let mut hits: Vec<(String, String, f32)> = segs
        .iter()
        .map(|c| {
            let cos = cosine(&qv, &c.vec);
            let kw = c
                .keywords
                .iter()
                .filter(|x| qk.iter().any(|q| *q == **x))
                .count() as f32;
            (c.seg_id.clone(), c.topic.clone(), cos * 2.0 + kw)
        })
        .filter(|(_, _, sc)| *sc > 0.0)
        .collect();
    hits.sort_by(|a, b| b.2.partial_cmp(&a.2).unwrap_or(std::cmp::Ordering::Equal));
    hits.truncate(k);
    hits
}

/// 段展开：按 seg_id 取回该段内各单元原文（可回溯）。
pub fn expand_segment(chain_id: &str, seg_id: &str) -> Option<String> {
    let segs = load_segments(chain_id);
    let c = segs.iter().find(|s| s.seg_id == seg_id)?;
    let units = load_units(chain_id);
    let mut out = Vec::new();
    for id in &c.unit_ids {
        if let Some(u) = units.iter().find(|u| &u.id == id) {
            out.push(u.text.clone());
        }
    }
    Some(out.join(
        "
",
    ))
}

/// 锚定段封存：窗口占用 ≥ 窗口 × ratio 时，把最老的非锚点未封存单元封成一张段卡（会话链）。
pub fn maybe_seal(chain_id: &str, window_tokens: u64) -> Option<SegmentCard> {
    let _guard = store_lock().lock().unwrap();
    let trigger: f64 = std::env::var("POSTRENDER_SEAL_RATIO")
        .ok()
        .and_then(|s| s.parse().ok())
        .unwrap_or_else(|| {
            if window_tokens >= 700_000 {
                0.6
            } else if window_tokens >= 180_000 {
                0.7
            } else {
                0.75
            }
        });
    let target: f64 = std::env::var("POSTRENDER_SEAL_TARGET")
        .ok()
        .and_then(|s| s.parse().ok())
        .unwrap_or(0.35);
    if window_tokens == 0 {
        return None;
    }
    let mut units = (*load_units(chain_id)).clone();
    // 锚点容量：超过 POSTRENDER_ANCHOR_CAP（默认 40）时，把最老的“非硬约束”锚点降级为普通 fact（可被封存），硬约束永不降级
    let anchor_cap: usize = std::env::var("POSTRENDER_ANCHOR_CAP")
        .ok()
        .and_then(|s| s.parse().ok())
        .unwrap_or(40);
    let anchor_total = units.iter().filter(|u| !u.sealed && is_anchor(u)).count();
    if anchor_total > anchor_cap {
        let mut idxs: Vec<usize> = units
            .iter()
            .enumerate()
            .filter(|(_, u)| !u.sealed && is_anchor(u) && u.kind != "constraint")
            .map(|(i, _)| i)
            .collect();
        idxs.sort_by_key(|&i| units[i].t_valid);
        let take = anchor_total - anchor_cap;
        let picked: Vec<usize> = idxs.into_iter().take(take).collect();
        if !picked.is_empty() {
            let texts: Vec<String> = picked.iter().map(|&i| units[i].text.clone()).collect();
            let joined = texts.join(" / ");
            let card = SegmentCard {
                seg_id: format!("seg-{}", load_segments(chain_id).len() + 1),
                from_round: 0,
                to_round: 0,
                topic: format!(
                    "锚点归档：{}",
                    texts
                        .get(0)
                        .cloned()
                        .unwrap_or_default()
                        .chars()
                        .take(60)
                        .collect::<String>()
                ),
                anchors: texts.iter().take(3).cloned().collect(),
                keywords: kws(&joined),
                vec: embed(&joined),
                refs: vec![],
                unit_ids: picked.iter().map(|&i| units[i].id.clone()).collect(),
                created_at: now(),
            };
            for &i in &picked {
                units[i].sealed = true;
            }
            save_units(chain_id, &units);
            append_segment(chain_id, &card);
        }
    }
    let wins = window_tokens as f64;
    let unsealed_tokens = |us: &[Unit]| -> f64 {
        us.iter()
            .filter(|u| !u.sealed)
            .map(|u| estimate_tokens(&u.text) as f64)
            .sum::<f64>()
    };
    if unsealed_tokens(&units) < wins * trigger {
        return None;
    }
    // 选最老的非锚点未封存单元（按 t_valid）；单段最多 SEG_MAX_UNITS，避免一次封出巨大段卡
    let mut idxs: Vec<usize> = units
        .iter()
        .enumerate()
        .filter(|(_, u)| !u.sealed && !is_anchor(u))
        .map(|(i, _)| i)
        .collect();
    idxs.sort_by_key(|&i| units[i].t_valid);
    let seg_max: usize = std::env::var("POSTRENDER_SEG_MAX_UNITS")
        .ok()
        .and_then(|x| x.parse().ok())
        .unwrap_or(500);
    idxs.truncate(seg_max);
    let mut picked: Vec<usize> = Vec::new();
    let total_unsealed = unsealed_tokens(&units);
    let mut picked_tokens = 0.0f64;
    for i in idxs {
        picked_tokens += estimate_tokens(&units[i].text) as f64;
        picked.push(i);
        if total_unsealed - picked_tokens <= wins * target {
            break;
        }
    }
    if picked.is_empty() {
        return None;
    }
    let ts = now();
    let texts: Vec<String> = picked.iter().map(|&i| units[i].text.clone()).collect();
    let joined = texts.join(" / ");
    let refs: Vec<String> = picked.iter().flat_map(|&i| units[i].refs.clone()).collect();
    let card = SegmentCard {
        seg_id: format!("seg-{}", load_segments(chain_id).len() + 1),
        from_round: picked.iter().map(|&i| units[i].t_valid).min().unwrap_or(ts),
        to_round: picked.iter().map(|&i| units[i].t_valid).max().unwrap_or(ts),
        topic: {
            let head = texts
                .iter()
                .take(3)
                .map(|t| t.chars().take(36).collect::<String>())
                .collect::<Vec<_>>()
                .join(" / ");
            let kw = kws(&joined)
                .iter()
                .take(8)
                .cloned()
                .collect::<Vec<_>>()
                .join(",");
            format!("{} [{}]", head.chars().take(100).collect::<String>(), kw)
        },
        anchors: Vec::new(),
        keywords: kws(&joined),
        vec: embed(&joined),
        refs,
        unit_ids: picked.iter().map(|&i| units[i].id.clone()).collect(),
        created_at: ts,
    };
    for &i in &picked {
        units[i].sealed = true;
    }
    save_units(chain_id, &units);
    append_segment(chain_id, &card);
    Some(card)
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct CtxState {
    #[serde(default)]
    pub epoch: u64,
    #[serde(default)]
    pub round: u64,
    #[serde(default)]
    pub prefix: String,
    #[serde(default)]
    pub sealed: usize,
    #[serde(default)]
    pub units_at: usize,
}

fn ctx_path(chain_id: &str) -> std::path::PathBuf {
    mem_path(chain_id, "ctx-state.json")
}
fn load_ctx(chain_id: &str) -> Option<CtxState> {
    std::fs::read_to_string(ctx_path(chain_id))
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
}
fn save_ctx(chain_id: &str, st: &CtxState) {
    let _ = std::fs::write(
        ctx_path(chain_id),
        serde_json::to_string(st).unwrap_or_default(),
    );
}

/// 稳定前缀：锚点层 + 段卡列表（顺序稳定：按 t_valid / seg 顺序，只追加不重排）。
pub fn build_prefix(chain_id: &str) -> String {
    let units = load_units(chain_id);
    let segs = load_segments(chain_id);
    let mut s = String::from(
        "## 稳定前缀
",
    );
    let mut anchors: Vec<Unit> = units
        .iter()
        .filter(|u| alive(u) && is_anchor(u) && u.scope != "task")
        .cloned()
        .collect();
    anchors.sort_by_key(|u| u.t_valid);
    if !anchors.is_empty() {
        s.push_str(
            "### 全局锚点（硬约束/决策/未决）
",
        );
        for u in anchors.iter().take(40) {
            s.push_str(&format!(
                "- [{}] {}
",
                u.kind,
                u.text.chars().take(300).collect::<String>()
            ));
        }
    }
    if !segs.is_empty() {
        s.push_str(
            "### 历史段（会话链）
",
        );
        for c in segs.iter().take(8) {
            s.push_str(&format!(
                "- {} (round {}-{}): {}
",
                c.seg_id,
                c.from_round,
                c.to_round,
                c.topic.chars().take(120).collect::<String>()
            ));
        }
    }
    s
}

/// 动态尾：rebuild 之后新增的单元 + 相关段（每轮变，放最后，未命中缓存也不贵）。
pub fn build_tail(chain_id: &str, user: &str, from: usize) -> String {
    let units = load_units(chain_id);
    let mut s = String::new();
    let mut shown_ids: std::collections::HashSet<String> = std::collections::HashSet::new();
    let mut newu: Vec<&Unit> = units
        .iter()
        .skip(from)
        .filter(|u| alive(u) && !is_internal_artifact(u))
        .collect();
    newu.sort_by_key(|u| u.t_valid);
    if !newu.is_empty() {
        s.push_str(
            "### 本轮新增
",
        );
        for u in newu.iter().take(12) {
            s.push_str(&format!(
                "- [{}] {}
",
                u.kind,
                u.text.chars().take(200).collect::<String>()
            ));
            shown_ids.insert(u.id.clone());
        }
    }
    let relu = search_units(chain_id, user, 10);
    let mut srel = String::new();
    let mut added = 0usize;
    for (id, text, sc) in &relu {
        if *sc <= 0.0 {
            continue;
        }
        srel.push_str(&format!(
            "- [{}] {}",
            id,
            text.chars().take(160).collect::<String>()
        ));
        srel.push('\n');
        shown_ids.insert(id.clone());
        added += 1;
        if added >= 4 {
            break;
        }
    }
    if !srel.is_empty() {
        s.push_str(
            "### 相关单元
",
        );
        s.push_str(&srel);
    }
    // 事实索引（页表）：相关单元优先，其次按新旧（旧索引按 importance 排序，长会话会把最早 10 条永远顶在前面）
    let idx_max: usize = std::env::var("POSTRENDER_FACT_INDEX_MAX")
        .ok()
        .and_then(|x| x.parse().ok())
        .unwrap_or(10);
    let rel_ids: Vec<String> = relu.iter().map(|(id, _, _)| id.clone()).collect();
    let mut idx: Vec<&Unit> = units
        .iter()
        .filter(|u| {
            alive(u) && !is_anchor(u) && !is_internal_artifact(u) && !shown_ids.contains(&u.id)
        })
        .collect();
    idx.sort_by(|a, b| {
        let ra = rel_ids
            .iter()
            .position(|x| x == &a.id)
            .map(|p| p as i32)
            .unwrap_or(9999);
        let rb = rel_ids
            .iter()
            .position(|x| x == &b.id)
            .map(|p| p as i32)
            .unwrap_or(9999);
        ra.cmp(&rb)
            .then_with(|| b.t_valid.cmp(&a.t_valid))
            .then_with(|| {
                b.importance
                    .partial_cmp(&a.importance)
                    .unwrap_or(std::cmp::Ordering::Equal)
            })
    });
    if !idx.is_empty() {
        s.push_str(
            "### 事实索引（相关优先 + 新近；id 可 expand）
",
        );
        for u in idx.iter().take(idx_max) {
            s.push_str(&format!(
                "- [{}] {} (id={})
",
                u.kind,
                u.text.chars().take(60).collect::<String>(),
                u.id
            ));
        }
    }
    let rel = search_segments(chain_id, user, 3);
    if !rel.is_empty() {
        s.push_str(
            "### 相关段（可 expand）
",
        );
        for (id, topic, sc) in &rel {
            s.push_str(&format!(
                "- {} score={:.2} {}
",
                id,
                sc,
                topic.chars().take(80).collect::<String>()
            ));
        }
    }
    if let Some((id, _, sc)) = rel.first() {
        if *sc > 0.7 {
            if let Some(txt) = expand_segment(chain_id, id) {
                s.push_str(
                    "### 相关段原文（auto-expand）
",
                );
                s.push_str(&txt.chars().take(600).collect::<String>());
                s.push('\n');
            }
        }
    }
    s
}

/// 增量版重构：稳定前缀跨轮不变（命中前缀缓存），只把增量放尾部；只在阈值/封存变化时重建前缀。
pub fn reconstruct_incremental_with_budget(
    chain_id: &str,
    user: &str,
    round: u64,
    budget_override: Option<usize>,
) -> String {
    let units = load_units(chain_id);
    if units.is_empty() {
        let segs = load_segments(chain_id);
        if segs.is_empty() {
            return String::new();
        }
    }
    // 可选：不依赖 compaction 的定期封存，防止长会话锚点/非锚点无限增长
    if std::env::var("POSTRENDER_AUTO_SEAL").ok().as_deref() == Some("1") {
        let every: usize = std::env::var("POSTRENDER_AUTO_SEAL_EVERY")
            .ok()
            .and_then(|x| x.parse().ok())
            .unwrap_or(1);
        let tick = AUTO_SEAL_TICK.fetch_add(1, std::sync::atomic::Ordering::Relaxed) + 1;
        if every == 0 || tick % every == 0 {
            let win: u64 = std::env::var("POSTRENDER_WINDOW_TOKENS")
                .ok()
                .and_then(|x| x.parse().ok())
                .unwrap_or(100_000);
            let _ = maybe_seal(chain_id, win);
        }
    }
    let segs = load_segments(chain_id);
    let rebuild_rounds: u64 = std::env::var("POSTRENDER_CTX_REBUILD_ROUNDS")
        .ok()
        .and_then(|x| x.parse().ok())
        .unwrap_or(10);
    let sealed = segs.len();
    let st = load_ctx(chain_id);
    // 状态一致性：有锚点失效/过期、或单元数回退 → 强制重建
    let anchor_bad = units
        .iter()
        .any(|u| is_anchor(u) && u.status != "invalid" && !alive(u));
    let need_rebuild = match &st {
        None => true,
        Some(c) => {
            c.sealed != sealed
                || round.saturating_sub(c.round) >= rebuild_rounds
                || round < c.round
                || anchor_bad
                || units.len() < c.units_at
        }
    };
    let cur = if need_rebuild {
        let prefix = build_prefix(chain_id);
        let st = CtxState {
            epoch: now(),
            round,
            prefix,
            sealed,
            units_at: units.len(),
        };
        save_ctx(chain_id, &st);
        st
    } else {
        st.unwrap()
    };
    let mut out = cur.prefix.clone();
    out.push_str(&build_tail(chain_id, user, cur.units_at));
    let budget: usize = budget_override
        .or_else(|| {
            std::env::var("POSTRENDER_CTX_BUDGET")
                .ok()
                .and_then(|s| s.parse().ok())
        })
        .unwrap_or(4000);
    if out.chars().count() > budget {
        // 软预算：锚点永远保留（不截断）；其余行按优先级顺序装填，装不下的整行跳过、绝不从中间切。
        let (anch, rest) = match out.find("### 历史段") {
            Some(i) => (out[..i].to_string(), out[i..].to_string()),
            None => (out.clone(), String::new()),
        };
        let mut acc = anch;
        for line in rest.lines() {
            if acc.chars().count() + line.chars().count() + 1 > budget {
                continue;
            }
            acc.push_str(line);
            acc.push('\n');
        }
        out = acc;
    }
    out
}

/// 从 DSH 消息里取纯文本：block 数组只取 text 块，跳过 reasoning / tool-call / tool-result。
fn message_text(m: &serde_json::Value) -> String {
    match m.get("content") {
        Some(serde_json::Value::String(s)) => s.clone(),
        Some(serde_json::Value::Array(arr)) => arr
            .iter()
            .filter(|b| b.get("type").and_then(|x| x.as_str()) == Some("text"))
            .filter_map(|b| {
                b.get("text")
                    .and_then(|x| x.as_str())
                    .map(|s| s.to_string())
            })
            .collect::<Vec<_>>()
            .join("\n"),
        _ => String::new(),
    }
}

/// 窗口折叠：把 messages 里最老的会话折叠成「锚点块 + 段卡 + 最近消息」。
/// 返回 (折叠后的 messages, 折叠前估算 tokens, 折叠后估算 tokens)。
pub fn fold_messages(
    chain_id: &str,
    messages: &[serde_json::Value],
    keep_recent: usize,
) -> (Vec<serde_json::Value>, usize, usize) {
    let text_all = |ms: &[serde_json::Value]| -> String {
        ms.iter().map(message_text).collect::<Vec<_>>().join("\n")
    };
    let before = estimate_tokens(&text_all(messages));
    let n = messages.len();
    let keep = keep_recent.min(n);
    let fold_n = n - keep;
    if fold_n < 2 {
        return (messages.to_vec(), before, before);
    }
    let head = &messages[..fold_n];
    let mut i = 0usize;
    let mut round = 0u64;
    while i < head.len() {
        let u = message_text(&head[i]);
        let a = if i + 1 < head.len() && head[i + 1]["role"].as_str() == Some("assistant") {
            message_text(&head[i + 1])
        } else {
            String::new()
        };
        if !u.trim().is_empty() || !a.trim().is_empty() {
            round += 1;
            let units = deconstruct_rule(round, &u, &a);
            append_units(chain_id, &units);
        }
        i += if head
            .get(i + 1)
            .map(|m| m["role"].as_str() == Some("assistant"))
            .unwrap_or(false)
        {
            2
        } else {
            1
        };
    }
    let _ = maybe_seal(chain_id, before.max(1) as u64);
    let units = load_units(chain_id);
    let anchors: Vec<Unit> = units
        .iter()
        .filter(|u| alive(u) && is_anchor(u))
        .cloned()
        .collect();
    let segs = load_segments(chain_id);
    let mut out: Vec<serde_json::Value> = Vec::new();
    if !anchors.is_empty() {
        let mut txt = String::from(
            "【驿呈锚点（逐字）】
",
        );
        for u in anchors.iter().take(40) {
            txt.push_str(&format!(
                "- [{}] {}
",
                u.kind,
                u.text.chars().take(300).collect::<String>()
            ));
        }
        out.push(serde_json::json!({"role": "user", "content": txt}));
    }
    if !segs.is_empty() {
        let mut txt = String::from(
            "【段卡（会话链）】
",
        );
        for c in segs.iter().rev().take(20) {
            txt.push_str(&format!(
                "- {} (round {}-{}): {} [{}]
",
                c.seg_id,
                c.from_round,
                c.to_round,
                c.topic.chars().take(120).collect::<String>(),
                c.keywords
                    .iter()
                    .take(6)
                    .cloned()
                    .collect::<Vec<_>>()
                    .join(",")
            ));
        }
        out.push(serde_json::json!({"role": "user", "content": txt}));
    }
    out.extend_from_slice(&messages[fold_n..]);
    let after = estimate_tokens(&text_all(&out));
    (out, before, after)
}

/// 注入质量探针：检查 ctx 是否带齐 constraint/open 锚点（在线监控）。
pub fn probe(chain_id: &str, ctx: &str) -> serde_json::Value {
    let units = load_units(chain_id);
    let anchors: Vec<&Unit> = units
        .iter()
        .filter(|u| alive(u) && (u.kind == "constraint" || u.kind == "open"))
        .collect();
    let mut missing: Vec<String> = Vec::new();
    for u in &anchors {
        if !ctx.contains(u.text.trim()) {
            missing.push(u.text.chars().take(80).collect::<String>());
        }
    }
    serde_json::json!({"anchors": anchors.len(), "missing": missing.len(), "ok": missing.is_empty(), "missing_texts": missing})
}

/// 探针 + 检索覆盖检查：锚点齐 + 检索最高分的相关单元内容出现在 ctx 中。
pub fn probe_query(chain_id: &str, ctx: &str, query: &str) -> serde_json::Value {
    let base = probe(chain_id, ctx);
    let hits = search_units(chain_id, query, 3);
    let (ret_score, ret_in) = match hits.first() {
        Some((_, t, sc)) => (*sc, ctx.contains(&t.chars().take(40).collect::<String>())),
        None => (0.0f32, true),
    };
    let ok = base["ok"].as_bool().unwrap_or(true) && ret_in;
    serde_json::json!({
        "anchors": base["anchors"], "missing": base["missing"], "missing_texts": base["missing_texts"],
        "retrieval_score": ret_score, "retrieval_in": ret_in, "ok": ok
    })
}

pub fn reconstruct_incremental(chain_id: &str, user: &str, round: u64) -> String {
    reconstruct_incremental_with_budget(chain_id, user, round, None)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mk(kind: &str, text: &str) -> Unit {
        Unit {
            id: "u-1".into(),
            kind: kind.into(),
            text: text.into(),
            refs: vec![],
            importance: 0.5,
            status: "active".into(),
            t_valid: 0,
            pinned: false,
            sealed: false,
            keywords: vec![],
            vec: vec![],
            scope: String::new(),
            expires_at: 0,
        }
    }

    #[test]
    fn sanitize_keeps_only_text_blocks() {
        let raw = r#"[{"type":"reasoning","text":"think hard"},{"type":"text","text":"最终答复"},{"type":"tool-call","id":"call_1","name":"ops_bash","arguments":"{}"},{"type":"tool-result","text":"ok"}]"#;
        assert_eq!(sanitize_answer(raw), "最终答复");
    }

    #[test]
    fn sanitize_leaves_plain_text_and_untyped_json() {
        assert_eq!(sanitize_answer("普通回答"), "普通回答");
        assert_eq!(sanitize_answer(r#"[1,2,3]"#), "[1,2,3]");
        assert_eq!(sanitize_answer(r#"[{"a":1}]"#), r#"[{"a":1}]"#);
    }

    #[test]
    fn internal_artifact_detected() {
        assert!(is_internal_artifact(&mk(
            "artifact",
            r#"[{"type":"reasoning","text":"x"}]"#
        )));
        assert!(is_internal_artifact(&mk(
            "artifact",
            r#"[{"type":"tool-call","id":"c1"}]"#
        )));
        assert!(!is_internal_artifact(&mk("artifact", "普通产出")));
        assert!(!is_internal_artifact(&mk(
            "intent",
            r#"[{"type":"reasoning","text":"x"}]"#
        )));
    }

    #[test]
    fn rule_deconstruct_skips_reasoning_only_answer() {
        let raw = r#"[{"type":"reasoning","text":"I should run a tool"},{"type":"tool-call","id":"call_1","name":"ops_bash","arguments":"{}"}]"#;
        let units = deconstruct_rule(1, "看一下进度", raw);
        assert_eq!(units.iter().filter(|u| u.kind == "artifact").count(), 0);
        assert_eq!(units.iter().filter(|u| u.kind == "intent").count(), 1);
    }

    #[test]
    fn rule_deconstruct_extracts_cannot_as_constraint() {
        let units = deconstruct_rule(1, "记住：不能调用云端模型。", "");
        assert_eq!(units.iter().filter(|u| u.kind == "constraint").count(), 1);
    }

    #[test]
    fn rule_deconstruct_extracts_decision_open_lesson() {
        let units = deconstruct_rule(
            1,
            "我们决定采用 Rust 实现。下一步待验证缓存。踩坑：注意不要直接改 options。",
            "",
        );
        assert_eq!(units.iter().filter(|u| u.kind == "decision").count(), 1);
        assert_eq!(units.iter().filter(|u| u.kind == "open").count(), 1);
        assert_eq!(units.iter().filter(|u| u.kind == "lesson").count(), 1);
    }

    #[test]
    fn entity_match_respects_number_boundaries() {
        assert!(has_entity("第 3 轮：请处理任务3", "3"));
        assert!(!has_entity("第 13 轮：请处理任务13", "1"));
        assert!(has_entity("记录50=值50", "50"));
    }

    #[test]
    fn chain_id_rejects_traversal() {
        assert!(chain_id_ok("session-74c48469"));
        assert!(chain_id_ok("default"));
        assert!(!chain_id_ok("../escaped"));
        assert!(!chain_id_ok("a/b"));
        assert!(!chain_id_ok(".."));
        assert!(!chain_id_ok(""));
    }
}
