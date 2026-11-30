//! 生产「外部审校渠道」（第五批，画布 provider-workflow C01–C03 / R01–R02 / E1–E7）。
//!
//! 语义契约（与画布 notes 一致）：
//! - **本地级联保持现状与第一优先**：本入口在 `/gec/detect` 出结果之后由前端
//!   后台发起，携带本地结果做服务端融合；首屏时延零变化。
//! - **重叠处本地优先显示**：外部命中与本地命中 span 重叠 → 本地行保留、外部
//!   来源记入 `also_found_by`（共识徽章）；云端独报永远不进自动替换（前端按
//!   `provider:` 前缀排除），UI 走「外部建议」徽标。
//! - **失败只降级不阻塞**：离线=403（E3）；端点未上线=409（E1）；熔断跳闸=
//!   已回句照常合并 + 剩余句缺口标注（E2，对齐测评 E3「继续+标注」）；单句
//!   失败=该句缺口继续；护栏触顶=显式截断（E4）。任何一条都不改变本地结论。
//! - **兜底位（C03）**：本批 ③-T / ③ LLM 照常在前台跑（学习供给天然 100%），
//!   渠道对灰区句是「平级补充 + 共识」；`provider_first` 的「跳过前台 LLM」
//!   引擎门控属后续批，`llm_sample_pct` 本批仅存储展示。
//! - 渠道形态：`parallel` 全文外呼；`fallback` 仅灰区句（前端回传 ③-T 的
//!   gray_spans；灰区在结果层的归因仍记 layers.llm，本入口不改）；`both` 全文。
//!
//! 缓存/熔断与端点管理同一本账（`EndpointRuntime` 内部门）：句级缓存键 =
//! 句文本 + scope 指纹，测评跑过的句子生产零成本；日预算是进程内日账
//! （[`BudgetLedger`]），与熔断器同为运行态，跨重启归零。

use std::collections::HashSet;
use std::sync::Arc;
use std::time::Instant;

use axum::extract::{Extension, Json, State};
use serde::{Deserialize, Serialize};

use crate::auth::{AuthContext, GatewayConfig};
use crate::routes::ApiError;
use crate::routes::providers::external_issue_to_error;
use crate::routes::settings::guard_settings_write;
use crate::state::AppState;

/// 每日外呼日账（E4 预算；跨天自动归零）。
#[derive(Debug, Default)]
pub struct BudgetLedger {
    /// 当前记账日（Unix 日序号）
    day: u64,
    /// 当日已外呼句次
    used: u64,
}

impl BudgetLedger {
    fn today() -> u64 {
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs() / 86_400)
            .unwrap_or(0)
    }

    fn roll(&mut self) {
        let day = Self::today();
        if self.day != day {
            self.day = day;
            self.used = 0;
        }
    }

    /// 当日剩余预算（budget=0 视为不限）
    pub fn remaining(&mut self, budget: u32) -> u64 {
        self.roll();
        if budget == 0 {
            return u64::MAX;
        }
        (budget as u64).saturating_sub(self.used)
    }

    pub fn spend(&mut self, n: u64) {
        self.roll();
        self.used = self.used.saturating_add(n);
    }
}

fn spans_overlap(a: [usize; 2], b: [usize; 2]) -> bool {
    a[0] < b[1] && b[0] < a[1]
}

/// POST /gec/providers/channel — 渠道一趟执行（前端在 detect 成功后后台发起）。
#[derive(Deserialize)]
pub struct ChannelRequest {
    pub lang: String,
    pub text: String,
    /// 本地级联结果（`/gec/detect` 的 errors 原样回传，服务端在其上做融合）
    pub local_errors: Vec<shared_model::Error>,
    /// ③-T 灰区句字节 span（有则 `fallback` 形态只外呼这些句；缺省 = 无灰区）
    #[serde(default)]
    pub gray_spans: Vec<[usize; 2]>,
}

#[derive(Serialize)]
pub struct EndpointUsed {
    pub identity: String,
    pub endpoint_id: String,
    pub fingerprint: String,
    pub arm_name: String,
}

#[derive(Serialize)]
pub struct GapRow {
    pub span: [usize; 2],
    pub reason: String,
}

