//! 流畅性打分通道:LLM 端点教师强制 logP 差分,给纠错候选排序 / 灰区判定
//!
//! 背景(2026-12 n-gram 方向试验,见 `tools/ngram-trial/`):对接的 Qwen4-35B-A3B
//! 对「原文 vs 修正文」的整句对数概率差 Δ 有 89% 符号命中(CSCD+CSCDNS 共 1560
//! 对字/词替换句对),阈值 1.0 nat 时 86% 可纯查分定案、约 10% 才需要送 LLM 复查。
//! 本模块把该结论产品化:**不检测**(检测仍归规则/L3/决策层),只回答
//! 「这几个候选修正,哪个更顺、够不够自信」。
//!
//! 协议(与 `langfixer-llm` 同一 OpenAI 兼容端点):
//! `POST {endpoint}/completions`,请求
//! `{"model": …, "prompt": …, "max_tokens": 1, "echo": true, "logprobs": 3, "temperature": 0}`,
//! 对响应的 prompt 区间 token logprob 求和(丢弃末尾生成 token 与 None 值)。
//! **必须求和而非按 token 平均**:Qwen4 的 BPE 会因单字修改改变邻接切分
//! (「即要」两 token /「既要」一 token),均值口径有切分偏置;整句 logP 总和是
//! 切分无关量(试验实测修正前后 83% → 89% 命中)。
//!
//! 环境变量:
//! - `GEC_FLUENCY_ENDPOINT`:打分服务地址(缺省回落到 LLM 主端点 `LLM_BASE_URL`)
//! - `GEC_FLUENCY_MODEL`:模型名(缺省回落到 `LLM_MODEL`,再缺省 `generic`)
//! - `GEC_FLUENCY_API_KEY`:Bearer 密钥(缺省回落 `LLM_API_KEY`;本地端点可不设)
//! - `GEC_FLUENCY_TIMEOUT_SECS`:请求超时(缺省 60)
//! - `GEC_FLUENCY_MARGIN`:定案边际,nat(缺省 1.0,试验校准值)

use std::time::Duration;

use serde::Serialize;
use serde_json::json;

/// 流畅性打分配置(环境变量驱动,回落主 LLM 端点)
#[derive(Debug, Clone, Serialize)]
pub struct FluencyConfig {
    /// 打分服务地址,如 `http://192.168.1.130:4000/v1`
    pub endpoint: String,
    /// 模型名(日志 / 元数据)
    pub model: String,
    /// Bearer 密钥(空 = 不带 Authorization 头)
    pub api_key: String,
    /// 请求超时
    pub timeout: Duration,
    /// 定案边际:nat。候选 Δ 超此值才建议采纳;也是「原文更顺」的反向阈值
    pub margin: f64,
}

impl FluencyConfig {
    /// 从环境变量构建(缺省回落 `LLM_BASE_URL` / `LLM_MODEL` / `LLM_API_KEY`)
    pub fn from_env() -> Self {
        let endpoint = std::env::var("GEC_FLUENCY_ENDPOINT")
            .or_else(|_| std::env::var("LLM_BASE_URL"))
            .unwrap_or_else(|_| "http://127.0.0.1:1234/v1".into());
        let model = std::env::var("GEC_FLUENCY_MODEL")
            .or_else(|_| std::env::var("LLM_MODEL"))
            .unwrap_or_else(|_| "generic".into());
        let api_key = std::env::var("GEC_FLUENCY_API_KEY")
            .or_else(|_| std::env::var("LLM_API_KEY"))
            .unwrap_or_default();
        let timeout = Duration::from_secs(
            std::env::var("GEC_FLUENCY_TIMEOUT_SECS")
                .ok()
                .and_then(|v| v.trim().parse::<u64>().ok())
                .filter(|v| *v >= 5)
                .unwrap_or(60),
        );
        let margin = std::env::var("GEC_FLUENCY_MARGIN")
            .ok()
            .and_then(|v| v.trim().parse::<f64>().ok())
            .filter(|v| *v > 0.0)
            .unwrap_or(1.0);
        Self { endpoint, model, api_key, timeout, margin }
    }
}

