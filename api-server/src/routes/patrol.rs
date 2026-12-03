//! 站点巡检只读视图（site-patrol 数据文件，见 docs/SITE_PATROL.md）。
//!
//! 边界：巡检抓取由 site-patrol CLI 执行——面板发起的「巡检任务」也只是
//! api-server 后台 spawn 同一个 CLI（POST /patrol/run），不另实现抓取；
//! 导出仍只走 CLI。state/reports 只读；写面（登记/发起/取消）均走
//! `guard_settings_write`，与设置写入同一授权口径。
//! 只出 url / sha / sig / 报告/任务日志等元数据，仓内本就没有页面正文，
//! 这里也不产正文。

use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};

use axum::Extension;
use axum::Json;
use axum::extract::{Path as AxPath, Query};
use chrono::Local;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::auth::{AuthContext, GatewayConfig};
use crate::routes::settings::guard_settings_write;

use super::ApiError;

/// 数据目录：与 site-patrol 同口径——LANGFIXER_PATROL_ROOT 可钉死，
/// 否则相对进程工作目录（dev 起在仓库根）；两边必须一致。
fn root() -> PathBuf {
    match std::env::var("LANGFIXER_PATROL_ROOT") {
        Ok(v) if !v.is_empty() => PathBuf::from(v),
        _ => PathBuf::from("patrol"),
    }
}

fn read_json(path: &Path) -> Option<Value> {
    fs::read_to_string(path)
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
}

fn sites_list() -> Vec<Value> {
    read_json(&root().join("sites.json"))
        .and_then(|v| v.as_array().cloned())
        .unwrap_or_default()
}

/// state 文件名直接由 domain 拼出——限定字符集挡住路径注入
fn safe_domain(d: &str) -> bool {
    !d.is_empty()
        && d.len() <= 253
        && d.chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_'))
}

fn sigs_of(page: &Value) -> Vec<String> {
    page.get("sigs")
        .and_then(Value::as_array)
        .map(|a| {
            a.iter()
                .filter_map(Value::as_str)
                .map(str::to_string)
                .collect()
        })
        .unwrap_or_default()
}

/// GET /patrol/sites —— 登记站点 + 各站巡检摘要（一页一呼，面板首屏用）
pub async fn sites() -> Json<Value> {
    let out: Vec<Value> = sites_list()
        .into_iter()
        .map(|s| {
            let domain = s
                .get("domain")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string();
            let st = if safe_domain(&domain) {
                read_json(&root().join("state").join(format!("{domain}.json")))
            } else {
                None
            };
            let summary = match st.as_ref().and_then(|st| st.get("pages")).and_then(Value::as_object) {
                Some(m) => json!({
                    "patrolled": true,
                    "pages": m.len(),
                    "pages_with_sig": m.values().filter(|p| !sigs_of(p).is_empty()).count(),
                    "sig_total": m.values().map(|p| sigs_of(p).len()).sum::<usize>(),
                    "resolved": st.as_ref().and_then(|st| st.get("resolved")).and_then(Value::as_array).map_or(0, |a| a.len()),
                    "last_run": st.as_ref().and_then(|st| st.get("last_run")).and_then(Value::as_str).unwrap_or(""),
                }),
                None => json!({"patrolled": false, "pages": 0, "pages_with_sig": 0, "sig_total": 0, "resolved": 0, "last_run": ""}),
            };
            json!({ "site": s, "summary": summary })
        })
        .collect();
    Json(json!({ "sites": out }))
}

/// POST /patrol/sites 请求体（字段与 site-patrol CLI `add` 一一对应）
#[derive(Debug, Deserialize)]
pub struct AddSiteReq {
    pub domain: String,
    #[serde(default)]
    pub scheme: String,
    #[serde(default)]
    pub shape: String,
    #[serde(default)]
    pub columns: Vec<String>,
    #[serde(default)]
    pub article_re: String,
    #[serde(default)]
    pub url_template: String,
    #[serde(default)]
    pub seeds: Vec<String>,
    #[serde(default)]
    pub id_range: Vec<u64>,
    #[serde(default)]
    pub max_pages: usize,
    #[serde(default)]
    pub authorized: bool,
    #[serde(default)]
    pub note: String,
}

