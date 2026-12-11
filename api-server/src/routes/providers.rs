//! 外部校对端点管理 API（EVAL_PROVIDERS.md 第二批；画布 N01–N04）。
//!
//! - `GET  /gec/providers` — 身份列表 + 端点列表（密钥脱敏为 has_key；熔断态实时）
//! - `POST /gec/providers/endpoints` — upsert 端点（配置变更 ⇒ E6 门与上线态失效）
//! - `POST /gec/providers/probe` — 样例句实调（N03：映射率预览 + can_go_live；
//!   离线模式 403；探测不读写缓存、不进生产熔断）
//! - `POST /gec/providers/call` — provider 臂实调（第三批：离线 403、端点不存在 404、
//!   未上线 409；熔断打开 503（E3 跳闸语义：测评侧记缺口继续）；实调失败 502）
//! - `POST /gec/providers/endpoints/{id}/enabled` — 上下线（未过 E6 门拒绝上线）
//! - `DELETE /gec/providers/endpoints/{id}` — 删除（评测报告引用检查 → 409）
//!
//! 写面全部走 `guard_settings_write`；评审身份在 `review_denied` 默认 403
//! （未进白名单——端点管理属产品运营面）。

use std::collections::BTreeMap;
use std::sync::Arc;

use axum::Json;
use axum::extract::{Extension, Path, State};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::auth::{AuthContext, GatewayConfig};
use crate::routes::ApiError;
use crate::routes::settings::guard_settings_write;
use crate::state::AppState;
use gec_providers::{
    BreakerConfig, CompatLayer, ExternalIssue, ProbeReport, ProofreadScope, ProviderEndpoint,
    ProviderError, endpoint_fingerprint,
};

/// 身份视图（N01 分组 + N02 表单数据源；type_map 可调故直出）
#[derive(Serialize)]
pub struct IdentityView {
    pub id: String,
    pub name: String,
    pub kind: &'static str,
    pub type_map: BTreeMap<String, String>,
    pub default_base_url: String,
    pub timeout_secs: u64,
}

/// 端点视图（密钥永不下发；has_key 供 UI 显示「已配置」）
#[derive(Serialize)]
pub struct EndpointView {
    pub id: String,
    pub identity: String,
    pub base_url: String,
    pub has_key: bool,
    /// 应用 id（蜜度等 OAuth2 厂商；非密，可直出）
    pub app_id: String,
    pub compat: Option<CompatLayer>,
    pub request_text_field: String,
    pub request_scope_field: String,
    pub scope: ProofreadScope,
    pub timeout_secs: u64,
    pub breaker: BreakerConfig,
    pub enabled: bool,
    pub gate_passed: bool,
    /// 熔断器实时态：closed / open / half-open
    pub breaker_state: String,
    /// 评测臂名（多实例形）
    pub arm_name: String,
    /// 配置指纹（12 位 hex，`endpoint_fingerprint`；eval_server 算 provider 臂缓存键的唯一来源）
    pub fingerprint: String,
}

#[derive(Serialize)]
pub struct ProvidersView {
    pub identities: Vec<IdentityView>,
    pub endpoints: Vec<EndpointView>,
}

/// GET /gec/providers
pub async fn list(
    State(state): State<Arc<AppState>>,
    Extension(ctx): Extension<AuthContext>,
    Extension(cfg): Extension<Arc<GatewayConfig>>,
) -> Result<Json<ProvidersView>, ApiError> {
    guard_settings_write(&ctx, &cfg)?;
    let s = state.settings.read().unwrap();
    let runtimes = state.providers.list();
    let endpoints = s
        .providers
        .endpoints
        .iter()
        .map(|ep| {
            let breaker_state = runtimes
                .iter()
                .find(|r| r.endpoint.id == ep.id)
                .map(|r| r.breaker().state_name().to_string())
                .unwrap_or_else(|| "closed".into());
            EndpointView {
                id: ep.id.clone(),
                identity: ep.identity.clone(),
                base_url: ep.base_url.clone(),
                has_key: !ep.api_key.is_empty(),
                app_id: ep.app_id.clone(),
                compat: ep.compat.clone(),
                request_text_field: ep.request_text_field.clone(),
                request_scope_field: ep.request_scope_field.clone(),
                scope: ep.scope.clone(),
                timeout_secs: ep.timeout_secs,
                breaker: ep.breaker.clone(),
                enabled: ep.enabled,
                gate_passed: ep.gate_passed,
                breaker_state,
                arm_name: ep.arm_name(),
                fingerprint: endpoint_fingerprint(ep),
            }
        })
        .collect();
    let identities = s
        .providers
        .identities
        .iter()
        .map(|i| IdentityView {
            id: i.id.clone(),
            name: i.name.clone(),
            kind: kind_str(i.kind),
            type_map: i.type_map.clone(),
            default_base_url: i.default_base_url.clone(),
            timeout_secs: i.timeout_secs,
        })
        .collect();
    Ok(Json(ProvidersView {
        identities,
        endpoints,
    }))
}

