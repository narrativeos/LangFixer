//! 生产「外部审校渠道」（第五批，画布 provider-workflow）HTTP 层验收：
//! 1. 建议并列融合：重叠处本地优先 + 共识记 provider 来源；独报追加（provider_only）；
//! 2. 端点持续失败：熔断跳闸只降级不阻塞（200 + 缺口标注 + breaker_open）；
//! 3. E4 护栏：单文档上限 / 日预算触顶 → 显式截断 + 缺口，不静默；
//! 4. E1 端点未上线 409 / E3 离线 403 / 渠道未启用 409；
//! 5. 兜底位分流位形态：仅灰区句外呼（sent 只计灰区）；
//! 6. 渠道设置读写面：默认值、非法枚举 400、未知端点实例点名 400。

use std::future::IntoFuture;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, OnceLock};

use api_server::{middleware, routes, state::AppState};
use axum::response::IntoResponse;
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
                    "GEC_L3_DATA_DIR",
                    "GEC_EVAL_REPORTS_DIR",
                ] {
                    std::env::remove_var(k);
                }
            }
        }
    }
}

fn unique(prefix: &str, ext: &str) -> std::path::PathBuf {
    std::env::temp_dir().join(format!(
        "lf-channel-{prefix}-{}{ext}",
        uuid::Uuid::new_v4().simple()
    ))
}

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