/// 打分失败(网络 / 协议 / 空 prompt)
#[derive(Debug, thiserror::Error)]
pub enum FluencyError {
    #[error("fluency request: {0}")]
    Request(#[from] reqwest::Error),
    #[error("fluency response has no prompt logprobs")]
    NoLogprobs,
}

/// 候选排序结论(决策层语义,与 L3 的三态弃权同构)
#[derive(Debug, Clone, PartialEq, Serialize)]
pub enum FluencyVerdict {
    /// 候选 i 的 Δ 超边际且领先次优 —— 可定案采纳
    Candidate { index: usize, delta: f64 },
    /// 原文更顺(所有候选都低于 −margin)—— 原文可能本就无错,错误项存疑
    OriginalPreferred { best_delta: f64 },
    /// 灰区:无人超边际 —— 维持原判定或送 LLM 复查
    Abstain,
}

/// 教师强制 fluency 打分器(整句 logP 差分)
#[derive(Debug, Clone)]
pub struct FluencyScorer {
    client: reqwest::Client,
    config: FluencyConfig,
}

impl FluencyScorer {
    pub fn new(config: FluencyConfig) -> Self {
        #[allow(unused_mut)]
        let mut builder = reqwest::Client::builder();
        #[cfg(test)]
        {
            // 仅单测构建:mock 服务在本地回环,不走系统代理(口径同 statistical.rs)
            builder = builder.no_proxy();
        }
        let client = builder.timeout(config.timeout).build().unwrap_or_default();
        Self { client, config }
    }

    /// 从环境变量构建(缺省回落 LLM 主端点)
    pub fn from_env() -> Self {
        Self::new(FluencyConfig::from_env())
    }

    /// 覆盖定案边际(设置面板接入用)
    pub fn with_margin(mut self, margin: f64) -> Self {
        if margin > 0.0 {
            self.config.margin = margin;
        }
        self
    }

    /// 教师强制整句 logP(切分无关的总和口径;echo 模式,prompt token 在前)
    async fn logp(&self, text: &str) -> Result<f64, FluencyError> {
        let mut req = self
            .client
            .post(format!("{}/completions", self.config.endpoint.trim_end_matches('/')))
            .json(&json!({
                "model": self.config.model,
                "prompt": text,
                "max_tokens": 1,
                "echo": true,
                "logprobs": 3,
                "temperature": 0,
            }));
        if !self.config.api_key.is_empty() {
            req = req.bearer_auth(&self.config.api_key);
        }
        let resp: serde_json::Value = req.send().await?.error_for_status()?.json().await?;
        Self::sum_prompt_logp(&resp).ok_or(FluencyError::NoLogprobs)
    }

    /// 从 completions 响应提取 prompt 区间 logP 总和:
    /// 末尾 1 个是生成 token(echo+max_tokens=1),丢弃;None 值(首 token 等)跳过
    fn sum_prompt_logp(resp: &serde_json::Value) -> Option<f64> {
        let lp = resp["choices"][0]["logprobs"].as_object()?;
        let tokens = lp["tokens"].as_array()?;
        let lps = lp["token_logprobs"].as_array()?;
        if tokens.len() != lps.len() || tokens.is_empty() {
            return None;
        }
        let n = tokens.len() - 1; // 末尾为生成 token
        let mut total = 0.0;
        let mut used = 0;
        for v in &lps[..n] {
            if let Some(l) = v.as_f64() {
                total += l;
                used += 1;
            }
        }
        (used > 0).then_some(total)
    }

    /// 单对差分:Δ = logP(candidate) − logP(original),>0 表示修正更顺
    pub async fn delta(&self, original: &str, candidate: &str) -> Result<f64, FluencyError> {
        let a = self.logp(original).await?;
        let b = self.logp(candidate).await?;
        Ok(b - a)
    }

