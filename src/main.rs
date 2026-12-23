//! postrender 独立入口：`postrender serve [addr]`（HTTP） / `postrender mcp`（MCP stdio）。
//! 不依赖任何宿主。

use serde_json::{json, Value};
use std::io::{BufRead, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::OnceLock;

static TOKEN: OnceLock<String> = OnceLock::new();
fn token() -> &'static str {
    TOKEN.get_or_init(|| {
        use std::hash::{Hash, Hasher};
        let mut h = std::collections::hash_map::DefaultHasher::new();
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
            .hash(&mut h);
        std::process::id().hash(&mut h);
        format!("{:016x}{:016x}", h.finish(), h.finish().rotate_left(17))
    })
}

fn out_line(v: &Value) -> String {
    v.to_string()
}

/// 可选的模型版解构：OpenAI 兼容 chat completions。未配置 POSTRENDER_DECONSTRUCT_URL 时用规则版。
fn chat_openai(url: &str, model: &str, sys: &str, msg: &str) -> Result<String, String> {
    let body = json!({
        "model": model,
        "temperature": 0.2,
        "messages": [
            {"role": "system", "content": sys},
            {"role": "user", "content": msg}
        ]
    });
    let agent = ureq::AgentBuilder::new()
        .timeout_connect(std::time::Duration::from_millis(800))
        .timeout(std::time::Duration::from_secs(30))
        .build();
    let mut req = agent.post(url).set("content-type", "application/json");
    if let Ok(key) = std::env::var("POSTRENDER_DECONSTRUCT_KEY") {
        if !key.trim().is_empty() {
            req = req.set("authorization", &format!("Bearer {}", key));
        }
    }
    let resp = req
        .send_string(&body.to_string())
        .map_err(|e| e.to_string())?;
    let v: Value = serde_json::from_str(&resp.into_string().map_err(|e| e.to_string())?)
        .map_err(|e| e.to_string())?;
    v["choices"][0]["message"]["content"]
        .as_str()
        .map(|s| s.to_string())
        .ok_or_else(|| "no choices[0].message.content".to_string())
}

fn render_json(v: &Value) -> Value {
    let t0 = std::time::Instant::now();
    let chain = v["chain"].as_str().unwrap_or("");
    let query = v["query"].as_str().unwrap_or("");
    let iu = v["ingest_user"].as_str().unwrap_or("");
    let ia = v["ingest_answer"].as_str().unwrap_or("");
    if chain.is_empty() {
        return json!({"ok": false, "error": "empty chain"});
    }
    if !postrender::chain_id_ok(chain) {
        return json!({"ok": false, "error": "invalid chain"});
    }
    if !iu.trim().is_empty() || !ia.trim().is_empty() {
        let round = postrender::load_units(chain).len() as u64 + 1;
        let mut units = if let Ok(url) = std::env::var("POSTRENDER_DECONSTRUCT_URL") {
            if url.trim().is_empty() {
                postrender::deconstruct_rule(round, iu, ia)
            } else {
                let chief = std::env::var("POSTRENDER_DECONSTRUCT_MODEL")
                    .unwrap_or_else(|_| "default".into());
                let chat = |m: &str, s: &str, u: &str| chat_openai(&url, m, s, u);
                postrender::deconstruct(&chat, &chief, round, iu, ia)
            }
        } else {
            postrender::deconstruct_rule(round, iu, ia)
        };
        // 模型版可能漏抽/降级锚点：规则版补齐缺失的 (kind,text)，保证 constraint/open/lesson 不丢
        for ru in postrender::deconstruct_rule(round, iu, ia) {
            if !units.iter().any(|u| u.kind == ru.kind && u.text == ru.text) {
                units.push(ru);
            }
        }
        postrender::append_units(chain, &units);
    }
    let round = postrender::load_units(chain).len() as u64 + 1;
    let budget = v["budget"].as_u64().map(|x| x as usize);
    let ctx = postrender::reconstruct_incremental_with_budget(chain, query, round, budget);
    json!({"ok": true, "ctx": ctx, "stats": {
        "units": postrender::load_units(chain).len(),
        "ctx_chars": ctx.chars().count(),
        "render_ms": t0.elapsed().as_millis() as u64,
        "embed_fallbacks": postrender::embed_fallbacks()
    }})
}