#[derive(Serialize)]
pub struct ChannelResponse {
    /// 融合后的完整结果（本地 ∪ 外部独报；共识已落 also_found_by），按 span 排序
    pub merged: Vec<shared_model::Error>,
    /// 外部独报条数（前端「外部建议」徽标；不进自动替换）
    pub provider_only: usize,
    /// 本地 ∩ 外部 共识命中数
    pub consensus: usize,
    /// 缺口句（熔断 / 失败 / 截断），「继续+标注」不静默
    pub gaps: Vec<GapRow>,
    /// 因成本护栏截断的句数（E4）
    pub truncated: usize,
    /// 是否有端点熔断跳闸（E2 横幅）
    pub breaker_open: bool,
    /// 实际发起外呼的句次（缓存命中也计——与测评账同口径）
    pub sent: usize,
    pub endpoints: Vec<EndpointUsed>,
    pub latency_ms: u64,
    /// 兜底位模式（C03；前端横幅与「外部建议·兜底位」徽标文案用）
    pub fallback_mode: String,
    /// 透明化说明（跳过的实例点名、无灰区、双跑/采样条款等）
    pub notes: Vec<String>,
}

pub async fn run(
    State(state): State<Arc<AppState>>,
    Json(req): Json<ChannelRequest>,
) -> Result<Json<ChannelResponse>, ApiError> {
    if req.text.trim().is_empty() {
        return Err(ApiError::BadRequest("待校文本不能为空".into()));
    }
    let settings = state.settings.read().unwrap().clone();
    let ch = settings.provider_channel.clone();
    if !ch.enabled {
        return Err(ApiError::Conflict(
            "外部审校渠道未启用（设置 · 外部审校渠道先开启）".into(),
        ));
    }
    if settings.offline_mode {
        return Err(ApiError::Forbidden(
            "离线模式已停用外部审校渠道；本地能力不受影响，退出离线模式后自动恢复".into(),
        ));
    }
    // 端点采纳：勾选 ∩（注册在案且已上线）；enabled⇒gate_passed 由端点管理 set_enabled 保证
    let mut rts: Vec<(
        gec_providers::ProviderEndpoint,
        Arc<gec_providers::EndpointRuntime>,
    )> = Vec::new();
    let mut notes: Vec<String> = Vec::new();
    for id in &ch.endpoints {
        let id = id.trim();
        match settings.providers.endpoint(id) {
            None => notes.push(format!("实例 {id} 已不在注册表，本轮跳过（端点管理已删）")),
            Some(ep) if !ep.enabled => {
                notes.push(format!("实例 {id} 未上线（E6 门/下线状态），本轮跳过"))
            }
            Some(ep) => match state.providers.get(id) {
                Some(rt) => rts.push((ep.clone(), rt)),
                None => notes.push(format!("实例 {id} 未接线（其引用身份缺失），本轮跳过")),
            },
        }
    }
    drop(settings);
    if rts.is_empty() {
        return Err(ApiError::Conflict(
            "无可用端点：勾选的端点实例均未上线或未过 E6 探测门（去端点管理上线）".into(),
        ));
    }

    // 送检句集合：parallel/both = 全文切句；fallback = 仅与灰区句重叠的切句
    let sentences = gec_core::sentence_spans(&req.text);
    let mut want: Vec<[usize; 2]> = match ch.form.as_str() {
        "fallback" => sentences
            .iter()
            .filter(|s| req.gray_spans.iter().any(|g| spans_overlap(**s, *g)))
            .copied()
            .collect(),
        _ => sentences,
    };
    if want.is_empty() {
        notes.push("分流位：本轮无灰区句，未外呼（本地结果即最终结果）".into());
        return Ok(Json(ChannelResponse {
            merged: req.local_errors,
            provider_only: 0,
            consensus: 0,
            gaps: Vec::new(),
            truncated: 0,
            breaker_open: false,
            sent: 0,
            endpoints: Vec::new(),
            latency_ms: 0,
            fallback_mode: ch.fallback_mode,
            notes,
        }));
    }

    // E4 护栏：单文档上限 ∩ 当日剩余预算；超出部分显式截断 + 缺口标注
    let mut gaps: Vec<GapRow> = Vec::new();
    let cap = {
        let mut ledger = state.provider_ledger.lock().unwrap();
        (ch.per_doc_limit as usize).min(ledger.remaining(ch.daily_budget) as usize)
    };
    let mut truncated = 0usize;
    if want.len() > cap {
        truncated = want.len() - cap;
        for s in &want[cap..] {
            gaps.push(GapRow {
                span: *s,
                reason: "成本护栏触顶，未外呼".into(),
            });
        }
        want.truncate(cap);
    }

    let started = Instant::now();
    let mut provider_errors: Vec<shared_model::Error> = Vec::new();
    let mut sent: u64 = 0;
    let mut dropped: HashSet<usize> = HashSet::new(); // 熔断/离线退出的端点下标
    let mut breaker_open = false;
    'sentences: for sp in &want {
        let seg = &req.text[sp[0]..sp[1]];
        if seg.trim().is_empty() {
            continue;
        }
        for (ei, (ep, rt)) in rts.iter().enumerate() {
            if dropped.contains(&ei) {
                continue;
            }
            let source = format!("provider:{}", ep.identity);
            match rt.proofread_with(false, ch.cache, seg).await {
                Ok(issues) => {
                    sent += 1;
                    for i in issues {
                        // 句局部字节 span → 全文坐标（ExternalIssue 与 Error 同为字节系）
                        let mut e = external_issue_to_error(&i, &req.lang, &source);
                        e.span = [sp[0] + i.span[0], sp[0] + i.span[1]];
                        provider_errors.push(e);
                    }
                }
                Err(gec_providers::ProviderError::BreakerOpen)
                | Err(gec_providers::ProviderError::BlockedOffline) => {
                    breaker_open = true;
                    dropped.insert(ei);
                    if dropped.len() == rts.len() {
                        // 全部端点退出：本句及其后各句缺口标注，渠道本轮停止（E2）
                        let idx = want.iter().position(|s| s == sp).unwrap_or(0);
                        for g in &want[idx..] {
                            gaps.push(GapRow {
                                span: *g,
                                reason: "外部渠道熔断/离线，未外部审校".into(),
                            });
                        }
                        break 'sentences;
                    }
                    gaps.push(GapRow {
                        span: *sp,
                        reason: format!("{} 熔断/离线退出，本句仅此端点缺口", source),
                    });
                }
                Err(e) => {
                    // 单句失败：该句缺口 + 继续（对齐测评 E3「继续+标注」）
                    gaps.push(GapRow {
                        span: *sp,
                        reason: format!("外呼失败：{e}"),
                    });
                }
            }
        }
    }
    if sent > 0 {
        state.provider_ledger.lock().unwrap().spend(sent);
    }

    // 多端点之间先按共识合并（同 span 重叠 → 落选方来源进 also_found_by）
    let mut external: Vec<shared_model::Error> = Vec::new();
    for e in provider_errors {
        gec_core::merge_errors(&mut external, [e]);
    }

    // 与本地融合：重叠处本地优先显示（外部来源只进共识），独报按策略采纳
    let mut merged = req.local_errors;
    let mut provider_only = 0usize;
    let mut consensus = 0usize;
    for e in external {
        let src = e.source.clone().unwrap_or_default();
        if let Some(p) = merged.iter_mut().find(|p| spans_overlap(p.span, e.span)) {
            p.add_also_found_by(&src);
            consensus += 1;
        } else {
            let accept = match ch.strategy.as_str() {
                "consensus" => false,
                // 灰区补位：仅在灰区句内、或与 LLM/定向层命中相邻的位置接受独报
                "gray_fill" => {
                    req.gray_spans.iter().any(|g| spans_overlap(*g, e.span))
                        || merged.iter().any(|p| {
                            matches!(p.source.as_deref(), Some("llm") | Some("targeted"))
                                && spans_overlap(
                                    p.span,
                                    [e.span[0].saturating_sub(2), e.span[1] + 2],
                                )
                        })
                }
                _ => true,
            };
            if accept {
                provider_only += 1;
                merged.push(e);
            }
        }
    }
    merged.sort_by_key(|e| e.span[0]);
    merged.sort_by_key(|e| e.span[0]);
    match ch.fallback_mode.as_str() {
        "dual" => notes.push(
            "双跑：前台 ③ LLM 与渠道 provider 各跑一遍，重叠互认共识；成本约 2×，触顶降为单跑（E7）"
                .into(),
        ),
        "provider_first" => notes.push(format!(
            "provider 优先：本批前台 ③ LLM 照常执行（学习供给 100%）；跳过前台 LLM + 采样 {}% 履约属后续批",
            ch.llm_sample_pct
        )),
        _ => notes.push(
            "兜底位默认档：灰区句缺口由前台 ③ LLM 结果天然补位，学习供给 100%".into(),
        ),
    }

    let endpoints = rts
        .iter()
        .map(|(ep, rt)| EndpointUsed {
            identity: ep.identity.clone(),
            endpoint_id: ep.id.clone(),
            fingerprint: rt.fingerprint(),
            arm_name: ep.arm_name(),
        })
        .collect();

    Ok(Json(ChannelResponse {
        merged,
        provider_only,
        consensus,
        gaps,
        truncated,
        breaker_open,
        sent: sent as usize,
        endpoints,
        latency_ms: started.elapsed().as_millis() as u64,
        fallback_mode: ch.fallback_mode,
        notes,
    }))
}

