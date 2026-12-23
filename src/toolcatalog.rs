//! 工具 / skill / MCP 目录注入（总案 §10）+ 工具三化：
//!  ①瘦身：目录描述截首句≤120字；完整 schema 去掉 examples/$comment（递归）
//!  ②动态子集：POSTRENDER_TOOLS_KEEP（逗号白名单）按名保留；目录常驻、完整 schema 用 load_tool 按需
//!  ③结果结构化：shape_result（字段白名单 + 截断）——用 POSTRENDER_TOOL_RESULT_KEYS / POSTRENDER_TOOL_RESULT_MAX
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ToolEntry {
    pub name: String,
    pub summary: String,
    #[serde(default)]
    pub tags: Vec<String>,
    #[serde(default)]
    pub schema: serde_json::Value,
    #[serde(default)]
    pub kind: String,
}

fn catalog_path() -> Option<PathBuf> {
    std::env::var("POSTRENDER_TOOL_CATALOG")
        .ok()
        .map(PathBuf::from)
}

fn builtin() -> Vec<ToolEntry> {
    vec![
        ToolEntry {
            name: "read_file".into(),
            summary: "读取工作区文件内容".into(),
            tags: vec!["fs".into()],
            schema: serde_json::json!({"type":"object","properties":{"path":{"type":"string"}},"required":["path"]}),
            kind: "builtin".into(),
        },
        ToolEntry {
            name: "write_file".into(),
            summary: "写入工作区文件".into(),
            tags: vec!["fs".into()],
            schema: serde_json::json!({"type":"object","properties":{"path":{"type":"string"},"content":{"type":"string"}},"required":["path","content"]}),
            kind: "builtin".into(),
        },
        ToolEntry {
            name: "run_cmd".into(),
            summary: "在沙箱运行命令".into(),
            tags: vec!["exec".into()],
            schema: serde_json::json!({"type":"object","properties":{"cmd":{"type":"string"}},"required":["cmd"]}),
            kind: "builtin".into(),
        },
        ToolEntry {
            name: "web_search".into(),
            summary: "联网检索".into(),
            tags: vec!["net".into()],
            schema: serde_json::json!({"type":"object","properties":{"query":{"type":"string"}},"required":["query"]}),
            kind: "builtin".into(),
        },
        ToolEntry {
            name: "expand".into(),
            summary: "按 ref 取链库原文片段（记日志）".into(),
            tags: vec!["chain".into()],
            schema: serde_json::json!({"type":"object","properties":{"ref":{"type":"string"},"offset":{"type":"integer"},"limit":{"type":"integer"}},"required":["ref"]}),
            kind: "builtin".into(),
        },
    ]
}

fn keep_filter() -> Vec<String> {
    std::env::var("POSTRENDER_TOOLS_KEEP")
        .ok()
        .map(|s| {
            s.split(',')
                .map(|x| x.trim().to_string())
                .filter(|x| !x.is_empty())
                .collect()
        })
        .unwrap_or_default()
}

pub fn catalog() -> Vec<ToolEntry> {
    let mut v: Vec<ToolEntry> = Vec::new();
    let mut loaded = false;
    if let Some(p) = catalog_path() {
        if let Ok(s) = std::fs::read_to_string(&p) {
            if let Ok(x) = serde_json::from_str::<Vec<ToolEntry>>(&s) {
                v = x;
                loaded = true;
            } else if let Ok(x) = serde_json::from_str::<serde_json::Value>(&s) {
                if let Some(arr) = x.get("tools").and_then(|t| t.as_array()) {
                    v = arr
                        .iter()
                        .filter_map(|e| serde_json::from_value::<ToolEntry>(e.clone()).ok())
                        .collect();
                    loaded = true;
                }
            }
        }
    }
    if !loaded {
        v = builtin();
    }
    let keep = keep_filter();
    if !keep.is_empty() {
        v.retain(|t| keep.iter().any(|k| k == &t.name));
    }
    v
}

/// 描述瘦身：只留第一句（到句号/换行），截 120 字。
pub fn slim_desc(s: &str) -> String {
    let first = s.split(['。', '\n']).next().unwrap_or(s).trim();
    let t: String = first.chars().take(120).collect();
    if t.is_empty() {
        s.chars().take(120).collect()
    } else {
        t
    }
}

/// 递归去掉 schema 冗余键（examples / $comment / title / default），保留类型/枚举。
pub fn slim_schema(v: &mut serde_json::Value) {
    match v {
        serde_json::Value::Object(m) => {
            m.remove("examples");
            m.remove("$comment");
            m.remove("title");
            m.remove("default");
            for (_k, x) in m.iter_mut() {
                slim_schema(x);
            }
        }
        serde_json::Value::Array(a) => {
            for x in a.iter_mut() {
                slim_schema(x);
            }
        }
        _ => {}
    }
}

/// 稳定前缀里的目录文本：只放名称 + 一行描述（瘦身后）+ 标签，不放完整 schema。
pub fn render() -> String {
    let mut s = String::from("工具目录（完整 schema 用 load_tool(name) 按需加载）：\n");
    for t in catalog() {
        s.push_str(&format!(
            "- {} — {} [{}]\n",
            t.name,
            slim_desc(&t.summary),
            t.tags.join(",")
        ));
    }
    s
}

/// 按需加载完整 schema（输出前做瘦身）。
pub fn load(name: &str) -> Option<ToolEntry> {
    catalog().into_iter().find(|t| t.name == name).map(|mut t| {
        slim_schema(&mut t.schema);
        t.summary = slim_desc(&t.summary);
        t
    })
}

/// ③结果结构化：字段白名单（空=不筛）+ 截断（字符）。
pub fn shape_result(v: &serde_json::Value, keep_keys: &[String], max_chars: usize) -> String {
    let picked = if keep_keys.is_empty() {
        v.clone()
    } else if let Some(obj) = v.as_object() {
        let mut m = serde_json::Map::new();
        for k in keep_keys {
            if let Some(x) = obj.get(k) {
                m.insert(k.clone(), x.clone());
            }
        }
        serde_json::Value::Object(m)
    } else {
        v.clone()
    };
    let s = picked.to_string();
    if max_chars > 0 && s.chars().count() > max_chars {
        s.chars().take(max_chars).collect::<String>() + "…(截断)"
    } else {
        s
    }
}