fn fold_json(v: &Value) -> Value {
    let chain = v["chain"].as_str().unwrap_or("");
    let msgs = v["messages"].as_array().cloned().unwrap_or_default();
    let keep = v["keep_recent"].as_u64().unwrap_or(4) as usize;
    if chain.is_empty() || msgs.is_empty() {
        return json!({"ok": false, "error": "empty chain or messages"});
    }
    if !postrender::chain_id_ok(chain) {
        return json!({"ok": false, "error": "invalid chain"});
    }
    let (m, b, a) = postrender::fold_messages(chain, &msgs, keep);
    json!({"ok": true, "messages": m, "tokens_before": b, "tokens_after": a})
}

fn search_json(v: &Value) -> Value {
    let chain = v["chain"].as_str().unwrap_or("");
    let q = v["query"].as_str().unwrap_or("");
    let k = v["k"].as_u64().unwrap_or(5) as usize;
    if !postrender::chain_id_ok(chain) {
        return json!({"ok": false, "error": "invalid chain"});
    }
    let units: Vec<Value> = postrender::search_units(chain, q, k)
        .into_iter()
        .map(|(id, t, s)| json!({"id": id, "text": t, "score": s}))
        .collect();
    let segs: Vec<Value> = postrender::search_segments(chain, q, k)
        .into_iter()
        .map(|(id, t, s)| json!({"id": id, "topic": t, "score": s}))
        .collect();
    json!({"ok": true, "units": units, "segments": segs})
}

fn expand_json(v: &Value) -> Value {
    let chain = v["chain"].as_str().unwrap_or("");
    let id = v["id"].as_str().unwrap_or("");
    if !postrender::chain_id_ok(chain) {
        return json!({"ok": false, "error": "invalid chain"});
    }
    match postrender::expand_segment(chain, id) {
        Some(t) => json!({"ok": true, "id": id, "text": t}),
        None => json!({"ok": false, "error": "not found"}),
    }
}

fn probe_json(v: &Value) -> Value {
    let chain = v["chain"].as_str().unwrap_or("");
    let ctx = v["ctx"].as_str().unwrap_or("");
    let query = v["query"].as_str().unwrap_or("");
    if !postrender::chain_id_ok(chain) {
        return json!({"ok": false, "error": "invalid chain"});
    }
    postrender::probe_query(chain, ctx, query)
}

fn dispatch(method: &str, path: &str, body: &str) -> Value {
    let v: Value =
        serde_json::from_str(if body.trim().is_empty() { "{}" } else { body }).unwrap_or(json!({}));
    match (method, path) {
        ("GET", "/health") => {
            json!({"ok": true, "name": "postrender", "version": env!("CARGO_PKG_VERSION")})
        }
        ("POST", "/render") => render_json(&v),
        ("POST", "/fold") => fold_json(&v),
        ("POST", "/search") => search_json(&v),
        ("POST", "/expand") => expand_json(&v),
        ("POST", "/probe") => probe_json(&v),
        _ => json!({"ok": false, "error": "not found"}),
    }
}