/// 样例句校对的本地 mock：恒返回一条 spelling 问题（span 字节，句局部坐标）
async fn mock_ok() -> String {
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

/// 首呼成功（供 E6 探测过门）、后续恒 500 的 mock（驱动渠道侧熔断降级路径）
async fn mock_flaky() -> String {
    let hits = Arc::new(AtomicUsize::new(0));
    let app = axum::Router::new().route(
        "/api",
        axum::routing::post(move |_: axum::body::Bytes| {
            let hits = hits.clone();
            async move {
                if hits.fetch_add(1, Ordering::SeqCst) == 0 {
                    axum::Json(json!({"issues": []})).into_response()
                } else {
                    (axum::http::StatusCode::INTERNAL_SERVER_ERROR, "boom").into_response()
                }
            }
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

async fn post_json(url: &str, body: Value) -> (reqwest::StatusCode, Value) {
    let r = client().post(url).json(&body).send().await.unwrap();
    let status = r.status();
    (status, r.json().await.unwrap_or(Value::Null))
}

async fn put_channel(base: &str, body: Value) -> (reqwest::StatusCode, Value) {
    let r = client()
        .put(format!("{base}/gec/providers/channel"))
        .json(&body)
        .send()
        .await
        .unwrap();
    let status = r.status();
    (status, r.json().await.unwrap_or(Value::Null))
}

async fn run_channel(base: &str, body: Value) -> (reqwest::StatusCode, Value) {
    post_json(&format!("{base}/gec/providers/channel"), body).await
}

fn channel_settings(overrides: Value) -> Value {
    let mut base = json!({
        "enabled": true,
        "form": "parallel",
        "endpoints": [],
        "strategy": "suggest",
        "fallback_mode": "llm_backfill",
        "llm_sample_pct": 10,
        "per_doc_limit": 2000,
        "daily_budget": 20000,
        "cache": true
    });
    for (k, v) in overrides.as_object().unwrap() {
        base[k] = v.clone();
    }
    base
}

/// 本地级联结果的一条（与 shared_model::Error 同形）
fn local(span: [usize; 2], original: &str, correction: &str, conf: f64, source: &str) -> Value {
    json!({
        "lang": "zh",
        "error_type": "typo",
        "confidence": conf,
        "span": span,
        "original": original,
        "correction": correction,
        "message": "本地命中",
        "category": null,
        "rule_id": null,
        "suggestions": [],
        "issue_type": null,
        "source": source,
        "also_found_by": []
    })
}

// 文本固定两句："他很好。今天晴。"（句局部 [0,3] 在第二句的全局坐标 = [12,15]）
const TWO_SENT: &str = "他很好。今天晴。";

#[tokio::test]
async fn suggest_merge_local_wins_overlap_and_appends_solo() {
    let _g = EnvGuard(Some(ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner())));
    let base = start(&[]).await;
    let mock = mock_ok().await;
    let (s, v) = post_json(
        &format!("{base}/gec/providers/endpoints"),
        json!({"id":"e1","identity":"custom","base_url":mock,"compat":custom_compat()}),
    )
    .await;
    assert!(s.is_success(), "{s} {v}");
    let (s, v) = post_json(
        &format!("{base}/gec/providers/probe"),
        json!({"endpoint_id":"e1","sample_text":"他很好"}),
    )
    .await;
    assert!(s.is_success() && v["can_go_live"] == true, "{s} {v}");
    let (s, v) = post_json(
        &format!("{base}/gec/providers/endpoints/e1/enabled"),
        json!({"enabled": true}),
    )
    .await;
    assert!(s.is_success(), "{s} {v}");
    let (s, v) = put_channel(&base, channel_settings(json!({"endpoints": ["e1"]}))).await;
    assert!(s.is_success(), "{s} {v}");

    let (s, v) = run_channel(
        &base,
        json!({"lang":"zh","text":TWO_SENT,
               "local_errors":[local([0,3],"他","她",0.9,"rule")],
               "gray_spans": []}),
    )
    .await;
    assert!(s.is_success(), "{s} {v}");
    assert_eq!(v["consensus"], 1, "重叠须记共识: {v}");
    assert_eq!(v["provider_only"], 1, "第二句独报须并入: {v}");
    assert_eq!(v["gaps"].as_array().unwrap().len(), 0);
    let merged = v["merged"].as_array().unwrap();
    assert_eq!(merged.len(), 2);
    // 重叠行本地优先显示，provider 来源进 also_found_by
    assert_eq!(merged[0]["source"], "rule");
    assert_eq!(merged[0]["span"], json!([0, 3]));
    assert!(
        merged[0]["also_found_by"]
            .as_array()
            .unwrap()
            .contains(&json!("provider:custom")),
        "共识徽章来源: {}",
        merged[0]
    );
    // 独报行：全局坐标 = 句起点 + 句局部 span
    assert_eq!(merged[1]["source"], "provider:custom");
    assert_eq!(merged[1]["span"], json!([12, 15]));
    assert_eq!(v["sent"], 2);
    assert_eq!(v["endpoints"][0]["arm_name"], "provider:custom@e1");
    assert_eq!(v["fallback_mode"], "llm_backfill");
}

#[tokio::test]
async fn breaker_trip_degrades_without_blocking() {
    let _g = EnvGuard(Some(ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner())));
    let base = start(&[]).await;
    let mock = mock_flaky().await;
    let (s, v) = post_json(
        &format!("{base}/gec/providers/endpoints"),
        json!({"id":"e1","identity":"custom","base_url":mock,"compat":custom_compat(),
               "breaker": {"threshold": 1, "cooldown_secs": 30}}),
    )
    .await;
    assert!(s.is_success(), "{s} {v}");
    let (s, v) = post_json(
        &format!("{base}/gec/providers/probe"),
        json!({"endpoint_id":"e1","sample_text":"他很好"}),
    )
    .await;
    assert!(s.is_success() && v["can_go_live"] == true, "{s} {v}");
    let (s, _) = post_json(
        &format!("{base}/gec/providers/endpoints/e1/enabled"),
        json!({"enabled": true}),
    )
    .await;
    assert!(s.is_success());
    let (s, _) = put_channel(&base, channel_settings(json!({"endpoints": ["e1"]}))).await;
    assert!(s.is_success());

    let locals = vec![local([0, 3], "他", "她", 0.9, "rule")];
    let (s, v) = run_channel(
        &base,
        json!({"lang":"zh","text":TWO_SENT,"local_errors":locals,"gray_spans":[]}),
    )
    .await;
    // E2：熔断只降级不阻塞——200、本地结论原样、缺口标注、breaker_open
    assert!(s.is_success(), "{s} {v}");
    assert_eq!(v["merged"].as_array().unwrap().len(), 1);
    assert_eq!(v["merged"][0]["source"], "rule");
    assert_eq!(v["provider_only"], 0);
    assert!(
        !v["gaps"].as_array().unwrap().is_empty(),
        "熔断后剩余句须缺口标注: {v}"
    );
    assert_eq!(v["breaker_open"], true, "{v}");
}

#[tokio::test]
async fn guardrail_truncates_explicitly() {
    let _g = EnvGuard(Some(ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner())));
    let base = start(&[]).await;
    let mock = mock_ok().await;
    let (s, v) = post_json(
        &format!("{base}/gec/providers/endpoints"),
        json!({"id":"e1","identity":"custom","base_url":mock,"compat":custom_compat()}),
    )
    .await;
    assert!(s.is_success(), "{s} {v}");
    let (s, _) = post_json(
        &format!("{base}/gec/providers/probe"),
        json!({"endpoint_id":"e1","sample_text":"他很好"}),
    )
    .await;
    assert!(s.is_success());
    let (s, _) = post_json(
        &format!("{base}/gec/providers/endpoints/e1/enabled"),
        json!({"enabled": true}),
    )
    .await;
    assert!(s.is_success());
    let (s, _) = put_channel(
        &base,
        channel_settings(json!({"endpoints": ["e1"], "per_doc_limit": 1})),
    )
    .await;
    assert!(s.is_success());

    let (s, v) = run_channel(
        &base,
        json!({"lang":"zh","text":TWO_SENT,"local_errors":[],"gray_spans":[]}),
    )
    .await;
    assert!(s.is_success(), "{s} {v}");
    assert_eq!(v["sent"], 1, "上限 1 句: {v}");
    assert_eq!(v["truncated"], 1, "超出部分显式截断: {v}");
    assert!(
        v["gaps"].as_array().unwrap().iter().any(|g| g["reason"]
            .as_str()
            .unwrap_or_default()
            .contains("成本护栏")),
        "缺口须点名护栏: {v}"
    );
}

#[tokio::test]
async fn gates_e1_offline_and_disabled() {
    let _g = EnvGuard(Some(ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner())));

    // E1：渠道开但实例未上线 ⇒ 409
    let base = start(&[]).await;
    let (s, v) = post_json(
        &format!("{base}/gec/providers/endpoints"),
        json!({"id":"off1","identity":"custom","base_url":"http://127.0.0.1:1/api","compat":custom_compat()}),
    )
    .await;
    assert!(s.is_success(), "{s} {v}");
    let (s, _) = put_channel(&base, channel_settings(json!({"endpoints": ["off1"]}))).await;
    assert!(s.is_success());
    let (s, v) = run_channel(
        &base,
        json!({"lang":"zh","text":TWO_SENT,"local_errors":[],"gray_spans":[]}),
    )
    .await;
    assert_eq!(s, 409, "未上线须点名: {s} {v}");

    // 渠道未启用 ⇒ 409（默认关）
    let base2 = start(&[]).await;
    let (s, v) = run_channel(
        &base2,
        json!({"lang":"zh","text":TWO_SENT,"local_errors":[],"gray_spans":[]}),
    )
    .await;
    assert_eq!(s, 409, "{s} {v}");
}

#[tokio::test]
async fn offline_blocks_channel_403() {
    let _g = EnvGuard(Some(ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner())));
    let base = start(&[("GEC_OFFLINE", "1")]).await;
    let (s, _) = put_channel(&base, channel_settings(json!({}))).await;
    assert!(s.is_success());
    let (s, v) = run_channel(
        &base,
        json!({"lang":"zh","text":TWO_SENT,"local_errors":[],"gray_spans":[]}),
    )
    .await;
    assert_eq!(s, 403, "离线模式 E3 语义: {s} {v}");
}

