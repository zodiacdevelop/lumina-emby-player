use crate::proxy::ProxyManager;
use futures_util::StreamExt;
use parking_lot::RwLock;
use quick_xml::events::Event;
use quick_xml::Reader;
use reqwest::header::{ACCEPT, CONTENT_RANGE, LOCATION, RANGE, USER_AGENT};
use reqwest::Client;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};
use tauri::{AppHandle, Emitter};

pub const CURRENT_APP_VERSION: &str = env!("CARGO_PKG_VERSION");
const GITHUB_REPO_RELEASES_URL: &str =
    "https://github.com/zodiacdevelop/lumina-emby-player/releases";
const GITHUB_RELEASES_LATEST_WEB: &str =
    "https://github.com/zodiacdevelop/lumina-emby-player/releases/latest";
const GITHUB_RELEASES_ATOM_URL: &str =
    "https://github.com/zodiacdevelop/lumina-emby-player/releases.atom";
const GITHUB_RELEASES_LATEST_API: &str =
    "https://api.github.com/repos/zodiacdevelop/lumina-emby-player/releases/latest";
const UPDATER_USER_AGENT: &str = concat!(
    "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36 Lumina/",
    env!("CARGO_PKG_VERSION")
);

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdateCheckResult {
    pub current_version: String,
    pub latest_version: String,
    pub has_update: bool,
    pub release_title: String,
    pub release_notes: String,
    pub published_at: Option<String>,
    pub html_url: String,
    /// "nsis" | "portable"
    pub install_mode: String,
    pub asset_name: Option<String>,
    pub asset_download_url: Option<String>,
    pub asset_size_bytes: u64,
    pub expected_sha256: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdateApplyRequest {
    pub asset_name: String,
    pub download_url: String,
    pub expected_sha256: Option<String>,
    /// "nsis" | "portable"
    pub install_mode: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdateProgressEvent {
    pub stage: String, // "downloading" | "verifying" | "extracting" | "applying"
    pub downloaded_bytes: u64,
    pub total_bytes: u64,
    pub speed_bps: u64,
    pub message: String,
}

#[derive(Deserialize)]
struct GitHubReleaseDto {
    tag_name: String,
    name: Option<String>,
    body: Option<String>,
    html_url: String,
    published_at: Option<String>,
    #[serde(default)]
    draft: bool,
    #[serde(default)]
    assets: Vec<GitHubAssetDto>,
}

#[derive(Deserialize, Clone)]
struct GitHubAssetDto {
    name: String,
    browser_download_url: String,
    size: u64,
}

#[derive(Debug, Clone)]
pub struct AtomReleaseEntry {
    pub tag_name: String,
    pub html_url: String,
    pub title: Option<String>,
    pub published_at: Option<String>,
    pub notes_text: Option<String>,
}

enum RedirectTagOutcome {
    FoundTag(String),
    NoReleasesYet,
    FollowedOrInconclusive,
}

struct NormalizedReleaseCandidate {
    tag_name: String,
    release_name: Option<String>,
    release_notes: Option<String>,
    published_at: Option<String>,
    html_url: String,
    assets: Vec<GitHubAssetDto>,
    sha256_entries: Vec<(String, String)>,
}

pub struct UpdaterService {
    proxy: Arc<ProxyManager>,
    downloading: AtomicBool,
    last_check: RwLock<Option<UpdateCheckResult>>,
}

impl UpdaterService {
    pub fn new(proxy: Arc<ProxyManager>) -> Arc<Self> {
        Arc::new(Self {
            proxy,
            downloading: AtomicBool::new(false),
            last_check: RwLock::new(None),
        })
    }

    pub fn detect_install_mode() -> &'static str {
        #[cfg(target_os = "macos")]
        {
            if let Some(app_bundle) = current_macos_app_bundle_path() {
                if is_macos_bundle_in_place_updatable(&app_bundle) {
                    return "macos_app";
                }
            }
            "macos_dmg"
        }
        #[cfg(not(target_os = "macos"))]
        {
            if let Ok(exe) = std::env::current_exe() {
                if let Some(dir) = exe.parent() {
                    if dir.join("uninstall.exe").exists() || dir.join("uninst.exe").exists() {
                        return "nsis";
                    }
                }
            }
            "portable"
        }
    }

    pub async fn check_latest_release(&self) -> Result<UpdateCheckResult, String> {
        let res = self.check_latest_release_inner().await?;
        *self.last_check.write() = Some(res.clone());
        Ok(res)
    }

    async fn check_latest_release_inner(&self) -> Result<UpdateCheckResult, String> {
        // Primary Tier: use configured ProxyManager clients.
        // Always prefer github.com Web 302 + Atom feed + SHA256SUMS.txt first because
        // api.github.com enforces a 60 req/hr unauthenticated IP quota that returns HTTP 403
        // on shared Clash / v2ray / airport proxy exit nodes.
        let primary_web_err = match Self::check_via_github_web(
            self.proxy.stream_client(),
            self.proxy.api_client(),
        )
        .await
        {
            Ok(res) => return Ok(res),
            Err(e) => e,
        };

        let primary_api_err = match Self::check_via_rest_api(self.proxy.api_client()).await {
            Ok(res) => return Ok(res),
            Err(e) => e,
        };

        let proxy_status = self.proxy.current_status();

        // Fallback Tier 2: If Lumina is set to a custom Emby-only proxy (or direct mode)
        // while Windows has an active HTTP(S) system proxy (e.g. Clash 127.0.0.1:7890), try system proxy.
        if proxy_status.mode != "system" {
            if let Some(sys_url) = proxy_status.system_proxy_detected.as_deref() {
                let differs_from_active = proxy_status
                    .effective_proxy_url
                    .as_deref()
                    .is_none_or(|eff| !eff.eq_ignore_ascii_case(sys_url));
                if differs_from_active
                    && (sys_url.starts_with("http://") || sys_url.starts_with("https://"))
                {
                    if let Some((no_redir_sys, follow_sys)) = build_fallback_client_pair(Some(sys_url))
                    {
                        if let Ok(res) =
                            Self::check_via_github_web(&no_redir_sys, &follow_sys).await
                        {
                            return Ok(res);
                        }
                        if let Ok(res) = Self::check_via_rest_api(&follow_sys).await {
                            return Ok(res);
                        }
                    }
                }
            }
        }

        // Fallback Tier 3: If an active proxy returned 403 (e.g. dedicated Emby whitelist proxy)
        // or failed to connect, retry via direct no_proxy() connection.
        if proxy_status.effective_proxy_url.is_some() {
            if let Some((no_redir_direct, follow_direct)) = build_fallback_client_pair(None) {
                if let Ok(res) = Self::check_via_github_web(&no_redir_direct, &follow_direct).await
                {
                    return Ok(res);
                }
                if let Ok(res) = Self::check_via_rest_api(&follow_direct).await {
                    return Ok(res);
                }
            }
        }

        if primary_api_err.contains("403") && !primary_web_err.contains("403") {
            return Err(format!(
                "无法连接 GitHub Release 页面（{primary_web_err}），且备用 API 触发共享代理 IP 频率限制 (HTTP 403)，请切换代理节点后重试"
            ));
        }
        if primary_web_err.contains("403") {
            return Err(format!(
                "访问 GitHub Release 被拒绝（{primary_web_err}），请检查代理节点是否限制访问 github.com 或切换节点后重试"
            ));
        }

        Err(format!("检查 GitHub 更新失败: {primary_web_err}"))
    }

    async fn check_via_github_web(
        no_redirect_client: &Client,
        follow_client: &Client,
    ) -> Result<UpdateCheckResult, String> {
        let (redirect_res, atom_res) = tokio::join!(
            Self::probe_latest_tag_redirect(no_redirect_client),
            Self::fetch_releases_atom(follow_client)
        );

        if matches!(redirect_res, Ok(RedirectTagOutcome::NoReleasesYet)) {
            return Ok(no_formal_release_result());
        }

        let resolved_tag = match &redirect_res {
            Ok(RedirectTagOutcome::FoundTag(tag)) => tag.clone(),
            _ => match &atom_res {
                Ok(entries) if entries.is_empty() => return Ok(no_formal_release_result()),
                Ok(entries) => entries
                    .iter()
                    .find(|e| !normalize_version_str(&e.tag_name).contains('-'))
                    .unwrap_or(&entries[0])
                    .tag_name
                    .clone(),
                Err(atom_err) => {
                    let redir_err = redirect_res
                        .err()
                        .unwrap_or_else(|| format!("Atom 订阅源不可用: {atom_err}"));
                    return Err(redir_err);
                }
            },
        };

        let latest_clean = normalize_version_str(&resolved_tag);
        if latest_clean.is_empty() {
            return Err("解析 GitHub Release 版本标签为空".to_string());
        }

        let matched_atom = atom_res.ok().and_then(|entries| {
            entries
                .into_iter()
                .find(|e| normalize_version_str(&e.tag_name) == latest_clean)
        });

        // Fetch SHA256SUMS.txt directly from github.com/releases/download/<tag>/SHA256SUMS.txt
        // (zero REST API quota usage; lists exact asset filenames and SHA-256 checksums).
        let sums_url = format!(
            "https://github.com/zodiacdevelop/lumina-emby-player/releases/download/{resolved_tag}/SHA256SUMS.txt"
        );
        let sha256_entries = if is_trusted_github_download_url(&sums_url) {
            match follow_client
                .get(&sums_url)
                .header(USER_AGENT, UPDATER_USER_AGENT)
                .send()
                .await
            {
                Ok(resp) if resp.status().is_success() => resp
                    .text()
                    .await
                    .map(|txt| parse_all_sha256_entries(&txt))
                    .unwrap_or_default(),
                _ => Vec::new(),
            }
        } else {
            Vec::new()
        };

        let assets: Vec<GitHubAssetDto> = sha256_entries
            .iter()
            .map(|(fname, _)| GitHubAssetDto {
                name: fname.clone(),
                browser_download_url: format!(
                    "https://github.com/zodiacdevelop/lumina-emby-player/releases/download/{resolved_tag}/{fname}"
                ),
                size: 0,
            })
            .collect();

        if assets.is_empty() && is_newer_semver(CURRENT_APP_VERSION, &latest_clean) {
            return Err("该 Release 未发布 SHA256SUMS.txt 签名清单，回退至 REST API 获取资产列表".to_string());
        }

        let html_url = matched_atom
            .as_ref()
            .map(|e| e.html_url.clone())
            .filter(|u| u.starts_with("https://github.com/"))
            .unwrap_or_else(|| {
                format!(
                    "https://github.com/zodiacdevelop/lumina-emby-player/releases/tag/{resolved_tag}"
                )
            });

        let mut result = finalize_update_check_result(NormalizedReleaseCandidate {
            tag_name: resolved_tag,
            release_name: matched_atom.as_ref().and_then(|e| e.title.clone()),
            release_notes: matched_atom.as_ref().and_then(|e| e.notes_text.clone()),
            published_at: matched_atom.as_ref().and_then(|e| e.published_at.clone()),
            html_url,
            assets,
            sha256_entries,
        });

        // When an actual newer version exists, do a lightweight 1-byte Range GET probe
        // (compatible with S3/Azure GET-signed redirect URLs) to populate asset_size_bytes.
        if result.has_update && result.asset_size_bytes == 0 {
            if let Some(dl_url) = result.asset_download_url.as_deref() {
                result.asset_size_bytes = probe_remote_asset_size(follow_client, dl_url).await;
            }
        }

        Ok(result)
    }

    async fn probe_latest_tag_redirect(
        no_redirect_client: &Client,
    ) -> Result<RedirectTagOutcome, String> {
        let resp = no_redirect_client
            .get(GITHUB_RELEASES_LATEST_WEB)
            .header(USER_AGENT, UPDATER_USER_AGENT)
            .header(
                ACCEPT,
                "text/html,application/xhtml+xml,application/xml;q=0.9,*/*;q=0.8",
            )
            .send()
            .await
            .map_err(|e| format!("连接 github.com 失败: {e}"))?;

        let status = resp.status();
        if status.as_u16() == 404 {
            return Ok(RedirectTagOutcome::NoReleasesYet);
        }

        if status.is_redirection() {
            if let Some(loc) = resp.headers().get(LOCATION).and_then(|v| v.to_str().ok()) {
                if let Some(tag) = extract_tag_from_release_url(loc) {
                    return Ok(RedirectTagOutcome::FoundTag(tag));
                }
                if is_empty_releases_redirect_url(loc) {
                    return Ok(RedirectTagOutcome::NoReleasesYet);
                }
            }
            return Ok(RedirectTagOutcome::FollowedOrInconclusive);
        }

        if status.is_success() {
            return Ok(RedirectTagOutcome::FollowedOrInconclusive);
        }

        Err(format!("github.com 返回 HTTP {status}"))
    }

    async fn fetch_releases_atom(follow_client: &Client) -> Result<Vec<AtomReleaseEntry>, String> {
        let resp = follow_client
            .get(GITHUB_RELEASES_ATOM_URL)
            .header(USER_AGENT, UPDATER_USER_AGENT)
            .header(
                ACCEPT,
                "application/atom+xml,application/xml,text/xml;q=0.9,*/*;q=0.8",
            )
            .send()
            .await
            .map_err(|e| format!("请求 releases.atom 失败: {e}"))?;

        if resp.status().as_u16() == 404 {
            return Ok(Vec::new());
        }
        if !resp.status().is_success() {
            return Err(format!("releases.atom 返回 HTTP {}", resp.status()));
        }

        let xml = resp
            .text()
            .await
            .map_err(|e| format!("读取 releases.atom 内容失败: {e}"))?;
        if !xml.contains("<feed") {
            return Err("releases.atom 响应不是有效的 Atom XML".to_string());
        }

        Ok(parse_github_releases_atom(&xml))
    }

    async fn check_via_rest_api(follow_client: &Client) -> Result<UpdateCheckResult, String> {
        let resp = follow_client
            .get(GITHUB_RELEASES_LATEST_API)
            .header(USER_AGENT, UPDATER_USER_AGENT)
            .header(ACCEPT, "application/vnd.github+json")
            .send()
            .await
            .map_err(|e| format!("请求 GitHub API 失败: {e}"))?;

        if resp.status().as_u16() == 404 {
            return Ok(no_formal_release_result());
        }

        if !resp.status().is_success() {
            return Err(format!("GitHub API 返回 HTTP {}", resp.status()));
        }

        let rel: GitHubReleaseDto = resp
            .json()
            .await
            .map_err(|e| format!("解析 GitHub Release JSON 失败: {e}"))?;

        if rel.draft {
            return Err("最新发行版仍处于草稿状态".to_string());
        }

        let mut sha256_entries = Vec::new();
        if let Some(sum_asset) = rel
            .assets
            .iter()
            .find(|a| a.name.eq_ignore_ascii_case("SHA256SUMS.txt"))
        {
            if is_trusted_github_download_url(&sum_asset.browser_download_url) {
                if let Ok(sum_resp) = follow_client
                    .get(&sum_asset.browser_download_url)
                    .header(USER_AGENT, UPDATER_USER_AGENT)
                    .send()
                    .await
                {
                    if sum_resp.status().is_success() {
                        if let Ok(sum_txt) = sum_resp.text().await {
                            sha256_entries = parse_all_sha256_entries(&sum_txt);
                        }
                    }
                }
            }
        }

        Ok(finalize_update_check_result(NormalizedReleaseCandidate {
            tag_name: rel.tag_name,
            release_name: rel.name,
            release_notes: rel.body,
            published_at: rel.published_at,
            html_url: rel.html_url,
            assets: rel.assets,
            sha256_entries,
        }))
    }

    pub async fn download_and_prepare_update(
        &self,
        app: &AppHandle,
        req: &UpdateApplyRequest,
    ) -> Result<PreparedUpdateAction, String> {
        // Authoritative backend verification: always bind downloaded URL, filename, install mode,
        // and SHA-256 digest to the last server-verified `check_latest_release()` result so
        // untrusted or stale frontend requests cannot redirect downloads or spoof checksums.
        let cached = self
            .last_check
            .read()
            .clone()
            .ok_or_else(|| "请先执行「检查更新」获取最新发行版元数据后再安装".to_string())?;
        if !cached.has_update {
            return Err("当前已是最新版本，无需更新".to_string());
        }
        let verified_url = cached
            .asset_download_url
            .as_deref()
            .ok_or_else(|| "最新发行版缺少可下载的资产链接".to_string())?;
        if !verified_url.eq_ignore_ascii_case(req.download_url.trim()) {
            return Err("安全拦截：请求的更新包地址与最近一次检查结果不一致，请重新检查更新".to_string());
        }
        if !is_trusted_github_download_url(verified_url) {
            return Err("安全拦截：更新包下载地址不属于受信任的 GitHub 官方域名".to_string());
        }

        let expected_sha256 = cached
            .expected_sha256
            .as_deref()
            .map(str::trim)
            .filter(|s| s.len() == 64 && s.chars().all(|c| c.is_ascii_hexdigit()))
            .ok_or_else(|| {
                "安全拦截：该发行版缺少有效的 SHA-256 校验签名，请点击「查看 Release 详情页」手动核对下载".to_string()
            })?
            .to_string();

        let verified_asset_name = cached
            .asset_name
            .as_deref()
            .unwrap_or(&req.asset_name);

        let verified_req = UpdateApplyRequest {
            asset_name: verified_asset_name.to_string(),
            download_url: verified_url.to_string(),
            expected_sha256: Some(expected_sha256.clone()),
            install_mode: cached.install_mode.clone(),
        };

        let safe_name: String = Path::new(&verified_req.asset_name)
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or("lumina_update.bin")
            .chars()
            .map(|c| {
                if c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_') {
                    c
                } else {
                    '_'
                }
            })
            .collect();

        if self
            .downloading
            .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
            .is_err()
        {
            return Err("已有更新下载任务正在进行中".to_string());
        }

        let res = self
            .download_and_prepare_inner(app, &verified_req, &safe_name, &expected_sha256)
            .await;
        self.downloading.store(false, Ordering::SeqCst);
        res
    }

    async fn download_and_prepare_inner(
        &self,
        app: &AppHandle,
        req: &UpdateApplyRequest,
        safe_name: &str,
        expected_sha256: &str,
    ) -> Result<PreparedUpdateAction, String> {
        let work_dir = std::env::temp_dir().join("lumina-self-updater");
        if work_dir.exists() {
            let _ = fs::remove_dir_all(&work_dir);
        }
        fs::create_dir_all(&work_dir).map_err(|e| format!("创建临时更新目录失败: {e}"))?;

        let part_path = work_dir.join(format!("{safe_name}.part"));
        let final_pkg_path = work_dir.join(safe_name);

        let resp = self.open_download_response(&req.download_url).await?;

        let total_bytes = resp.content_length().unwrap_or(0);
        let mut downloaded: u64 = 0;
        let mut hasher = Sha256::new();
        let mut out_file =
            fs::File::create(&part_path).map_err(|e| format!("创建更新缓存文件失败: {e}"))?;

        let start_inst = Instant::now();
        let mut last_emit = Instant::now() - Duration::from_millis(200);
        let mut stream = resp.bytes_stream();

        while let Some(chunk_res) = stream.next().await {
            let chunk = chunk_res.map_err(|e| format!("下载流中断: {e}"))?;
            out_file
                .write_all(&chunk)
                .map_err(|e| format!("写入更新包失败: {e}"))?;
            hasher.update(&chunk);
            downloaded += chunk.len() as u64;

            if last_emit.elapsed() >= Duration::from_millis(120) {
                let elapsed = start_inst.elapsed().as_secs_f64().max(0.05);
                let speed = (downloaded as f64 / elapsed) as u64;
                let _ = app.emit(
                    "updater-progress",
                    UpdateProgressEvent {
                        stage: "downloading".to_string(),
                        downloaded_bytes: downloaded,
                        total_bytes,
                        speed_bps: speed,
                        message: "正在下载更新包...".to_string(),
                    },
                );
                last_emit = Instant::now();
            }
        }

        let _ = out_file.sync_all();
        drop(out_file);

        let _ = app.emit(
            "updater-progress",
            UpdateProgressEvent {
                stage: "verifying".to_string(),
                downloaded_bytes: downloaded,
                total_bytes: total_bytes.max(downloaded),
                speed_bps: 0,
                message: "正在校验 SHA-256 完整性签名...".to_string(),
            },
        );

        let actual_sha256 = hex::encode(hasher.finalize());
        if !actual_sha256.eq_ignore_ascii_case(expected_sha256) {
            let _ = fs::remove_file(&part_path);
            return Err(format!(
                "SHA-256 校验未通过（期望 {}…，实际 {}…），已终止更新",
                &expected_sha256[..12],
                &actual_sha256[..12]
            ));
        }

        fs::rename(&part_path, &final_pkg_path)
            .map_err(|e| format!("重命名更新包失败: {e}"))?;

        let lower_name = safe_name.to_ascii_lowercase();

        if lower_name.ends_with(".dmg") || req.install_mode == "macos_dmg" {
            let _ = app.emit(
                "updater-progress",
                UpdateProgressEvent {
                    stage: "applying".to_string(),
                    downloaded_bytes: downloaded,
                    total_bytes: total_bytes.max(downloaded),
                    speed_bps: 0,
                    message: "校验完成，正在挂载 macOS 安装镜像...".to_string(),
                },
            );
            return Ok(PreparedUpdateAction::OpenMacOsDmg(final_pkg_path));
        }

        if cfg!(target_os = "macos")
            || lower_name.ends_with(".app.zip")
            || req.install_mode == "macos_app"
        {
            let _ = app.emit(
                "updater-progress",
                UpdateProgressEvent {
                    stage: "extracting".to_string(),
                    downloaded_bytes: downloaded,
                    total_bytes: total_bytes.max(downloaded),
                    speed_bps: 0,
                    message: "正在解压 macOS 应用包...".to_string(),
                },
            );

            let extract_dir = work_dir.join("extracted");
            fs::create_dir_all(&extract_dir).map_err(|e| e.to_string())?;
            extract_macos_ditto_zip(&final_pkg_path, &extract_dir)?;

            let new_app_bundle = locate_extracted_macos_app_bundle(&extract_dir)
                .ok_or_else(|| "解压后的更新包内未找到 Lumina.app".to_string())?;

            let Some(target_app_bundle) = current_macos_app_bundle_path() else {
                return Ok(PreparedUpdateAction::OpenMacOsDmg(new_app_bundle));
            };

            let script_path = work_dir.join("apply_macos_update.sh");
            let script_content = build_macos_updater_shell_script(
                std::process::id(),
                &new_app_bundle,
                &target_app_bundle,
                &work_dir,
            );
            fs::write(&script_path, script_content)
                .map_err(|e| format!("生成 macOS 自更新脚本失败: {e}"))?;
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                let _ = fs::set_permissions(&script_path, fs::Permissions::from_mode(0o755));
            }

            let _ = app.emit(
                "updater-progress",
                UpdateProgressEvent {
                    stage: "applying".to_string(),
                    downloaded_bytes: downloaded,
                    total_bytes: total_bytes.max(downloaded),
                    speed_bps: 0,
                    message: "准备就绪，正在替换应用包并重启 Lumina...".to_string(),
                },
            );

            return Ok(PreparedUpdateAction::RunShellScript(script_path));
        }

        if req.install_mode == "nsis" || lower_name.ends_with(".exe") {
            let _ = app.emit(
                "updater-progress",
                UpdateProgressEvent {
                    stage: "applying".to_string(),
                    downloaded_bytes: downloaded,
                    total_bytes: total_bytes.max(downloaded),
                    speed_bps: 0,
                    message: "校验完成，正在启动安装程序...".to_string(),
                },
            );
            return Ok(PreparedUpdateAction::LaunchInstaller(final_pkg_path));
        }

        // Portable ZIP mode: extract and generate detached post-exit self-replace script
        let _ = app.emit(
            "updater-progress",
            UpdateProgressEvent {
                stage: "extracting".to_string(),
                downloaded_bytes: downloaded,
                total_bytes: total_bytes.max(downloaded),
                speed_bps: 0,
                message: "正在解压便携版组件...".to_string(),
            },
        );

        let extract_dir = work_dir.join("extracted");
        fs::create_dir_all(&extract_dir).map_err(|e| e.to_string())?;
        extract_zip_archive(&final_pkg_path, &extract_dir)?;

        let payload_dir = locate_extracted_payload_dir(&extract_dir)
            .ok_or_else(|| "解压后的更新包内未找到 Lumina.exe".to_string())?;

        let current_exe =
            std::env::current_exe().map_err(|e| format!("获取当前程序路径失败: {e}"))?;
        let target_dir = current_exe
            .parent()
            .ok_or_else(|| "无法定位应用所在目录".to_string())?;

        let script_path = work_dir.join("apply_portable_update.cmd");
        let script_content = build_portable_updater_batch(&payload_dir, target_dir, &current_exe);
        fs::write(&script_path, script_content)
            .map_err(|e| format!("生成自更新脚本失败: {e}"))?;

        let _ = app.emit(
            "updater-progress",
            UpdateProgressEvent {
                stage: "applying".to_string(),
                downloaded_bytes: downloaded,
                total_bytes: total_bytes.max(downloaded),
                speed_bps: 0,
                message: "准备就绪，正在重启应用完成热更新...".to_string(),
            },
        );

        Ok(PreparedUpdateAction::RunBatchScript(script_path))
    }

    async fn open_download_response(
        &self,
        download_url: &str,
    ) -> Result<reqwest::Response, String> {
        // Override api_client's 22s metadata timeout so ~100MB binary packages never abort mid-stream
        const BINARY_DOWNLOAD_TIMEOUT: Duration = Duration::from_secs(900);

        let primary_err = match self
            .proxy
            .api_client()
            .get(download_url)
            .header(USER_AGENT, UPDATER_USER_AGENT)
            .timeout(BINARY_DOWNLOAD_TIMEOUT)
            .send()
            .await
        {
            Ok(resp) if resp.status().is_success() => return Ok(resp),
            Ok(resp) => format!("下载更新包返回 HTTP {}", resp.status()),
            Err(e) => format!("连接更新包下载源失败: {e}"),
        };

        let proxy_status = self.proxy.current_status();

        if proxy_status.mode != "system" {
            if let Some(sys_url) = proxy_status.system_proxy_detected.as_deref() {
                if sys_url.starts_with("http://") || sys_url.starts_with("https://") {
                    if let Some(client) = build_download_fallback_client(Some(sys_url)) {
                        if let Ok(resp) = client
                            .get(download_url)
                            .header(USER_AGENT, UPDATER_USER_AGENT)
                            .timeout(BINARY_DOWNLOAD_TIMEOUT)
                            .send()
                            .await
                        {
                            if resp.status().is_success() {
                                return Ok(resp);
                            }
                        }
                    }
                }
            }
        }

        if proxy_status.effective_proxy_url.is_some() {
            if let Some(client) = build_download_fallback_client(None) {
                if let Ok(resp) = client
                    .get(download_url)
                    .header(USER_AGENT, UPDATER_USER_AGENT)
                    .timeout(BINARY_DOWNLOAD_TIMEOUT)
                    .send()
                    .await
                {
                    if resp.status().is_success() {
                        return Ok(resp);
                    }
                }
            }
        }

        Err(primary_err)
    }
}