/// upsert 请求 = N02 整表单提交。`api_key` 省略 = 保留旧值（编辑不重输密钥）；
/// 其余字段省略 = 走默认（新）或保留旧值（改，见 merge 注释）。
#[derive(Deserialize)]
pub struct UpsertEndpointRequest {
    /// 实例短名；省略 = 新建自动起名
    #[serde(default)]
    pub id: Option<String>,
    pub identity: String,
    pub base_url: String,
    #[serde(default)]
    pub api_key: Option<String>,
    /// 应用 id（蜜度需；省略 = 保留旧值）
    #[serde(default)]
    pub app_id: Option<String>,
    #[serde(default)]
    pub compat: Option<CompatLayer>,
    #[serde(default)]
    pub request_text_field: Option<String>,
    #[serde(default)]
    pub request_scope_field: Option<String>,
    #[serde(default)]
    pub scope: Option<ProofreadScope>,
    #[serde(default)]
    pub timeout_secs: Option<u64>,
    #[serde(default)]
    pub breaker: Option<BreakerConfig>,
}

fn validate_base_url(url: &str) -> Result<(), ApiError> {
    let u = url.trim();
    if u.is_empty() || !(u.starts_with("http://") || u.starts_with("https://")) {
        return Err(ApiError::BadRequest(
            "base_url 必须是 http(s):// 开头的完整请求 URL".into(),
        ));
    }
    Ok(())
}

fn kind_str(k: gec_providers::ProviderKind) -> &'static str {
    match k {
        gec_providers::ProviderKind::Midu => "midu",
        gec_providers::ProviderKind::Fangzheng => "fangzheng",
        gec_providers::ProviderKind::CustomRest => "custom_rest",
    }
}

/// 表单合入既有实例（api_key 省略保留旧值；其余字段省略用默认）。
fn merge_endpoint(old: Option<&ProviderEndpoint>, req: &UpsertEndpointRequest) -> ProviderEndpoint {
    ProviderEndpoint {
        id: req.id.clone().unwrap_or_default(),
        identity: req.identity.clone(),
        base_url: req.base_url.trim().to_string(),
        api_key: match &req.api_key {
            Some(k) => k.clone(),
            None => old.map(|e| e.api_key.clone()).unwrap_or_default(),
        },
        app_id: match &req.app_id {
            Some(v) => v.trim().to_string(),
            None => old.map(|e| e.app_id.clone()).unwrap_or_default(),
        },
        compat: req
            .compat
            .clone()
            .or_else(|| old.and_then(|e| e.compat.clone())),
        request_text_field: req
            .request_text_field
            .clone()
            .filter(|v| !v.trim().is_empty())
            .or_else(|| old.map(|e| e.request_text_field.clone()))
            .unwrap_or_else(|| "text".into()),
        request_scope_field: req
            .request_scope_field
            .clone()
            .filter(|v| !v.trim().is_empty())
            .or_else(|| old.map(|e| e.request_scope_field.clone()))
            .unwrap_or_default(),
        scope: req
            .scope
            .clone()
            .or_else(|| old.map(|e| e.scope.clone()))
            .unwrap_or_default(),
        timeout_secs: req
            .timeout_secs
            .or_else(|| old.map(|e| e.timeout_secs))
            .unwrap_or(30)
            .max(1),
        breaker: req
            .breaker
            .clone()
            .or_else(|| old.map(|e| e.breaker.clone()))
            .unwrap_or_default(),
        // 整表单提交语义：配置由探测重验——上下线态与 E6 门不沿用旧实例
        enabled: false,
        gate_passed: false,
    }
}