/// 后台跑 site-patrol probe 判形（登记适配用：仅首页 + 必要时 1 栏目页）
async fn probe_site(domain: &str) -> Result<Value, ApiError> {
    let mut cmd = match patrol_cmd() {
        Some(PatrolCmd::Bin(p)) => {
            let mut c = tokio::process::Command::new(p);
            c.arg("probe").arg("--domain").arg(domain);
            c
        }
        Some(PatrolCmd::DevCargo) => {
            let mut c = tokio::process::Command::new("cargo");
            c.args([
                "run",
                "-q",
                "-p",
                "site-patrol",
                "--bin",
                "site-patrol",
                "--",
                "probe",
                "--domain",
            ]);
            c.arg(domain);
            c
        }
        None => {
            return Err(ApiError::Internal(
                "巡检程序未就绪，暂时无法探测站点".into(),
            ));
        }
    };
    // 服务端超时：CLI 内部单页 30s 超时管不到探测多页的累计
    let out = match tokio::time::timeout(
        std::time::Duration::from_secs(240),
        cmd.stdin(std::process::Stdio::null()).output(),
    )
    .await
    {
        Ok(r) => r.map_err(|e| ApiError::Internal(format!("站点探测启动失败: {e}")))?,
        Err(_) => return Err(ApiError::Internal("站点探测超时，稍后再试".into())),
    };
    let stdout = String::from_utf8_lossy(&out.stdout).trim().to_string();
    if out.status.success() {
        serde_json::from_str(&stdout)
            .map_err(|e| ApiError::Internal(format!("站点探测结果无法解析: {e}")))
    } else {
        let msg = serde_json::from_str::<Value>(&stdout)
            .ok()
            .and_then(|v| v.get("error").and_then(Value::as_str).map(str::to_string))
            .unwrap_or(stdout);
        // 裸域名打不开而带 www 的同站往往可达：直接给出改填建议
        let www_hint = if !domain.starts_with("www.") && msg.contains("首页不可达") {
            format!("；若该站网址带 www，可把站点域名改为 www.{domain} 再试")
        } else {
            String::new()
        };
        Err(ApiError::BadRequest(format!(
            "站点探测失败: {msg}{www_hint}；或在「高级选项」中手动选择站点类型"
        )))
    }
}

/// www 前缀等价比较用：去头 www. 后的裸域名
fn www_bare(d: &str) -> &str {
    d.strip_prefix("www.").unwrap_or(d)
}

