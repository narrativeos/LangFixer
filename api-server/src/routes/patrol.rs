//! 站点巡检只读视图（site-patrol 数据文件，见 docs/SITE_PATROL.md）。
//!
//! 边界：巡检/导出由 site-patrol CLI 执行，本模块**只读** `patrol/` 下的
//! sites/state/reports 三类 JSON/MD——只出 url / sha / sig / 报告文本等元数据，
//! 仓内本就没有页面正文，这里也不产正文、不触发抓取。

use std::collections::HashMap;
use std::fs;
use std::path::Path;

use axum::extract::Query;
use axum::Json;
use serde_json::{Value, json};

use super::ApiError;

/// 数据目录：与 site-patrol 一致，相对进程工作目录（dev 起在仓库根）
fn root() -> &'static Path {
    Path::new("patrol")
}

fn read_json(path: &Path) -> Option<Value> {
    fs::read_to_string(path)
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
}

fn sites_list() -> Vec<Value> {
    read_json(&root().join("sites.json"))
        .and_then(|v| v.as_array().cloned())
        .unwrap_or_default()
}

/// state 文件名直接由 domain 拼出——限定字符集挡住路径注入
fn safe_domain(d: &str) -> bool {
    !d.is_empty()
        && d.len() <= 253
        && d.chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_'))
}

fn sigs_of(page: &Value) -> Vec<String> {
    page.get("sigs")
        .and_then(Value::as_array)
        .map(|a| a.iter().filter_map(Value::as_str).map(str::to_string).collect())
        .unwrap_or_default()
}

/// GET /patrol/sites —— 登记站点 + 各站巡检摘要（一页一呼，面板首屏用）
pub async fn sites() -> Json<Value> {
    let out: Vec<Value> = sites_list()
        .into_iter()
        .map(|s| {
            let domain = s
                .get("domain")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string();
            let st = if safe_domain(&domain) {
                read_json(&root().join("state").join(format!("{domain}.json")))
            } else {
                None
            };
            let summary = match st.as_ref().and_then(|st| st.get("pages")).and_then(Value::as_object) {
                Some(m) => json!({
                    "patrolled": true,
                    "pages": m.len(),
                    "pages_with_sig": m.values().filter(|p| !sigs_of(p).is_empty()).count(),
                    "sig_total": m.values().map(|p| sigs_of(p).len()).sum::<usize>(),
                    "resolved": st.as_ref().and_then(|st| st.get("resolved")).and_then(Value::as_array).map_or(0, |a| a.len()),
                    "last_run": st.as_ref().and_then(|st| st.get("last_run")).and_then(Value::as_str).unwrap_or(""),
                }),
                None => json!({"patrolled": false, "pages": 0, "pages_with_sig": 0, "sig_total": 0, "resolved": 0, "last_run": ""}),
            };
            json!({ "site": s, "summary": summary })
        })
        .collect();
    Json(json!({ "sites": out }))
}

/// GET /patrol/state?domain=D —— 单站逐页 sig 明细（须已登记）
pub async fn state(Query(q): Query<HashMap<String, String>>) -> Result<Json<Value>, ApiError> {
    let Some(domain) = q.get("domain") else {
        return Err(ApiError::BadRequest("缺少 domain".into()));
    };
    if !safe_domain(domain)
        || !sites_list()
            .iter()
            .any(|s| s.get("domain").and_then(Value::as_str) == Some(domain.as_str()))
    {
        return Err(ApiError::NotFound(format!("站点未登记: {domain}")));
    }
    let Some(st) = read_json(&root().join("state").join(format!("{domain}.json"))) else {
        return Ok(Json(json!({ "domain": domain, "last_run": null, "resolved": [], "pages": [] })));
    };
    let mut pages: Vec<Value> = st
        .get("pages")
        .and_then(Value::as_object)
        .map(|m| {
            m.iter()
                .map(|(u, p)| {
                    let sigs = sigs_of(p);
                    json!({ "url": u, "n_sig": sigs.len(), "sigs": sigs, "sha": p.get("sha").and_then(Value::as_str).unwrap_or("") })
                })
                .collect()
        })
        .unwrap_or_default();
    pages.sort_by_key(|p| p.get("n_sig").and_then(Value::as_u64).map_or(0, |n| 999_999 - n));
    Ok(Json(json!({
        "domain": domain,
        "last_run": st.get("last_run").and_then(Value::as_str),
        "resolved": st.get("resolved").and_then(Value::as_array).map(|a| a.iter().filter_map(Value::as_str).collect::<Vec<_>>()),
        "pages": pages,
    })))
}

/// GET /patrol/reports —— 历轮报告 id（新→旧）
pub async fn reports() -> Json<Value> {
    let mut runs: Vec<String> = fs::read_dir(root().join("reports"))
        .map_or_else(|_| vec![], |rd| {
            rd.filter_map(|e| e.ok())
                .filter_map(|e| {
                    e.file_name()
                        .to_string_lossy()
                        .strip_suffix(".md")
                        .map(str::to_string)
                })
                .collect()
        });
    runs.sort();
    runs.reverse();
    Json(json!({
        "reports": runs.iter().map(|r| json!({ "run": r })).collect::<Vec<_>>()
    }))
}

/// GET /patrol/report?run=R —— 某轮报告 md 原文
pub async fn report(Query(q): Query<HashMap<String, String>>) -> Result<Json<Value>, ApiError> {
    let Some(run) = q.get("run") else {
        return Err(ApiError::BadRequest("缺少 run".into()));
    };
    if run.is_empty() || !run.chars().all(|c| c.is_ascii_digit() || c == '-') {
        return Err(ApiError::BadRequest("run 形不合法".into()));
    }
    match fs::read_to_string(root().join("reports").join(format!("{run}.md"))) {
        Ok(md) => Ok(Json(json!({ "run": run, "md": md }))),
        Err(_) => Err(ApiError::NotFound(format!("报告不存在: {run}"))),
    }
}