/// POST /gec/providers/endpoints — upsert（任何配置变化 ⇒ gate 失效且下线）
pub async fn upsert_endpoint(
    State(state): State<Arc<AppState>>,
    Extension(ctx): Extension<AuthContext>,
    Extension(cfg): Extension<Arc<GatewayConfig>>,
    Json(req): Json<UpsertEndpointRequest>,
) -> Result<Json<EndpointView>, ApiError> {
    guard_settings_write(&ctx, &cfg)?;
    validate_base_url(&req.base_url)?;
    let mut next = state.settings.read().unwrap().clone();
    let identity = next
        .providers
        .identity(&req.identity)
        .cloned()
        .ok_or_else(|| {
            ApiError::BadRequest(format!(
                "未知身份 {:?}（N01 先选已有或新建身份）",
                req.identity
            ))
        })?;
    let id = match req.id.as_deref().filter(|s| !s.trim().is_empty()) {
        Some(id) => id.trim().to_string(),
        None => format!(
            "{}-{}",
            req.identity,
            &uuid::Uuid::new_v4().simple().to_string()[..8]
        ),
    };
    let old = next.providers.endpoint(&id).cloned();
    // 同 id 换身份 = 另一实例，不得静默顶替
    if let Some(old) = old.as_ref().filter(|e| e.identity != req.identity) {
        return Err(ApiError::Conflict(format!(
            "实例 id {id} 已被身份 {} 占用，请换短名",
            old.identity
        )));
    }
    let mut ep = merge_endpoint(old.as_ref(), &req);
    ep.id.clone_from(&id);
    // custom_rest 身份必须显式带兼容层（否则响应结构无从解析）
    if identity.kind == gec_providers::ProviderKind::CustomRest && ep.compat.is_none() {
        return Err(ApiError::BadRequest(
            "自定义 REST 身份需显式配置兼容层（issues_path/字段映射）".into(),
        ));
    }
    // 旧实例的「上线且已过门」状态只有配置逐字节等价才值得保留——
    // 整表单里密钥也可能被省略保留，故按指纹判等
    if let Some(existing) = old.as_ref().filter(|e| e.enabled && e.gate_passed)
        && endpoint_fingerprint(existing) == endpoint_fingerprint(&ep)
    {
        ep.enabled = true;
        ep.gate_passed = true;
    }
    if let Some(existing) = next.providers.endpoints.iter_mut().find(|e| e.id == id) {
        existing.clone_from(&ep);
    } else {
        next.providers.endpoints.push(ep.clone());
    }
    state.apply_settings(next);
    let arm_name = ep.arm_name();
    let fingerprint = endpoint_fingerprint(&ep);
    Ok(Json(EndpointView {
        id: ep.id,
        identity: ep.identity,
        base_url: ep.base_url,
        has_key: !ep.api_key.is_empty(),
        app_id: ep.app_id,
        compat: ep.compat,
        request_text_field: ep.request_text_field,
        request_scope_field: ep.request_scope_field,
        scope: ep.scope,
        timeout_secs: ep.timeout_secs,
        breaker: ep.breaker,
        enabled: ep.enabled,
        gate_passed: ep.gate_passed,
        breaker_state: "closed".into(),
        arm_name,
        fingerprint,
    }))
}

/// POST /gec/providers/probe — 样例句实调（N03）
#[derive(Deserialize)]
pub struct ProbeRequest {
    /// 已保存端点 id（与 draft 二选一；两者都空 = 400）
    #[serde(default)]
    pub endpoint_id: Option<String>,
    /// 未保存草稿（N02 表单「先探后存」；不落盘、不写 gate）
    #[serde(default)]
    pub draft: Option<UpsertEndpointRequest>,
    pub sample_text: String,
}

#[derive(Serialize)]
pub struct ProbeResponse {
    #[serde(flatten)]
    pub report: ProbeReport,
    /// 探测通过并已把 gate_passed 持久化到该端点
    pub gate_passed_persisted: bool,
    pub endpoint_id: Option<String>,
}

