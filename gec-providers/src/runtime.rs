//! 端点运行时：实例配置 + adapter + 进程级熔断器 + 结果缓存（带 E6 门）+ 探测。
//!
//! 规则（EVAL_PROVIDERS.md §7 决策）：
//! - **缓存门**：`gate_passed == false` 的端点严禁读写缓存——探测流量不得
//!   污染生产结果；
//! - **探测隔离**：probe 不读写缓存、不触碰生产熔断器（失败不累加）；
//! - **离线门**：`offline` 下一律 [`ProviderError::BlockedOffline`]，不发请求；
//! - 配置指纹变化 ⇒ 熔断器由上层按指纹保留/重建（apply_settings 热更新）。

use std::collections::{BTreeSet, HashMap, VecDeque};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use sha2::{Digest, Sha256};

use crate::adapter::{ProofreadProvider, RestAdapter};
use crate::circuit::CircuitBreaker;
use crate::config::{ProviderEndpoint, ProviderIdentity, ProviderKind, endpoint_fingerprint};
use crate::mapping::{TypeMapping, TypeReport, map_type};
use crate::midu::MiduAdapter;
use crate::types::{ExternalIssue, ProofreadScope, ProviderError};

/// 结果缓存上限（按文本+范围指纹）。
const CACHE_CAP: usize = 64;