fn handle_conn(mut s: TcpStream) {
    let _ = s.set_read_timeout(Some(std::time::Duration::from_secs(15)));
    let max_request = std::env::var("POSTRENDER_MAX_REQUEST")
        .ok()
        .and_then(|x| x.parse().ok())
        .unwrap_or(64 * 1024 * 1024);
    let mut buf = Vec::new();
    let mut tmp = [0u8; 8192];
    loop {
        match s.read(&mut tmp) {
            Ok(0) => break,
            Ok(n) => {
                if buf.len() + n > max_request {
                    let out = out_line(&json!({"ok": false, "error": "request too large"}));
                    let resp = format!("HTTP/1.1 413 Payload Too Large\r\nContent-Type: application/json; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}", out.len(), out);
                    let _ = s.write_all(resp.as_bytes());
                    return;
                }
                buf.extend_from_slice(&tmp[..n]);
                let text = String::from_utf8_lossy(&buf).to_string();
                if let Some(pos) = text.find("\r\n\r\n") {
                    let head = &text[..pos];
                    let cl = head
                        .lines()
                        .find_map(|l| {
                            let l = l.to_ascii_lowercase();
                            l.strip_prefix("content-length:")
                                .map(|x| x.trim().parse::<usize>().unwrap_or(0))
                        })
                        .unwrap_or(0);
                    if buf.len() >= pos + 4 + cl {
                        break;
                    }
                }
            }
            Err(_) => break,
        }
    }
    let text = String::from_utf8_lossy(&buf).to_string();
    let (head, body) = match text.find("\r\n\r\n") {
        Some(p) => (&text[..p], &text[p + 4..]),
        None => (text.as_str(), ""),
    };
    let mut it = head.lines().next().unwrap_or("").split_whitespace();
    let method = it.next().unwrap_or("GET");
    let path = it.next().unwrap_or("/").split('?').next().unwrap_or("/");
    let auth = head
        .lines()
        .find(|l| l.to_ascii_lowercase().starts_with("authorization:"))
        .and_then(|l| l.splitn(2, ':').nth(1))
        .map(|s| s.trim().to_string())
        .unwrap_or_default();
    let authorized = path == "/health" || auth == format!("Bearer {}", token());
    if !authorized {
        let out = out_line(&json!({"ok": false, "error": "unauthorized"}));
        let resp = format!("HTTP/1.1 401 Unauthorized\r\nContent-Type: application/json; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}", out.len(), out);
        let _ = s.write_all(resp.as_bytes());
        return;
    }
    let res = dispatch(method, path, body);
    let out = out_line(&res);
    let resp = format!(
        "HTTP/1.1 200 OK\r\nContent-Type: application/json; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
        out.len(), out);
    let _ = s.write_all(resp.as_bytes());
}

fn serve(addr: &str) -> std::io::Result<()> {
    let root = postrender::root();
    let _ = std::fs::create_dir_all(&root);
    let disc = root.join(".server.json");
    // 单实例：发现文件里那个端口还活着就退出
    if let Ok(s) = std::fs::read_to_string(&disc) {
        if let Ok(v) = serde_json::from_str::<Value>(&s) {
            if let Some(p) = v["port"].as_u64() {
                if let Ok(sa) = format!("127.0.0.1:{p}").parse() {
                    if std::net::TcpStream::connect_timeout(
                        &sa,
                        std::time::Duration::from_millis(400),
                    )
                    .is_ok()
                    {
                        eprintln!("[postrender] already running on 127.0.0.1:{p}");
                        return Ok(());
                    }
                }
            }
        }
    }
    let l = if !addr.trim().is_empty() {
        TcpListener::bind(addr)?
    } else {
        match TcpListener::bind("127.0.0.1:8138") {
            Ok(l) => l,
            Err(_) => TcpListener::bind("127.0.0.1:0")?,
        }
    };
    let port = l.local_addr()?.port();
    let _ = std::fs::write(
        &disc,
        json!({"host": "127.0.0.1", "port": port, "pid": std::process::id(),
        "token": token(), "version": env!("CARGO_PKG_VERSION")})
        .to_string(),
    );
    eprintln!("[postrender] serving on http://127.0.0.1:{port}");
    for c in l.incoming() {
        match c {
            Ok(s) => {
                std::thread::spawn(move || handle_conn(s));
            }
            Err(e) => eprintln!("[postrender] accept error: {e}"),
        }
    }
    Ok(())
}