pub async fn probe(
    State(state): State<Arc<AppState>>,
    Extension(ctx): Extension<AuthContext>,
    Extension(cfg): Extension<Arc<GatewayConfig>>,
    Json(req): Json<ProbeRequest>,
) -> Result<Json<ProbeResponse>, ApiError> {
    guard_settings_write(&ctx, &cfg)?;
    if req.sample_text.trim().is_empty() {
        return Err(ApiError::BadRequest("样例句不能为空".into()));
    }
    let offline = state.settings.read().unwrap().offline_mode;
    if offline {
        return Err(ApiError::Forbidden(
            "离线模式（GEC_OFFLINE）已拦截外部端点探测；先关闭离线模式".into(),
        ));
    }
    let (report, endpoint_id, persisted) = match (&req.endpoint_id, &req.draft) {
        (Some(id), None) => {
            let rt = state
                .providers
                .get(id.trim())
                .ok_or_else(|| ApiError::NotFound(format!("端点 {id} 不存在")))?;
            let rep = rt.probe(false, &req.sample_text).await;
            let persisted = rep.ok && rep.can_go_live;
            if persisted {
                let mut next = state.settings.read().unwrap().clone();
                if let Some(ep) = next
                    .providers
                    .endpoints
                    .iter_mut()
                    .find(|e| e.id == rt.endpoint.id)
                {
                    ep.gate_passed = true;
                }
                state.apply_settings(next);
            }
            (rep, Some(rt.endpoint.id.clone()), persisted)
        }
        (None, Some(draft)) => {
            validate_base_url(&draft.base_url)?;
            let identity = {
                let s = state.settings.read().unwrap();
                s.providers
                    .identity(&draft.identity)
                    .cloned()
                    .ok_or_else(|| {
                        ApiError::BadRequest(format!(
                            "未知身份 {:?}（N02 先选已有身份）",
                            draft.identity
                        ))
                    })?
            };
            let ep = merge_endpoint(None, draft);
            let rt = gec_providers::EndpointRuntime::new(ep, identity);
            (rt.probe(false, &req.sample_text).await, None, false)
        }
        _ => {
            return Err(ApiError::BadRequest(
                "endpoint_id 与 draft 必须二选一".into(),
            ));
        }
    };
    Ok(Json(ProbeResponse {
        report,
        gate_passed_persisted: persisted,
        endpoint_id,
    }))
}

/// POST /gec/providers/endpoints/{id}/enabled — 上下线
#[derive(Deserialize)]
pub struct SetEnabledRequest {
    pub enabled: bool,
}

pub async fn set_enabled(
    State(state): State<Arc<AppState>>,
    Extension(ctx): Extension<AuthContext>,
    Extension(cfg): Extension<Arc<GatewayConfig>>,
    Path(id): Path<String>,
    Json(req): Json<SetEnabledRequest>,
) -> Result<Json<EndpointView>, ApiError> {
    guard_settings_write(&ctx, &cfg)?;
    let mut next = state.settings.read().unwrap().clone();
    let ep = next
        .providers
        .endpoints
        .iter_mut()
        .find(|e| e.id == id)
        .ok_or_else(|| ApiError::NotFound(format!("端点 {id} 不存在")))?;
    if req.enabled && !ep.gate_passed {
        return Err(ApiError::Conflict(
            "E6 门未通过，不可上线：先用样例句实调探测（鉴权/超时/未映射类型都会拒）".into(),
        ));
    }
    ep.enabled = req.enabled;
    let view = EndpointView {
        id: ep.id.clone(),
        identity: ep.identity.clone(),
        base_url: ep.base_url.clone(),
        has_key: !ep.api_key.is_empty(),
        app_id: ep.app_id.clone(),
        compat: ep.compat.clone(),
        request_text_field: ep.request_text_field.clone(),
        request_scope_field: ep.request_scope_field.clone(),
        scope: ep.scope.clone(),
        timeout_secs: ep.timeout_secs,
        breaker: ep.breaker.clone(),
        enabled: ep.enabled,
        gate_passed: ep.gate_passed,
        breaker_state: state
            .providers
            .get(&id)
            .map(|r| r.breaker().state_name().to_string())
            .unwrap_or_else(|| "closed".into()),
        arm_name: ep.arm_name(),
        fingerprint: endpoint_fingerprint(ep),
    };
    state.apply_settings(next);
    Ok(Json(view))
}

