pub mod admin;
pub mod agent;
pub mod analyze;
pub mod attribute;
pub mod auth;
pub mod custom_words;
pub mod deps;
pub mod detect;
pub mod detect_progress;
pub mod doc_jobs;
pub mod dual_judge;
pub mod eval;
pub mod explain;
pub mod feedback;
pub mod history;
pub mod knowledge;
pub mod knowledge_dataset;
pub mod knowledge_ingest;
pub mod l3;
pub mod languages;
pub mod learned_knowledge;
pub mod llm_feedback;
pub mod mcp;
pub mod media;
pub mod observability;
pub mod optimization;
pub mod patrol;
pub mod provider_channel;
pub mod providers;
pub mod recheck;
pub mod reflection_center;
pub mod rules;
pub mod session;
pub mod settings;
pub mod tables;
pub mod training_center;

use axum::Router;
use axum::response::IntoResponse;
use std::sync::Arc;

use crate::state::AppState;

/// API 统一错误
#[derive(Debug, thiserror::Error)]
pub enum ApiError {
    #[error("bad request: {0}")]
    BadRequest(String),
    #[error("not found: {0}")]
    NotFound(String),
    #[error("unauthorized: {0}")]
    Unauthorized(String),
    #[error("forbidden: {0}")]
    Forbidden(String),
    #[error("conflict: {0}")]
    Conflict(String),
    #[error("quota exceeded: {0}")]
    TooManyRequests(String),
    #[error("upstream error: {0}")]
    Upstream(String),
    #[error("service unavailable: {0}")]
    ServiceUnavailable(String),
    #[error("internal error: {0}")]
    Internal(String),
}

impl ApiError {
    fn status(&self) -> http::StatusCode {
        match self {
            ApiError::BadRequest(_) => http::StatusCode::BAD_REQUEST,
            ApiError::NotFound(_) => http::StatusCode::NOT_FOUND,
            ApiError::Unauthorized(_) => http::StatusCode::UNAUTHORIZED,
            ApiError::Forbidden(_) => http::StatusCode::FORBIDDEN,
            ApiError::Conflict(_) => http::StatusCode::CONFLICT,
            ApiError::TooManyRequests(_) => http::StatusCode::TOO_MANY_REQUESTS,
            ApiError::Upstream(_) => http::StatusCode::BAD_GATEWAY,
            ApiError::ServiceUnavailable(_) => http::StatusCode::SERVICE_UNAVAILABLE,
            ApiError::Internal(_) => http::StatusCode::INTERNAL_SERVER_ERROR,
        }
    }

    /// 人读详情（去掉英文枚举前缀）：随错误体 `message` 字段下发给前端直接展示。
    /// 程序分支仍用 `error` 字段；409 的机器码约定见 `conflict()`。
    fn detail(&self) -> &str {
        match self {
            ApiError::BadRequest(s)
            | ApiError::NotFound(s)
            | ApiError::Unauthorized(s)
            | ApiError::Forbidden(s)
            | ApiError::Conflict(s)
            | ApiError::TooManyRequests(s)
            | ApiError::Upstream(s)
            | ApiError::ServiceUnavailable(s)
            | ApiError::Internal(s) => s,
        }
    }
}

impl IntoResponse for ApiError {
    fn into_response(self) -> axum::response::Response {
        let status = self.status();
        let body = serde_json::json!({ "error": self.to_string(), "message": self.detail() });
        (status, axum::Json(body)).into_response()
    }
}
impl From<gec_core::DetectorError> for ApiError {
    fn from(err: gec_core::DetectorError) -> Self {
        match err {
            gec_core::DetectorError::UnsupportedLanguage(lang) => {
                ApiError::NotFound(format!("不支持的语言: {lang}"))
            }
            gec_core::DetectorError::ServiceUnavailable(msg) => ApiError::Upstream(msg),
            gec_core::DetectorError::DetectionFailed(msg) => ApiError::Internal(msg),
        }
    }
}

impl From<attribution_engine::AttributionError> for ApiError {
    fn from(err: attribution_engine::AttributionError) -> Self {
        match err {
            attribution_engine::AttributionError::LoadFailed(msg) => ApiError::BadRequest(msg),
            attribution_engine::AttributionError::EvaluationFailed(msg) => ApiError::Internal(msg),
        }
    }
}

