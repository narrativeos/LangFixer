//! 外部校对端点管理路由的 HTTP 层验收（EVAL_PROVIDERS.md 第二批）：
//! 1. upsert 校验（未知身份 / 非法 URL / custom 缺兼容层）+ 密钥脱敏（has_key）；
//! 2. E6 门流：探测失败不可上线（409）；样例句实调通过 ⇒ gate 持久化 ⇒ 可上线；
//!    配置变更 ⇒ gate 与上线态失效；
//! 3. 离线模式拦截探测（403，不发请求）；
//! 4. 删除的评测报告引用检查（409，GEC_EVAL_REPORTS_DIR 指向临时档案目录；
//!    报告 JSON 顶层 "arm" 与旧形 config.arm 都计引用）；
//! 5. provider 臂实调 /gec/providers/call（第三批：未上线 409 / 离线 403 /
//!    过门上线后 200 双轨响应；列表响应带 fingerprint 供 eval_server 算缓存键）。

use std::future::IntoFuture;
use std::sync::{Arc, Mutex, OnceLock};

use api_server::{middleware, routes, state::AppState};
use serde_json::{Value, json};

static ENV_LOCK: Mutex<()> = Mutex::new(());

struct EnvGuard(Option<std::sync::MutexGuard<'static, ()>>);

impl Drop for EnvGuard {
    fn drop(&mut self) {
        if self.0.is_some() {
            unsafe {
                for k in [
                    "GEC_SETTINGS_FILE",
                    "GEC_DB_FILE",
                    "GEC_DEC_ENABLED",
                    "GEC_OFFLINE",
                    "GEC_EVAL_REPORTS_DIR",
                    "GEC_L3_DATA_DIR",
                ] {
                    std::env::remove_var(k);
                }
            }
        }
    }
}

fn unique(prefix: &str, ext: &str) -> std::path::PathBuf {
    std::env::temp_dir().join(format!(
        "lf-providers-{prefix}-{}{ext}",
        uuid::Uuid::new_v4().simple()
    ))
}

/// reqwest 客户端：builder 会探测系统代理并对 resolver 做一次 blocking DNS，
/// 绝不能在 current-thread 运行时线程内首次构建（会卡死主调度器）——
/// 放专用 blocking 线程懒构建，每个测试进程一次，测试内只复用。
fn client() -> &'static reqwest::Client {
    static CLIENT: OnceLock<reqwest::Client> = OnceLock::new();
    CLIENT.get_or_init(|| {
        std::thread::scope(|s| {
            s.spawn(|| reqwest::Client::builder().no_proxy().build().unwrap())
                .join()
                .unwrap()
        })
    })
}

/// 起一个 providers 路由可用的 server（单机未激活形态：匿名即可写）。
/// 调用方须已持 env 锁并在 guard 里清理变量。
async fn start(extra: &[(&str, &str)]) -> String {
    let tables_dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../decision-tables");
    unsafe {
        std::env::set_var("GEC_SETTINGS_FILE", unique("settings", ".json"));
        std::env::set_var("GEC_DB_FILE", unique("db", ".db"));
        std::env::set_var("GEC_DEC_ENABLED", "0");
        std::env::set_var("GEC_L3_DATA_DIR", unique("l3", ""));
        std::env::remove_var("GEC_OFFLINE");
        std::env::remove_var("GEC_EVAL_REPORTS_DIR");
        for (k, v) in extra {
            std::env::set_var(k, v);
        }
    }
    let state = Arc::new(AppState::from_env(
        Some(&tables_dir),
        Some(&unique("x", ".db")),
    ));
    let app = middleware::auth::with_standalone_tenant(routes::router(state.clone()))
        .layer(middleware::cors::cors_layer());
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(axum::serve(listener, app).into_future());
    format!("http://{addr}")
}

/// 样例句校对的本地 mock（返回一条 spelling 问题，span 为字节）
async fn mock_proofread() -> String {
    let app = axum::Router::new().route(
        "/api",
        axum::routing::post(|_: axum::body::Bytes| async move {
            axum::Json(json!({"issues": [
                {"span": [0, 3], "src": "他", "ref": "她", "type": "spelling"}
            ]}))
        }),
    );
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(axum::serve(listener, app).into_future());
    format!("http://{addr}/api")
}

