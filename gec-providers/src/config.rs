//! 端点注册表：身份 › 实例两层（对齐 `gec_core::models` 的注册表先例）。
//!
//! - **身份**（[`ProviderIdentity`]）：厂商/协议模板——类型映射表、缺省兼容层、
//!   缺省超时。内置蜜度 / 方正 / 自定义 REST 三个；type_map 内 seed 属草稿，
//!   N03 实调后在 N02 表单可调（EVAL_PROVIDERS.md §7 决策 3）。
//! - **实例**（[`ProviderEndpoint`]）：一份可上下线的具体端点配置——
//!   身份引用 + base URL + 本地密钥 + 兼容层覆盖 + 范围 + 超时/熔断。
//!   评测臂名单：单实例 `provider:<身份>`，多实例 `provider:<身份>@<实例短名>`。
//!
//! 密钥与 `llm.api_key` 同款存本地 settings JSON；GET 侧必须脱敏。

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::compat::CompatLayer;
use crate::types::ProofreadScope;

/// 身份类别（决定请求形态模板与兼容层缺省）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProviderKind {
    Midu,
    Fangzheng,
    CustomRest,
}

pub type TypeMap = BTreeMap<String, String>;

fn default_timeout_secs() -> u64 {
    30
}

/// 身份模板。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ProviderIdentity {
    /// 稳定 id：`midu` / `fangzheng` / `custom`（臂名前缀用）
    pub id: String,
    /// 显示名
    pub name: String,
    pub kind: ProviderKind,
    /// 缺省兼容层（实例可覆盖）
    #[serde(default)]
    pub compat: Option<CompatLayer>,
    /// 原始类型码 → LangFixer error_type（草稿 seed，实调可调）
    #[serde(default)]
    pub type_map: TypeMap,
    /// 建议 base URL（N02 表单预填，可空）
    #[serde(default)]
    pub default_base_url: String,
    /// 缺省超时（秒）
    #[serde(default = "default_timeout_secs")]
    pub timeout_secs: u64,
}

/// 熔断参数（按实例配置）。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BreakerConfig {
    /// 连续失败跳闸阈值
    #[serde(default = "default_breaker_threshold")]
    pub threshold: u64,
    /// 跳闸冷却（秒）
    #[serde(default = "default_breaker_cooldown")]
    pub cooldown_secs: u64,
}

fn default_breaker_threshold() -> u64 {
    3
}
fn default_breaker_cooldown() -> u64 {
    30
}

impl Default for BreakerConfig {
    fn default() -> Self {
        Self {
            threshold: default_breaker_threshold(),
            cooldown_secs: default_breaker_cooldown(),
        }
    }
}

/// 端点实例。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ProviderEndpoint {
    /// 实例短名（多实例臂名后缀；注册表内唯一）
    pub id: String,
    /// 引用的身份 id
    pub identity: String,
    /// 完整请求 URL（POST 目标；含路径）
    pub base_url: String,
    /// API Key（仅本地存储；响应侧只回 has_key）——蜜度侧 = appSecret
    #[serde(default)]
    pub api_key: String,
    /// 应用 id（蜜度等 OAuth2 厂商用；非密钥，响应侧可直出）。
    /// Bearer 型端点不需（留空）。
    #[serde(default)]
    pub app_id: String,
    /// 兼容层覆盖（custom 身份必填；其余身份留空 = 用模板）
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub compat: Option<CompatLayer>,
    /// 请求体里正文的字段名（草稿：`text`；N03 实调期可校准）
    #[serde(default = "default_text_field")]
    pub request_text_field: String,
    /// 请求体里范围数组的字段名（空 = 不发范围字段）
    #[serde(default)]
    pub request_scope_field: String,
    /// 校对项范围
    #[serde(default)]
    pub scope: ProofreadScope,
    /// 请求超时（秒；connect + read 各自上限，勿设总时限）
    #[serde(default = "default_timeout_secs")]
    pub timeout_secs: u64,
    /// 熔断参数
    #[serde(default)]
    pub breaker: BreakerConfig,
    /// 是否上线（上线前提：gate_passed）
    #[serde(default)]
    pub enabled: bool,
    /// E6 门：当前配置是否通过实调探测（配置变更即失效）
    #[serde(default)]
    pub gate_passed: bool,
}

fn default_text_field() -> String {
    "text".into()
}

impl ProviderEndpoint {
    /// 臂名：单实例按身份聚合展示用短形，实例全名带 `@` 后缀。
    pub fn arm_name(&self) -> String {
        format!("provider:{}@{}", self.identity, self.id)
    }

    /// 生效兼容层 = 实例覆盖 > 身份模板 > custom 缺省。
    pub fn effective_compat(&self, identity: &ProviderIdentity) -> CompatLayer {
        self.compat
            .clone()
            .or_else(|| identity.compat.clone())
            .unwrap_or_else(CompatLayer::custom_default)
    }
}

/// 注册表整体（settings JSON 的 `providers` 段）。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
pub struct ProviderRegistry {
    #[serde(default)]
    pub identities: Vec<ProviderIdentity>,
    #[serde(default)]
    pub endpoints: Vec<ProviderEndpoint>,
}

impl ProviderRegistry {
    /// 内置三身份模板 + 空实例列表（AppSettings 缺省值）。
    pub fn builtin() -> Self {
        Self {
            identities: vec![midu_identity(), fangzheng_identity(), custom_identity()],
            endpoints: Vec::new(),
        }
    }

    pub fn identity(&self, id: &str) -> Option<&ProviderIdentity> {
        self.identities.iter().find(|i| i.id == id)
    }