pub enum PreparedUpdateAction {
    LaunchInstaller(PathBuf),
    RunBatchScript(PathBuf),
    OpenMacOsDmg(PathBuf),
    RunShellScript(PathBuf),
}

impl PreparedUpdateAction {
    pub fn requires_app_exit(&self) -> bool {
        !matches!(self, PreparedUpdateAction::OpenMacOsDmg(_))
    }

    pub fn spawn_detached(&self) -> Result<(), String> {
        #[cfg(windows)]
        use std::os::windows::process::CommandExt;
        #[cfg(windows)]
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;

        match self {
            PreparedUpdateAction::LaunchInstaller(exe_path) => {
                #[cfg(windows)]
                {
                    if launch_windows_installer_elevated(exe_path).is_ok() {
                        return Ok(());
                    }
                }
                Command::new(exe_path)
                    .spawn()
                    .map_err(|e| format!("启动安装向导失败: {e}"))?;
                Ok(())
            }
            PreparedUpdateAction::RunBatchScript(cmd_path) => {
                let mut cmd = Command::new("cmd.exe");
                cmd.args(["/D", "/C", &cmd_path.display().to_string()]);
                #[cfg(windows)]
                cmd.creation_flags(CREATE_NO_WINDOW);
                cmd.spawn()
                    .map_err(|e| format!("启动自更新替换进程失败: {e}"))?;
                Ok(())
            }
            PreparedUpdateAction::OpenMacOsDmg(dmg_or_app_path) => {
                Command::new("/usr/bin/open")
                    .arg(dmg_or_app_path)
                    .spawn()
                    .map_err(|e| format!("打开 macOS 更新镜像失败: {e}"))?;
                Ok(())
            }
            PreparedUpdateAction::RunShellScript(sh_path) => {
                Command::new("/bin/sh")
                    .arg(sh_path)
                    .spawn()
                    .map_err(|e| format!("启动 macOS 热更新脚本失败: {e}"))?;
                Ok(())
            }
        }
    }
}

