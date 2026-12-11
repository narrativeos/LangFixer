pub(crate) fn eval_endpoint() -> String {
    std::env::var("GEC_EVAL_ENDPOINT")
        .map(|s| s.trim_end_matches('/').to_string())
        .unwrap_or_else(|_| "http://127.0.0.1:4807".to_string())
}

async fn eval_forward(
    method: &str,
    path: &str,
    body: Option<&serde_json::Value>,
    timeout: std::time::Duration,
) -> Result<serde_json::Value, String> {
    let client = reqwest::Client::builder()
        .timeout(timeout)
        .build()
        .map_err(|e| format!("HTTP 客户端构建失败: {e}"))?;
    let mut req = client.request(
        method
            .parse::<reqwest::Method>()
            .map_err(|e| e.to_string())?,
        format!("{}{}", eval_endpoint(), path),
    );
    if let Some(b) = body {
        req = req.json(b);
    }
    let resp = req.send().await.map_err(|e| {
        format!("测评服务未运行（{path} 不可达：{e}；启动：cd datasets && python eval_server.py）")
    })?;
    let (code, body) = (resp.status(), resp.json::<serde_json::Value>().await);
    let body = body.map_err(|e| format!("测评服务响应解析失败: {e}"))?;
    if !code.is_success() {
        let msg = body
            .get("detail")
            .and_then(|v| v.as_str())
            .or_else(|| body.get("error").and_then(|v| v.as_str()))
            .unwrap_or("评测请求失败");
        return Err(format!("{msg}（HTTP {code}）"));
    }
    Ok(body)
}

/// 测评中心：发起评测（转发测评服务 POST /eval/run；body 透传）
#[tauri::command]
pub async fn run_eval(body: serde_json::Value) -> Result<serde_json::Value, String> {
    eval_forward(
        "POST",
        "/eval/run",
        Some(&body),
        std::time::Duration::from_secs(30),
    )
    .await
}

/// 测评中心：任务进度（转发 GET /eval/job/:id）
#[tauri::command]
pub async fn eval_job(id: String) -> Result<serde_json::Value, String> {
    eval_forward(
        "GET",
        &format!("/eval/job/{id}"),
        None,
        std::time::Duration::from_secs(10),
    )
    .await
}

/// 测评中心：历史报告列表（转发 GET /eval/reports）
#[tauri::command]
pub async fn list_eval_reports() -> Result<serde_json::Value, String> {
    eval_forward(
        "GET",
        "/eval/reports",
        None,
        std::time::Duration::from_secs(10),
    )
    .await
}

/// 测评中心：离线臂任务包导出（转发 POST /eval/offline/export；body 透传）
#[tauri::command]
pub async fn offline_export(body: serde_json::Value) -> Result<serde_json::Value, String> {
    eval_forward(
        "POST",
        "/eval/offline/export",
        Some(&body),
        std::time::Duration::from_secs(30),
    )
    .await
}

/// 测评中心：离线臂交付物回收（转发 POST /eval/offline/ingest；body 透传，含 base64）
#[tauri::command]
pub async fn offline_ingest(body: serde_json::Value) -> Result<serde_json::Value, String> {
    eval_forward(
        "POST",
        "/eval/offline/ingest",
        Some(&body),
        std::time::Duration::from_secs(60),
    )
    .await
}

/// 测评中心：离线任务包台账（转发 GET /eval/offline/runs）
#[tauri::command]
pub async fn offline_runs() -> Result<serde_json::Value, String> {
    eval_forward(
        "GET",
        "/eval/offline/runs",
        None,
        std::time::Duration::from_secs(10),
    )
    .await
}

/// 测评中心：离线任务包下载（转发 GET /eval/offline/package/:id）。
/// `eval_forward` 只解析 JSON 体；task.docx 是文件流，单独取字节，按 media 侧
/// 口径回 `{ content_type, data_b64 }`（web 端 `b64ToBlob` 抹平传输差异）。
#[tauri::command]
pub async fn offline_package(orun_id: String) -> Result<serde_json::Value, String> {
    use base64::Engine as _;
    let client = reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(60))
        .build()
        .map_err(|e| format!("HTTP 客户端构建失败: {e}"))?;
    let url = format!("{}/eval/offline/package/{}", eval_endpoint(), orun_id);
    let resp = client.get(&url).send().await.map_err(|e| {
        format!("测评服务未运行（{url} 不可达：{e}；启动：cd datasets && python eval_server.py）")
    })?;
    let status = resp.status();
    let content_type = resp
        .headers()
        .get(reqwest::header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("application/vnd.openxmlformats-officedocument.wordprocessingml.document")
        .to_string();
    let bytes = resp
        .bytes()
        .await
        .map_err(|e| format!("读取任务包失败: {e}"))?;
    if !status.is_success() {
        let msg = serde_json::from_slice::<serde_json::Value>(&bytes)
            .ok()
            .and_then(|v| v.get("detail").and_then(|d| d.as_str()).map(String::from))
            .unwrap_or("任务包下载失败".to_string());
        return Err(format!("{msg}（HTTP {status}）"));
    }
    Ok(serde_json::json!({
        "content_type": content_type,
        "data_b64": base64::engine::general_purpose::STANDARD.encode(&bytes),
        "size_bytes": bytes.len(),
    }))
}

/// 测评中心：报告详情（转发 GET /eval/report/:id）
#[tauri::command]
pub async fn get_eval_report(id: String) -> Result<serde_json::Value, String> {
    eval_forward(
        "GET",
        &format!("/eval/report/{id}"),
        None,
        std::time::Duration::from_secs(10),
    )
    .await
}