/// POST /gec/providers/call — provider 臂实调（第三批：eval_server 的 provider 臂走这条生产路径）。
///
/// 与探测不同：实调进生产熔断与缓存门（`EndpointRuntime::proofread` 内部），
/// 离线模式与「未上线（E6 门/下线状态）」都在本入口硬拦。
/// 响应双轨：`errors` 是转换后的 [`shared_model::Error`]（span 字节坐标直通），
/// `issues` 是 [`ExternalIssue`] 原样封存（保留原始类型码等证据）。
#[derive(Deserialize)]
pub struct CallRequest {
    pub endpoint_id: String,
    pub text: String,
    #[serde(default)]
    pub lang: Option<String>,
}

#[derive(Serialize)]
pub struct CallResponse {
    pub errors: Vec<shared_model::Error>,
    pub issues: Vec<ExternalIssue>,
    pub identity: String,
    pub endpoint_id: String,
    pub fingerprint: String,
    pub arm_name: String,
    pub latency_ms: u64,
}

/// [`ExternalIssue`] → [`shared_model::Error`]：span 同为**字节**偏移，坐标系一致直通。
pub fn external_issue_to_error(
    issue: &ExternalIssue,
    lang: &str,
    source: &str,
) -> shared_model::Error {
    shared_model::Error {
        lang: lang.to_string(),
        error_type: issue.error_type.clone().unwrap_or_else(|| "other".into()),
        confidence: 1.0,
        span: issue.span,
        original: issue.src.clone(),
        correction: Some(issue.reference.clone()),
        message: format!("外部审校命中（原始类型码 {}）", issue.type_code),
        category: None,
        rule_id: None,
        suggestions: Vec::new(),
        issue_type: None,
        source: Some(source.to_string()),
        also_found_by: Vec::new(),
    }
}

pub async fn call(
    State(state): State<Arc<AppState>>,
    Extension(ctx): Extension<AuthContext>,
    Extension(cfg): Extension<Arc<GatewayConfig>>,
    Json(req): Json<CallRequest>,
) -> Result<Json<CallResponse>, ApiError> {
    guard_settings_write(&ctx, &cfg)?;
    if req.text.trim().is_empty() {
        return Err(ApiError::BadRequest("待校文本不能为空".into()));
    }
    if state.settings.read().unwrap().offline_mode {
        return Err(ApiError::Forbidden(
            "离线模式（GEC_OFFLINE）已拦截外部端点调用；先关闭离线模式".into(),
        ));
    }
    let id = req.endpoint_id.trim();
    let ep = state
        .settings
        .read()
        .unwrap()
        .providers
        .endpoint(id)
        .cloned()
        .ok_or_else(|| ApiError::NotFound(format!("端点 {id} 不存在")))?;
    if !ep.enabled {
        return Err(ApiError::Conflict(
            "端点未上线（E6 门/下线状态），不可实调".into(),
        ));
    }
    let rt = state
        .providers
        .get(id)
        .ok_or_else(|| ApiError::NotFound(format!("端点 {id} 未接线（其引用身份缺失？）")))?;
    let source = format!("provider:{}", ep.identity);
    let started = std::time::Instant::now();
    match rt.proofread(false, &req.text).await {
        Ok(issues) => {
            let lang = req.lang.unwrap_or_else(|| "zh".into());
            let errors = issues
                .iter()
                .map(|i| external_issue_to_error(i, &lang, &source))
                .collect();
            let fingerprint = endpoint_fingerprint(&ep);
            let arm_name = ep.arm_name();
            Ok(Json(CallResponse {
                errors,
                issues,
                identity: ep.identity,
                endpoint_id: ep.id,
                fingerprint,
                arm_name,
                latency_ms: started.elapsed().as_millis() as u64,
            }))
        }
        Err(ProviderError::BreakerOpen) => Err(ApiError::ServiceUnavailable(format!(
            "{source} 熔断器打开（连续失败冷却中）：E3 跳闸语义，测评侧记缺口继续"
        ))),
        // BlockedOffline 在实调内部不可达（离线已在入口拦截），落入 502 亦语义无碍
        Err(e) => Err(ApiError::Upstream(format!("{source} 实调失败：{e}"))),
    }
}