#[cfg(windows)]
fn launch_windows_installer_elevated(exe_path: &Path) -> Result<(), String> {
    unsafe {
        let lib = libloading::Library::new("shell32.dll").map_err(|e| e.to_string())?;
        let shell_exec: libloading::Symbol<
            unsafe extern "system" fn(
                isize,
                *const u16,
                *const u16,
                *const u16,
                *const u16,
                i32,
            ) -> isize,
        > = lib.get(b"ShellExecuteW\0").map_err(|e| e.to_string())?;
        let op: Vec<u16> = "open\0".encode_utf16().collect();
        let target: Vec<u16> = format!("{}\0", exe_path.display()).encode_utf16().collect();
        let rc = shell_exec(
            0,
            op.as_ptr(),
            target.as_ptr(),
            std::ptr::null(),
            std::ptr::null(),
            1, // SW_SHOWNORMAL
        );
        if rc <= 32 {
            return Err(format!("ShellExecuteW failed (code {rc})"));
        }
    }
    Ok(())
}

#[cfg(target_os = "macos")]
fn is_macos_bundle_in_place_updatable(app_bundle: &Path) -> bool {
    use std::ffi::{c_char, c_int, CString};
    extern "C" {
        fn access(path: *const c_char, amode: c_int) -> c_int;
    }
    const W_OK: c_int = 2;

    let bundle_str = app_bundle.display().to_string();
    // Never attempt in-place self-replace inside read-only mounted DMGs or Gatekeeper AppTranslocation
    if bundle_str.starts_with("/Volumes/") || bundle_str.contains("/AppTranslocation/") {
        return false;
    }
    let Some(parent) = app_bundle.parent() else {
        return false;
    };
    let (Ok(c_parent), Ok(c_bundle)) = (
        CString::new(parent.display().to_string()),
        CString::new(bundle_str),
    ) else {
        return false;
    };
    unsafe { access(c_parent.as_ptr(), W_OK) == 0 && access(c_bundle.as_ptr(), W_OK) == 0 }
}

