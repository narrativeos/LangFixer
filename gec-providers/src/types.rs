//! 外部校对端点的统一数据模型。
//!
//! 所有 provider 的响应最终都被兼容层归一为 [`ExternalIssue`]：
//! 字节 span + 原文片段 + 建议替换 + 原始类型码 + 映射后的 LangFixer error_type。
//! 类型映射见 [`crate::mapping`]，响应形态差异见 [`crate::compat`]。

use serde::{Deserialize, Serialize};

/// 校对范围项（N02 表单勾选；provider 侧按各自协议裁剪，不支持项静默忽略）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ScopeItem {
    /// 错别字 / 字词错误
    Spelling,
    /// 标点符号
    Punctuation,
    /// 语法 / 句法
    Grammar,
    /// 风格 / 用词
    Style,
    /// 语义 / 逻辑
    Semantic,
}

impl ScopeItem {
    pub const ALL: [ScopeItem; 5] = [
        ScopeItem::Spelling,
        ScopeItem::Punctuation,
        ScopeItem::Grammar,
        ScopeItem::Style,
        ScopeItem::Semantic,
    ];

    /// provider 协议里的稳定 code（与端点协议字段对齐用）
    pub fn code(self) -> &'static str {
        match self {
            ScopeItem::Spelling => "spelling",
            ScopeItem::Punctuation => "punctuation",
            ScopeItem::Grammar => "grammar",
            ScopeItem::Style => "style",
            ScopeItem::Semantic => "semantic",
        }
    }
}

/// 校对项范围。缺省 = 全开。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProofreadScope {
    #[serde(default = "default_scope_items")]
    pub items: Vec<ScopeItem>,
}

fn default_scope_items() -> Vec<ScopeItem> {
    ScopeItem::ALL.to_vec()
}

impl Default for ProofreadScope {
    fn default() -> Self {
        Self {
            items: ScopeItem::ALL.to_vec(),
        }
    }
}

/// 归一后的外部校对问题。`span` 是**字节**偏移 `[start, end)`，
/// 与 LangFixer 内部 Error 的坐标系一致（span 坐标口径铁律，勿改成字符数）。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ExternalIssue {
    /// 字节偏移 [start, end)
    pub span: [usize; 2],
    /// 原文片段（按 span 切片回填，不信任 provider 回显）
    pub src: String,
    /// 建议替换文本（空串 = 建议删除）。字段名避开 Rust 关键字，序列化为 `ref`
    #[serde(rename = "ref")]
    pub reference: String,
    /// provider 原始类型码（映射前的证据，必须保留）
    pub type_code: String,
    /// 映射后的 LangFixer error_type（None = 未映射，进未映射清单）
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error_type: Option<String>,
}

/// 端点调用错误。
#[derive(Debug, thiserror::Error)]
pub enum ProviderError {
    #[error("鉴权失败：{0}")]
    Auth(String),
    #[error("请求超时")]
    Timeout,
    #[error("端点不可达：{0}")]
    Unreachable(String),
    #[error("上游 HTTP {status}：{body}")]
    Http { status: u16, body: String },
    /// HTTP 200 但**业务码**非成功（蜜度这类在 body 里回 `code`/`msg` 的厂商）。
    /// 与 [`ProviderError::Http`] 分开：前者看 HTTP 状态，后者看响应体内的码。
    #[error("上游业务码 {code}：{msg}")]
    Business { code: String, msg: String },
    #[error("响应畸形：{0}")]
    Malformed(String),
    #[error("离线模式已拦截外部端点调用")]
    BlockedOffline,
    #[error("熔断器打开（连续失败冷却中）")]
    BreakerOpen,
}

impl ProviderError {
    /// 是否计入生产熔断失败。
    ///
    /// 401/403 是**配置错误**而非服务故障：端点下线后仍被调用（引用残留）时
    /// 不应把健康端点的熔断器拖开，故鉴权失败不计入。业务码失败（额度、参数、
    /// 上游内部错）属服务侧异常，计入。
    pub fn counts_for_breaker(&self) -> bool {
        !matches!(self, ProviderError::Auth(_))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scope_serde_roundtrip_and_default() {
        let s: ProofreadScope = serde_json::from_str("{}").unwrap();
        assert_eq!(s.items.len(), 5);
        let json = serde_json::to_string(&ProofreadScope {
            items: vec![ScopeItem::Spelling, ScopeItem::Punctuation],
        })
        .unwrap();
        assert_eq!(json, r#"{"items":["spelling","punctuation"]}"#);
        let back: ProofreadScope = serde_json::from_str(&json).unwrap();
        assert_eq!(
            back.items,
            vec![ScopeItem::Spelling, ScopeItem::Punctuation]
        );
    }

    #[test]
    fn external_issue_serializes_ref_key() {
        let issue = ExternalIssue {
            span: [2, 4],
            src: "以经".into(),
            reference: "已经".into(),
            type_code: "101".into(),
            error_type: Some("spelling".into()),
        };
        let json = serde_json::to_string(&issue).unwrap();
        assert!(json.contains(r#""ref":"已经""#), "{json}");
        assert!(!json.contains("meta"), "{json}");
    }

    #[test]
    fn auth_error_does_not_count_for_breaker() {
        assert!(!ProviderError::Auth("401".into()).counts_for_breaker());
        assert!(ProviderError::Timeout.counts_for_breaker());
        assert!(
            ProviderError::Http {
                status: 503,
                body: String::new()
            }
            .counts_for_breaker()
        );
        assert!(
            ProviderError::Business {
                code: "30001".into(),
                msg: "超出字数限制".into()
            }
            .counts_for_breaker()
        );
    }
}
