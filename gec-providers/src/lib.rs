//! 外部校对端点接入层（EVAL_PROVIDERS.md）。
//!
//! 第二批落地：把「蜜度 / 方正 / 自定义 REST」这类外部校对服务收敛到同一抽象，
//! 供评测臂（第三批）、端点管理页（本批）与未来生产路径共用。
//!
//! 设计铁律（勿破坏）：
//! - span 一律**字节偏移**，与内部 Error 坐标系一致；
//! - 类型映射不改写打分口径：未映射类型必须显式暴露（E6 门），不得静默归粗；
//! - 探测流量不进生产缓存 / 生产熔断器；`gate_passed` 前端点不读写缓存；
//! - 离线模式（offline_mode / GEC_OFFLINE）拦截一切外部调用。

pub mod adapter;
pub mod circuit;
pub mod compat;
pub mod config;
pub mod diff;
pub mod mapping;
pub mod midu;
pub mod runtime;
pub mod types;

pub use adapter::{ProofreadProvider, RestAdapter};
pub use circuit::CircuitBreaker;
pub use compat::{CompatLayer, SpanUnit};
pub use config::{
    BreakerConfig, ProviderEndpoint, ProviderIdentity, ProviderKind, ProviderRegistry, TypeMap,
    custom_identity, endpoint_fingerprint, fangzheng_identity, midu_identity,
};
pub use mapping::{TypeMapping, TypeReport, canonical_types, map_type};
pub use midu::MiduAdapter;
pub use runtime::{EndpointRuntime, ProbeReport, apply_mapping, probe_draft, type_report};
pub use types::{ExternalIssue, ProofreadScope, ProviderError, ScopeItem};