fn current_macos_app_bundle_path() -> Option<PathBuf> {
    let exe = std::env::current_exe().ok()?;
    for ancestor in exe.ancestors() {
        if ancestor
            .extension()
            .and_then(|e| e.to_str())
            .is_some_and(|ext| ext.eq_ignore_ascii_case("app"))
        {
            return Some(ancestor.to_path_buf());
        }
    }
    None
}

fn extract_macos_ditto_zip(zip_path: &Path, dest_dir: &Path) -> Result<(), String> {
    let status = Command::new("/usr/bin/ditto")
        .args(["-x", "-k"])
        .arg(zip_path)
        .arg(dest_dir)
        .status()
        .map_err(|e| format!("调用 ditto 解压应用包失败: {e}"))?;
    if !status.success() {
        return Err("ditto 解压 macOS 更新包返回非零状态".to_string());
    }
    Ok(())
}

fn locate_extracted_macos_app_bundle(extract_root: &Path) -> Option<PathBuf> {
    let direct = extract_root.join("Lumina.app");
    if direct.is_dir() {
        return Some(direct);
    }
    let entries = fs::read_dir(extract_root).ok()?;
    for entry in entries.flatten() {
        let p = entry.path();
        if p.is_dir()
            && p.extension()
                .and_then(|e| e.to_str())
                .is_some_and(|ext| ext.eq_ignore_ascii_case("app"))
        {
            return Some(p);
        }
    }
    None
}

fn build_macos_updater_shell_script(
    old_pid: u32,
    new_app: &Path,
    target_app: &Path,
    work_dir: &Path,
) -> String {
    let sq = |p: &Path| format!("'{}'", p.display().to_string().replace('\'', "'\\''"));
    let new_q = sq(new_app);
    let target_q = sq(target_app);
    let work_q = sq(work_dir);
    let backup_str = format!("{}.lumina_old", target_app.display());
    let backup_q = format!("'{}'", backup_str.replace('\'', "'\\''"));

    format!(
        "#!/bin/sh\n\
         for _i in 1 2 3 4 5 6 7 8 9 10 11 12 13 14 15 16 17 18 19 20 21 22 23 24; do\n\
           kill -0 {old_pid} 2>/dev/null || break\n\
           sleep 0.4\n\
         done\n\
         xattr -cr {new_q} 2>/dev/null || true\n\
         rm -rf {backup_q} 2>/dev/null || true\n\
         if mv {target_q} {backup_q} 2>/dev/null; then\n\
           if mv {new_q} {target_q} 2>/dev/null || /usr/bin/ditto {new_q} {target_q} 2>/dev/null; then\n\
             rm -rf {backup_q} 2>/dev/null || true\n\
             open {target_q}\n\
             rm -rf {work_q} 2>/dev/null || true\n\
             exit 0\n\
           else\n\
             rm -rf {target_q} 2>/dev/null || true\n\
             mv {backup_q} {target_q} 2>/dev/null || true\n\
           fi\n\
         fi\n\
         open -R {new_q}\n"
    )
}

