use crate::proxy::ProxyManager;
use futures_util::StreamExt;
use reqwest::header::{ACCEPT, USER_AGENT};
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
const GITHUB_RELEASES_LATEST_API: &str =
    "https://api.github.com/repos/zodiacdevelop/lumina-emby-player/releases/latest";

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

pub struct UpdaterService {
    proxy: Arc<ProxyManager>,
    downloading: AtomicBool,
}

impl UpdaterService {
    pub fn new(proxy: Arc<ProxyManager>) -> Arc<Self> {
        Arc::new(Self {
            proxy,
            downloading: AtomicBool::new(false),
        })
    }

    pub fn detect_install_mode() -> &'static str {
        if let Ok(exe) = std::env::current_exe() {
            if let Some(dir) = exe.parent() {
                if dir.join("uninstall.exe").exists() || dir.join("uninst.exe").exists() {
                    return "nsis";
                }
            }
        }
        "portable"
    }

    pub async fn check_latest_release(&self) -> Result<UpdateCheckResult, String> {
        let client = self.proxy.api_client();
        let resp = client
            .get(GITHUB_RELEASES_LATEST_API)
            .header(USER_AGENT, format!("Lumina-Updater/{CURRENT_APP_VERSION}"))
            .header(ACCEPT, "application/vnd.github+json")
            .send()
            .await
            .map_err(|e| format!("请求 GitHub Release 接口失败（请检查网络或代理设置）: {e}"))?;

        if resp.status().as_u16() == 404 {
            return Ok(UpdateCheckResult {
                current_version: CURRENT_APP_VERSION.to_string(),
                latest_version: CURRENT_APP_VERSION.to_string(),
                has_update: false,
                release_title: format!("v{CURRENT_APP_VERSION}"),
                release_notes: "仓库暂未发布正式 Release 版本。".to_string(),
                published_at: None,
                html_url: "https://github.com/zodiacdevelop/lumina-emby-player/releases".to_string(),
                install_mode: Self::detect_install_mode().to_string(),
                asset_name: None,
                asset_download_url: None,
                asset_size_bytes: 0,
                expected_sha256: None,
            });
        }

        if !resp.status().is_success() {
            return Err(format!("GitHub API 返回 HTTP {}", resp.status()));
        }

        let rel: GitHubReleaseDto = resp
            .json()
            .await
            .map_err(|e| format!("解析 GitHub Release 数据失败: {e}"))?;

        if rel.draft {
            return Err("最新发行版仍处于草稿状态".to_string());
        }

        let latest_clean = normalize_version_str(&rel.tag_name);
        let has_update = is_newer_semver(CURRENT_APP_VERSION, &latest_clean);
        let ahead_of_release =
            !has_update && is_newer_semver(&latest_clean, CURRENT_APP_VERSION);
        let install_mode = Self::detect_install_mode();

        let selected_asset = pick_best_windows_asset(&rel.assets, install_mode);
        let effective_mode = match &selected_asset {
            Some(a) if a.name.to_ascii_lowercase().ends_with(".zip") => "portable",
            Some(a) if a.name.to_ascii_lowercase().ends_with(".exe") => "nsis",
            _ => install_mode,
        };

        // Optionally fetch SHA256SUMS.txt if published alongside release artifacts
        let mut expected_sha256 = None;
        if let Some(target_asset) = &selected_asset {
            if let Some(sum_asset) = rel
                .assets
                .iter()
                .find(|a| a.name.eq_ignore_ascii_case("SHA256SUMS.txt"))
            {
                if is_trusted_github_download_url(&sum_asset.browser_download_url) {
                    if let Ok(sum_resp) = client
                        .get(&sum_asset.browser_download_url)
                        .header(USER_AGENT, format!("Lumina-Updater/{CURRENT_APP_VERSION}"))
                        .send()
                        .await
                    {
                        if sum_resp.status().is_success() {
                            if let Ok(sum_txt) = sum_resp.text().await {
                                expected_sha256 =
                                    extract_sha256_for_filename(&sum_txt, &target_asset.name);
                            }
                        }
                    }
                }
            }
        }

        let display_title = if ahead_of_release {
            format!("当前运行构建 v{CURRENT_APP_VERSION}（最新正式标签 v{latest_clean}）")
        } else {
            rel.name
                .filter(|s| !s.trim().is_empty())
                .unwrap_or_else(|| format!("Lumina v{latest_clean}"))
        };

        Ok(UpdateCheckResult {
            current_version: CURRENT_APP_VERSION.to_string(),
            latest_version: if ahead_of_release {
                CURRENT_APP_VERSION.to_string()
            } else {
                latest_clean.clone()
            },
            has_update,
            release_title: display_title,
            release_notes: rel
                .body
                .filter(|s| !s.trim().is_empty())
                .unwrap_or_else(|| "常规稳定性提升与问题修复。".to_string()),
            published_at: rel.published_at,
            html_url: rel.html_url,
            install_mode: effective_mode.to_string(),
            asset_name: selected_asset.as_ref().map(|a| a.name.clone()),
            asset_download_url: selected_asset
                .as_ref()
                .map(|a| a.browser_download_url.clone()),
            asset_size_bytes: selected_asset.as_ref().map(|a| a.size).unwrap_or(0),
            expected_sha256,
        })
    }

    pub async fn download_and_prepare_update(
        &self,
        app: &AppHandle,
        req: &UpdateApplyRequest,
    ) -> Result<PreparedUpdateAction, String> {
        if !is_trusted_github_download_url(&req.download_url) {
            return Err("安全拦截：更新包下载地址不属于受信任的 GitHub 官方域名".to_string());
        }

        let safe_name: String = Path::new(&req.asset_name)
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
            .download_and_prepare_inner(app, req, &safe_name)
            .await;
        self.downloading.store(false, Ordering::SeqCst);
        res
    }

    async fn download_and_prepare_inner(
        &self,
        app: &AppHandle,
        req: &UpdateApplyRequest,
        safe_name: &str,
    ) -> Result<PreparedUpdateAction, String> {
        let work_dir = std::env::temp_dir().join("lumina-self-updater");
        if work_dir.exists() {
            let _ = fs::remove_dir_all(&work_dir);
        }
        fs::create_dir_all(&work_dir).map_err(|e| format!("创建临时更新目录失败: {e}"))?;

        let part_path = work_dir.join(format!("{safe_name}.part"));
        let final_pkg_path = work_dir.join(safe_name);

        let resp = self
            .proxy
            .api_client()
            .get(&req.download_url)
            .header(USER_AGENT, format!("Lumina-Updater/{CURRENT_APP_VERSION}"))
            .send()
            .await
            .map_err(|e| format!("连接更新包下载源失败: {e}"))?;

        if !resp.status().is_success() {
            return Err(format!("下载更新包返回 HTTP {}", resp.status()));
        }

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
        if let Some(expected) = req
            .expected_sha256
            .as_deref()
            .map(|s| s.trim())
            .filter(|s| s.len() == 64)
        {
            if !actual_sha256.eq_ignore_ascii_case(expected) {
                let _ = fs::remove_file(&part_path);
                return Err(format!(
                    "SHA-256 校验未通过（期望 {}…，实际 {}…），已终止更新",
                    &expected[..12],
                    &actual_sha256[..12]
                ));
            }
        }

        fs::rename(&part_path, &final_pkg_path)
            .map_err(|e| format!("重命名更新包失败: {e}"))?;

        if req.install_mode == "nsis" || safe_name.to_ascii_lowercase().ends_with(".exe") {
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
}

pub enum PreparedUpdateAction {
    LaunchInstaller(PathBuf),
    RunBatchScript(PathBuf),
}

impl PreparedUpdateAction {
    pub fn spawn_detached(&self) -> Result<(), String> {
        #[cfg(windows)]
        use std::os::windows::process::CommandExt;
        #[cfg(windows)]
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;

        match self {
            PreparedUpdateAction::LaunchInstaller(exe_path) => {
                Command::new(exe_path)
                    .spawn()
                    .map_err(|e| format!("启动安装向导失败: {e}"))?;
                Ok(())
            }
            PreparedUpdateAction::RunBatchScript(cmd_path) => {
                let mut cmd = Command::new("cmd.exe");
                cmd.args(["/C", &cmd_path.display().to_string()]);
                #[cfg(windows)]
                cmd.creation_flags(CREATE_NO_WINDOW);
                cmd.spawn()
                    .map_err(|e| format!("启动自更新替换进程失败: {e}"))?;
                Ok(())
            }
        }
    }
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
    let exe_name = target_exe
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("Lumina.exe");
    let src = src_dir.display();
    let dst = dst_dir.display();
    let target = target_exe.display();

    format!(
        "@echo off\r\n\
         chcp 65001 >nul\r\n\
         setlocal\r\n\
         for /L %%i in (1,1,25) do (\r\n\
           copy /Y \"{src}\\Lumina.exe\" \"{target}\" >nul 2>&1 && goto :copied_exe\r\n\
           ping 127.0.0.1 -n 2 >nul\r\n\
         )\r\n\
         :copied_exe\r\n\
         if exist \"{src}\\libmpv-2.dll\" (\r\n\
           copy /Y \"{src}\\libmpv-2.dll\" \"{dst}\\libmpv-2.dll\" >nul 2>&1\r\n\
         )\r\n\
         for %%F in (\"{src}\\*\") do (\r\n\
           if /I not \"%%~nxF\"==\"Lumina.exe\" (\r\n\
             copy /Y \"%%~fF\" \"{dst}\\%%~nxF\" >nul 2>&1\r\n\
           )\r\n\
         )\r\n\
         start \"\" \"{dst}\\{exe_name}\"\r\n\
         endlocal\r\n"
    )
}

fn pick_best_windows_asset(
    assets: &[GitHubAssetDto],
    install_mode: &str,
) -> Option<GitHubAssetDto> {
    let find_portable = || {
        assets
            .iter()
            .find(|a| {
                let nl = a.name.to_ascii_lowercase();
                nl.ends_with(".zip") && (nl.contains("portable") || nl.contains("windows"))
            })
            .or_else(|| {
                assets
                    .iter()
                    .find(|a| a.name.to_ascii_lowercase().ends_with(".zip"))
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
            .starts_with("/zodiacdevelop/lumina-emby-player/")
    } else {
        hl == "objects.githubusercontent.com" || hl == "release-assets.githubusercontent.com"
    }
}

pub fn extract_sha256_for_filename(sums_text: &str, asset_name: &str) -> Option<String> {
    for raw_line in sums_text.lines() {
        let line = raw_line.trim();
        if line.len() < 66 {
            continue;
        }
        let mut parts = line.split_whitespace();
        let hash = parts.next()?;
        let fname = parts.next()?.trim_start_matches('*');
        if hash.len() == 64
            && hash.chars().all(|c| c.is_ascii_hexdigit())
            && fname.eq_ignore_ascii_case(asset_name)
        {
            return Some(hash.to_ascii_lowercase());
        }
    }
    None
}

pub fn normalize_version_str(v: &str) -> String {
    v.trim()
        .trim_start_matches(|c| c == 'v' || c == 'V')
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
    }
}