fn custom_compat() -> Value {
    json!({
        "issues_path": "issues",
        "src_field": "src",
        "ref_field": "ref",
        "type_field": "type",
        "span_field": "span",
        "span_unit": "bytes"
    })
}

async fn upsert(base: &str, body: Value) -> (reqwest::StatusCode, Value) {
    let r = client()
        .post(format!("{base}/gec/providers/endpoints"))
        .json(&body)
        .send()
        .await
        .unwrap();
    let status = r.status();
    (status, r.json().await.unwrap_or(Value::Null))
}

async fn get_providers(base: &str) -> Value {
    client()
        .get(format!("{base}/gec/providers"))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap()
}

async fn probe(base: &str, body: Value) -> (reqwest::StatusCode, Value) {
    let r = client()
        .post(format!("{base}/gec/providers/probe"))
        .json(&body)
        .send()
        .await
        .unwrap();
    let status = r.status();
    (status, r.json().await.unwrap_or(Value::Null))
}

async fn call(base: &str, body: Value) -> (reqwest::StatusCode, Value) {
    let r = client()
        .post(format!("{base}/gec/providers/call"))
        .json(&body)
        .send()
        .await
        .unwrap();
    let status = r.status();
    (status, r.json().await.unwrap_or(Value::Null))
}

#[tokio::test]
async fn upsert_validation_and_key_masking() {
    let _g = EnvGuard(Some(ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner())));
    let base = start(&[]).await;

    // 未知身份 / 非法 URL / custom 缺兼容层 → 400
    let (s, _) = upsert(
        &base,
        json!({"identity":"nope","base_url":"https://x.invalid/api"}),
    )
    .await;
    assert_eq!(s, 400);
    let (s, _) = upsert(&base, json!({"identity":"custom","base_url":"ftp://x"})).await;
    assert_eq!(s, 400);
    let (s, _) = upsert(
        &base,
        json!({"identity":"custom","base_url":"http://127.0.0.1:1/api"}),
    )
    .await;
    assert_eq!(s, 400);

    // 带兼容层 + 密钥 → 200；GET 侧密钥脱敏
    let (s, v) = upsert(
        &base,
        json!({"identity":"custom","base_url":"http://127.0.0.1:1/api",
               "api_key":"secret-k","compat":custom_compat()}),
    )
    .await;
    assert_eq!(s, 200, "{v}");
    assert_eq!(v["has_key"], true);
    let view = get_providers(&base).await;
    let raw = serde_json::to_string(&view).unwrap();
    assert!(!raw.contains("secret-k"), "GET 响应泄露密钥: {raw}");
    let eps = view["endpoints"].as_array().unwrap();
    assert_eq!(eps.len(), 1);
    assert_eq!(eps[0]["has_key"], true);
    // 内置身份模板可见
    assert!(view["identities"].as_array().unwrap().len() >= 3);

    // appId 非密：可直出展示（蜜度侧 = appId/appSecret 配对）
    let id = eps[0]["id"].as_str().unwrap().to_string();
    let (s, v) = upsert(
        &base,
        json!({"id":id,"identity":"custom","base_url":"http://127.0.0.1:1/api",
               "app_id":"app-42","compat":custom_compat()}),
    )
    .await;
    assert_eq!(s, 200, "{v}");
    assert_eq!(v["app_id"], "app-42");
    let view = get_providers(&base).await;
    assert_eq!(view["endpoints"][0]["app_id"], "app-42");
    // 省略 app_id = 保留旧值（整表单重提不丢 appId）
    let (s, v) = upsert(
        &base,
        json!({"id":id,"identity":"custom","base_url":"http://127.0.0.1:1/api",
               "compat":custom_compat()}),
    )
    .await;
    assert_eq!(s, 200, "{v}");
    assert_eq!(v["app_id"], "app-42", "appId 应与密钥一样支持省略保留");
}