// ---------- MCP (stdio JSON-RPC) ----------
fn mcp_tools() -> Value {
    json!({"tools": [
        {"name": "postrender_context", "description": "驿呈上下文治理：返回工作台（锚点+段卡+相关单元）。",
         "inputSchema": {"type": "object", "properties": {"chain": {"type": "string"}, "query": {"type": "string"}, "ingest_user": {"type": "string"}, "ingest_answer": {"type": "string"}}, "required": ["chain", "query"]}},
        {"name": "postrender_fold", "description": "窗口折叠：把老消息折成锚点+段卡+最近消息。",
         "inputSchema": {"type": "object", "properties": {"chain": {"type": "string"}, "messages": {"type": "array"}, "keep_recent": {"type": "integer"}}, "required": ["chain", "messages"]}},
        {"name": "postrender_search", "description": "检索意义单元与段卡。",
         "inputSchema": {"type": "object", "properties": {"chain": {"type": "string"}, "query": {"type": "string"}, "k": {"type": "integer"}}, "required": ["chain", "query"]}},
        {"name": "postrender_expand", "description": "按段 id 取回原文。",
         "inputSchema": {"type": "object", "properties": {"chain": {"type": "string"}, "id": {"type": "string"}}, "required": ["chain", "id"]}}
    ]})
}

fn mcp_run() {
    let stdin = std::io::stdin();
    let mut stdout = std::io::stdout();
    for line in stdin.lock().lines() {
        let line = match line {
            Ok(l) => l,
            Err(_) => break,
        };
        if line.trim().is_empty() {
            continue;
        }
        let req: Value = match serde_json::from_str(&line) {
            Ok(v) => v,
            Err(_) => continue,
        };
        let id = req.get("id").cloned();
        let method = req["method"].as_str().unwrap_or("");
        let params = req.get("params").cloned().unwrap_or(json!({}));
        let result: Option<Value> = match method {
            "initialize" => Some(
                json!({"protocolVersion": params["protocolVersion"].as_str().unwrap_or("2025-06-18"),
                "capabilities": {"tools": {}}, "serverInfo": {"name": "postrender", "version": env!("CARGO_PKG_VERSION")}}),
            ),
            "tools/list" => Some(mcp_tools()),
            "tools/call" => {
                let name = params["name"].as_str().unwrap_or("");
                let args = params["arguments"].clone();
                let res = match name {
                    "postrender_context" => render_json(&args),
                    "postrender_fold" => fold_json(&args),
                    "postrender_search" => search_json(&args),
                    "postrender_expand" => expand_json(&args),
                    _ => json!({"ok": false, "error": "unknown tool"}),
                };
                Some(json!({"content": [{"type": "text", "text": res.to_string()}]}))
            }
            "ping" => Some(json!({})),
            _ => None,
        };
        if let (Some(id), Some(r)) = (id, result) {
            let resp = json!({"jsonrpc": "2.0", "id": id, "result": r});
            let _ = writeln!(stdout, "{}", resp);
            let _ = stdout.flush();
        }
    }
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    match args.get(1).map(|s| s.as_str()) {
        Some("serve") => {
            let addr = args.get(2).map(|s| s.as_str()).unwrap_or("");
            if let Err(e) = serve(addr) {
                eprintln!("serve failed: {e}");
                std::process::exit(1);
            }
        }
        Some("mcp") => mcp_run(),
        Some("sanitize") => {
            let chain = args.get(2).map(|s| s.as_str()).unwrap_or("all");
            if chain == "all" {
                let root = postrender::root();
                let mut total = 0usize;
                if let Ok(rd) = std::fs::read_dir(&root) {
                    for e in rd.flatten() {
                        if !e.path().is_dir() {
                            continue;
                        }
                        if let Some(name) = e.file_name().to_str() {
                            let n = postrender::sanitize_units(name);
                            if n > 0 {
                                println!("{}: {} internal artifact(s) invalidated", name, n);
                            }
                            total += n;
                        }
                    }
                }
                println!("total: {}", total);
            } else {
                println!(
                    "{}: {} internal artifact(s) invalidated",
                    chain,
                    postrender::sanitize_units(chain)
                );
            }
        }
        Some("init") => {
            println!(
                "postrender ready. data root: {} (env POSTRENDER_ROOT, default ./out/render)",
                postrender::root().display()
            );
            println!("run: postrender serve 127.0.0.1:8138   or   postrender mcp");
        }
        _ => {
            eprintln!("postrender {} — 上下文治理引擎", env!("CARGO_PKG_VERSION"));
            eprintln!("usage: postrender serve [addr] | postrender mcp | postrender sanitize [chain|all] | postrender init");
        }
    }
}