/// POST /patrol/sites —— 登记巡检站点（追加写 patrol/sites.json，与 CLI 同形）。
/// 未指定形态（shape/columns/seeds/url_template 均空）时后台 spawn site-patrol
/// probe 自动判形；用户显式字段始终优先于探测结果。
/// 面板只做登记；抓取/巡检仍由 site-patrol CLI（或面板发起的任务）执行。
pub async fn add_site(
    Extension(ctx): Extension<AuthContext>,
    Extension(cfg): Extension<std::sync::Arc<GatewayConfig>>,
    Json(req): Json<AddSiteReq>,
) -> Result<Json<Value>, ApiError> {
    guard_settings_write(&ctx, &cfg)?;
    let domain = req.domain.trim().to_lowercase();
    if !safe_domain(&domain) {
        return Err(ApiError::BadRequest(
            "域名格式不正确（仅允许字母、数字、点、连字符、下划线）".into(),
        ));
    }
    let sites_path = root().join("sites.json");
    let mut sites = sites_list();
    // www 前缀等价：cfemg.cn 与 www.cfemg.cn 视作同一站，报错时报已登记的写法
    if let Some(dup) = sites.iter().find(|s| {
        s.get("domain")
            .and_then(Value::as_str)
            .is_some_and(|x| www_bare(x) == www_bare(&domain))
    }) {
        let existing = dup.get("domain").and_then(Value::as_str).unwrap_or(&domain);
        return Err(ApiError::Conflict(format!("该站点已登记：{existing}")));
    }
    const SHAPES: [&str; 3] = ["trs_index", "id_sweep", "link_seed"];
    let clean = |v: Vec<String>| -> Vec<String> {
        v.into_iter()
            .map(|x| x.trim().to_string())
            .filter(|x| !x.is_empty())
            .collect()
    };
    // 未给任何形态信息 → 探测适配（查重之后才取页，重复登记不白跑）
    let auto_probe = req.shape.trim().is_empty()
        && req.columns.is_empty()
        && req.seeds.is_empty()
        && req.url_template.trim().is_empty();
    let probe: Option<Value> = if auto_probe {
        Some(probe_site(&domain).await?)
    } else {
        None
    };
    let pick_str = |mine: &str, key: &str| -> String {
        if !mine.trim().is_empty() {
            return mine.trim().to_string();
        }
        probe
            .as_ref()
            .and_then(|p| p.get(key).and_then(Value::as_str))
            .unwrap_or_default()
            .to_string()
    };
    let pick_vec = |mine: Vec<String>, key: &str| -> Vec<String> {
        let mine = clean(mine);
        if !mine.is_empty() {
            return mine;
        }
        probe
            .as_ref()
            .and_then(|p| p.get(key).and_then(Value::as_array))
            .map(|a| {
                a.iter()
                    .filter_map(Value::as_str)
                    .map(str::to_string)
                    .collect()
            })
            .unwrap_or_default()
    };
    let shape = if auto_probe {
        pick_str("", "shape")
    } else if req.shape.trim().is_empty() {
        "trs_index".to_string()
    } else {
        req.shape.trim().to_string()
    };
    if !SHAPES.contains(&shape.as_str()) {
        return Err(ApiError::BadRequest(format!(
            "站点类型无法识别：{shape}（仅支持 {}）",
            SHAPES.join(" / ")
        )));
    }
    let url_template = pick_str(&req.url_template, "url_template");
    let req_seeds_empty = req.seeds.is_empty();
    let mut seeds = pick_vec(req.seeds, "seeds");
    let columns = pick_vec(req.columns, "columns");
    let id_range = if req.id_range.is_empty() {
        probe
            .as_ref()
            .and_then(|p| p.get("id_range").and_then(Value::as_array))
            .map(|a| a.iter().filter_map(Value::as_u64).collect())
            .unwrap_or_default()
    } else {
        req.id_range.clone()
    };
    if shape == "id_sweep" && (!url_template.contains("{id}") || id_range.len() != 2) {
        return Err(ApiError::BadRequest(
            "「编号遍历」需要填写含 {id} 的网址模板和编号范围（如 1,500）".into(),
        ));
    }
    if shape == "link_seed" && seeds.is_empty() {
        return Err(ApiError::BadRequest(
            "「链接抽取」需要至少填写一个列表页地址".into(),
        ));
    }
    if shape != "link_seed" && req_seeds_empty {
        seeds.clear(); // 探测附带的首页种子仅对 link_seed 有意义
    }
    let article_re = pick_str(&req.article_re, "article_re");
    let max_pages = if req.max_pages != 0 {
        req.max_pages
    } else {
        probe
            .as_ref()
            .and_then(|p| p.get("max_pages").and_then(Value::as_u64))
            .unwrap_or(0) as usize
    };
    let site = json!({
        "domain": domain,
        "scheme": pick_str(&req.scheme, "scheme"),
        "shape": shape,
        "columns": columns,
        "article_re": article_re,
        "url_template": url_template,
        "seeds": seeds,
        "id_range": id_range,
        "max_pages": max_pages,
        "authorized": req.authorized,
        "note": req.note.trim(),
        "added": Local::now().format("%Y-%m-%d").to_string(),
    });
    sites.push(site.clone());
    // 与 CLI save_sites 同形：to_string_pretty + 末尾换行
    fs::create_dir_all(root()).map_err(|e| ApiError::Internal(format!("创建目录失败: {e}")))?;
    fs::write(
        &sites_path,
        serde_json::to_string_pretty(&sites).map_err(|e| ApiError::Internal(e.to_string()))? + "\n",
    )
    .map_err(|e| ApiError::Internal(format!("写入 sites.json 失败: {e}")))?;
    Ok(Json(json!({
        "site": site,
        "probe_notes": probe.as_ref().and_then(|p| p.get("notes")).cloned().unwrap_or_else(|| json!([])),
    })))
}