/// 构建路由
pub fn router(state: Arc<AppState>) -> Router {
    Router::new()
        .route("/gec/detect", axum::routing::post(detect::detect))
        // 分阶段进度条：检测进行中按 progress_id 轮询阶段事件（见 routes/detect_progress）
        .route(
            "/gec/detect/progress",
            axum::routing::get(detect_progress::progress),
        )
        // ── 多模态审校（MULTIMODAL.md §8）：上传载体可达数十 MB，单独放宽 body limit ──
        .nest(
            "/gec/media",
            Router::new()
                .route("/probes", axum::routing::post(media::probes))
                .route("/inspect", axum::routing::post(media::inspect))
                .route(
                    "/jobs",
                    axum::routing::post(media::create_job).get(media::jobs),
                )
                .route("/jobs/{id}", axum::routing::get(media::job))
                .route("/jobs/{id}/preview", axum::routing::get(media::preview))
                .route("/jobs/{id}/apply", axum::routing::post(media::apply))
                .route("/report", axum::routing::post(media::report))
                .route("/reports/{id}", axum::routing::get(media::report_file))
                .layer(axum::extract::DefaultBodyLimit::max(64 * 1024 * 1024)),
        )
        // ── 文档级审校作业（10 万字+：请求变作业，块级 checkpoint/断点续跑）──
        .nest(
            "/gec/doc-jobs",
            Router::new()
                .route(
                    "/",
                    axum::routing::post(doc_jobs::create).get(doc_jobs::list),
                )
                .route("/{id}", axum::routing::get(doc_jobs::get))
                .route("/{id}/results", axum::routing::get(doc_jobs::results))
                .route("/{id}/events", axum::routing::get(doc_jobs::events))
                .route("/{id}/cancel", axum::routing::post(doc_jobs::cancel))
                .route("/{id}/retry", axum::routing::post(doc_jobs::retry))
                .layer(axum::extract::DefaultBodyLimit::max(64 * 1024 * 1024)),
        )
        .route("/gec/eval/run", axum::routing::post(eval::run))
        .route(
            "/gec/eval/offline/export",
            axum::routing::post(eval::offline_export),
        )
        .nest(
            "/gec/eval/offline",
            Router::new()
                // base64 回传的批注版 .docx 走 JSON body，axum 默认 2MB 会 413
                .route("/ingest", axum::routing::post(eval::offline_ingest))
                .layer(axum::extract::DefaultBodyLimit::max(32 * 1024 * 1024)),
        )
        .route(
            "/gec/eval/offline/runs",
            axum::routing::get(eval::offline_runs),
        )
        .route(
            "/gec/eval/offline/package/{orun_id}",
            axum::routing::get(eval::offline_package),
        )
        .route("/gec/eval/job/{id}", axum::routing::get(eval::job))
        .route("/gec/eval/reports", axum::routing::get(eval::reports))
        .route("/gec/eval/compare", axum::routing::get(eval::compare))
        .route("/gec/eval/report/{id}", axum::routing::get(eval::report))
        .route("/gec/eval/layers", axum::routing::get(eval::layers))
        // ── 站点巡检（site-patrol 数据文件；登记/发起走写守卫，巡检本体由
        // 后台 spawn CLI 执行；视图只出元数据，不产正文）──
        .nest(
            "/patrol",
            Router::new()
                .route(
                    "/sites",
                    axum::routing::get(patrol::sites).post(patrol::add_site),
                )
                .route("/run", axum::routing::post(patrol::run))
                .route("/jobs", axum::routing::get(patrol::jobs_view))
                .route("/job/{id}", axum::routing::get(patrol::job))
                .route("/job/{id}/cancel", axum::routing::post(patrol::job_cancel))
                .route("/state", axum::routing::get(patrol::state))
                .route("/page-issues", axum::routing::get(patrol::page_issues))
                .route("/reports", axum::routing::get(patrol::reports))
                .route("/report", axum::routing::get(patrol::report)),
        )
        // 外部校对端点管理（EVAL_PROVIDERS.md 第二批；写面走 guard_settings_write，
        // 评审身份未入白名单 ⇒ 默认 403）
        .route("/gec/providers", axum::routing::get(providers::list))
        .route(
            "/gec/providers/endpoints",
            axum::routing::post(providers::upsert_endpoint),
        )
        .route(
            "/gec/providers/probe",
            axum::routing::post(providers::probe),
        )
        // provider 臂实调（第三批）：生产熔断/缓存门 + 离线 403 / 未上线 409 / 熔断 503
        .route("/gec/providers/call", axum::routing::post(providers::call))
        // 生产外部审校渠道（第五批，画布 provider-workflow）：设置读写 + 后台渐进合并执行
        .route(
            "/gec/providers/channel",
            axum::routing::get(provider_channel::get_settings)
                .put(provider_channel::put_settings)
                .post(provider_channel::run),
        )
        .route(
            "/gec/providers/endpoints/{id}/enabled",
            axum::routing::post(providers::set_enabled),
        )
        .route(
            "/gec/providers/endpoints/{id}",
            axum::routing::delete(providers::delete_endpoint),
        )
        .route("/gec/deps", axum::routing::get(deps::list))
        .route("/gec/deps/start", axum::routing::post(deps::start))
        .route("/gec/deps/recheck", axum::routing::post(deps::recheck))
        // §7 可观测性：两路告警 + 按天聚合看板（request_summary 账本）+ source 归因（反馈日志）
        .route(
            "/gec/observability/alerts",
            axum::routing::get(observability::alerts),
        )
        .route(
            "/gec/observability/summary",
            axum::routing::get(observability::summary),
        )
        .route(
            "/gec/observability/sources",
            axum::routing::get(observability::sources),
        )
        .route(
            "/gec/eval/contributions",
            axum::routing::post(optimization::contributions),
        )
        .route(
            "/gec/round/evaluate",
            axum::routing::post(optimization::evaluate),
        )
        .route("/gec/rounds", axum::routing::get(optimization::rounds))
        .route("/gec/round/{id}", axum::routing::get(optimization::round))
        .route(
            "/gec/round/{id}/confirm",
            axum::routing::post(optimization::confirm_round),
        )
        .route(
            "/gec/round/{id}/reject",
            axum::routing::post(optimization::reject_round),
        )
        .route(
            "/gec/round/{id}/execute",
            axum::routing::post(optimization::execute_round),
        )
        .route(
            "/gec/round/{id}/report",
            axum::routing::get(optimization::round_report),
        )
        .route("/gec/attribute", axum::routing::post(attribute::attribute))
        .route("/gec/analyze", axum::routing::post(analyze::analyze))
        .route(
            "/gec/recheck",
            axum::routing::post(recheck::recheck_sentence),
        )
        .route("/gec/explain", axum::routing::post(explain::explain))
        .route(
            "/gec/explain/stream",
            axum::routing::post(explain::explain_stream),
        )
        .route("/gec/tables", axum::routing::get(tables::list))
        .route(
            "/gec/tables/{lang}",
            axum::routing::get(tables::get).put(tables::update),
        )
        .route(
            "/gec/tables/{lang}/validate",
            axum::routing::post(tables::validate),
        )
        .route("/gec/tables/{lang}/try", axum::routing::post(tables::try_))
        .route(
            "/gec/tables/{lang}/versions",
            axum::routing::get(tables::versions),
        )
        .route(
            "/gec/tables/{lang}/rollback",
            axum::routing::post(tables::rollback),
        )
        .route(
            "/gec/knowledge/sources",
            axum::routing::get(knowledge::list_sources).put(knowledge::update_sources),
        )
        .route(
            "/gec/knowledge/points",
            axum::routing::get(knowledge::list_points),
        )
        .route(
            "/gec/knowledge/points/{lang}",
            axum::routing::put(knowledge::update_points),
        )
        .route(
            "/gec/knowledge/ingest",
            axum::routing::get(knowledge_ingest::list_ingests).post(knowledge_ingest::start_ingest),
        )
        .route(
            "/gec/knowledge/ingest/{source_id}",
            axum::routing::get(knowledge_ingest::get_ingest),
        )
        .route(
            "/gec/knowledge/ingest/{source_id}/plan",
            axum::routing::get(knowledge_ingest::get_ingest_plan),
        )
        .route(
            "/gec/knowledge/ingest/{source_id}/drafts",
            axum::routing::get(knowledge_ingest::get_ingest_drafts),
        )
        .route(
            "/gec/knowledge/ingest/{source_id}/publish",
            axum::routing::post(knowledge_ingest::publish_ingest),
        )
        .route(
            "/gec/knowledge/ingest/{source_id}/discard",
            axum::routing::post(knowledge_ingest::discard_ingest),
        )
        .route(
            "/gec/knowledge/ingest/{source_id}/derive-rules",
            axum::routing::post(knowledge_ingest::derive_rules),
        )
        .route(
            "/gec/knowledge/ingest/{source_id}/rules-plan",
            axum::routing::get(knowledge_ingest::get_ingest_rules_plan),
        )
        .route(
            "/gec/knowledge/dataset/{source_id}",
            axum::routing::get(knowledge_dataset::summary),
        )
        .route(
            "/gec/knowledge/dataset/{source_id}/export",
            axum::routing::post(knowledge_dataset::export),
        )
        // 资源包导入请求体 = zip 压缩包 / 完整资源包 JSON（含 aux 决策数据），
        // 书本上传文件（epub/docx/pdf）同量级，均远超 axum 默认 2MB 上限。
        // Router::layer 只作用于「此前已注册」的全部路由，直接挂在主链上会把
        // 放宽泄漏给所有接口 → 大请求体路由单独装进子 Router 放宽（64MB）后
        // merge，其余路由维持默认上限
        .merge(
            Router::new()
                .route(
                    "/gec/knowledge/dataset/import",
                    axum::routing::post(knowledge_dataset::import),
                )
                .route(
                    "/gec/knowledge/parse-preview",
                    axum::routing::post(knowledge_ingest::parse_preview),
                )
                .route(
                    "/gec/knowledge/ingest/upload",
                    axum::routing::post(knowledge_ingest::upload_ingest),
                )
                .layer(axum::extract::DefaultBodyLimit::max(64 * 1024 * 1024)),
        )
        .route(
            "/gec/knowledge/dataset/{source_id}/clean",
            axum::routing::post(knowledge_dataset::clean),
        )
        .route("/gec/rules", axum::routing::get(rules::list_rules))
        .route(
            "/gec/rules/{lang}/toggles",
            axum::routing::put(rules::put_toggles),
        )
        .route(
            "/gec/rules/{id}/examples",
            axum::routing::get(rules::list_examples),
        )
        .route("/gec/languages", axum::routing::get(languages::list))
        .route(
            "/gec/rules/{id}/toggle",
            axum::routing::put(rules::toggle_rule),
        )
        .route(
            "/gec/{lang}/detect",
            axum::routing::post(detect::detect_lang),
        )
        .route(
            "/gec/custom-words",
            axum::routing::get(custom_words::list_words).post(custom_words::add_word),
        )
        .route(
            "/gec/custom-words/{id}",
            axum::routing::delete(custom_words::remove_word),
        )
        .route(
            "/gec/llm-feedback",
            axum::routing::post(llm_feedback::llm_feedback),
        )
        .route("/gec/feedback", axum::routing::post(feedback::feedback))
        .route("/gec/agent/run", axum::routing::post(agent::agent_run))
        .route(
            "/gec/agent/confirm",
            axum::routing::post(agent::agent_confirm),
        )
        .route(
            "/gec/feedback/action",
            axum::routing::post(feedback::feedback_action),
        )
        .route(
            "/gec/feedback/reflect-llm",
            axum::routing::post(feedback::reflect_llm),
        )
        .route(
            "/gec/feedback/history",
            axum::routing::get(feedback::feedback_history),
        )
        .route("/gec/dual-judge", axum::routing::get(dual_judge::recent))
        .route(
            "/gec/sessions",
            axum::routing::post(session::create).delete(session::remove_all),
        )
        .route(
            "/gec/sessions/{id}",
            axum::routing::get(session::get).delete(session::remove),
        )
        .route(
            "/gec/sessions/{id}/record",
            axum::routing::post(session::record),
        )
        .route(
            "/gec/sessions/{id}/profile",
            axum::routing::put(session::update_profile),
        )
        .route(
            "/gec/sessions/{id}/mistakes",
            axum::routing::get(session::mistakes),
        )
        .route(
            "/gec/sessions/{id}/review",
            axum::routing::get(session::review_queue),
        )
        .route(
            "/gec/sessions/{id}/mistakes/{mid}/review",
            axum::routing::post(session::review_mistake),
        )
        .route(
            "/gec/sessions/{id}/mistakes/{mid}/review/undo",
            axum::routing::post(session::undo_review_mistake),
        )
        .route(
            "/gec/sessions/{id}/analysis",
            axum::routing::get(session::analysis),
        )
        .route(
            "/gec/mistakes",
            axum::routing::get(session::global_mistakes),
        )
        .route(
            "/gec/mistakes/{gid}/review",
            axum::routing::post(session::review_global_mistake),
        )
        .route(
            "/gec/mistakes/{gid}/review/undo",
            axum::routing::post(session::undo_global_review),
        )
        .route("/gec/stats", axum::routing::get(session::learning_stats))
        .route(
            "/gec/review",
            axum::routing::get(session::global_review_queue),
        )
        .route(
            "/gec/analysis",
            axum::routing::get(session::global_analysis),
        )
        .route(
            "/gec/sessions/{id}/archive",
            axum::routing::put(session::archive),
        )
        .route(
            "/gec/sessions/{id}/restore",
            axum::routing::put(session::restore),
        )
        .route(
            "/gec/history",
            axum::routing::get(history::list).delete(history::clear),
        )
        .route("/gec/cache/clear", axum::routing::post(detect::clear_cache))
        .route(
            "/gec/history/{id}",
            axum::routing::get(history::get).delete(history::remove),
        )
        .route(
            "/gec/settings",
            axum::routing::get(settings::get).put(settings::put),
        )
        .route("/gec/settings/test", axum::routing::post(settings::test))
        .route("/gec/ops/unlock", axum::routing::post(settings::ops_unlock))
        .route(
            "/gec/learned-knowledge",
            axum::routing::get(learned_knowledge::list).post(learned_knowledge::add),
        )
        .route(
            "/gec/learned-knowledge/{id}",
            axum::routing::delete(learned_knowledge::remove),
        )
        .route(
            "/gec/knowledge/recall-test",
            axum::routing::post(learned_knowledge::recall_test),
        )
        .route("/gec/l3/collect", axum::routing::post(l3::collect))
        .route("/gec/l3/status", axum::routing::get(l3::status))
        .route("/gec/l3/retrain", axum::routing::post(l3::retrain))
        .route(
            "/gec/reflect/run",
            axum::routing::post(reflection_center::run),
        )
        .route(
            "/gec/reflect/reports",
            axum::routing::get(reflection_center::reports),
        )
        .route(
            "/gec/reflect/report/{id}",
            axum::routing::get(reflection_center::report),
        )
        .route(
            "/gec/reflect/suggestions",
            axum::routing::get(reflection_center::suggestions),
        )
        .route(
            "/gec/reflect/suggestion/{id}",
            axum::routing::put(reflection_center::update_suggestion),
        )
        .route(
            "/gec/train/pool",
            axum::routing::post(training_center::build_pool),
        )
        .route(
            "/gec/train/llm-data",
            axum::routing::post(training_center::build_llm_data),
        )
        .route(
            "/gec/train/l3/retrain",
            axum::routing::post(training_center::retrain_l3),
        )
        .route(
            "/gec/train/lexicon/apply",
            axum::routing::post(training_center::apply_lexicon),
        )
        .route(
            "/gec/train/suggestion/{id}/run",
            axum::routing::post(training_center::run_suggestion),
        )
        .route("/gec/train/jobs", axum::routing::get(training_center::jobs))
        .route(
            "/gec/train/job/{id}",
            axum::routing::get(training_center::job),
        )
        .with_state(state)
}