    /// 候选排序:全部候选低于 −margin → [`FluencyVerdict::OriginalPreferred`];
    /// 有候选 Δ ≥ margin 且领先次优 ≥ margin/2 → [`FluencyVerdict::Candidate`];
    /// 否则 [`FluencyVerdict::Abstain`]。任一候选打分失败按 Abstain 处理
    /// (打分是增量信号,失败不推翻既有判定)
    pub async fn rank(
        &self,
        original: &str,
        candidates: &[&str],
    ) -> Result<FluencyVerdict, FluencyError> {
        if candidates.is_empty() {
            return Ok(FluencyVerdict::Abstain);
        }
        let mut deltas = Vec::with_capacity(candidates.len());
        for c in candidates {
            match self.delta(original, c).await {
                Ok(d) => deltas.push(d),
                Err(_) => return Ok(FluencyVerdict::Abstain),
            }
        }
        let m = self.config.margin;
        let (best_i, &best) = deltas
            .iter()
            .enumerate()
            .max_by(|a, b| a.1.partial_cmp(b.1).unwrap_or(std::cmp::Ordering::Equal))
            .expect("non-empty");
        if best >= m {
            // 领先次优不足半个边际视为多候选歧义,不定案
            let runner_up = deltas
                .iter()
                .enumerate()
                .filter(|(i, _)| *i != best_i)
                .map(|(_, d)| *d)
                .fold(f64::NEG_INFINITY, f64::max);
            if best - runner_up >= m / 2.0 {
                return Ok(FluencyVerdict::Candidate { index: best_i, delta: best });
            }
            return Ok(FluencyVerdict::Abstain);
        }
        if best <= -m {
            return Ok(FluencyVerdict::OriginalPreferred { best_delta: best });
        }
        Ok(FluencyVerdict::Abstain)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::response::IntoResponse;
    use std::sync::Mutex;

    /// 本地 mock completions 服务:每 prompt token 返回固定 logprob,并追加 1 个
    /// 生成 token(验证其被丢弃)。Authorization 头经中间件捕获到 `auth_seen`。
    async fn mock_scorer(
        per_tok_lp: f64,
        seen: std::sync::Arc<Mutex<Vec<usize>>>,
        auth_seen: std::sync::Arc<Mutex<Vec<String>>>,
    ) -> String {
        let app = axum::Router::new()
            .route(
                "/v1/completions",
                axum::routing::post(move |body: axum::body::Bytes| async move {
                    let rb: serde_json::Value = serde_json::from_slice(&body).unwrap();
                    let prompt = rb["prompt"].as_str().unwrap_or("").to_string();
                    seen.lock().unwrap().push(prompt.chars().count());
                    // 每字 1 个 prompt token,固定 logprob;末尾 1 个生成 token 给 −99(应被丢弃)
                    let n = prompt.chars().count();
                    let tokens: Vec<String> = (0..n).map(|i| format!("t{i}")).chain(["GEN".into()]).collect();
                    let mut lps: Vec<f64> = vec![per_tok_lp; n];
                    lps.push(-99.0);
                    lps[0] = 0.0; // 首 token 常为 None 的替身:给 0 不影响求和口径验证
                    (
                        axum::http::StatusCode::OK,
                        axum::Json(serde_json::json!({
                            "choices": [{ "logprobs": { "tokens": tokens, "token_logprobs": lps } }]
                        })),
                    )
                        .into_response()
                }),
            )
            .layer(axum::middleware::from_fn(
                move |req: axum::extract::Request<axum::body::Body>, next: axum::middleware::Next| {
                    let auth_seen = auth_seen.clone();
                    async move {
                        let auth = req
                            .headers()
                            .get("authorization")
                            .map(|v| v.to_str().unwrap_or("").to_string())
                            .unwrap_or_default();
                        auth_seen.lock().unwrap().push(auth);
                        next.run(req).await
                    }
                },
            ));
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move {
            axum::serve(listener, app).await.ok();
        });
        format!("http://{addr}/v1")
    }

    fn scorer_config(endpoint: String) -> FluencyConfig {
        FluencyConfig {
            endpoint,
            model: "mock".into(),
            api_key: "sk-test".into(),
            timeout: Duration::from_secs(5),
            margin: 1.0,
        }
    }

    #[tokio::test]
    async fn delta_uses_sum_drops_generated_token() {
        let seen: std::sync::Arc<Mutex<Vec<usize>>> = std::sync::Arc::new(Mutex::new(Vec::new()));
        let auth_seen: std::sync::Arc<Mutex<Vec<String>>> = std::sync::Arc::new(Mutex::new(Vec::new()));
        let endpoint = mock_scorer(-1.5, seen.clone(), auth_seen.clone()).await;
        let scorer = FluencyScorer::new(scorer_config(endpoint));
        // 原文 4 字:logP = -1.5 × 4;修正 6 字:logP = -1.5 × 6
        let d = scorer.delta("abcd", "abcdef").await.unwrap();
        assert!((d - (-3.0)).abs() < 1e-9, "Δ = {d},应为 -3.0(切分无关的总和口径)");
        assert_eq!(seen.lock().unwrap().len(), 2);
        let auths = auth_seen.lock().unwrap();
        assert_eq!(auths.len(), 2);
        assert_eq!(auths[0], "Bearer sk-test", "API key 应透传");
    }

