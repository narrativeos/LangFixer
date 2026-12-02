//! 站点巡检只读视图（site-patrol 数据文件，见 docs/SITE_PATROL.md）。
//!
//! 边界：巡检/导出由 site-patrol CLI 执行；本模块**只读** state/reports，
//! 唯一的写面是站点登记（POST /patrol/sites，写 `patrol/sites.json`）——
//! 写面走 `guard_settings_write`，与设置写入同一授权口径。
//! 只出 url / sha / sig / 报告文本等元数据，仓内本就没有页面正文，
//! 这里也不产正文、不触发抓取。

use std::collections::HashMap;
use std::fs;
use std::path::Path;

use axum::Extension;
use axum::Json;
use axum::extract::Query;
use chrono::Local;
use serde::Deserialize;
use serde_json::{Value, json};

use crate::auth::{AuthContext, GatewayConfig};
use crate::routes::settings::guard_settings_write;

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
        .map(|a| {
            a.iter()
                .filter_map(Value::as_str)
                .map(str::to_string)
                .collect()
        })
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

/// POST /patrol/sites 请求体（字段与 site-patrol CLI `add` 一一对应）
#[derive(Debug, Deserialize)]
pub struct AddSiteReq {
    pub domain: String,
    #[serde(default)]
    pub scheme: String,
    #[serde(default)]
    pub shape: String,
    #[serde(default)]
    pub columns: Vec<String>,
    #[serde(default)]
    pub article_re: String,
    #[serde(default)]
    pub url_template: String,
    #[serde(default)]
    pub seeds: Vec<String>,
    #[serde(default)]
    pub id_range: Vec<u64>,
    #[serde(default)]
    pub max_pages: usize,
    #[serde(default)]
    pub authorized: bool,
    #[serde(default)]
    pub note: String,
}

/// POST /patrol/sites —— 登记巡检站点（追加写 patrol/sites.json，与 CLI 同形）。
/// 面板只做登记；抓取/巡检仍由 site-patrol CLI 执行。
pub async fn add_site(
    Extension(ctx): Extension<AuthContext>,
    Extension(cfg): Extension<std::sync::Arc<GatewayConfig>>,
    Json(req): Json<AddSiteReq>,
) -> Result<Json<Value>, ApiError> {
    guard_settings_write(&ctx, &cfg)?;
    let domain = req.domain.trim().to_lowercase();
    if !safe_domain(&domain) {
        return Err(ApiError::BadRequest(
            "domain 形不合法（仅允许字母/数字/./-/_）".into(),
        ));
    }
    const SHAPES: [&str; 3] = ["trs_index", "id_sweep", "link_seed"];
    let shape = if req.shape.trim().is_empty() {
        "trs_index".to_string()
    } else {
        req.shape.trim().to_string()
    };
    if !SHAPES.contains(&shape.as_str()) {
        return Err(ApiError::BadRequest(format!(
            "shape 非法 {:?}（{}）",
            shape,
            SHAPES.join(" | ")
        )));
    }
    if shape == "id_sweep" && (!req.url_template.contains("{id}") || req.id_range.len() != 2) {
        return Err(ApiError::BadRequest(
            "id_sweep 需要 url_template（含 {id}）与 id_range a,b".into(),
        ));
    }
    if shape == "link_seed" && req.seeds.is_empty() {
        return Err(ApiError::BadRequest(
            "link_seed 需要至少一个 seeds 列表页 URL".into(),
        ));
    }
    let sites_path = root().join("sites.json");
    let mut sites = sites_list();
    if sites
        .iter()
        .any(|s| s.get("domain").and_then(Value::as_str) == Some(domain.as_str()))
    {
        return Err(ApiError::Conflict(format!("站点已登记: {domain}")));
    }
    let clean = |v: Vec<String>| -> Vec<String> {
        v.into_iter()
            .map(|x| x.trim().to_string())
            .filter(|x| !x.is_empty())
            .collect()
    };
    let site = json!({
        "domain": domain,
        "scheme": req.scheme.trim(),
        "shape": shape,
        "columns": clean(req.columns),
        "article_re": req.article_re.trim(),
        "url_template": req.url_template.trim(),
        "seeds": clean(req.seeds),
        "id_range": req.id_range,
        "max_pages": req.max_pages,
        "authorized": req.authorized,
        "note": req.note.trim(),
        "added": Local::now().format("%Y-%m-%d").to_string(),
    });
    sites.push(site.clone());
    // 与 CLI save_sites 同形：to_string_pretty + 末尾换行
    fs::create_dir_all(root()).map_err(|e| ApiError::Internal(format!("创建目录失败: {e}")))?;
    fs::write(
        &sites_path,
        serde_json::to_string_pretty(&sites).map_err(|e| ApiError::Internal(e.to_string()))? + "\n",
    )
    .map_err(|e| ApiError::Internal(format!("写入 sites.json 失败: {e}")))?;
    Ok(Json(json!({ "site": site })))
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
        return Ok(Json(
            json!({ "domain": domain, "last_run": null, "resolved": [], "pages": [] }),
        ));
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
    pages.sort_by_key(|p| {
        p.get("n_sig")
            .and_then(Value::as_u64)
            .map_or(0, |n| 999_999 - n)
    });
    Ok(Json(json!({
        "domain": domain,
        "last_run": st.get("last_run").and_then(Value::as_str),
        "resolved": st.get("resolved").and_then(Value::as_array).map(|a| a.iter().filter_map(Value::as_str).collect::<Vec<_>>()),
        "pages": pages,
    })))
}

/// GET /patrol/reports —— 历轮报告 id（新→旧）
pub async fn reports() -> Json<Value> {
    let mut runs: Vec<String> = fs::read_dir(root().join("reports")).map_or_else(
        |_| vec![],
        |rd| {
            rd.filter_map(|e| e.ok())
                .filter_map(|e| {
                    e.file_name()
                        .to_string_lossy()
                        .strip_suffix(".md")
                        .map(str::to_string)
                })
                .collect()
        },
    );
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