/// 探测报告（N03 卡数据源；也用于 upsert 后的 can_go_live 判定）。
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct ProbeReport {
    /// 调用是否成功（鉴权 + 解析通过）
    pub ok: bool,
    /// 端到端延迟（毫秒；失败为 0）
    pub latency_ms: u64,
    /// 样例句命中的归一问题（error_type 已按身份映射填充）
    pub issues: Vec<ExternalIssue>,
    /// 类型映射率预览
    pub types: TypeReport,
    /// E6 上线门结论
    pub can_go_live: bool,
    /// 结论理由（N03 文案直出）
    pub reasons: Vec<String>,
    /// 失败原因（ok=false 时）
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

/// 一个端点实例的运行时。
pub struct EndpointRuntime {
    pub endpoint: ProviderEndpoint,
    pub identity: ProviderIdentity,
    /// 按身份 kind 选定：蜜度走契约专用 adapter，其余走通用 REST + 兼容层
    adapter: Arc<dyn ProofreadProvider>,
    breaker: Arc<CircuitBreaker>,
    /// gate_passed 后才读写的小 LRU：指纹 → 归一问题
    cache: Mutex<CacheMap>,
}

struct CacheMap {
    order: VecDeque<String>,
    map: HashMap<String, Vec<ExternalIssue>>,
}

impl CacheMap {
    fn new() -> Self {
        Self {
            order: VecDeque::new(),
            map: HashMap::new(),
        }
    }
    fn get(&mut self, key: &str) -> Option<Vec<ExternalIssue>> {
        let v = self.map.get(key).cloned()?;
        if let Some(pos) = self.order.iter().position(|k| k == key) {
            let k = self.order.remove(pos)?;
            self.order.push_back(k);
        }
        Some(v)
    }
    fn put(&mut self, key: String, v: Vec<ExternalIssue>) {
        if self.map.insert(key.clone(), v).is_none() {
            self.order.push_back(key);
            while self.order.len() > CACHE_CAP {
                if let Some(old) = self.order.pop_front() {
                    self.map.remove(&old);
                }
            }
        }
    }
}

impl EndpointRuntime {
    /// 按端点配置创建熔断器（新实例；热更新保留旧熔断器走 with_breaker）。
    pub fn new(endpoint: ProviderEndpoint, identity: ProviderIdentity) -> Self {
        let breaker = Arc::new(CircuitBreaker::new(
            endpoint.breaker.threshold.max(1),
            Duration::from_secs(endpoint.breaker.cooldown_secs.max(1)),
        ));
        Self::with_breaker(endpoint, identity, breaker)
    }

    /// 上层热更新入口：指纹未变时把旧熔断器带过来（连续失败计数不清零）。
    pub fn with_breaker(
        endpoint: ProviderEndpoint,
        identity: ProviderIdentity,
        breaker: Arc<CircuitBreaker>,
    ) -> Self {
        // 身份 kind 决定请求形态：蜜度是 form + OAuth2 专用契约，
        // 方正/自定义 REST 走 Bearer + JSON + 兼容层
        let adapter: Arc<dyn ProofreadProvider> = match identity.kind {
            ProviderKind::Midu => Arc::new(MiduAdapter::new(&endpoint, &identity)),
            ProviderKind::Fangzheng | ProviderKind::CustomRest => {
                Arc::new(RestAdapter::new(&endpoint, &identity))
            }
        };
        Self {
            endpoint,
            identity,
            adapter,
            breaker,
            cache: Mutex::new(CacheMap::new()),
        }
    }

    pub fn breaker(&self) -> &Arc<CircuitBreaker> {
        &self.breaker
    }

    pub fn fingerprint(&self) -> String {
        endpoint_fingerprint(&self.endpoint)
    }

    fn cache_key(text: &str, scope: &ProofreadScope) -> String {
        let mut h = Sha256::new();
        h.update(text.as_bytes());
        h.update([0]);
        h.update(serde_json::to_string(scope).unwrap_or_default().as_bytes());
        // sha2 0.11（digest 3.x）的 Array 不再实现 LowerHex，手动 hex 编码
        let digest = h.finalize();
        let mut s = String::with_capacity(digest.len() * 2);
        for b in &digest {
            s.push_str(&format!("{b:02x}"));
        }
        s
    }

    /// 生产调用路径：离线门 → 熔断门 → 缓存门（仅 gate_passed）→ 实调。
    pub async fn proofread(
        &self,
        offline: bool,
        text: &str,
    ) -> Result<Vec<ExternalIssue>, ProviderError> {
        self.proofread_with(offline, true, text).await
    }

    /// 同上，外加缓存开关：生产渠道设置里「句级缓存」关闭时上层传
    /// `use_cache = false` 强制实调（测评臂与本方法共用同一本缓存账）。
    pub async fn proofread_with(
        &self,
        offline: bool,
        use_cache: bool,
        text: &str,
    ) -> Result<Vec<ExternalIssue>, ProviderError> {
        if offline {
            return Err(ProviderError::BlockedOffline);
        }
        if !self.breaker.allow_request() {
            return Err(ProviderError::BreakerOpen);
        }
        let key = Self::cache_key(text, &self.endpoint.scope);
        let cache_read = use_cache && self.endpoint.gate_passed;
        if cache_read && let Some(hit) = self.cache.lock().unwrap().get(&key) {
            return Ok(hit);
        }
        match self.adapter.proofread(text, &self.endpoint.scope).await {
            Ok(mut issues) => {
                self.breaker.on_success();
                apply_mapping(&mut issues, &self.identity.type_map);
                if cache_read {
                    self.cache.lock().unwrap().put(key, issues.clone());
                }
                Ok(issues)
            }
            Err(e) => {
                if e.counts_for_breaker() {
                    self.breaker.on_failure();
                }
                Err(e)
            }
        }
    }

    /// 探测路径（N03 / upsert 门）：独立于缓存与生产熔断器。
    pub async fn probe(&self, offline: bool, text: &str) -> ProbeReport {
        if offline {
            return ProbeReport {
                ok: false,
                latency_ms: 0,
                issues: Vec::new(),
                types: TypeReport::default(),
                can_go_live: false,
                reasons: vec!["离线模式拦截外部端点调用".into()],
                error: Some(ProviderError::BlockedOffline.to_string()),
            };
        }
        let started = Instant::now();
        match self.adapter.proofread(text, &self.endpoint.scope).await {
            Ok(mut issues) => {
                apply_mapping(&mut issues, &self.identity.type_map);
                let types = type_report(&issues);
                let mut reasons = Vec::new();
                let can_go_live = if types.has_unmapped() {
                    reasons.push(format!(
                        "存在未映射类型码：{}（在 N02 补充类型映射后再试）",
                        types.unmapped.join("、")
                    ));
                    false
                } else if issues.is_empty() {
                    reasons.push(
                        "样例句未命中问题，类型映射未经实证；建议换含典型差错的样例再探".into(),
                    );
                    true
                } else {
                    reasons.push(format!(
                        "映射覆盖：exact {} / canonical {}，共 {} 条",
                        types.exact, types.canonical, types.total
                    ));
                    true
                };
                ProbeReport {
                    ok: true,
                    latency_ms: started.elapsed().as_millis() as u64,
                    issues,
                    types,
                    can_go_live,
                    reasons,
                    error: None,
                }
            }
            Err(e) => ProbeReport {
                ok: false,
                latency_ms: 0,
                issues: Vec::new(),
                types: TypeReport::default(),
                can_go_live: false,
                reasons: vec![probe_reason(&e)],
                error: Some(e.to_string()),
            },
        }
    }
}

fn probe_reason(e: &ProviderError) -> String {
    match e {
        ProviderError::Auth(_) => "鉴权失败：检查密钥与账号权限".into(),
        ProviderError::Timeout => "请求超时：调大超时或换样例句".into(),
        ProviderError::Unreachable(_) => "端点不可达：检查 base URL 与网络".into(),
        ProviderError::Http { status, .. } => {
            format!("上游返回 HTTP {status}：核对请求形态与参数")
        }
        ProviderError::Business { code, msg } => {
            format!("上游业务码 {code}（{msg}）：核对 appId/appSecret、能力值与文本参数")
        }
        ProviderError::Malformed(_) => "响应解析失败：在 N02 调整兼容层字段映射".into(),
        ProviderError::BlockedOffline => "离线模式拦截外部端点调用".into(),
        ProviderError::BreakerOpen => "熔断器打开".into(),
    }
}

/// 把身份映射表套到问题上（填充 error_type）。
pub fn apply_mapping(issues: &mut [ExternalIssue], type_map: &crate::config::TypeMap) {
    for issue in issues.iter_mut() {
        issue.error_type = match map_type(type_map, &issue.type_code) {
            TypeMapping::Exact(t) => Some(t),
            TypeMapping::Canonical(t) => Some(t.to_string()),
            TypeMapping::Unmapped => None,
        };
    }
}

/// 从已映射的问题列表生成类型报告。
pub fn type_report(issues: &[ExternalIssue]) -> TypeReport {
    let mut exact = 0;
    let mut canonical = 0;
    let mut unmapped: BTreeSet<String> = BTreeSet::new();
    for issue in issues {
        match &issue.error_type {
            Some(t) => {
                // error_type 与原始码同串 = canonical 直通；不同 = type_map 命中
                if *t == issue.type_code {
                    canonical += 1;
                } else {
                    exact += 1;
                }
            }
            None => {
                unmapped.insert(issue.type_code.clone());
            }
        }
    }
    TypeReport {
        total: issues.len(),
        exact,
        canonical,
        unmapped: unmapped.into_iter().collect(),
    }
}

/// 探测（独立 runtime 之外也能用）：按草稿配置构造瞬态实例并探测。
pub async fn probe_draft(
    endpoint: &ProviderEndpoint,
    identity: &ProviderIdentity,
    offline: bool,
    text: &str,
) -> ProbeReport {
    let rt = EndpointRuntime::new(endpoint.clone(), identity.clone());
    rt.probe(offline, text).await
}

// 类型探测辅助（供上层展示）
impl ProbeReport {
    pub fn unmapped_list(&self) -> &[String] {
        &self.types.unmapped
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::{ProviderKind, custom_identity};
    use std::sync::atomic::{AtomicUsize, Ordering as AtomicOrdering};

    fn endpoint(base_url: String) -> ProviderEndpoint {
        ProviderEndpoint {
            id: "t".into(),
            identity: "custom".into(),
            base_url,
            api_key: String::new(),
            app_id: String::new(),
            compat: None,
            request_text_field: "text".into(),
            request_scope_field: String::new(),
            scope: ProofreadScope::default(),
            timeout_secs: 5,
            breaker: Default::default(),
            enabled: true,
            gate_passed: true,
        }
    }

    fn identity() -> ProviderIdentity {
        ProviderIdentity {
            id: "custom".into(),
            name: "custom".into(),
            kind: ProviderKind::CustomRest,
            compat: Some(crate::compat::CompatLayer::custom_default()),
            type_map: std::collections::BTreeMap::from([(
                "101".to_string(),
                "spelling".to_string(),
            )]),
            default_base_url: String::new(),
            timeout_secs: 5,
        }
    }

    /// 计数 mock：记录调用次数
    async fn counting_server(response: serde_json::Value) -> (String, Arc<AtomicUsize>) {
        let hits = Arc::new(AtomicUsize::new(0));
        let hits2 = hits.clone();
        let app = axum::Router::new().route(
            "/api",
            axum::routing::post(move |_: axum::body::Bytes| {
                let resp = response.clone();
                let hits = hits2.clone();
                async move {
                    hits.fetch_add(1, AtomicOrdering::SeqCst);
                    axum::Json(resp)
                }
            }),
        );
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move {
            axum::serve(listener, app).await.ok();
        });
        (format!("http://{addr}/api"), hits)
    }

    #[tokio::test]
    async fn offline_blocks_everything() {
        let rt = EndpointRuntime::new(endpoint("http://127.0.0.1:1/api".into()), identity());
        let err = rt.proofread(true, "x").await.unwrap_err();
        assert!(matches!(err, ProviderError::BlockedOffline));
        let rep = rt.probe(true, "x").await;
        assert!(!rep.ok && !rep.can_go_live);
    }

    #[tokio::test]
    async fn cache_gate_respects_gate_passed() {
        let ok_body = serde_json::json!({"issues": [
            {"span": [0, 3], "src": "己", "ref": "已", "type": "101"}
        ]});
        // gate_passed = false：两次调用两次实调，且不落缓存
        let (url, hits) = counting_server(ok_body.clone()).await;
        let mut ep = endpoint(url.clone());
        ep.gate_passed = false;
        let rt = EndpointRuntime::new(ep, identity());
        rt.proofread(false, "他己经").await.unwrap();
        rt.proofread(false, "他己经").await.unwrap();
        assert_eq!(
            hits.load(AtomicOrdering::SeqCst),
            2,
            "gate_passed=false 不得走缓存"
        );

        // gate_passed = true：第二次命中缓存
        let (url, hits) = counting_server(ok_body).await;
        let mut ep = endpoint(url.clone());
        ep.gate_passed = true;
        let rt = EndpointRuntime::new(ep, identity());
        let first = rt.proofread(false, "他己经").await.unwrap();
        assert_eq!(first[0].error_type.as_deref(), Some("spelling"));
        let second = rt.proofread(false, "他己经").await.unwrap();
        assert_eq!(second, first);
        assert_eq!(
            hits.load(AtomicOrdering::SeqCst),
            1,
            "gate_passed=true 应命中缓存"
        );
        // 不同文本不串缓存
        rt.proofread(false, "不同文本").await.unwrap();
        assert_eq!(hits.load(AtomicOrdering::SeqCst), 2);
    }

    #[tokio::test]
    async fn breaker_trips_and_blocks() {
        // 拒连端点（127.0.0.1:1 必 Unreachable）验生产路径熔断：
        // 探测不污染生产熔断由 probe_isolated 测试保证
        let mut ep = endpoint("http://127.0.0.1:1/api".into());
        ep.breaker.threshold = 2;
        ep.breaker.cooldown_secs = 60;
        let rt = EndpointRuntime::new(ep, identity());
        assert!(matches!(
            rt.proofread(false, "x").await.unwrap_err(),
            ProviderError::Unreachable(_)
        ));
        assert!(matches!(
            rt.proofread(false, "y").await.unwrap_err(),
            ProviderError::Unreachable(_)
        ));
        // 达阈值跳闸：第三次立即 BreakerOpen（毫秒级，不发请求）
        assert!(matches!(
            rt.proofread(false, "z").await.unwrap_err(),
            ProviderError::BreakerOpen
        ));
    }

    #[tokio::test]
    async fn probe_isolated_from_breaker_and_cache() {
        // 拒连端点：探测失败不得累加生产熔断器
        let rt = EndpointRuntime::new(endpoint("http://127.0.0.1:1/api".into()), identity());
        for _ in 0..5 {
            let rep = rt.probe(false, "x").await;
            assert!(!rep.ok);
        }
        assert!(rt.breaker().allow_request(), "探测失败不得计入生产熔断");
    }

    #[test]
    fn type_report_buckets() {
        let mut issues = vec![
            ExternalIssue {
                span: [0, 3],
                src: "己".into(),
                reference: "已".into(),
                type_code: "101".into(),
                error_type: None,
            },
            ExternalIssue {
                span: [3, 6],
                src: "的".into(),
                reference: "".into(),
                type_code: "punctuation".into(),
                error_type: None,
            },
            ExternalIssue {
                span: [6, 9],
                src: "地".into(),
                reference: "的".into(),
                type_code: "777".into(),
                error_type: None,
            },
        ];
        apply_mapping(&mut issues, &identity().type_map);
        let rep = type_report(&issues);
        assert_eq!((rep.total, rep.exact, rep.canonical), (3, 1, 1));
        assert_eq!(rep.unmapped, vec!["777".to_string()]);
    }

    #[tokio::test]
    async fn probe_can_go_live_rules() {
        // 全部映射（type_map 命中 + canonical 直通）→ 可上线
        let (url, _) = counting_server(serde_json::json!({"issues": [
            {"span": [0, 3], "src": "己", "ref": "已", "type": "101"},
            {"span": [3, 6], "src": "的", "ref": "", "type": "punctuation"}
        ]}))
        .await;
        let rt = EndpointRuntime::new(endpoint(url), identity());
        let rep = rt.probe(false, "他己经的").await;
        assert!(rep.ok && rep.can_go_live);

        // 未映射类型 → 不可上线
        let (url, _) = counting_server(serde_json::json!({"issues": [
            {"span": [0, 3], "src": "己", "ref": "已", "type": "999"}
        ]}))
        .await;
        let rt = EndpointRuntime::new(endpoint(url), identity());
        let rep = rt.probe(false, "他己经").await;
        assert!(rep.ok && !rep.can_go_live && rep.reasons[0].contains("999"));

        // 零问题 → 可上线但带提示
        let (url, _) = counting_server(serde_json::json!({"issues": []})).await;
        let rt = EndpointRuntime::new(endpoint(url), custom_identity());
        let rep = rt.probe(false, "完全正确的句子").await;
        assert!(rep.ok && rep.can_go_live && rep.reasons[0].contains("未命中"));
    }

    #[test]
    fn fingerprint_drives_breaker_preservation() {
        // 模拟 apply_settings 重建：指纹不变保留熔断器，变化则新建
        let ep = endpoint("http://x/api".into());
        let old = EndpointRuntime::new(ep.clone(), identity());
        old.breaker().on_failure();
        let mut keep = HashMap::new();
        keep.insert(old.fingerprint(), old.breaker().clone());

        let rebuilt_same = EndpointRuntime::with_breaker(
            ep.clone(),
            identity(),
            keep.get(&endpoint_fingerprint(&ep))
                .cloned()
                .unwrap_or_default(),
        );
        assert_eq!(
            rebuilt_same.breaker().state_name(),
            old.breaker().state_name()
        );
        let mut changed = ep.clone();
        changed.timeout_secs = 9;
        let rebuilt_new = EndpointRuntime::new(changed, identity());
        assert_eq!(rebuilt_new.breaker().state_name(), "closed");
    }
}