#[tokio::test]
async fn gate_flow_probe_and_enable() {
    let _g = EnvGuard(Some(ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner())));
    let mock = mock_proofread().await;
    let base = start(&[]).await;

    // 保存指向 mock 的端点
    let (_, ep) = upsert(
        &base,
        json!({"id":"p1","identity":"custom","base_url":mock,"compat":custom_compat()}),
    )
    .await;
    let id = ep["id"].as_str().unwrap().to_string();
    assert_eq!(id, "p1");

    // 未过 E6 门不得上线
    let r = client()
        .post(format!("{base}/gec/providers/endpoints/{id}/enabled"))
        .json(&json!({"enabled": true}))
        .send()
        .await
        .unwrap();
    assert_eq!(r.status(), 409, "未过门必须拒上线");

    // 样例句实调 → 全部映射（canonical 直通）→ 可上线 + gate 持久化
    let (s, rep) = probe(&base, json!({"endpoint_id": id, "sample_text": "他很好"})).await;
    assert_eq!(s, 200);
    assert_eq!(rep["ok"], true, "{rep}");
    assert_eq!(rep["can_go_live"], true, "{rep}");
    assert_eq!(rep["gate_passed_persisted"], true);
    assert_eq!(rep["types"]["canonical"], 1);
    assert_eq!(rep["types"]["unmapped"].as_array().unwrap().len(), 0);

    // 上线成功
    let r = client()
        .post(format!("{base}/gec/providers/endpoints/{id}/enabled"))
        .json(&json!({"enabled": true}))
        .send()
        .await
        .unwrap();
    assert_eq!(r.status(), 200);

    // 配置变更 ⇒ gate 失效且下线 ⇒ 再上线 409
    let (_, ep2) = upsert(
        &base,
        json!({"id":"p1","identity":"custom","base_url":mock,
               "timeout_secs": 17, "compat":custom_compat()}),
    )
    .await;
    assert_eq!(ep2["gate_passed"], false, "配置变了 gate 必须失效");
    assert_eq!(ep2["enabled"], false);
    let r = client()
        .post(format!("{base}/gec/providers/endpoints/{id}/enabled"))
        .json(&json!({"enabled": true}))
        .send()
        .await
        .unwrap();
    assert_eq!(r.status(), 409);
}

#[tokio::test]
async fn probe_unreachable_and_draft_not_persisted() {
    let _g = EnvGuard(Some(ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner())));
    let base = start(&[]).await;
    let (_, ep) = upsert(
        &base,
        json!({"id":"bad","identity":"custom","base_url":"http://127.0.0.1:1/api",
               "compat":custom_compat()}),
    )
    .await;
    let id = ep["id"].as_str().unwrap().to_string();
    let (s, rep) = probe(&base, json!({"endpoint_id": id, "sample_text": "文本"})).await;
    assert_eq!(s, 200);
    assert_eq!(rep["ok"], false, "拒连端点探测必须失败");
    assert_eq!(rep["can_go_live"], false);
    assert_eq!(rep["gate_passed_persisted"], false);

    // 草稿探测（先探后存）：不落 gate
    let mock = mock_proofread().await;
    let (s, rep) = probe(
        &base,
        json!({"draft": {"identity":"custom","base_url":mock,"compat":custom_compat()},
               "sample_text": "他很好"}),
    )
    .await;
    assert_eq!(s, 200);
    assert_eq!(rep["ok"], true, "{rep}");
    assert_eq!(rep["gate_passed_persisted"], false);
    assert_eq!(rep["endpoint_id"], Value::Null);
    // 草稿不落盘：端点列表仍只有 bad
    let view = get_providers(&base).await;
    assert_eq!(view["endpoints"].as_array().unwrap().len(), 1);
}

#[tokio::test]
async fn probe_blocked_in_offline_mode() {
    let _g = EnvGuard(Some(ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner())));
    let base = start(&[("GEC_OFFLINE", "1")]).await;
    let mock = mock_proofread().await;
    let (_, ep) = upsert(
        &base,
        json!({"id":"off","identity":"custom","base_url":mock,"compat":custom_compat()}),
    )
    .await;
    let id = ep["id"].as_str().unwrap().to_string();
    let (s, rep) = probe(&base, json!({"endpoint_id": id, "sample_text": "文本"})).await;
    assert_eq!(s, 403, "离线模式必须拒探测: {rep}");
    // 离线拦截发生在路由入口，runtime 的 BlockedOffline 由单元测试覆盖
}