#[tokio::test]
async fn fallback_form_sends_only_gray_sentences() {
    let _g = EnvGuard(Some(ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner())));
    let base = start(&[]).await;
    let mock = mock_ok().await;
    let (s, v) = post_json(
        &format!("{base}/gec/providers/endpoints"),
        json!({"id":"e1","identity":"custom","base_url":mock,"compat":custom_compat()}),
    )
    .await;
    assert!(s.is_success(), "{s} {v}");
    let (s, _) = post_json(
        &format!("{base}/gec/providers/probe"),
        json!({"endpoint_id":"e1","sample_text":"他很好"}),
    )
    .await;
    assert!(s.is_success());
    let (s, _) = post_json(
        &format!("{base}/gec/providers/endpoints/e1/enabled"),
        json!({"enabled": true}),
    )
    .await;
    assert!(s.is_success());
    let (s, _) = put_channel(
        &base,
        channel_settings(json!({"endpoints": ["e1"], "form": "fallback"})),
    )
    .await;
    assert!(s.is_success());

    // 仅第二句是灰区句：只外呼它（第一句「他很好。」即使 mock 会命中也不送）
    let (s, v) = run_channel(
        &base,
        json!({"lang":"zh","text":TWO_SENT,"local_errors":[],"gray_spans":[[12, 24]]}),
    )
    .await;
    assert!(s.is_success(), "{s} {v}");
    assert_eq!(v["sent"], 1, "分流位只送灰区句: {v}");
    assert_eq!(v["provider_only"], 1);
    assert_eq!(v["merged"].as_array().unwrap()[0]["span"], json!([12, 15]));

    // 无灰区句 ⇒ 不外呼（notes 点名，本地结果原样返回）
    let (s, v) = run_channel(
        &base,
        json!({"lang":"zh","text":TWO_SENT,"local_errors":[],"gray_spans":[]}),
    )
    .await;
    assert!(s.is_success(), "{s} {v}");
    assert_eq!(v["sent"], 0);
    assert!(
        v["notes"]
            .as_array()
            .unwrap()
            .iter()
            .any(|n| n.as_str().unwrap_or_default().contains("无灰区句")),
        "{v}"
    );
}