/// 端点侧配置面同族约定：渠道设置读（无机密，直接回全量）。
/// GET /gec/providers/channel
pub async fn get_settings(
    State(state): State<Arc<AppState>>,
) -> Json<crate::settings::ProviderChannelSettings> {
    Json(state.settings.read().unwrap().provider_channel.clone())
}

/// PUT /gec/providers/channel — 渠道设置写入（guard 与端点管理同语义）。
pub async fn put_settings(
    State(state): State<Arc<AppState>>,
    Extension(ctx): Extension<AuthContext>,
    Extension(cfg): Extension<Arc<GatewayConfig>>,
    Json(next_channel): Json<crate::settings::ProviderChannelSettings>,
) -> Result<Json<crate::settings::ProviderChannelSettings>, ApiError> {
    guard_settings_write(&ctx, &cfg)?;
    const FORMS: [&str; 3] = ["parallel", "fallback", "both"];
    const STRATEGIES: [&str; 3] = ["suggest", "consensus", "gray_fill"];
    const MODES: [&str; 3] = ["llm_backfill", "dual", "provider_first"];
    if !FORMS.contains(&next_channel.form.as_str()) {
        return Err(ApiError::BadRequest(format!(
            "渠道形态非法 {:?}（{}）",
            next_channel.form,
            FORMS.join(" | ")
        )));
    }
    if !STRATEGIES.contains(&next_channel.strategy.as_str()) {
        return Err(ApiError::BadRequest(format!(
            "融合策略非法 {:?}（{}）",
            next_channel.strategy,
            STRATEGIES.join(" | ")
        )));
    }
    if !MODES.contains(&next_channel.fallback_mode.as_str()) {
        return Err(ApiError::BadRequest(format!(
            "兜底位模式非法 {:?}（{}）",
            next_channel.fallback_mode,
            MODES.join(" | ")
        )));
    }
    if next_channel.llm_sample_pct > 100 {
        return Err(ApiError::BadRequest("LLM 采样百分比须 ≤100".into()));
    }
    if next_channel.per_doc_limit == 0 || next_channel.daily_budget == 0 {
        return Err(ApiError::BadRequest(
            "成本护栏（单文档上限 / 日预算）须 ≥1；不限请改走渠道总开关".into(),
        ));
    }
    let mut next = state.settings.read().unwrap().clone();
    for id in &next_channel.endpoints {
        if next.providers.endpoint(id.trim()).is_none() {
            return Err(ApiError::BadRequest(format!(
                "端点实例 {id} 不存在（先在端点管理登记）"
            )));
        }
    }
    next.provider_channel = next_channel;
    state.apply_settings(next);
    Ok(Json(
        state.settings.read().unwrap().provider_channel.clone(),
    ))
}