fn extract_zip_archive(zip_path: &Path, dest_dir: &Path) -> Result<(), String> {
    #[cfg(windows)]
    use std::os::windows::process::CommandExt;
    #[cfg(windows)]
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;

    // Try built-in Windows 10/11 bsdtar (`C:\Windows\System32\tar.exe`) first (fast, zero PowerShell startup cost)
    let mut tar_cmd = Command::new("tar.exe");
    tar_cmd.args([
        "-xf",
        &zip_path.display().to_string(),
        "-C",
        &dest_dir.display().to_string(),
    ]);
    #[cfg(windows)]
    tar_cmd.creation_flags(CREATE_NO_WINDOW);

    if let Ok(status) = tar_cmd.status() {
        if status.success() {
            return Ok(());
        }
    }

    // Fallback to Windows PowerShell Expand-Archive
    let mut ps_cmd = Command::new("powershell.exe");
    ps_cmd.args([
        "-NoProfile",
        "-NonInteractive",
        "-Command",
        &format!(
            "Expand-Archive -LiteralPath '{}' -DestinationPath '{}' -Force",
            zip_path.display().to_string().replace('\'', "''"),
            dest_dir.display().to_string().replace('\'', "''")
        ),
    ]);
    #[cfg(windows)]
    ps_cmd.creation_flags(CREATE_NO_WINDOW);

    let status = ps_cmd
        .status()
        .map_err(|e| format!("解压 ZIP 更新包失败: {e}"))?;
    if !status.success() {
        return Err("解压 ZIP 更新包返回非零状态".to_string());
    }
    Ok(())
}

fn locate_extracted_payload_dir(extract_root: &Path) -> Option<PathBuf> {
    if extract_root.join("Lumina.exe").exists() {
        return Some(extract_root.to_path_buf());
    }
    let entries = fs::read_dir(extract_root).ok()?;
    for entry in entries.flatten() {
        let p = entry.path();
        if p.is_dir() && p.join("Lumina.exe").exists() {
            return Some(p);
        }
    }
    None
}

fn build_portable_updater_batch(src_dir: &Path, dst_dir: &Path, target_exe: &Path) -> String {
    let esc_cmd = |s: &str| s.replace('%', "%%");
    let exe_name = esc_cmd(
        target_exe
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or("Lumina.exe"),
    );
    let src = esc_cmd(&src_dir.display().to_string());
    let dst = esc_cmd(&dst_dir.display().to_string());
    let target = esc_cmd(&target_exe.display().to_string());

    format!(
        "@echo off\r\n\
         chcp 65001 >nul\r\n\
         setlocal DisableDelayedExpansion\r\n\
         set \"COPIED=0\"\r\n\
         for /L %%i in (1,1,25) do (\r\n\
           copy /Y \"{src}\\Lumina.exe\" \"{target}\" >nul 2>&1 && (\r\n\
             set \"COPIED=1\"\r\n\
             goto :copied_exe\r\n\
           )\r\n\
           ping 127.0.0.1 -n 2 >nul\r\n\
         )\r\n\
         :copied_exe\r\n\
         if not \"%COPIED%\"==\"1\" goto :launch_app\r\n\
         if exist \"{src}\\libmpv-2.dll\" (\r\n\
           for /L %%j in (1,1,15) do (\r\n\
             copy /Y \"{src}\\libmpv-2.dll\" \"{dst}\\libmpv-2.dll\" >nul 2>&1 && goto :copied_dll\r\n\
             ping 127.0.0.1 -n 2 >nul\r\n\
           )\r\n\
         )\r\n\
         :copied_dll\r\n\
         for %%F in (\"{src}\\*\") do (\r\n\
           if /I not \"%%~nxF\"==\"Lumina.exe\" if /I not \"%%~nxF\"==\"libmpv-2.dll\" (\r\n\
             copy /Y \"%%~fF\" \"{dst}\\%%~nxF\" >nul 2>&1\r\n\
           )\r\n\
         )\r\n\
         for /D %%D in (\"{src}\\*\") do (\r\n\
           xcopy /E /I /Y \"%%~fD\" \"{dst}\\%%~nxD\" >nul 2>&1\r\n\
         )\r\n\
         :launch_app\r\n\
         start \"\" \"{dst}\\{exe_name}\"\r\n\
         endlocal\r\n"
    )
}

fn no_formal_release_result() -> UpdateCheckResult {
    UpdateCheckResult {
        current_version: CURRENT_APP_VERSION.to_string(),
        latest_version: CURRENT_APP_VERSION.to_string(),
        has_update: false,
        release_title: format!("v{CURRENT_APP_VERSION}"),
        release_notes: "仓库暂未发布正式 Release 版本。".to_string(),
        published_at: None,
        html_url: GITHUB_REPO_RELEASES_URL.to_string(),
        install_mode: UpdaterService::detect_install_mode().to_string(),
        asset_name: None,
        asset_download_url: None,
        asset_size_bytes: 0,
        expected_sha256: None,
    }
}

fn finalize_update_check_result(cand: NormalizedReleaseCandidate) -> UpdateCheckResult {
    let latest_clean = normalize_version_str(&cand.tag_name);
    let has_update = is_newer_semver(CURRENT_APP_VERSION, &latest_clean);
    let ahead_of_release = !has_update && is_newer_semver(&latest_clean, CURRENT_APP_VERSION);
    let install_mode = UpdaterService::detect_install_mode();

    let current_os = if cfg!(target_os = "macos") {
        "macos"
    } else if cfg!(windows) {
        "windows"
    } else {
        "linux"
    };
    let selected_asset = pick_best_platform_asset(
        &cand.assets,
        current_os,
        std::env::consts::ARCH,
        install_mode,
    );
    let effective_mode = match &selected_asset {
        Some(a) if a.name.to_ascii_lowercase().ends_with(".app.zip") => "macos_app",
        Some(a) if a.name.to_ascii_lowercase().ends_with(".dmg") => "macos_dmg",
        Some(a) if a.name.to_ascii_lowercase().ends_with(".zip") => {
            if cfg!(target_os = "macos") {
                "macos_app"
            } else {
                "portable"
            }
        }
        Some(a) if a.name.to_ascii_lowercase().ends_with(".exe") => "nsis",
        _ => install_mode,
    };

    let expected_sha256 = selected_asset.as_ref().and_then(|target| {
        cand.sha256_entries
            .iter()
            .find(|(fname, _)| fname.eq_ignore_ascii_case(&target.name))
            .map(|(_, hash)| hash.clone())
    });

    let display_title = if ahead_of_release {
        format!("当前运行构建 v{CURRENT_APP_VERSION}（最新正式标签 v{latest_clean}）")
    } else {
        cand.release_name
            .filter(|s| !s.trim().is_empty())
            .unwrap_or_else(|| format!("Lumina v{latest_clean}"))
    };

    UpdateCheckResult {
        current_version: CURRENT_APP_VERSION.to_string(),
        latest_version: if ahead_of_release {
            CURRENT_APP_VERSION.to_string()
        } else {
            latest_clean
        },
        has_update,
        release_title: display_title,
        release_notes: cand
            .release_notes
            .filter(|s| !s.trim().is_empty())
            .unwrap_or_else(|| "常规稳定性提升与问题修复。".to_string()),
        published_at: cand.published_at,
        html_url: cand.html_url,
        install_mode: effective_mode.to_string(),
        asset_name: selected_asset.as_ref().map(|a| a.name.clone()),
        asset_download_url: selected_asset
            .as_ref()
            .map(|a| a.browser_download_url.clone()),
        asset_size_bytes: selected_asset.as_ref().map(|a| a.size).unwrap_or(0),
        expected_sha256,
    }
}

fn build_fallback_client_pair(proxy_url: Option<&str>) -> Option<(Client, Client)> {
    let build_one = |follow_redirects: bool| -> Option<Client> {
        let mut b = Client::builder()
            .connect_timeout(Duration::from_secs(6))
            .timeout(Duration::from_secs(15));
        b = if follow_redirects {
            b.redirect(reqwest::redirect::Policy::limited(8))
        } else {
            b.redirect(reqwest::redirect::Policy::none())
        };
        b = match proxy_url {
            Some(u) => b.proxy(reqwest::Proxy::all(u).ok()?),
            None => b.no_proxy(),
        };
        b.build().ok()
    };

    Some((build_one(false)?, build_one(true)?))
}

fn build_download_fallback_client(proxy_url: Option<&str>) -> Option<Client> {
    let mut b = Client::builder()
        .connect_timeout(Duration::from_secs(10))
        .timeout(Duration::from_secs(900))
        .redirect(reqwest::redirect::Policy::limited(8));
    b = match proxy_url {
        Some(u) => b.proxy(reqwest::Proxy::all(u).ok()?),
        None => b.no_proxy(),
    };
    b.build().ok()
}

async fn probe_remote_asset_size(follow_client: &Client, download_url: &str) -> u64 {
    if !is_trusted_github_download_url(download_url) {
        return 0;
    }
    let fut = async {
        let resp = follow_client
            .get(download_url)
            .header(USER_AGENT, UPDATER_USER_AGENT)
            .header(RANGE, "bytes=0-0")
            .send()
            .await
            .ok()?;
        if resp.status().as_u16() == 206 {
            if let Some(cr) = resp.headers().get(CONTENT_RANGE).and_then(|v| v.to_str().ok()) {
                if let Some((_, total_str)) = cr.rsplit_once('/') {
                    if let Ok(total) = total_str.trim().parse::<u64>() {
                        return Some(total);
                    }
                }
            }
        }
        if resp.status().is_success() {
            return resp.content_length();
        }
        None
    };

    tokio::time::timeout(Duration::from_secs(4), fut)
        .await
        .ok()
        .flatten()
        .unwrap_or(0)
}