/// GET /patrol/state?domain=D —— 单站逐页 sig 明细（须已登记）
pub async fn state(Query(q): Query<HashMap<String, String>>) -> Result<Json<Value>, ApiError> {
    let Some(domain) = q.get("domain") else {
        return Err(ApiError::BadRequest("缺少 domain".into()));
    };
    if !safe_domain(domain)
        || !sites_list()
            .iter()
            .any(|s| s.get("domain").and_then(Value::as_str) == Some(domain.as_str()))
    {
        return Err(ApiError::NotFound(format!("该站点尚未登记：{domain}")));
    }
    let Some(st) = read_json(&root().join("state").join(format!("{domain}.json"))) else {
        return Ok(Json(
            json!({ "domain": domain, "last_run": null, "resolved": [], "pages": [] }),
        ));
    };
    let mut pages: Vec<Value> = st
        .get("pages")
        .and_then(Value::as_object)
        .map(|m| {
            m.iter()
                .map(|(u, p)| {
                    let sigs = sigs_of(p);
                    json!({ "url": u, "n_sig": sigs.len(), "sigs": sigs, "sha": p.get("sha").and_then(Value::as_str).unwrap_or("") })
                })
                .collect()
        })
        .unwrap_or_default();
    pages.sort_by_key(|p| {
        p.get("n_sig")
            .and_then(Value::as_u64)
            .map_or(0, |n| 999_999 - n)
    });
    Ok(Json(json!({
        "domain": domain,
        "last_run": st.get("last_run").and_then(Value::as_str),
        "resolved": st.get("resolved").and_then(Value::as_array).map(|a| a.iter().filter_map(Value::as_str).collect::<Vec<_>>()),
        "pages": pages,
    })))
}

/// GET /patrol/page-issues?domain=D&url=U —— 单页现场重抓并出整改建议。
/// 与巡检同边界：正文不落盘，仅内存展示；要求站点已登记 + 已授权 +
/// url 主机与域名匹配，避免变成通用代理抓取入口。
pub async fn page_issues(
    Extension(ctx): Extension<AuthContext>,
    Extension(cfg): Extension<Arc<GatewayConfig>>,
    Query(q): Query<HashMap<String, String>>,
) -> Result<Json<Value>, ApiError> {
    guard_settings_write(&ctx, &cfg)?;
    let Some(domain) = q.get("domain") else {
        return Err(ApiError::BadRequest("缺少 domain".into()));
    };
    let domain = domain.trim().to_lowercase();
    let url = q.get("url").cloned().unwrap_or_default();
    if !safe_domain(&domain) {
        return Err(ApiError::BadRequest("域名格式不正确".into()));
    }
    if !(url.starts_with("http://") || url.starts_with("https://")) {
        return Err(ApiError::BadRequest(
            "url 需以 http:// 或 https:// 开头".into(),
        ));
    }
    let Some(site) = sites_list()
        .into_iter()
        .find(|s| s.get("domain").and_then(Value::as_str) == Some(domain.as_str()))
    else {
        return Err(ApiError::NotFound(format!("该站点尚未登记：{domain}")));
    };
    if site.get("authorized").and_then(Value::as_bool) != Some(true) {
        return Err(ApiError::Conflict(format!(
            "{domain} 尚未授权监测，无法查看页面内容"
        )));
    }
    let Some(host) = url_host(&url) else {
        return Err(ApiError::BadRequest("url 缺少域名".into()));
    };
    if host != domain && !host.ends_with(&format!(".{domain}")) {
        return Err(ApiError::BadRequest("只能查看该登记站点内的页面".into()));
    }
    let mut cmd = match patrol_cmd() {
        Some(PatrolCmd::Bin(p)) => {
            let mut c = tokio::process::Command::new(p);
            c.arg("page");
            c
        }
        Some(PatrolCmd::DevCargo) => {
            let mut c = tokio::process::Command::new("cargo");
            c.args([
                "run",
                "-q",
                "-p",
                "site-patrol",
                "--bin",
                "site-patrol",
                "--",
                "page",
            ]);
            c
        }
        None => {
            return Err(ApiError::Internal(
                "巡检程序未就绪，暂时无法查看页面".into(),
            ));
        }
    };
    cmd.args(["--url", &url, "--json"])
        .stdin(std::process::Stdio::null());
    let out = match tokio::time::timeout(std::time::Duration::from_secs(120), cmd.output()).await {
        Ok(r) => r.map_err(|e| ApiError::Internal(format!("页面查看启动失败: {e}")))?,
        Err(_) => return Err(ApiError::Internal("页面查看超时，稍后再试".into())),
    };
    let stdout = String::from_utf8_lossy(&out.stdout).trim().to_string();
    let parsed: Value = serde_json::from_str(&stdout)
        .map_err(|_| ApiError::Internal("页面查看结果无法解析".into()))?;
    if let Some(err) = parsed.get("error").and_then(Value::as_str) {
        return Err(ApiError::BadRequest(format!("页面抓取失败: {err}")));
    }
    Ok(Json(parsed))
}

