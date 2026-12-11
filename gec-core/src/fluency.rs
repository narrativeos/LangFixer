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

/// 定案边际缺省(nat;试验校准值,CSCDNS 1500 对 89% 命中口径)
pub const DEFAULT_MARGIN: f64 = 1.0;

/// ⑤ 通道生产开关:缺省**开**(2026-12-12 生产启用定案,A/B 见
/// `tools/rerank-vs-fluency/RESULTS.md`),`GEC_FLUENCY_ENABLED=0/false` 显式关闭。
/// 引擎门控与 API 层(是否随 level 1 挂 LLM 引擎)共用此判定。
pub fn enabled() -> bool {
    std::env::var("GEC_FLUENCY_ENABLED")
        .map(|v| v != "0" && v != "false")
        .unwrap_or(true)
}

/// 读 `GEC_FLUENCY_MARGIN` 覆盖值(nat,须 > 0);未设 / 非法 → [`None`]
/// (= 用 [`DEFAULT_MARGIN`] 试验校准值)。配置解析与 [`FluencyConfig::from_env`] 同口径。
pub fn env_margin() -> Option<f64> {
    std::env::var("GEC_FLUENCY_MARGIN")
        .ok()
        .and_then(|v| v.trim().parse::<f64>().ok())
        .filter(|v| *v > 0.0)
}