pub fn extract_tag_from_release_url(raw_url: &str) -> Option<String> {
    let trimmed = raw_url.trim();
    let without_frag = trimmed.split('#').next().unwrap_or(trimmed);
    let without_query = without_frag.split('?').next().unwrap_or(without_frag);
    let lower = without_query.to_ascii_lowercase();

    const MARKER: &str = "/zodiacdevelop/lumina-emby-player/releases/tag/";
    let idx = lower.find(MARKER)?;

    if !without_query.starts_with('/') {
        let parsed = reqwest::Url::parse(trimmed).ok()?;
        if parsed.scheme() != "https"
            || !parsed
                .host_str()
                .is_some_and(|h| h.eq_ignore_ascii_case("github.com"))
        {
            return None;
        }
    }

    let tag_part = without_query[idx + MARKER.len()..].trim_matches('/');
    if tag_part.is_empty() || tag_part.contains('/') {
        return None;
    }
    Some(percent_decode_simple(tag_part))
}

fn is_empty_releases_redirect_url(raw_url: &str) -> bool {
    let trimmed = raw_url.trim();
    let without_frag = trimmed.split('#').next().unwrap_or(trimmed);
    let without_query = without_frag
        .split('?')
        .next()
        .unwrap_or(without_frag)
        .trim_end_matches('/');
    without_query
        .to_ascii_lowercase()
        .ends_with("/zodiacdevelop/lumina-emby-player/releases")
}

fn percent_decode_simple(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            let hex_str = std::str::from_utf8(&bytes[i + 1..i + 3]).ok();
            if let Some(val) = hex_str.and_then(|s| u8::from_str_radix(s, 16).ok()) {
                out.push(val);
                i += 3;
                continue;
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

pub fn parse_github_releases_atom(xml: &str) -> Vec<AtomReleaseEntry> {
    #[derive(Default)]
    struct AtomEntryAcc {
        id: String,
        link_href: String,
        title: String,
        published: String,
        updated: String,
        content_html: String,
    }

    #[derive(Clone, Copy, PartialEq, Eq)]
    enum ActiveField {
        None,
        Id,
        Title,
        Published,
        Updated,
        Content,
    }

    let push_field_text = |acc: &mut AtomEntryAcc, field: ActiveField, text: &str| match field {
        ActiveField::Id => acc.id.push_str(text),
        ActiveField::Title => acc.title.push_str(text),
        ActiveField::Published => acc.published.push_str(text),
        ActiveField::Updated => acc.updated.push_str(text),
        ActiveField::Content => acc.content_html.push_str(text),
        ActiveField::None => {}
    };

    let extract_link_href = |e: &quick_xml::events::BytesStart<'_>| -> Option<String> {
        let mut href_val = None;
        let mut rel_val = None;
        for attr in e.attributes().flatten() {
            let key_local = attr.key.local_name();
            let key: &str = key_local.as_ref();
            let raw_v: &str = attr.value.as_ref();
            let val = quick_xml::escape::unescape(raw_v)
                .map(|c| c.into_owned())
                .unwrap_or_else(|_| raw_v.to_owned());
            if key.eq_ignore_ascii_case("href") {
                href_val = Some(val);
            } else if key.eq_ignore_ascii_case("rel") {
                rel_val = Some(val);
            }
        }
        let is_alt = rel_val
            .as_deref()
            .is_none_or(|r| r.is_empty() || r.eq_ignore_ascii_case("alternate"));
        if is_alt {
            href_val.filter(|h| !h.trim().is_empty())
        } else {
            None
        }
    };

    let mut reader = Reader::from_str(xml);
    let mut entries = Vec::new();
    let mut current: Option<AtomEntryAcc> = None;
    let mut entry_depth: usize = 0;
    let mut active_field = ActiveField::None;

    loop {
        match reader.read_event() {
            Ok(Event::Start(ref e)) => {
                let local = e.local_name();
                let name: &str = local.as_ref();
                if current.is_none() {
                    if name.eq_ignore_ascii_case("entry") {
                        current = Some(AtomEntryAcc::default());
                        entry_depth = 1;
                        active_field = ActiveField::None;
                    }
                } else if let Some(acc) = current.as_mut() {
                    if entry_depth == 1 {
                        if name.eq_ignore_ascii_case("id") {
                            active_field = ActiveField::Id;
                        } else if name.eq_ignore_ascii_case("title") {
                            active_field = ActiveField::Title;
                        } else if name.eq_ignore_ascii_case("published") {
                            acc.published.clear();
                            active_field = ActiveField::Published;
                        } else if name.eq_ignore_ascii_case("updated") {
                            acc.updated.clear();
                            active_field = ActiveField::Updated;
                        } else if name.eq_ignore_ascii_case("link") {
                            if let Some(href) = extract_link_href(e) {
                                acc.link_href = href;
                            }
                        } else if name.eq_ignore_ascii_case("content")
                            || (name.eq_ignore_ascii_case("summary") && acc.content_html.is_empty())
                        {
                            if name.eq_ignore_ascii_case("content") {
                                acc.content_html.clear();
                            }
                            active_field = ActiveField::Content;
                        }
                    } else if active_field == ActiveField::Content {
                        acc.content_html.push('<');
                        acc.content_html.push_str(name);
                        acc.content_html.push('>');
                    }
                    entry_depth += 1;
                }
            }
            Ok(Event::Empty(ref e)) => {
                if let Some(acc) = current.as_mut() {
                    let local = e.local_name();
                    let name: &str = local.as_ref();
                    if entry_depth == 1 && name.eq_ignore_ascii_case("link") {
                        if let Some(href) = extract_link_href(e) {
                            acc.link_href = href;
                        }
                    } else if active_field == ActiveField::Content
                        && (name.eq_ignore_ascii_case("br") || name.eq_ignore_ascii_case("hr"))
                    {
                        acc.content_html.push_str("<br>");
                    }
                }
            }
            Ok(Event::Text(ref t)) => {
                if active_field != ActiveField::None {
                    if let Some(acc) = current.as_mut() {
                        let raw_str: &str = t.as_ref();
                        let unescaped = quick_xml::escape::unescape(raw_str)
                            .map(|c| c.into_owned())
                            .unwrap_or_else(|_| raw_str.to_owned());
                        push_field_text(acc, active_field, &unescaped);
                    }
                }
            }
            Ok(Event::CData(ref c)) => {
                if active_field != ActiveField::None {
                    if let Some(acc) = current.as_mut() {
                        let raw_str: &str = c.as_ref();
                        push_field_text(acc, active_field, raw_str);
                    }
                }
            }
            Ok(Event::GeneralRef(ref g)) => {
                if active_field != ActiveField::None {
                    if let Some(acc) = current.as_mut() {
                        let ref_name: &str = g.as_ref();
                        if let Some(resolved) = resolve_xml_entity(ref_name) {
                            push_field_text(acc, active_field, &resolved);
                        }
                    }
                }
            }
            Ok(Event::End(ref e)) => {
                if current.is_some() {
                    let local = e.local_name();
                    let name: &str = local.as_ref();
                    entry_depth = entry_depth.saturating_sub(1);
                    if entry_depth == 0 {
                        if let Some(acc) = current.take() {
                            let tag_opt = extract_tag_from_release_url(&acc.link_href).or_else(
                                || {
                                    acc.id
                                        .trim()
                                        .rsplit('/')
                                        .next()
                                        .map(str::trim)
                                        .filter(|s| !s.is_empty() && *s != "releases")
                                        .map(ToOwned::to_owned)
                                },
                            );
                            if let Some(tag_name) = tag_opt {
                                let html_url = if acc.link_href.starts_with("https://github.com/") {
                                    acc.link_href
                                } else {
                                    format!(
                                        "https://github.com/zodiacdevelop/lumina-emby-player/releases/tag/{tag_name}"
                                    )
                                };
                                let title = Some(acc.title.trim().to_string())
                                    .filter(|s| !s.is_empty());
                                let published_at = Some(
                                    if !acc.published.trim().is_empty() {
                                        acc.published.trim()
                                    } else {
                                        acc.updated.trim()
                                    }
                                    .to_string(),
                                )
                                .filter(|s| !s.is_empty());
                                let plain_notes = html_fragment_to_plain_text(&acc.content_html);
                                let notes_text =
                                    Some(plain_notes).filter(|s| !s.trim().is_empty());

                                entries.push(AtomReleaseEntry {
                                    tag_name,
                                    html_url,
                                    title,
                                    published_at,
                                    notes_text,
                                });
                            }
                        }
                        active_field = ActiveField::None;
                    } else if entry_depth == 1 {
                        active_field = ActiveField::None;
                    } else if active_field == ActiveField::Content {
                        if let Some(acc) = current.as_mut() {
                            acc.content_html.push_str("</");
                            acc.content_html.push_str(name);
                            acc.content_html.push('>');
                        }
                    }
                }
            }
            Ok(Event::Eof) | Err(_) => break,
            _ => {}
        }
    }

    entries
}

fn resolve_xml_entity(ref_name: &str) -> Option<String> {
    if let Some(hex) = ref_name
        .strip_prefix("#x")
        .or_else(|| ref_name.strip_prefix("#X"))
    {
        return u32::from_str_radix(hex, 16)
            .ok()
            .and_then(char::from_u32)
            .map(|c| c.to_string());
    }
    if let Some(dec) = ref_name.strip_prefix('#') {
        return dec
            .parse::<u32>()
            .ok()
            .and_then(char::from_u32)
            .map(|c| c.to_string());
    }
    match ref_name {
        "amp" => Some("&".to_string()),
        "lt" => Some("<".to_string()),
        "gt" => Some(">".to_string()),
        "quot" => Some("\"".to_string()),
        "apos" => Some("'".to_string()),
        "nbsp" => Some(" ".to_string()),
        _ => None,
    }
}

fn html_fragment_to_plain_text(html: &str) -> String {
    if html.trim().is_empty() {
        return String::new();
    }

    let ensure_newline = |buf: &mut String| {
        if !buf.is_empty() && !buf.ends_with('\n') {
            buf.push('\n');
        }
    };

    let mut raw_out = String::with_capacity(html.len());
    let mut chars = html.chars().peekable();

    while let Some(ch) = chars.next() {
        if ch == '<' {
            let mut tag_buf = String::new();
            for tc in chars.by_ref() {
                if tc == '>' {
                    break;
                }
                tag_buf.push(tc);
            }
            let tag_trimmed = tag_buf.trim().trim_end_matches('/').trim();
            let (is_closing, rest) = match tag_trimmed.strip_prefix('/') {
                Some(r) => (true, r.trim()),
                None => (false, tag_trimmed),
            };
            let tag_name = rest
                .split_whitespace()
                .next()
                .unwrap_or("")
                .to_ascii_lowercase();

            match (is_closing, tag_name.as_str()) {
                (_, "br" | "hr") => raw_out.push('\n'),
                (false, "li") => {
                    ensure_newline(&mut raw_out);
                    raw_out.push_str("• ");
                }
                (false, "p" | "div" | "h1" | "h2" | "h3" | "h4" | "h5" | "h6" | "blockquote" | "pre") => {
                    ensure_newline(&mut raw_out);
                }
                (
                    true,
                    "li" | "p" | "div" | "h1" | "h2" | "h3" | "h4" | "h5" | "h6" | "tr" | "ul"
                    | "ol" | "blockquote" | "pre",
                ) => {
                    ensure_newline(&mut raw_out);
                }
                _ => {}
            }
        } else if ch == '&' {
            let mut ent = String::new();
            let mut terminated = false;
            for _ in 0..12 {
                match chars.peek().copied() {
                    Some(';') => {
                        chars.next();
                        terminated = true;
                        break;
                    }
                    Some(c) if c.is_ascii_alphanumeric() || c == '#' => {
                        ent.push(c);
                        chars.next();
                    }
                    _ => break,
                }
            }
            if terminated {
                if let Some(decoded) = resolve_xml_entity(&ent) {
                    raw_out.push_str(&decoded);
                } else {
                    raw_out.push('&');
                    raw_out.push_str(&ent);
                    raw_out.push(';');
                }
            } else {
                raw_out.push('&');
                raw_out.push_str(&ent);
            }
        } else if ch != '\r' {
            raw_out.push(ch);
        }
    }

    let mut cleaned_lines = Vec::new();
    let mut consecutive_blank = 0usize;
    for line in raw_out.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            consecutive_blank += 1;
            if consecutive_blank <= 1 && !cleaned_lines.is_empty() {
                cleaned_lines.push(String::new());
            }
        } else {
            consecutive_blank = 0;
            cleaned_lines.push(trimmed.to_string());
        }
    }

    cleaned_lines.join("\n").trim().to_string()
}