/// 取 URL 的 host 段（去 scheme / userinfo / 端口 / 路径）
fn url_host(url: &str) -> Option<String> {
    let rest = url.split_once("://").map(|x| x.1)?;
    let authority = rest
        .split(['/', '?', '#'])
        .next()
        .filter(|s| !s.is_empty())?;
    let authority = authority.rsplit_once('@').map_or(authority, |x| x.1);
    let host = if let Some(h) = authority.strip_prefix('[') {
        h.get(..h.find(']')?)?
    } else {
        authority.split(':').next()?
    };
    (!host.is_empty()).then(|| host.to_lowercase())
}

/// GET /patrol/reports —— 历轮报告 id（新→旧）
pub async fn reports() -> Json<Value> {
    let mut runs: Vec<String> = fs::read_dir(root().join("reports")).map_or_else(
        |_| vec![],
        |rd| {
            rd.filter_map(|e| e.ok())
                .filter_map(|e| {
                    e.file_name()
                        .to_string_lossy()
                        .strip_suffix(".md")
                        .map(str::to_string)
                })
                .collect()
        },
    );
    runs.sort();
    runs.reverse();
    Json(json!({
        "reports": runs.iter().map(|r| json!({ "run": r })).collect::<Vec<_>>()
    }))
}

/// GET /patrol/report?run=R —— 某轮报告 md 原文
pub async fn report(Query(q): Query<HashMap<String, String>>) -> Result<Json<Value>, ApiError> {
    let Some(run) = q.get("run") else {
        return Err(ApiError::BadRequest("缺少 run".into()));
    };
    if run.is_empty() || !run.chars().all(|c| c.is_ascii_digit() || c == '-') {
        return Err(ApiError::BadRequest("run 形不合法".into()));
    }
    match fs::read_to_string(root().join("reports").join(format!("{run}.md"))) {
        Ok(md) => Ok(Json(json!({ "run": run, "md": md }))),
        Err(_) => Err(ApiError::NotFound(format!("报告不存在: {run}"))),
    }
}

// ---------------------------------------------------------------- 巡检后台任务
//
// 面板发起 = 后台 spawn site-patrol CLI（同一个执行体，不另实现抓取）。
// 任务表仅内存（服务重启即丢历史，但巡检结果照常落 patrol/ 文件不受影响）；
// 每任务保留逐页实时日志尾部，面板轮询展示。

const JOB_LOG_CAP: usize = 2000;
const JOB_KEEP: usize = 20;

#[derive(Clone, Serialize, Deserialize)]
struct PatrolJob {
    id: String,
    domain: String,
    /// running | done | failed | canceled | interrupted
    status: String,
    started_at: String,
    finished_at: Option<String>,
    exit_code: Option<i32>,
    log: Vec<String>,
    /// 面板已请求终止（子进程退出后据此判 canceled 而非 failed）
    cancel_requested: bool,
    /// 深度轮（spawn CLI 带 --deep）；定时调度永远 false
    #[serde(default)]
    deep: bool,
    pid: u32,
}

fn job_table() -> &'static Arc<Mutex<HashMap<String, PatrolJob>>> {
    static JOBS: OnceLock<Arc<Mutex<HashMap<String, PatrolJob>>>> = OnceLock::new();
    JOBS.get_or_init(|| {
        // 重启后从盘上恢复：上一世标 running 的任务不可能还有活进程，标中断
        let mut m: HashMap<String, PatrolJob> = fs::read_to_string(root().join("jobs.json"))
            .ok()
            .and_then(|s| serde_json::from_str(&s).ok())
            .unwrap_or_default();
        for j in m.values_mut() {
            if j.status == "running" {
                j.status = "interrupted".into();
                j.finished_at = Some(now_ts());
                j.log.clear();
            }
        }
        Arc::new(Mutex::new(m))
    })
}