#[tokio::test]
async fn settings_roundtrip_and_validation() {
    let _g = EnvGuard(Some(ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner())));
    let base = start(&[]).await;

    // 默认：关 + 建议并列 + 兜底位默认档
    let r = client()
        .get(format!("{base}/gec/providers/channel"))
        .send()
        .await
        .unwrap();
    let v: Value = r.json().await.unwrap();
    assert_eq!(v["enabled"], false);
    assert_eq!(v["strategy"], "suggest");
    assert_eq!(v["fallback_mode"], "llm_backfill");
    assert_eq!(v["llm_sample_pct"], 10);

    // 非法枚举与未知端点实例点名 400
    let (s, _) = put_channel(&base, channel_settings(json!({"form": "weird"}))).await;
    assert_eq!(s, 400);
    let (s, _) = put_channel(&base, channel_settings(json!({"strategy": "weird"}))).await;
    assert_eq!(s, 400);
    let (s, _) = put_channel(&base, channel_settings(json!({"fallback_mode": "weird"}))).await;
    assert_eq!(s, 400);
    let (s, _) = put_channel(&base, channel_settings(json!({"llm_sample_pct": 101}))).await;
    assert_eq!(s, 400);
    let (s, v) = put_channel(&base, channel_settings(json!({"endpoints": ["ghost"]}))).await;
    assert_eq!(s, 400, "未知实例须点名: {v}");

    // 合法写入回读一致
    let body = channel_settings(json!({"form": "both", "strategy": "consensus"}));
    let (s, v) = put_channel(&base, body.clone()).await;
    assert!(s.is_success(), "{s} {v}");
    assert_eq!(v["form"], "both");
    assert_eq!(v["strategy"], "consensus");
}