pub fn parse_all_sha256_entries(sums_text: &str) -> Vec<(String, String)> {
    let mut out = Vec::new();
    for raw_line in sums_text.lines() {
        let line = raw_line.trim().trim_start_matches('\u{feff}').trim();
        if line.len() < 66 {
            continue;
        }
        let Some(first_ws) = line.find(char::is_whitespace) else {
            continue;
        };
        let hash = &line[..first_ws];
        if hash.len() != 64 || !hash.chars().all(|c| c.is_ascii_hexdigit()) {
            continue;
        }
        let rest = line[first_ws..].trim().trim_start_matches('*').trim();
        let fname = rest.rsplit(['/', '\\']).next().unwrap_or("").trim();
        if fname.is_empty()
            || fname.eq_ignore_ascii_case("SHA256SUMS.txt")
            || !fname
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_' | '+'))
        {
            continue;
        }
        out.push((fname.to_string(), hash.to_ascii_lowercase()));
    }
    out
}

fn pick_best_platform_asset(
    assets: &[GitHubAssetDto],
    os_kind: &str,
    arch: &str,
    install_mode: &str,
) -> Option<GitHubAssetDto> {
    if os_kind == "macos" {
        let is_macos_asset = |nl: &str| {
            !nl.ends_with(".exe")
                && !nl.contains("windows")
                && (nl.ends_with(".dmg")
                    || nl.ends_with(".app.zip")
                    || (nl.ends_with(".zip") && (nl.contains("macos") || nl.contains("darwin"))))
        };
        let matches_mac_arch = |nl: &str| {
            if nl.contains("universal") {
                return true;
            }
            if arch == "aarch64" {
                nl.contains("arm64") || nl.contains("aarch64")
            } else if arch == "x86_64" {
                nl.contains("x64") || nl.contains("x86_64") || nl.contains("intel")
            } else {
                true
            }
        };

        let find_app_zip = || {
            assets
                .iter()
                .find(|a| {
                    let nl = a.name.to_ascii_lowercase();
                    is_macos_asset(&nl)
                        && (nl.ends_with(".app.zip") || nl.ends_with(".zip"))
                        && matches_mac_arch(&nl)
                })
                .cloned()
        };
        let find_dmg = || {
            assets
                .iter()
                .find(|a| {
                    let nl = a.name.to_ascii_lowercase();
                    is_macos_asset(&nl) && nl.ends_with(".dmg") && matches_mac_arch(&nl)
                })
                .cloned()
        };

        if install_mode == "macos_dmg" {
            return find_dmg().or_else(find_app_zip);
        }
        return find_app_zip().or_else(find_dmg);
    }

    // Windows asset selection (strictly excludes macOS .dmg / .app.zip / darwin assets)
    let is_windows_zip = |nl: &str| {
        nl.ends_with(".zip")
            && !nl.ends_with(".app.zip")
            && !nl.contains("macos")
            && !nl.contains("darwin")
    };

    let find_portable = || {
        assets
            .iter()
            .find(|a| {
                let nl = a.name.to_ascii_lowercase();
                is_windows_zip(&nl) && (nl.contains("portable") || nl.contains("windows"))
            })
            .or_else(|| {
                assets
                    .iter()
                    .find(|a| is_windows_zip(&a.name.to_ascii_lowercase()))
            })
            .cloned()
    };

    let find_nsis = || {
        assets
            .iter()
            .find(|a| {
                let nl = a.name.to_ascii_lowercase();
                nl.ends_with(".exe") && (nl.contains("setup") || nl.contains("x64"))
            })
            .or_else(|| {
                assets
                    .iter()
                    .find(|a| a.name.to_ascii_lowercase().ends_with(".exe"))
            })
            .cloned()
    };

    if install_mode == "nsis" {
        find_nsis().or_else(find_portable)
    } else {
        find_portable().or_else(find_nsis)
    }
}

pub fn is_trusted_github_download_url(raw_url: &str) -> bool {
    let Ok(u) = reqwest::Url::parse(raw_url) else {
        return false;
    };
    if u.scheme() != "https" {
        return false;
    }
    let Some(host) = u.host_str() else {
        return false;
    };
    let hl = host.to_ascii_lowercase();
    if hl == "github.com" {
        u.path()
            .to_ascii_lowercase()
            .starts_with("/zodiacdevelop/lumina-emby-player/releases/download/")
    } else {
        hl == "objects.githubusercontent.com" || hl == "release-assets.githubusercontent.com"
    }
}

pub fn extract_sha256_for_filename(sums_text: &str, asset_name: &str) -> Option<String> {
    parse_all_sha256_entries(sums_text)
        .into_iter()
        .find(|(fname, _)| fname.eq_ignore_ascii_case(asset_name))
        .map(|(_, hash)| hash)
}

pub fn normalize_version_str(v: &str) -> String {
    v.trim()
        .trim_start_matches(['v', 'V'])
        .trim()
        .to_string()
}