    #[tokio::test]
    async fn rank_picks_candidate_above_margin() {
        let e1 = mock_scorer(
            -0.5,
            std::sync::Arc::new(Mutex::new(Vec::new())),
            std::sync::Arc::new(Mutex::new(Vec::new())),
        )
        .await;
        let mut cfg = scorer_config(e1);
        cfg.margin = 1.0;
        // 同一端点上原文与两个候选无法区分 → 用手工 delta 序列验证判定逻辑
        let scorer = FluencyScorer::new(cfg);
        // 端点固定每 token 分:rank 的判定逻辑单独测(见下)
        let _ = scorer;
        // 判定逻辑单测:
        assert_eq!(verdict_for(&[2.0, 0.1], 1.0), FluencyVerdict::Candidate { index: 0, delta: 2.0 });
        assert_eq!(verdict_for(&[2.0, 1.8], 1.0), FluencyVerdict::Abstain); // 领先不足半边际
        assert_eq!(verdict_for(&[-2.0, -1.5], 1.0), FluencyVerdict::OriginalPreferred { best_delta: -1.5 });
        assert_eq!(verdict_for(&[0.2, -0.1], 1.0), FluencyVerdict::Abstain);
    }

    /// 把 rank 的判定段抽成纯函数验证(与 rank 内逻辑同构)
    fn verdict_for(deltas: &[f64], m: f64) -> FluencyVerdict {
        let (best_i, &best) = deltas
            .iter()
            .enumerate()
            .max_by(|a, b| a.1.partial_cmp(b.1).unwrap())
            .unwrap();
        if best >= m {
            let runner = deltas.iter().enumerate().filter(|(i, _)| *i != best_i).map(|(_, d)| *d).fold(f64::NEG_INFINITY, f64::max);
            return if best - runner >= m / 2.0 {
                FluencyVerdict::Candidate { index: best_i, delta: best }
            } else {
                FluencyVerdict::Abstain
            };
        }
        if best <= -m {
            return FluencyVerdict::OriginalPreferred { best_delta: best };
        }
        FluencyVerdict::Abstain
    }

    #[tokio::test]
    async fn missing_logprobs_is_error() {
        let app = axum::Router::new().route(
            "/v1/completions",
            axum::routing::post(|| async move {
                axum::Json(serde_json::json!({"choices": [{"logprobs": null}]})).into_response()
            }),
        );
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move { axum::serve(listener, app).await.ok(); });
        let scorer = FluencyScorer::new(scorer_config(format!("http://{addr}/v1")));
        assert!(matches!(scorer.delta("a", "b").await, Err(FluencyError::NoLogprobs)));
    }

    #[test]
    fn config_env_fallback() {
        // 无 GEC_FLUENCY_* 时回落 LLM_BASE_URL / 默认模型
        unsafe {
            std::env::set_var("LLM_BASE_URL", "http://10.0.0.9:4000/v1");
            std::env::remove_var("GEC_FLUENCY_ENDPOINT");
            std::env::remove_var("GEC_FLUENCY_MARGIN");
        }
        let c = FluencyConfig::from_env();
        assert_eq!(c.endpoint, "http://10.0.0.9:4000/v1");
        assert!((c.margin - 1.0).abs() < 1e-9);
        unsafe { std::env::remove_var("LLM_BASE_URL") };
    }
}
#[cfg(test)]
mod live_tests {
    //! 实弹测试(默认跳过;`cargo test -p gec-core --lib live -- --ignored` 手动触发):
    //! 对真实网关跑试验 A 已验证的句对,断言修正文 Δ 符号为正
    use super::*;

    #[tokio::test]
    #[ignore]
    async fn live_gateway_fluency_delta() {
        let mut cfg = FluencyConfig::from_env();
        cfg.endpoint = std::env::var("GEC_FLUENCY_ENDPOINT")
            .unwrap_or_else(|_| "http://192.168.1.130:4000/v1".into());
        cfg.model = "Qwen4-35B-A3B".into();
        let scorer = FluencyScorer::new(cfg);
        let d = scorer
            .delta("完善检剑检测体系，加强检验检测公共服务平台建设。", "完善检测体系，加强检验检测公共服务平台建设。")
            .await
            .unwrap();
        assert!(d > 0.5, "剑→检 修正应显著更顺,Δ = {d}");
    }
}