    pub fn endpoint(&self, id: &str) -> Option<&ProviderEndpoint> {
        self.endpoints.iter().find(|e| e.id == id)
    }
}

/// 蜜度身份模板。蜜度走 [`crate::midu::MiduAdapter`]（OAuth2 + form 表单），
/// **不经通用兼容层**，故 `compat` 为空；type_map 以 belongId 为键。
pub fn midu_identity() -> ProviderIdentity {
    ProviderIdentity {
        id: "midu".into(),
        name: "蜜度（校对通 / 铀媒）".into(),
        kind: ProviderKind::Midu,
        compat: None,
        // belongId → error_type seed（docs/PROVIDER_MIDU.md）；N02 可调
        type_map: crate::midu::type_map(),
        default_base_url: crate::midu::MIDU_API_ROOT.into(),
        timeout_secs: 30,
    }
}

/// 方正身份模板。
pub fn fangzheng_identity() -> ProviderIdentity {
    ProviderIdentity {
        id: "fangzheng".into(),
        name: "方正智能审校".into(),
        kind: ProviderKind::Fangzheng,
        compat: Some(CompatLayer::fangzheng()),
        type_map: TypeMap::new(),
        default_base_url: String::new(),
        timeout_secs: 30,
    }
}

/// 自定义 REST 身份模板：兼容层完全可配，类型码约定直通分类法。
pub fn custom_identity() -> ProviderIdentity {
    ProviderIdentity {
        id: "custom".into(),
        name: "自定义 REST".into(),
        kind: ProviderKind::CustomRest,
        compat: Some(CompatLayer::custom_default()),
        type_map: TypeMap::new(),
        default_base_url: String::new(),
        timeout_secs: 30,
    }
}

/// 端点配置指纹：变化即熔断器重建 + gate_passed 失效的依据。
pub fn endpoint_fingerprint(ep: &ProviderEndpoint) -> String {
    let compat_json = ep
        .compat
        .as_ref()
        .map(|c| serde_json::to_string(c).unwrap_or_default())
        .unwrap_or_default();
    let scope_json = serde_json::to_string(&ep.scope).unwrap_or_default();
    let mut h = Sha256::new();
    h.update(ep.base_url.as_bytes());
    h.update([0]);
    h.update(ep.api_key.as_bytes());
    h.update([0]);
    h.update(ep.app_id.as_bytes());
    h.update([0]);
    h.update(ep.identity.as_bytes());
    h.update([0]);
    h.update(compat_json.as_bytes());
    h.update([0]);
    h.update(scope_json.as_bytes());
    h.update([0]);
    h.update(ep.timeout_secs.to_string().as_bytes());
    h.update([0]);
    h.update(ep.request_text_field.as_bytes());
    h.update([0]);
    h.update(ep.request_scope_field.as_bytes());
    let digest = h.finalize();
    let mut s = String::with_capacity(12);
    for b in &digest[..6] {
        s.push_str(&format!("{b:02x}"));
    }
    s
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ep() -> ProviderEndpoint {
        ProviderEndpoint {
            id: "prod".into(),
            identity: "custom".into(),
            base_url: "https://x.invalid/api".into(),
            api_key: "k".into(),
            app_id: String::new(),
            compat: None,
            request_text_field: "text".into(),
            request_scope_field: String::new(),
            scope: ProofreadScope::default(),
            timeout_secs: 30,
            breaker: BreakerConfig::default(),
            enabled: false,
            gate_passed: false,
        }
    }

    #[test]
    fn builtin_registry_shape() {
        let r = ProviderRegistry::builtin();
        assert_eq!(r.identities.len(), 3);
        assert!(r.identity("midu").is_some());
        assert!(r.identity("fangzheng").is_some());
        assert!(r.identity("custom").is_some());
        assert!(r.endpoint("nope").is_none());
    }

    #[test]
    fn fingerprint_stable_and_sensitive() {
        let a = ep();
        let mut b = ep();
        assert_eq!(endpoint_fingerprint(&a), endpoint_fingerprint(&b));
        b.api_key = "k2".into();
        assert_ne!(endpoint_fingerprint(&a), endpoint_fingerprint(&b));
        // appId 换了 = 另一份商务开通，同样算配置变更
        let mut c = ep();
        c.app_id = "app-2".into();
        assert_ne!(endpoint_fingerprint(&a), endpoint_fingerprint(&c));
        let mut d = ep();
        d.timeout_secs = 31;
        assert_ne!(endpoint_fingerprint(&a), endpoint_fingerprint(&d));
        // gate/enabled 属运行态，不参与指纹（否则上下线会误判配置变更）
        let mut e = ep();
        e.enabled = true;
        e.gate_passed = true;
        assert_eq!(endpoint_fingerprint(&a), endpoint_fingerprint(&e));
    }

    #[test]
    fn serde_defaults_roundtrip() {
        let ep: ProviderEndpoint =
            serde_json::from_str(r#"{"id":"a","identity":"custom","base_url":"https://x/api"}"#)
                .unwrap();
        assert_eq!(ep.timeout_secs, 30);
        assert_eq!(ep.breaker.threshold, 3);
        assert_eq!(ep.request_text_field, "text");
        assert!(ep.app_id.is_empty());
        assert!(!ep.enabled && !ep.gate_passed);
        assert_eq!(ep.scope.items.len(), 5);
        assert_eq!(ep.arm_name(), "provider:custom@a");
    }

    #[test]
    fn registry_serde_defaults_empty() {
        let r: ProviderRegistry = serde_json::from_str("{}").unwrap();
        assert!(r.identities.is_empty());
        assert!(r.endpoints.is_empty());
    }
}