pub fn is_newer_semver(current: &str, latest: &str) -> bool {
    let parse_ver = |raw: &str| -> ((u64, u64, u64), Option<String>) {
        let clean = normalize_version_str(raw);
        let (core, pre) = match clean.split_once('-') {
            Some((c, p)) => (c, Some(p.to_string())),
            None => (clean.as_str(), None),
        };
        let mut nums = core
            .split('.')
            .map(|seg| seg.trim().parse::<u64>().unwrap_or(0));
        let maj = nums.next().unwrap_or(0);
        let min = nums.next().unwrap_or(0);
        let pat = nums.next().unwrap_or(0);
        ((maj, min, pat), pre)
    };

    let (curr_core, curr_pre) = parse_ver(current);
    let (lat_core, lat_pre) = parse_ver(latest);

    if lat_core != curr_core {
        return lat_core > curr_core;
    }
    // Stable 0.2.0 is newer than 0.2.0-beta.1
    match (curr_pre, lat_pre) {
        (Some(_), None) => true,
        (None, Some(_)) => false,
        (Some(cp), Some(lp)) => lp > cp,
        (None, None) => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_semver_comparison_and_prerelease_handling() {
        assert!(is_newer_semver("0.1.0", "v0.1.1"));
        assert!(is_newer_semver("v0.1.0", "0.2.0"));
        assert!(is_newer_semver("0.2.0-beta.1", "0.2.0"));
        assert!(!is_newer_semver("0.1.0", "v0.1.0"));
        assert!(!is_newer_semver("0.2.0", "0.1.9"));
        assert!(!is_newer_semver("0.2.0", "0.2.0-rc.1"));
    }

    #[test]
    fn test_sha256sums_parser_and_trusted_github_origin() {
        let sums = "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855  Lumina-Windows-x64-Portable.zip\n\
                    0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef  Lumina_0.1.1_x64-setup.exe\n";
        assert_eq!(
            extract_sha256_for_filename(sums, "Lumina-Windows-x64-Portable.zip").as_deref(),
            Some("e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855")
        );
        assert!(is_trusted_github_download_url(
            "https://github.com/zodiacdevelop/lumina-emby-player/releases/download/v0.1.1/Lumina-Windows-x64-Portable.zip"
        ));
        assert!(!is_trusted_github_download_url(
            "https://github.com/evil-org/malware/releases/download/v1/payload.exe"
        ));
        assert!(!is_trusted_github_download_url(
            "http://github.com/zodiacdevelop/lumina-emby-player/releases/download/v0.1.1/a.zip"
        ));

        // UTF-8 BOM on line 1 (Windows PowerShell 5.1 Set-Content -Encoding UTF8)
        let bom_sums = "\u{feff}e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855  Lumina-Windows-x64-Portable.zip\r\n\
                        0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef  *Lumina_0.2.1_x64-setup.exe\r\n";
        let entries = parse_all_sha256_entries(bom_sums);
        assert_eq!(entries.len(), 2);
        assert_eq!(entries[0].0, "Lumina-Windows-x64-Portable.zip");
        assert_eq!(entries[1].0, "Lumina_0.2.1_x64-setup.exe");
    }

    #[test]
    fn test_release_tag_redirect_extractor() {
        assert_eq!(
            extract_tag_from_release_url(
                "https://github.com/zodiacdevelop/lumina-emby-player/releases/tag/v0.2.1"
            )
            .as_deref(),
            Some("v0.2.1")
        );
        assert_eq!(
            extract_tag_from_release_url(
                "/zodiacdevelop/lumina-emby-player/releases/tag/v0.3.0-rc.1/?foo=1#notes"
            )
            .as_deref(),
            Some("v0.3.0-rc.1")
        );
        assert!(is_empty_releases_redirect_url(
            "https://github.com/zodiacdevelop/lumina-emby-player/releases"
        ));
        assert_eq!(
            extract_tag_from_release_url("https://github.com/other/repo/releases/tag/v1.0.0"),
            None
        );
    }

    #[test]
    fn test_github_releases_atom_parser_and_html_notes() {
        let sample_atom = r#"<?xml version="1.0" encoding="UTF-8"?>
<feed xmlns="http://www.w3.org/2005/Atom" xmlns:media="http://search.yahoo.com/mrss/" xml:lang="en-US">
  <id>tag:github.com,2008:https://github.com/zodiacdevelop/lumina-emby-player/releases</id>
  <title>Release notes from lumina-emby-player</title>
  <entry>
    <id>tag:github.com,2008:Repository/987654321/v0.2.1</id>
    <updated>2026-12-29T08:00:00Z</updated>
    <link rel="alternate" type="text/html" href="https://github.com/zodiacdevelop/lumina-emby-player/releases/tag/v0.2.1"/>
    <title>Lumina v0.2.1</title>
    <content type="html">&lt;h2&gt;What&#39;s Changed&lt;/h2&gt;
&lt;ul&gt;
&lt;li&gt;修复共享代理 IP 下检查更新返回 403 的问题&lt;/li&gt;
&lt;li&gt;优化 Direct3D 11 &amp;amp; libmpv 全屏切换体验&lt;/li&gt;
&lt;/ul&gt;</content>
    <author>
      <name>zodiacdevelop</name>
    </author>
  </entry>
</feed>"#;

        let entries = parse_github_releases_atom(sample_atom);
        assert_eq!(entries.len(), 1);
        let first = &entries[0];
        assert_eq!(first.tag_name, "v0.2.1");
        assert_eq!(first.title.as_deref(), Some("Lumina v0.2.1"));
        assert_eq!(first.published_at.as_deref(), Some("2026-12-29T08:00:00Z"));
        assert_eq!(
            first.html_url,
            "https://github.com/zodiacdevelop/lumina-emby-player/releases/tag/v0.2.1"
        );
        let notes = first.notes_text.as_deref().unwrap_or("");
        assert!(notes.contains("What's Changed"));
        assert!(notes.contains("• 修复共享代理 IP 下检查更新返回 403 的问题"));
        assert!(notes.contains("• 优化 Direct3D 11 & libmpv 全屏切换体验"));
    }

    #[test]
    fn test_multiplatform_asset_picker_windows_and_macos_arch() {
        let mk = |name: &str| GitHubAssetDto {
            name: name.to_string(),
            browser_download_url: format!(
                "https://github.com/zodiacdevelop/lumina-emby-player/releases/download/v0.2.1/{name}"
            ),
            size: 1024,
        };
        let mixed_assets = vec![
            mk("Lumina-macOS-arm64.app.zip"),
            mk("Lumina-macOS-arm64.dmg"),
            mk("Lumina-macOS-x64.app.zip"),
            mk("Lumina-macOS-x64.dmg"),
            mk("Lumina-Windows-x64-Portable.zip"),
            mk("Lumina_0.2.1_x64-setup.exe"),
        ];

        assert_eq!(
            pick_best_platform_asset(&mixed_assets, "windows", "x86_64", "portable")
                .unwrap()
                .name,
            "Lumina-Windows-x64-Portable.zip"
        );
        assert_eq!(
            pick_best_platform_asset(&mixed_assets, "windows", "x86_64", "nsis")
                .unwrap()
                .name,
            "Lumina_0.2.1_x64-setup.exe"
        );
        assert_eq!(
            pick_best_platform_asset(&mixed_assets, "macos", "aarch64", "macos_app")
                .unwrap()
                .name,
            "Lumina-macOS-arm64.app.zip"
        );
        assert_eq!(
            pick_best_platform_asset(&mixed_assets, "macos", "aarch64", "macos_dmg")
                .unwrap()
                .name,
            "Lumina-macOS-arm64.dmg"
        );
        assert_eq!(
            pick_best_platform_asset(&mixed_assets, "macos", "x86_64", "macos_dmg")
                .unwrap()
                .name,
            "Lumina-macOS-x64.dmg"
        );
    }

    #[test]
    fn test_updater_scripts_include_dll_retry_subdir_sync_and_macos_ditto_fallback() {
        let win_bat = build_portable_updater_batch(
            Path::new(r"C:\Temp\100%App\extracted"),
            Path::new(r"D:\Lumina"),
            Path::new(r"D:\Lumina\Lumina.exe"),
        );
        assert!(win_bat.contains("DisableDelayedExpansion"));
        assert!(win_bat.contains("100%%App"));
        assert!(win_bat.contains(":copied_dll"));
        assert!(win_bat.contains("xcopy /E /I /Y"));

        let mac_sh = build_macos_updater_shell_script(
            4242,
            Path::new("/tmp/lumina/Lumina.app"),
            Path::new("/Applications/Lumina.app"),
            Path::new("/tmp/lumina"),
        );
        assert!(mac_sh.contains("/usr/bin/ditto"));
        assert!(mac_sh.contains("xattr -cr"));
    }
}
