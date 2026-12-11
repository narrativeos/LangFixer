//! ProofreadProvider 抽象与通用 REST adapter。
//!
//! 请求形态（草稿，N03 实调期校准）：`POST {base_url}`，
//! JSON body `{ <request_text_field>: 原文, [<request_scope_field>: [范围码…]] }`，
//! 密钥走 `Authorization: Bearer`。响应按兼容层解析。
//! 超时对齐 gec-core LLM 客户端先例：**connect + read 各自设，勿设总时限**
//! （detect 长文本语境下总时限会误杀慢响应）。

use std::time::Duration;

use async_trait::async_trait;
use serde_json::{Value, json};

use crate::compat::{CompatLayer, extract_issues};
use crate::config::{ProviderEndpoint, ProviderIdentity};
use crate::types::{ExternalIssue, ProofreadScope, ProviderError};

#[async_trait]
pub trait ProofreadProvider: Send + Sync {
    /// 端点显示标识（日志用）
    fn id(&self) -> &str;

    /// 送检原文，返回归一问题列表（error_type 未填，由 runtime 映射）。
    async fn proofread(
        &self,
        text: &str,
        scope: &ProofreadScope,
    ) -> Result<Vec<ExternalIssue>, ProviderError>;
}

/// 通用 REST 实现：一个实例一个。
pub struct RestAdapter {
    label: String,
    base_url: String,
    api_key: String,
    compat: CompatLayer,
    request_text_field: String,
    request_scope_field: String,
    client: reqwest::Client,
}

impl RestAdapter {
    pub fn new(endpoint: &ProviderEndpoint, identity: &ProviderIdentity) -> Self {
        let timeout = Duration::from_secs(endpoint.timeout_secs.max(1));
        #[allow(unused_mut)] // 非测试构建不走 no_proxy 分支（同 gec-core 先例）
        let mut builder = reqwest::Client::builder()
            .connect_timeout(timeout)
            .read_timeout(timeout);
        #[cfg(test)]
        {
            // 同 gec-core 先例：系统代理会干扰本机 mock 连接，仅测试构建绕开
            builder = builder.no_proxy();
        }
        Self {
            label: format!("{}@{}", identity.id, endpoint.id),
            base_url: endpoint.base_url.clone(),
            api_key: endpoint.api_key.clone(),
            compat: endpoint.effective_compat(identity),
            request_text_field: endpoint.request_text_field.clone(),
            request_scope_field: endpoint.request_scope_field.clone(),
            client: builder.build().unwrap_or_default(),
        }
    }

    fn build_body(&self, text: &str, scope: &ProofreadScope) -> Value {
        let mut body = serde_json::Map::new();
        body.insert(self.request_text_field.clone(), json!(text));
        if !self.request_scope_field.is_empty() {
            body.insert(
                self.request_scope_field.clone(),
                Value::Array(scope.items.iter().map(|i| json!(i.code())).collect()),
            );
        }
        Value::Object(body)
    }
}

/// 发送一次：hyper 1（reqwest 0.13）池化复用 keep-alive 连接时，对端可能已先关闭，
/// POST 非幂等不自动重试 → `IncompleteMessage`；连接级错误手动重试一次换新连接。
async fn send_once(req: reqwest::RequestBuilder) -> Result<reqwest::Response, ProviderError> {
    let map = |e: reqwest::Error| {
        if e.is_timeout() {
            ProviderError::Timeout
        } else {
            ProviderError::Unreachable(e.to_string())
        }
    };
    match req.try_clone() {
        Some(retry) => match req.send().await {
            Ok(r) => Ok(r),
            // 连接级失败换新连接重试一次；超时不重试（已耗满预算）
            Err(e) if !e.is_timeout() => retry.send().await.map_err(map),
            Err(e) => Err(map(e)),
        },
        // json body 非 stream，try_clone 实际不会失败
        None => req.send().await.map_err(map),
    }
}

#[async_trait]
impl ProofreadProvider for RestAdapter {
    fn id(&self) -> &str {
        &self.label
    }

    async fn proofread(
        &self,
        text: &str,
        scope: &ProofreadScope,
    ) -> Result<Vec<ExternalIssue>, ProviderError> {
        let mut req = self
            .client
            .post(&self.base_url)
            .json(&self.build_body(text, scope));
        if !self.api_key.is_empty() {
            req = req.bearer_auth(&self.api_key);
        }
        let resp = send_once(req).await?;
        let status = resp.status();
        if status == reqwest::StatusCode::UNAUTHORIZED || status == reqwest::StatusCode::FORBIDDEN {
            return Err(ProviderError::Auth(format!("HTTP {status}")));
        }
        if !status.is_success() {
            let body = resp.text().await.unwrap_or_default();
            let body: String = body.chars().take(200).collect();
            return Err(ProviderError::Http {
                status: status.as_u16(),
                body,
            });
        }
        let body: Value = resp
            .json()
            .await
            .map_err(|e| ProviderError::Malformed(format!("响应 JSON 解析失败: {e}")))?;
        extract_issues(&self.compat, &body, text)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::custom_identity;

    /// 本地 mock 校对服务（langfixer-llm 测试同款模式）
    async fn mock_server(response: Value, status: u16) -> String {
        let app = axum::Router::new().route(
            "/api/proofread",
            axum::routing::post(move |body: axum::body::Bytes| async move {
                let _req: Value = serde_json::from_slice(&body).unwrap();
                let resp = response.clone();
                (
                    axum::http::StatusCode::from_u16(status).unwrap(),
                    axum::Json(resp),
                )
            }),
        );
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move {
            axum::serve(listener, app).await.ok();
        });
        format!("http://{addr}/api/proofread")
    }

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

    #[tokio::test]
    async fn custom_rest_roundtrip_maps_issues() {
        let url = mock_server(
            json!({"issues": [
                {"span": [3, 6], "src": "己", "ref": "已", "type": "extra_char"}
            ]}),
            200,
        )
        .await;
        let adapter = RestAdapter::new(&endpoint(url), &custom_identity());
        let issues = adapter
            .proofread("他己经走了", &ProofreadScope::default())
            .await
            .unwrap();
        assert_eq!(issues.len(), 1);
        assert_eq!(issues[0].src, "己");
        assert_eq!(issues[0].type_code, "extra_char");
    }

    #[tokio::test]
    async fn http_errors_map_to_provider_error() {
        let url = mock_server(json!({"error": "boom"}), 503).await;
        let adapter = RestAdapter::new(&endpoint(url), &custom_identity());
        let err = adapter
            .proofread("x", &ProofreadScope::default())
            .await
            .unwrap_err();
        assert!(
            matches!(err, ProviderError::Http { status: 503, .. }),
            "{err:?}"
        );

        let url = mock_server(json!({}), 401).await;
        let adapter = RestAdapter::new(&endpoint(url), &custom_identity());
        let err = adapter
            .proofread("x", &ProofreadScope::default())
            .await
            .unwrap_err();
        assert!(matches!(err, ProviderError::Auth(_)), "{err:?}");
    }

    #[tokio::test]
    async fn unreachable_maps_to_unreachable() {
        // 拒连端点
        let adapter = RestAdapter::new(
            &endpoint("http://127.0.0.1:1/api".into()),
            &custom_identity(),
        );
        let err = adapter
            .proofread("x", &ProofreadScope::default())
            .await
            .unwrap_err();
        assert!(matches!(err, ProviderError::Unreachable(_)), "{err:?}");
    }
}