/// 任务表落盘（temp+rename；日志不落盘）：重启不丢面板历史
fn persist_jobs() {
    let slim: HashMap<String, PatrolJob> = job_table()
        .lock()
        .unwrap()
        .iter()
        .map(|(k, j)| {
            let mut j = j.clone();
            j.log.clear();
            (k.clone(), j)
        })
        .collect();
    let p = root().join("jobs.json");
    if let Ok(s) = serde_json::to_string_pretty(&slim) {
        let tmp = root().join("jobs.json.tmp");
        let _ = fs::write(&tmp, s).and_then(|()| fs::rename(&tmp, &p));
    }
}

fn now_ts() -> String {
    Local::now().format("%Y-%m-%d %H:%M:%S").to_string()
}

fn job_view(j: &PatrolJob, with_log: bool, offset: usize) -> Value {
    let mut v = json!({
        "id": j.id,
        "domain": j.domain,
        "status": j.status,
        "started_at": j.started_at,
        "finished_at": j.finished_at,
        "exit_code": j.exit_code,
        "log_lines": j.log.len(),
        "deep": j.deep,
    });
    if with_log {
        v["log"] = json!(j.log.iter().skip(offset).cloned().collect::<Vec<_>>());
    }
    v
}

/// 定位 site-patrol 执行体：环境变量覆盖 → api-server 同目录兄弟二进制 →
/// dev 仓库内 cargo run（首次会先编译，稍慢）。
enum PatrolCmd {
    Bin(PathBuf),
    DevCargo,
}

fn patrol_cmd() -> Option<PatrolCmd> {
    if let Ok(p) = std::env::var("GEC_SITE_PATROL_BIN") {
        let p = PathBuf::from(p);
        if p.exists() {
            return Some(PatrolCmd::Bin(p));
        }
    }
    if let Ok(exe) = std::env::current_exe() {
        let sib = exe.parent()?.join("site-patrol");
        if sib.exists() {
            return Some(PatrolCmd::Bin(sib));
        }
    }
    if Path::new("target/debug/site-patrol").exists() || Path::new("Cargo.toml").exists() {
        return Some(PatrolCmd::DevCargo);
    }
    None
}

async fn read_lines<R: tokio::io::AsyncBufRead + Unpin + Send>(
    r: R,
    jobs: Arc<Mutex<HashMap<String, PatrolJob>>>,
    id: String,
) {
    use tokio::io::AsyncBufReadExt;
    let mut lines = r.lines();
    while let Ok(Some(line)) = lines.next_line().await {
        let mut js = jobs.lock().unwrap();
        if let Some(j) = js.get_mut(&id) {
            if j.log.len() >= JOB_LOG_CAP {
                let drop_n = j.log.len() - JOB_LOG_CAP + 1;
                j.log.drain(..drop_n);
                j.log.push("…（日志过长，早期行已省略）".into());
            }
            j.log.push(line);
        }
    }
}

/// POST /patrol/run {domain, deep?} —— 后台发起一轮巡检（仅 authorized 站点）；
/// deep=true 走服务端完整审校（费 LLM，面板侧二次确认过才到这里）
pub async fn run(
    Extension(ctx): Extension<AuthContext>,
    Extension(cfg): Extension<Arc<GatewayConfig>>,
    Json(req): Json<RunReq>,
) -> Result<Json<Value>, ApiError> {
    guard_settings_write(&ctx, &cfg)?;
    let domain = req.domain.trim().to_lowercase();
    if !safe_domain(&domain) {
        return Err(ApiError::BadRequest("domain 形不合法".into()));
    }
    let id = start_run(&domain, req.deep).await?;
    Ok(Json(json!({ "job_id": id, "status": "running" })))
}