/// ⑤ 设置界面展示用的生效端点 / 模型(`GEC_FLUENCY_ENDPOINT / MODEL` 覆盖 >
/// 主 LLM 端点基线;api-server 与桌面端设置屏共用,避免两端实现漂移)
pub fn effective_endpoint_model(llm_base_url: &str, llm_model: &str) -> (String, String) {
    let env_set = |k: &str| {
        std::env::var(k)
            .ok()
            .map(|v| v.trim().to_string())
            .filter(|v| !v.is_empty())
    };
    (
        env_set("GEC_FLUENCY_ENDPOINT").unwrap_or_else(|| llm_base_url.to_string()),
        env_set("GEC_FLUENCY_MODEL").unwrap_or_else(|| llm_model.to_string()),
    )
}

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
        Self { endpoint, model, api_key, timeout, margin: env_margin().unwrap_or(DEFAULT_MARGIN) }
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

    /// ⑤ 打分端点独立配置(生产路径,2026-12-12 核查修复):基线是 LLM 引擎
    /// (设置面)端点;`GEC_FLUENCY_ENDPOINT / MODEL / API_KEY / TIMEOUT_SECS`
    /// 显式设置时覆盖对应字段,未设 / 空白 = 保持引擎配置(文档口径:缺省回落
    /// 主 LLM 端点)。定案边际不在覆盖范围(调用方已用 [`env_margin`] 处理)。
    pub fn with_env_overrides(mut self) -> Self {
        let env_set = |k: &str| {
            std::env::var(k)
                .ok()
                .map(|v| v.trim().to_string())
                .filter(|v| !v.is_empty())
        };
        if let Some(v) = env_set("GEC_FLUENCY_ENDPOINT") {
            self.config.endpoint = v;
        }
        if let Some(v) = env_set("GEC_FLUENCY_MODEL") {
            self.config.model = v;
        }
        if let Some(v) = env_set("GEC_FLUENCY_API_KEY") {
            self.config.api_key = v;
        }
        if let Some(t) = env_set("GEC_FLUENCY_TIMEOUT_SECS")
            .and_then(|v| v.parse::<u64>().ok())
            .filter(|v| *v >= 5)
        {
            self.config.timeout = Duration::from_secs(t);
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

/// 复核报告(阶段事件 / 日志用)
#[derive(Debug, Clone, Default, serde::Serialize)]
pub struct FluencyReviewReport {
    /// 实际打分数(去重后)
    pub scored: usize,
    /// 因「原文更顺」被剔错的错误数
    pub dropped: usize,
    /// 打分失败按保留处理的数
    pub failed: usize,
    /// ⑤ 定案数(最优候选 Δ ≥ margin,纯查分即可采纳,无需 LLM 复查)
    pub settled: usize,
    /// 灰区数(0 < Δ ≤ margin → ⑤ 复查路由送 LLM 定向复查)
    pub gray: usize,
    /// 多候选按 fluency 重排的错误数(fluency 独占排序位)
    pub ranked: usize,
    /// 灰区错误的原文 span(字节偏移;送定向 LLM 复查前由调用方合并去重)
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub gray_spans: Vec<[usize; 2]>,
}

/// ⑤ 流畅性复核 + 排序(生产默认通道;A/B 定案见 `tools/rerank-vs-fluency/RESULTS.md`):
/// 对带修正 / 带多候选的错误逐个验分——
/// - Δ ≤ −margin →「原文更顺」剔错;
/// - 最优候选 Δ ≥ margin → 定案(纯查分采纳,无需 LLM 复查);
/// - 0 < Δ ≤ margin → 灰区,span 记入报告(调用方 ⑤ 复查路由送 LLM 定向复查);
/// - 多候选(`suggestions` ≥ 2 且打分成功 ≥ 2)→ 按 fluency Δ 降序**重排**
///   候选(fluency 独占排序位),`correction` 同步为最优候选。
///
/// 打分对 = 错误所在**句**的原文 vs 把 span 替换为候选后的句子
///(句级打分即试验 A 验证过的口径;span 不在任何句内时退化为
/// `original` vs 候选 短文本对)。(原文, 候选文) 相同的对共享一次打分。
/// 打分失败 / 无 logprobs 一律保留(增量信号不推翻既有判定)。
pub async fn review_errors(
    scorer: &FluencyScorer,
    text: &str,
    errors: &mut Vec<shared_model::Error>,
) -> FluencyReviewReport {
    use std::collections::HashMap;
    let mut report = FluencyReviewReport::default();
    let sentences = crate::knowledge_recall::split_sentences(text);
    // 句表:包含 span 起点的句(字节偏移语义一致)
    let containing = |start: usize| {
        sentences
            .iter()
            .find(|(_, s, e)| *s <= start && start < *e)
            .map(|(s, s0, e0)| (s.clone(), *s0, *e0))
    };
    // 候选的句级打分对(span 吸附 char 边界;吸附后退化为同点 → 无法句级打分)
    let sentence_pair = |err: &shared_model::Error, candidate: &str| -> Option<(String, String)> {
        match containing(err.span[0]) {
            Some((sentence, s0, _)) => {
                let snap_floor = |i: usize| {
                    let mut i = i.min(sentence.len());
                    while i > 0 && !sentence.is_char_boundary(i) { i -= 1; }
                    i
                };
                let rel = snap_floor(err.span[0].saturating_sub(s0));
                let rel_end = snap_floor((err.span[1].saturating_sub(s0)).min(sentence.len()));
                if rel_end <= rel {
                    return None;
                }
                let mut fixed_sentence = String::with_capacity(sentence.len());
                fixed_sentence.push_str(&sentence[..rel]);
                fixed_sentence.push_str(candidate);
                fixed_sentence.push_str(&sentence[rel_end..]);
                Some((sentence, fixed_sentence))
            }
            None => Some((err.original.clone(), candidate.to_string())),
        }
    };
    let margin = scorer.config.margin;
    let mut cache: HashMap<(String, String), f64> = HashMap::new();
    let mut drop_mask = vec![false; errors.len()];
    for (i, err) in errors.iter_mut().enumerate() {
        // 候选表 = correction(即 suggestions[0])+ suggestions 去重、剔与原文全等
        // (持有 String 所有权:后续重排会变更 err,引用会被借折)
        let mut cands: Vec<String> = Vec::new();
        if let Some(c) = err.correction.as_deref() {
            if c != err.original && !cands.iter().any(|t| t == c) {
                cands.push(c.to_string());
            }
        }
        for s in &err.suggestions {
            let t = s.text.as_str();
            if !t.is_empty() && t != err.original && !cands.iter().any(|u| u == t) {
                cands.push(t.to_string());
            }
        }
        if cands.is_empty() {
            continue;
        }
        // 逐候选打分(去重缓存);全部失败 → 保留不推翻
        let mut scored: Vec<(usize, f64)> = Vec::with_capacity(cands.len()); // (候选下标, Δ)
        for (ci, c) in cands.iter().enumerate() {
            let Some((orig, fixed)) = sentence_pair(err, c) else { continue };
            let key = (orig.clone(), fixed.clone());
            let delta = match cache.get(&key) {
                Some(d) => *d,
                None => match scorer.delta(&orig, &fixed).await {
                    Ok(d) => { report.scored += 1; d }
                    Err(_) => { report.failed += 1; continue }
                },
            };
            cache.insert(key, delta);
            scored.push((ci, delta));
        }
        if scored.is_empty() {
            continue;
        }
        // 排序位(fluency 独占):多候选打分成功 ≥ 2 → suggestions 按 Δ 降序重排,
        // correction 同步为最优候选;未打分的候选视为最差(Δ = −∞)沉底
        if scored.len() >= 2 && err.suggestions.len() >= 2 {
            let delta_of = |s: &shared_model::Suggestion| -> f64 {
                scored
                    .iter()
                    .find(|(ci, _)| cands.get(*ci).is_some_and(|u| u == &s.text))
                    .map(|(_, d)| *d)
                    .unwrap_or(f64::NEG_INFINITY)
            };
            err.suggestions.sort_by(|a, b| delta_of(b).partial_cmp(&delta_of(a)).unwrap_or(std::cmp::Ordering::Equal));
            if let Some(best) = err.suggestions.first() {
                err.correction = Some(best.text.clone());
            }
            report.ranked += 1;
        }
        let &(bi, bd) = scored
            .iter()
            .max_by(|a, b| a.1.partial_cmp(&b.1).unwrap_or(std::cmp::Ordering::Equal))
            .expect("non-empty");
        if bd <= -margin {
            drop_mask[i] = true;
            report.dropped += 1;
            tracing::info!(
                error_type = %err.error_type,
                source = err.source.as_deref().unwrap_or("?"),
                original = %err.original,
                correction = %cands[bi],
                delta = bd,
                "⑤ 流畅性复核:原文更顺,剔错(候选存疑)"
            );
        } else if bd >= margin {
            report.settled += 1;
        } else {
            // 灰区 → ⑤ 复查路由(调用方在 ③ LLM 未跑时送定向复查)
            report.gray += 1;
            report.gray_spans.push(err.span);
        }
    }
    if report.dropped > 0 {
        let mut kept = Vec::with_capacity(errors.len() - report.dropped);
        for (i, err) in std::mem::take(errors).into_iter().enumerate() {
            if !drop_mask[i] {
                kept.push(err);
            }
        }
        *errors = kept;
    }
    report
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

    #[tokio::test]
    async fn review_errors_drops_original_preferred() {
        // 每 token logprob = -1.0:2 字换 6 字 → 修正句多 4 token → Δ=-4 ≤ -margin 剔错;
        // 等长替换 → Δ=0 → 灰区保留(负 logprob 下修正句越短 Δ 越正——剔错方向是「变差」)
        let endpoint = mock_scorer(
            -1.0,
            std::sync::Arc::new(Mutex::new(Vec::new())),
            std::sync::Arc::new(Mutex::new(Vec::new())),
        )
        .await;
        let scorer = FluencyScorer::new(scorer_config(endpoint));
        let text = "abcdef ghij.";
        let mut errors = vec![
            // 2 字换 6 字 → 句多 4 token → Δ=-4 剔错
            shared_model::Error::new(
                "zh", "spelling", 0.9, [0, 2], "ab", Some("xxxxxx".into()), "加长修正",
            ),
            // 等长替换 → Δ=0 → 灰区保留
            shared_model::Error::new(
                "zh", "spelling", 0.9, [8, 9], "i", Some("k".into()), "替换修正",
            ),
            // 无修正 → 不参与复核
            shared_model::Error::new(
                "zh", "grammar", 0.9, [4, 5], "e", None, "无修正",
            ),
        ];
        let report = review_errors(&scorer, text, &mut errors).await;
        assert_eq!(report.dropped, 1);
        // 等长替换 → Δ=0 → 灰区(⑤ 复查路由候选)
        assert_eq!(report.gray, 1);
        assert_eq!(report.gray_spans, vec![[8, 9]]);
        // 带修正且被复核的错误只剩等长替换那条;无修正的原样保留
        assert_eq!(errors.len(), 2);
        assert_eq!(errors[0].original, "i");
        assert_eq!(errors[1].correction, None);
    }

    #[tokio::test]
    async fn review_errors_ranks_suggestions_by_fluency() {
        // 每 token logprob = -1.0:suggestion A 把 2 字换 4 字 → 句 +2 token → Δ=-2;
        // suggestion B 等长替换 → Δ=0。margin 1.0:无人超 +1.0 / 无人 ≤ -1.0 → 灰区,
        // 但多候选应被重排:B(Δ=0) 升首,correction 同步为 B(不剔错)
        let endpoint = mock_scorer(
            -1.0,
            std::sync::Arc::new(std::sync::Mutex::new(Vec::new())),
            std::sync::Arc::new(std::sync::Mutex::new(Vec::new())),
        )
        .await;
        let scorer = FluencyScorer::new(scorer_config(endpoint));
        let text = "abcdef ghij.";
        let mut errors = vec![shared_model::Error::new(
            "zh", "spelling", 0.9, [0, 2], "ab", Some("cdef".into()), "加长候选(A,应沉底)",
        )];
        // 追加两个候选(与 correction 同文的首建议 + 等长替换 Δ=0 更顺者):
        // 候选表去重后 ["cdef"(correction/suggestions[0]), "cd"]
        errors[0].suggestions.push(shared_model::Suggestion::new("cdef", 0.7));
        errors[0].suggestions.push(shared_model::Suggestion::new("cd", 0.5));
        let report = review_errors(&scorer, text, &mut errors).await;
        assert_eq!(report.dropped, 0);
        assert_eq!(report.ranked, 1, "两候选均打分成功应计入重排");
        assert_eq!(report.gray, 1);
        // 重排后:更顺的 "cd" 升首,correction 同步;A 沉底
        assert_eq!(errors[0].suggestions[0].text, "cd");
        assert_eq!(errors[0].correction.as_deref(), Some("cd"));
    }

    #[tokio::test]
    async fn review_errors_keeps_on_scorer_failure() {
        // 端点回 null logprobs → 全部打分失败但错误全保留(增量信号不推翻判定)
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
        let mut errors = vec![shared_model::Error::new(
            "zh", "spelling", 0.9, [0, 2], "ab", Some("cd".into()), "替换修正",
        )];
        let report = review_errors(&scorer, "abcdef", &mut errors).await;
        assert_eq!(report.failed, 1);
        assert_eq!(report.dropped, 0);
        assert_eq!(errors.len(), 1);
    }

    #[test]
    fn env_overrides_prefer_fluency_vars() {
        // 生产路径覆盖:显式设置覆盖引擎基线,未设字段保持基线
        unsafe {
            std::env::set_var("GEC_FLUENCY_MODEL", "f-model");
            std::env::set_var("GEC_FLUENCY_TIMEOUT_SECS", "90");
            std::env::remove_var("GEC_FLUENCY_ENDPOINT");
            std::env::remove_var("GEC_FLUENCY_API_KEY");
        }
        let base = FluencyConfig {
            endpoint: "http://engine-base/v1".into(),
            model: "engine-model".into(),
            api_key: "engine-key".into(),
            timeout: Duration::from_secs(45),
            margin: 2.0,
        };
        let s = FluencyScorer::new(base).with_env_overrides();
        assert_eq!(s.config.endpoint, "http://engine-base/v1"); // 未设 → 保持基线
        assert_eq!(s.config.model, "f-model");
        assert_eq!(s.config.api_key, "engine-key");
        assert_eq!(s.config.timeout, Duration::from_secs(90));
        assert!((s.config.margin - 2.0).abs() < 1e-9); // 边际不被覆盖
        unsafe {
            std::env::remove_var("GEC_FLUENCY_MODEL");
            std::env::remove_var("GEC_FLUENCY_TIMEOUT_SECS");
        }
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
    //! 对真实网关跑试验 A 已验证的句对,断言修正文 Δ 符号为正;
    //! 并在完整级联(CascadeDetector + 真 LLM 引擎)上验证 ⑤ 流畅性复核的
    //! 剔错/保留行为。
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

    /// 固定错误集的假规则引擎(级联实弹用)
    struct FixedRule(Vec<shared_model::Error>);

    #[async_trait::async_trait]
    impl crate::detector::GECDetector for FixedRule {
        fn language(&self) -> &str {
            "zh"
        }
        async fn detect(&self, _text: &str) -> Result<Vec<shared_model::Error>, crate::detector::DetectorError> {
            Ok(self.0.clone())
        }
    }

    #[tokio::test]
    #[ignore]
    async fn live_cascade_fluency_review() {
        let base = std::env::var("GEC_FLUENCY_ENDPOINT")
            .unwrap_or_else(|_| "http://192.168.1.130:4000/v1".into());
        let key = std::env::var("GEC_FLUENCY_API_KEY").unwrap_or_default();
        let llm_cfg = crate::llm::LlmDetectConfig::from_parts(
            base, key, "Qwen4-35B-A3B", 60, "s", "u",
        );
        let llm = crate::llm::LlmGecEngine::new("zh", llm_cfg);
        let text = "完善检剑检测体系，加强检验检测公共服务平台建设。";
        // 完善=bytes 0..6 检剑=6..12 检测=12..18
        let rule = FixedRule(vec![
            // 检剑→检测:试验验证 Δ 为正 → 应保留
            shared_model::Error::new(
                "zh", "spelling", 0.9, [6, 12], "检剑", Some("检测".into()), "剑→测",
            ),
            // 检测→检测检测:句加长 2 字 → Δ 显著为负 → 应被 ⑤ 剔错
            shared_model::Error::new(
                "zh", "spelling", 0.9, [12, 18], "检测", Some("检测检测".into()), "加长对照",
            ),
        ]);
        let engine = crate::engine::CascadeDetector::new(
            "zh",
            std::sync::Arc::new(rule),
            None,
        );
        use crate::engine::GecEngine;
        let outcome = engine
            .detect_level(text, 1, false, Some(&llm))
            .await
            .unwrap();
        let kept: Vec<&str> = outcome
            .errors
            .iter()
            .filter_map(|e| e.correction.as_deref())
            .collect();
        assert!(kept.contains(&"检测"), "好修正应被保留,实得 {kept:?}");
        assert!(
            !kept.contains(&"检测检测"),
            "差修正应被 ⑤ 剔错,实得 {kept:?}"
        );
        assert!(
            outcome.layers.iter().any(|l| l.layer == shared_model::sources::FLUENCY),
            "⑤ 应入 layers 账本"
        );
    }
}