#[tokio::test]
async fn delete_blocks_when_referenced_by_eval_reports() {
    let _g = EnvGuard(Some(ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner())));
    let reports = unique("reports", "");
    std::fs::create_dir_all(&reports).unwrap();
    // 真实报告 JSON 把臂写在顶层 "arm"，旧形嵌在 config.arm——两份 fixture 都要计引用
    let file_top = reports.join("r-001.json");
    let file_cfg = reports.join("r-002.json");
    std::fs::write(
        &file_top,
        json!({"ts":"2026-01-01T00:00:00Z","arm":"provider:custom@e1"}).to_string(),
    )
    .unwrap();
    std::fs::write(
        &file_cfg,
        json!({"ts":"2026-01-01T00:00:00Z","config":{"arm":"provider:custom@e1"}}).to_string(),
    )
    .unwrap();
    let base = start(&[("GEC_EVAL_REPORTS_DIR", &reports.display().to_string())]).await;

    let (_, ep) = upsert(
        &base,
        json!({"id":"e1","identity":"custom","base_url":"http://127.0.0.1:1/api",
               "compat":custom_compat()}),
    )
    .await;
    let id = ep["id"].as_str().unwrap().to_string();
    let r = client()
        .delete(format!("{base}/gec/providers/endpoints/{id}"))
        .send()
        .await
        .unwrap();
    assert_eq!(r.status(), 409, "报告仍引用该臂，必须拦住删除");

    // 只剩顶层 arm 形引用 → 仍拦住
    std::fs::write(
        &file_cfg,
        json!({"ts":"2026-01-01T00:00:00Z","config":{"arm":"current"}}).to_string(),
    )
    .unwrap();
    let r = client()
        .delete(format!("{base}/gec/providers/endpoints/{id}"))
        .send()
        .await
        .unwrap();
    assert_eq!(r.status(), 409, "顶层 arm 单独存在也必须计引用");

    // 只剩 config.arm 旧形引用 → 仍拦住
    std::fs::write(
        &file_top,
        json!({"ts":"2026-01-01T00:00:00Z","arm":"current"}).to_string(),
    )
    .unwrap();
    std::fs::write(
        &file_cfg,
        json!({"ts":"2026-01-01T00:00:00Z","config":{"arm":"provider:custom@e1"}}).to_string(),
    )
    .unwrap();
    let r = client()
        .delete(format!("{base}/gec/providers/endpoints/{id}"))
        .send()
        .await
        .unwrap();
    assert_eq!(r.status(), 409, "config.arm 旧形单独存在也必须计引用");

    // 解除引用后删除放行
    std::fs::write(
        &file_cfg,
        json!({"ts":"2026-01-01T00:00:00Z","config":{"arm":"current"}}).to_string(),
    )
    .unwrap();
    let r = client()
        .delete(format!("{base}/gec/providers/endpoints/{id}"))
        .send()
        .await
        .unwrap();
    assert_eq!(r.status(), 200);
    let view = get_providers(&base).await;
    assert!(view["endpoints"].as_array().unwrap().is_empty());

    // 短形臂 provider:custom 同样按引用计（顶层形）
    std::fs::write(&file_top, json!({"arm":"provider:custom"}).to_string()).unwrap();
    let (_, ep) = upsert(
        &base,
        json!({"id":"e2","identity":"custom","base_url":"http://127.0.0.1:1/api",
               "compat":custom_compat()}),
    )
    .await;
    let r = client()
        .delete(format!(
            "{}/gec/providers/endpoints/{}",
            base,
            ep["id"].as_str().unwrap()
        ))
        .send()
        .await
        .unwrap();
    assert_eq!(r.status(), 409);
    let _ = std::fs::remove_dir_all(&reports);
    let _ = &base;
}