/// 面板与定时调度共用：查站 → 查重入表 → spawn CLI → 后台收日志。
/// 调度侧固定 deep=false；深度只从面板 run 请求体进。
pub async fn start_run(domain: &str, deep: bool) -> Result<String, ApiError> {
    let site = sites_list()
        .into_iter()
        .find(|s| s.get("domain").and_then(Value::as_str) == Some(domain))
        .ok_or_else(|| ApiError::NotFound(format!("该站点尚未登记：{domain}")))?;
    if site.get("authorized").and_then(Value::as_bool) != Some(true) {
        return Err(ApiError::Conflict(format!(
            "{domain} 尚未授权监测，无法开始巡检"
        )));
    }
    let id = format!("patrol-{}", Local::now().format("%Y%m%d-%H%M%S"));
    {
        let mut js = job_table().lock().unwrap();
        if js
            .values()
            .any(|j| j.domain == domain && j.status == "running")
        {
            return Err(ApiError::Conflict(format!(
                "{domain} 已有巡检任务正在进行，请等待完成或先终止"
            )));
        }
        if js.len() >= JOB_KEEP {
            let mut done: Vec<(String, String)> = js
                .iter()
                .filter(|(_, j)| j.status != "running")
                .map(|(k, j)| (k.clone(), j.started_at.clone()))
                .collect();
            done.sort();
            for (k, _) in done.into_iter().take(js.len() - JOB_KEEP + 1) {
                js.remove(&k);
            }
        }
        js.insert(
            id.clone(),
            PatrolJob {
                id: id.clone(),
                domain: domain.to_string(),
                status: "running".into(),
                started_at: now_ts(),
                finished_at: None,
                exit_code: None,
                log: Vec::new(),
                cancel_requested: false,
                deep,
                pid: 0,
            },
        );
    }
    persist_jobs();
    let cmd = match patrol_cmd() {
        Some(c) => c,
        None => {
            job_table().lock().unwrap().get_mut(&id).unwrap().status = "failed".into();
            persist_jobs();
            return Err(ApiError::Internal(
                "巡检程序未就绪，暂时无法开始巡检".into(),
            ));
        }
    };
    let mut cmdx = match cmd {
        PatrolCmd::Bin(p) => {
            let mut c = tokio::process::Command::new(p);
            c.arg("run").arg("--domain").arg(&domain);
            c
        }
        PatrolCmd::DevCargo => {
            let mut c = tokio::process::Command::new("cargo");
            c.args([
                "run",
                "-q",
                "-p",
                "site-patrol",
                "--bin",
                "site-patrol",
                "--",
                "run",
                "--domain",
            ]);
            c.arg(&domain);
            c
        }
    };
    // 独立进程组：终止时按负 pid 杀整组（cargo 包装+孙进程一起走）
    if deep {
        cmdx.arg("--deep");
    }
    #[cfg(unix)]
    cmdx.process_group(0);
    let mut child = cmdx
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .kill_on_drop(false)
        .spawn()
        .map_err(|e| ApiError::Internal(format!("巡检任务启动失败: {e}")))?;
    let pid = child.id().unwrap_or(0);
    job_table().lock().unwrap().get_mut(&id).unwrap().pid = pid;
    let stdout = child.stdout.take();
    let stderr = child.stderr.take();
    let jobs_arc = job_table().clone();
    let jid = id.clone();
    tokio::spawn(async move {
        // 日志管道必须与子进程并发消费（管道塞满会卡住 CLI）；退出后再回收状态
        let out_t = stdout.map(|o| {
            let (j, i) = (jobs_arc.clone(), jid.clone());
            tokio::spawn(read_lines(tokio::io::BufReader::new(o), j, i))
        });
        let err_t = stderr.map(|e| {
            let (j, i) = (jobs_arc.clone(), jid.clone());
            tokio::spawn(read_lines(tokio::io::BufReader::new(e), j, i))
        });
        let status = child.wait().await;
        if let Some(t) = out_t {
            let _ = t.await;
        }
        if let Some(t) = err_t {
            let _ = t.await;
        }
        let mut js = jobs_arc.lock().unwrap();
        if let Some(j) = js.get_mut(&jid) {
            let ok = matches!(&status, Ok(s) if s.success());
            if ok {
                j.status = "done".into();
            } else if j.cancel_requested {
                j.status = "canceled".into();
            } else {
                j.status = "failed".into();
                j.exit_code = status.ok().and_then(|s| s.code());
            }
            j.finished_at = Some(now_ts());
        }
        drop(js);
        persist_jobs();
    });
    Ok(id)
}