/// 评测报告引用检查：扫报告档案里恰好等于该端点臂名（短形/长形）的 config.arm。
fn referenced_reports(ep: &ProviderEndpoint) -> Vec<String> {
    let Some(dir) = super::eval::reports_dir() else {
        return Vec::new();
    };
    let short = format!("provider:{}", ep.identity);
    let full = ep.arm_name();
    let mut hits = Vec::new();
    let Ok(entries) = std::fs::read_dir(&dir) else {
        return Vec::new();
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.extension().and_then(|e| e.to_str()) != Some("json") {
            continue;
        }
        let Ok(text) = std::fs::read_to_string(&path) else {
            continue;
        };
        let Ok(v) = serde_json::from_str::<Value>(&text) else {
            continue;
        };
        // 真实报告 JSON 把臂写在**顶层** "arm"；旧形才嵌在 config.arm——两处都查，顶层优先
        let arm = v.get("arm").and_then(|a| a.as_str()).or_else(|| {
            v.get("config")
                .and_then(|c| c.get("arm"))
                .and_then(|a| a.as_str())
        });
        if matches!(arm, Some(a) if a == short || a == full) {
            hits.push(
                path.file_stem()
                    .map(|s| s.to_string_lossy().into_owned())
                    .unwrap_or_default(),
            );
        }
    }
    hits
}

/// DELETE /gec/providers/endpoints/{id} — 删除（评测报告引用即拦）
pub async fn delete_endpoint(
    State(state): State<Arc<AppState>>,
    Extension(ctx): Extension<AuthContext>,
    Extension(cfg): Extension<Arc<GatewayConfig>>,
    Path(id): Path<String>,
) -> Result<Json<serde_json::Value>, ApiError> {
    guard_settings_write(&ctx, &cfg)?;
    let mut next = state.settings.read().unwrap().clone();
    let Some(ep) = next.providers.endpoint(&id).cloned() else {
        return Err(ApiError::NotFound(format!("端点 {id} 不存在")));
    };
    let hits = referenced_reports(&ep);
    if !hits.is_empty() {
        return Err(ApiError::Conflict(format!(
            "臂 provider 仍被 {} 份评测报告引用（{}），先清理报告或在评测里解除引用",
            hits.len(),
            hits.join("、")
        )));
    }
    next.providers.endpoints.retain(|e| e.id != id);
    state.apply_settings(next);
    Ok(Json(serde_json::json!({ "deleted": id })))
}

#[cfg(test)]
mod tests {
    use super::external_issue_to_error;
    use gec_providers::ExternalIssue;

    #[test]
    fn external_issue_to_error_maps_fields() {
        let issue = ExternalIssue {
            span: [6, 12],
            src: "以经".into(),
            reference: "已经".into(),
            type_code: "101".into(),
            error_type: Some("spelling".into()),
        };
        let err = external_issue_to_error(&issue, "zh", "provider:custom");
        assert_eq!(err.lang, "zh");
        assert_eq!(err.error_type, "spelling");
        assert_eq!(err.confidence, 1.0);
        assert_eq!(err.span, [6, 12], "span 字节坐标直通");
        assert_eq!(err.original, "以经");
        assert_eq!(err.correction.as_deref(), Some("已经"));
        assert!(err.message.contains("101"), "{}", err.message);
        assert_eq!(err.source.as_deref(), Some("provider:custom"));
        assert!(err.suggestions.is_empty() && err.also_found_by.is_empty());
        assert!(err.category.is_none() && err.rule_id.is_none() && err.issue_type.is_none());

        // 未映射类型回落 "other"；lang 由调用方注入
        let mut open = issue.clone();
        open.error_type = None;
        let err = external_issue_to_error(&open, "en", "provider:x");
        assert_eq!(err.error_type, "other");
        assert_eq!(err.lang, "en");
    }
}