#[tokio::test]
async fn call_requires_online_and_gate() {
    let _g = EnvGuard(Some(ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner())));
    let mock = mock_proofread().await;
    let base = start(&[]).await;

    let (_, ep) = upsert(
        &base,
        json!({"id":"c1","identity":"custom","base_url":mock,"compat":custom_compat()}),
    )
    .await;
    let id = ep["id"].as_str().unwrap().to_string();

    // 参数/存在性拦截在上线态之前：空文本 400、端点不存在 404
    let (s, v) = call(&base, json!({"endpoint_id": id, "text": "   "})).await;
    assert_eq!(s, 400, "空文本必须 400: {v}");
    let (s, v) = call(&base, json!({"endpoint_id": "nope", "text": "文本"})).await;
    assert_eq!(s, 404, "端点不存在必须 404: {v}");

    // 未过 E6 门/未上线 ⇒ 拒实调
    let (s, v) = call(&base, json!({"endpoint_id": id, "text": "他很好"})).await;
    assert_eq!(s, 409, "未上线端点必须拒实调: {v}");

    // 过门法同 gate_flow：探测持久化 gate → 上线
    let (s, rep) = probe(&base, json!({"endpoint_id": id, "sample_text": "他很好"})).await;
    assert_eq!(s, 200);
    assert_eq!(rep["can_go_live"], true, "{rep}");
    let r = client()
        .post(format!("{base}/gec/providers/endpoints/{id}/enabled"))
        .json(&json!({"enabled": true}))
        .send()
        .await
        .unwrap();
    assert_eq!(r.status(), 200);

    // 实调 200：errors 已转换 + issues 原样封存
    let (s, v) = call(&base, json!({"endpoint_id": id, "text": "他很好"})).await;
    assert_eq!(s, 200, "{v}");
    assert_eq!(v["endpoint_id"], id);
    assert_eq!(v["identity"], "custom");
    assert_eq!(v["arm_name"], format!("provider:custom@{id}"));
    assert!(v["latency_ms"].is_number(), "latency_ms 必须上报: {v}");
    let fp = v["fingerprint"].as_str().unwrap().to_string();
    assert!(
        fp.len() == 12 && fp.chars().all(|c| c.is_ascii_hexdigit()),
        "fingerprint 须为 12 位 hex: {fp}"
    );
    let errors = v["errors"].as_array().unwrap();
    assert_eq!(errors.len(), 1);
    assert_eq!(errors[0]["lang"], "zh");
    assert_eq!(errors[0]["error_type"], "spelling");
    assert_eq!(errors[0]["confidence"], 1.0);
    assert_eq!(errors[0]["span"], json!([0, 3]), "span 字节坐标直通");
    assert_eq!(errors[0]["original"], "他");
    assert_eq!(errors[0]["correction"], "她");
    assert_eq!(errors[0]["source"], "provider:custom");
    assert!(errors[0]["message"].as_str().unwrap().contains("spelling"));
    let issues = v["issues"].as_array().unwrap();
    assert_eq!(issues.len(), 1, "ExternalIssue 原样封存");
    assert_eq!(issues[0]["span"], json!([0, 3]));
    assert_eq!(issues[0]["src"], "他");
    assert_eq!(issues[0]["ref"], "她");
    assert_eq!(issues[0]["type_code"], "spelling");

    // 列表响应端点条目带 fingerprint（eval_server 算缓存键的唯一来源）
    let view = get_providers(&base).await;
    assert_eq!(view["endpoints"][0]["fingerprint"].as_str().unwrap(), fp);
}

#[tokio::test]
async fn call_blocked_in_offline_mode() {
    let _g = EnvGuard(Some(ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner())));
    let base = start(&[("GEC_OFFLINE", "1")]).await;
    let mock = mock_proofread().await;
    let (_, ep) = upsert(
        &base,
        json!({"id":"off2","identity":"custom","base_url":mock,"compat":custom_compat()}),
    )
    .await;
    let id = ep["id"].as_str().unwrap().to_string();
    let (s, v) = call(&base, json!({"endpoint_id": id, "text": "文本"})).await;
    assert_eq!(s, 403, "离线模式必须拒实调: {v}");
    // 离线拦截发生在路由入口，不发请求；runtime 的 BlockedOffline 由单元测试覆盖
}