#[derive(Debug, Deserialize)]
pub struct RunReq {
    pub domain: String,
    /// true = 深度巡检（服务端完整审校）；缺省 false = 快检
    #[serde(default)]
    pub deep: bool,
}

// ---------------------------------------------------------------- 定时巡检（可选）

/// 设了 LANGFIXER_PATROL_EVERY_MIN 才开：api-server 起来后按周期串行巡检授权站；
/// 默认不启（仅面板手动）。CLI 侧 .run.lock 保证与人肉手跑不撞。
pub fn spawn_scheduler() {
    let Ok(v) = std::env::var("LANGFIXER_PATROL_EVERY_MIN") else {
        return;
    };
    let Ok(min) = v.trim().parse::<u64>() else {
        eprintln!("LANGFIXER_PATROL_EVERY_MIN 不是数字，定时巡检未启动");
        return;
    };
    if min == 0 {
        return;
    }
    tokio::spawn(async move {
        let mut tk = tokio::time::interval(std::time::Duration::from_secs(min * 60));
        tk.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        tk.tick().await;
        loop {
            tk.tick().await;
            for s in sites_list() {
                let Some(d) = s.get("domain").and_then(Value::as_str) else {
                    continue;
                };
                if s.get("authorized").and_then(Value::as_bool) != Some(true) || !safe_domain(d) {
                    continue;
                }
                match start_run(d, false).await {
                    Ok(id) => loop {
                        // 单轮内串行：等本站走完再走下一站，避免 N 站并发抓取
                        let done = job_table()
                            .lock()
                            .unwrap()
                            .get(&id)
                            .map(|j| j.status != "running")
                            .unwrap_or(true);
                        if done {
                            break;
                        }
                        tokio::time::sleep(std::time::Duration::from_secs(10)).await;
                    },
                    Err(e) => eprintln!("定时巡检 {d} 启动失败: {e:?}"),
                }
            }
        }
    });
}

/// GET /patrol/jobs —— 近期巡检任务列表（新→旧，不含日志正文）
pub async fn jobs_view() -> Json<Value> {
    let js = job_table().lock().unwrap();
    let mut list: Vec<&PatrolJob> = js.values().collect();
    list.sort_by(|a, b| b.started_at.cmp(&a.started_at));
    Json(json!({
        "jobs": list.iter().map(|j| job_view(j, false, 0)).collect::<Vec<_>>()
    }))
}

/// GET /patrol/job/:id?offset=N —— 单任务状态 + 日志（offset 增量拉取）
pub async fn job(
    AxPath(id): AxPath<String>,
    Query(q): Query<HashMap<String, String>>,
) -> Result<Json<Value>, ApiError> {
    let js = job_table().lock().unwrap();
    let j = js
        .get(&id)
        .ok_or_else(|| ApiError::NotFound(format!("任务不存在: {id}")))?;
    let offset = q.get("offset").and_then(|s| s.parse().ok()).unwrap_or(0);
    Ok(Json(job_view(j, true, offset)))
}

/// POST /patrol/job/:id/cancel —— 终止运行中的巡检任务
pub async fn job_cancel(
    Extension(ctx): Extension<AuthContext>,
    Extension(cfg): Extension<Arc<GatewayConfig>>,
    AxPath(id): AxPath<String>,
) -> Result<Json<Value>, ApiError> {
    guard_settings_write(&ctx, &cfg)?;
    let pid = {
        let mut js = job_table().lock().unwrap();
        let j = js
            .get_mut(&id)
            .ok_or_else(|| ApiError::NotFound(format!("任务不存在: {id}")))?;
        if j.status != "running" {
            return Err(ApiError::Conflict("该任务已结束，无需终止".into()));
        }
        j.cancel_requested = true;
        j.log.push("（面板已请求终止）".into());
        j.pid
    };
    if pid > 0 {
        // 负 pid＝整组：dev cargo 包装形态不留孤儿抓取进程；组杀败则退杀单进程
        let group_ok = std::process::Command::new("kill")
            .arg(format!("-{pid}"))
            .status()
            .map(|s| s.success())
            .unwrap_or(false);
        if !group_ok {
            let _ = std::process::Command::new("kill")
                .arg(pid.to_string())
                .output();
        }
    }
    persist_jobs();
    Ok(Json(json!({ "id": id, "status": "canceling" })))
}
