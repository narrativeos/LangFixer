//! §7 可观测性只读端点：告警（integrity / quality 两路）、按天聚合看板数据
//! 与线上 source 归因看板（§5 步 6：采纳/放弃按来源聚合，provider 坍缩到身份）。
//!
//! 数据源 = `request_summary` 账本（每次 detect/analyze 一行，见
//! [`crate::request_summary`]）+ 反馈日志（source 归因，与反思中心同源）。
//! 纯读、无副作用；不鉴权扩展，跟随其余 GET 路由。

use std::sync::Arc;

use axum::Json;
use axum::extract::{Query, State};

use crate::routes::ApiError;
use crate::state::AppState;

/// GET /gec/observability/alerts — 24h 窗口两路告警
pub async fn alerts(
    State(state): State<Arc<AppState>>,
) -> Result<Json<serde_json::Value>, ApiError> {
    state
        .request_summary
        .alerts()
        .map(Json)
        .map_err(|e| ApiError::Internal(format!("告警查询失败: {e}")))
}

#[derive(serde::Deserialize)]
pub struct SummaryQuery {
    /// 聚合窗口（天，默认 14，钳制 1..=90）
    #[serde(default)]
    pub days: Option<i64>,
}

/// GET /gec/observability/summary?days=14 — day × 规则指纹 聚合时间序列
pub async fn summary(
    State(state): State<Arc<AppState>>,
    Query(q): Query<SummaryQuery>,
) -> Result<Json<serde_json::Value>, ApiError> {
    let days = q.days.unwrap_or(14).clamp(1, 90);
    state
        .request_summary
        .daily_summary(days)
        .map(Json)
        .map_err(|e| ApiError::Internal(format!("摘要聚合失败: {e}")))
}

#[derive(serde::Deserialize)]
pub struct SourcesQuery {
    /// 语言（缺省 zh；反馈日志按 lang 分账）
    #[serde(default)]
    pub lang: Option<String>,
}

/// GET /gec/observability/sources?lang=zh — 线上 source 归因看板（§5 步 6）
///
/// 数据源 = 反馈日志：按来源聚合采纳/放弃；规则层按 rule_id 的细分在此坍缩到
/// 层；`provider:<身份>[@实例]` 坍缩到身份层（N01「采纳归因挂身份」）。
/// 纯只读；全量反馈日志口径（不受可观测窗口约束，与反思中心同源）。
pub async fn sources(
    State(state): State<Arc<AppState>>,
    Query(q): Query<SourcesQuery>,
) -> Result<Json<serde_json::Value>, ApiError> {
    let lang = q.lang.unwrap_or_else(|| "zh".to_string());
    let stats = state
        .feedback_log
        .stats(&lang)
        .map_err(|e| ApiError::Internal(format!("source 归因聚合失败: {e}")))?;
    // (source, rule_id) 粒度 → 来源粒度；provider 去实例后缀
    let mut agg: std::collections::BTreeMap<String, (i64, i64, String)> = Default::default();
    for s in stats {
        let name = match s.source.strip_prefix("provider:") {
            Some(rest) => format!("provider:{}", rest.split('@').next().unwrap_or(rest)),
            None => s.source,
        };
        let e = agg.entry(name).or_insert_with(|| (0, 0, String::new()));
        e.0 += s.adopted;
        e.1 += s.rejected;
        if s.last_at > e.2 {
            e.2 = s.last_at;
        }
    }
    let mut rows: Vec<serde_json::Value> = agg
        .into_iter()
        .map(|(source, (adopted, rejected, last_at))| {
            serde_json::json!({
                "source": source,
                "adopted": adopted,
                "rejected": rejected,
                "last_at": last_at,
            })
        })
        .collect();
    // 层（管线固定序由前端映射）→ provider 身份 → 其它写入源；组内按反馈量降序
    let rank = |s: &str| -> u8 {
        if s.starts_with("provider:") {
            1
        } else if matches!(
            s,
            "rule" | "decision" | "knowledge" | "feature" | "statistical" | "llm" | "targeted"
        ) {
            0
        } else {
            2
        }
    };
    rows.sort_by(|a, b| {
        let key = |v: &serde_json::Value| {
            let s = v["source"].as_str().unwrap_or_default();
            let total = v["adopted"].as_i64().unwrap_or(0) + v["rejected"].as_i64().unwrap_or(0);
            (rank(s), std::cmp::Reverse(total), s.to_string())
        };
        key(a).cmp(&key(b))
    });
    Ok(Json(serde_json::json!({ "lang": lang, "rows": rows })))
}
