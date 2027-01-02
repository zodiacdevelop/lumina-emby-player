import React, { useEffect, useMemo, useRef, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import {
  Check,
  Cloud,
  CloudDownload,
  CloudUpload,
  Captions,
  Download,
  ExternalLink,
  Eye,
  EyeOff,
  Globe,
  Info,
  Keyboard,
  Loader2,
  Lock,
  MonitorPlay,
  Plus,
  RefreshCw,
  RotateCcw,
  ShieldCheck,
  SlidersHorizontal,
  Unlock,
  X,
} from "lucide-react";
import { useShallow } from "zustand/react/shallow";
import { type SettingsTabId, useAppStore } from "../stores/useAppStore";
import {
  type ContentFilterCatalogPayload,
  formatBytes,
  formatNetSpeed,
} from "../types/emby";
import { IS_MACOS } from "../utils/platform";
import {
  DEFAULT_KEYBINDINGS,
  SHORTCUT_DEFINITIONS,
  type ShortcutActionId,
  eventToShortcutString,
  formatShortcutDisplay,
  isReservedSystemShortcut,
  resolveKeybindings,
} from "../utils/shortcuts";

const SETTINGS_TABS: {
  id: SettingsTabId;
  label: string;
  desc: string;
  icon: React.ReactNode;
}[] = [
  {
    id: "general",
    label: "常规与窗口",
    desc: "托盘行为、缓存与自动更新",
    icon: <SlidersHorizontal className="h-4 w-4 stroke-[1.75]" />,
  },
  {
    id: "family",
    label: "家庭与长辈过滤",
    desc: "默认隐藏分类与管理密码",
    icon: <ShieldCheck className="h-4 w-4 stroke-[1.75]" />,
  },
  {
    id: "playback",
    label: "播放与音画",
    desc: "HDR 直通、硬解与源码音频",
    icon: <MonitorPlay className="h-4 w-4 stroke-[1.75]" />,
  },
  {
    id: "network",
    label: "网络与代理",
    desc: "HTTP / SOCKS5 分流与预读缓冲",
    icon: <Globe className="h-4 w-4 stroke-[1.75]" />,
  },
  {
    id: "subtitles",
    label: "字幕、弹幕与刮削",
    desc: "HDR 字幕压制、弹幕源与密钥",
    icon: <Captions className="h-4 w-4 stroke-[1.75]" />,
  },
  {
    id: "shortcuts",
    label: "快捷键",
    desc: "自定义键位绑定与冲突检测",
    icon: <Keyboard className="h-4 w-4 stroke-[1.75]" />,
  },
  {
    id: "about",
    label: "关于与更新",
    desc: "内核状态与 GitHub 在线更新",
    icon: <Info className="h-4 w-4 stroke-[1.75]" />,
  },
];

export const SettingsPage: React.FC = () => {
  const {
    settings,
    contentFilterHasPin,
    activeServerId,
    proxyStatus,
    monitorHdr,
    mpvAvailable,
    mpvDllPath,
    cacheSizeBytes,
    settingsInitialTab,
    updateCheckResult,
    updateChecking,
    updateApplying,
    updateProgress,
    updateSettings,
    saveContentFilter,
    refreshProxyStatus,
    clearCache,
    checkForUpdates,
    applyGithubUpdate,
    showToast,
  } = useAppStore(
    useShallow((s) => ({
      settings: s.settings,
      contentFilterHasPin: s.contentFilterHasPin,
      activeServerId: s.activeServerId,
      proxyStatus: s.proxyStatus,
      monitorHdr: s.monitorHdr,
      mpvAvailable: s.mpvAvailable,
      mpvDllPath: s.mpvDllPath,
      cacheSizeBytes: s.cacheSizeBytes,
      settingsInitialTab: s.settingsInitialTab,
      updateCheckResult: s.updateCheckResult,
      updateChecking: s.updateChecking,
      updateApplying: s.updateApplying,
      updateProgress: s.updateProgress,
      updateSettings: s.updateSettings,
      saveContentFilter: s.saveContentFilter,
      refreshProxyStatus: s.refreshProxyStatus,
      clearCache: s.clearCache,
      checkForUpdates: s.checkForUpdates,
      applyGithubUpdate: s.applyGithubUpdate,
      showToast: s.showToast,
    }))
  );

  const [activeTab, setActiveTab] = useState<SettingsTabId>(settingsInitialTab);
  const [recordingAction, setRecordingAction] =
    useState<ShortcutActionId | null>(null);
  const [revealedSecrets, setRevealedSecrets] = useState<
    Record<string, boolean>
  >({});

  const rootRef = useRef<HTMLDivElement | null>(null);

  useEffect(() => {
    setActiveTab(settingsInitialTab);
  }, [settingsInitialTab]);

  useEffect(() => {
    const mainEl = rootRef.current?.closest("main");
    if (mainEl) mainEl.scrollTop = 0;
  }, [activeTab]);

  const resolvedBindings = useMemo(
    () => resolveKeybindings(settings.keybindings),
    [settings.keybindings]
  );

  const hasCustomBindings = useMemo(() => {
    return SHORTCUT_DEFINITIONS.some(
      (d) => resolvedBindings[d.id] !== DEFAULT_KEYBINDINGS[d.id]
    );
  }, [resolvedBindings]);

  // Interactive shortcut recorder listener
  useEffect(() => {
    if (!recordingAction) return;

    const onKeyDown = (e: KeyboardEvent) => {
      if (e.isComposing || e.keyCode === 229) return;
      if (useAppStore.getState().showCloseConfirmModal) return;
      if (isReservedSystemShortcut(e)) {
        return;
      }
      e.preventDefault();
      e.stopPropagation();

      if (e.key === "Escape") {
        setRecordingAction(null);
        return;
      }

      // Backspace or Delete without modifiers clears the shortcut binding
      if (
        (e.key === "Backspace" || e.key === "Delete") &&
        !e.ctrlKey &&
        !e.altKey &&
        !e.metaKey &&
        !e.shiftKey
      ) {
        const nextMap = { ...resolvedBindings, [recordingAction]: "" };
        void updateSettings({ keybindings: nextMap });
        setRecordingAction(null);
        showToast("已解除该功能快捷键绑定");
        return;
      }

      const combo = eventToShortcutString(e);
      if (!combo) return;

      const nextMap: Record<string, string> = { ...resolvedBindings };
      let conflictLabel: string | null = null;
      for (const def of SHORTCUT_DEFINITIONS) {
        if (
          def.id !== recordingAction &&
          nextMap[def.id]?.toLowerCase() === combo.toLowerCase()
        ) {
          nextMap[def.id] = "";
          conflictLabel = def.label;
        }
      }
      nextMap[recordingAction] = combo;

      void updateSettings({ keybindings: nextMap });
      setRecordingAction(null);

      if (conflictLabel) {
        showToast(
          `已将「${formatShortcutDisplay(combo)}」从「${conflictLabel}」移至当前项`
        );
      }
    };

    window.addEventListener("keydown", onKeyDown, true);
    return () => window.removeEventListener("keydown", onKeyDown, true);
  }, [recordingAction, resolvedBindings, updateSettings, showToast]);

  const toggleRevealSecret = (key: string) => {
    setRevealedSecrets((prev) => ({ ...prev, [key]: !prev[key] }));
  };

  const openExternal = (url: string) => {
    void invoke("open_external_url", { url }).catch((err) =>
      showToast(String(err))
    );
  };

  const shortcutCategories = [
    "播放与进度",
    "音量与画面",
    "字幕、弹幕与全局",
  ] as const;

  const updatePct =
    updateProgress && updateProgress.totalBytes > 0
      ? Math.min(
          100,
          Math.round(
            (updateProgress.downloadedBytes / updateProgress.totalBytes) * 100
          )
        )
      : 0;

  return (
    <div
      ref={rootRef}
      className="mx-auto max-w-5xl px-8 pt-14 pb-16 text-xs text-zinc-200"
    >
      <div className="mb-7 flex flex-wrap items-end justify-between gap-4">
        <div>
          <h1 className="text-xl font-bold tracking-tight text-white">设置</h1>
          <p className="mt-1 text-xs text-zinc-400">
            管理播放管线、系统托盘行为、代理网络、快捷键与在线更新
          </p>
        </div>
      </div>

      <div className="grid grid-cols-1 gap-7 md:grid-cols-[216px_1fr]">
        {/* Left Category Navigation Rail */}
        <nav className="flex flex-row gap-1 overflow-x-auto md:flex-col md:overflow-visible no-scrollbar">
          {SETTINGS_TABS.map((tab) => {
            const isActive = activeTab === tab.id;
            const showUpdateBadge =
              tab.id === "about" && Boolean(updateCheckResult?.hasUpdate);
            return (
              <button
                key={tab.id}
                type="button"
                onClick={() => {
                  setRecordingAction(null);
                  setActiveTab(tab.id);
                }}
                className={`flex flex-shrink-0 items-center gap-3 rounded-xl px-3.5 py-2.5 text-left transition-colors ${
                  isActive
                    ? "bg-white/[0.1] text-white ring-1 ring-white/[0.12]"
                    : "text-zinc-400 hover:bg-white/[0.04] hover:text-zinc-200"
                }`}
              >
                <span className={isActive ? "text-white" : "text-zinc-400"}>
                  {tab.icon}
                </span>
                <div className="min-w-0 flex-1">
                  <div className="flex items-center gap-1.5 font-medium">
                    <span className="truncate text-[13px]">{tab.label}</span>
                    {showUpdateBadge && (
                      <span className="rounded-full bg-emerald-500/20 px-1.5 py-0.5 text-[10px] font-semibold text-emerald-300 ring-1 ring-emerald-400/30">
                        新版本
                      </span>
                    )}
                  </div>
                  <div className="mt-0.5 hidden truncate text-[11px] text-zinc-500 md:block">
                    {tab.desc}
                  </div>
                </div>
              </button>
            );
          })}
        </nav>

        {/* Right Detail Pane */}
        <div className="min-w-0 space-y-6">
          {/* TAB 1: GENERAL & WINDOW */}
          {activeTab === "general" && (
            <>
              <SettingsGroup
                title={IS_MACOS ? "语言、窗口与程序坞" : "语言、窗口与系统托盘"}
              >
                <SettingsRow
                  label="界面显示语言 (UI Language)"
                  desc="切换侧边栏与媒体库检索界面语言（支持简体中文、繁體中文与 English）"
                  right={
                    <select
                      value={settings.uiLanguage ?? "zh-CN"}
                      onChange={(e) =>
                        void updateSettings({
                          uiLanguage: e.target.value as
                            | "zh-CN"
                            | "zh-TW"
                            | "en-US",
                        })
                      }
                      className="rounded-lg border border-white/10 bg-zinc-900 px-3 py-1.5 text-xs text-zinc-100 outline-none focus:border-white/25"
                    >
                      <option value="zh-CN">简体中文 (zh-CN)</option>
                      <option value="zh-TW">繁體中文 (zh-TW)</option>
                      <option value="en-US">English (en-US)</option>
                    </select>
                  }
                />

                <SettingsRow
                  label="点击关闭按钮时"
                  desc={
                    IS_MACOS
                      ? "后台待命时会自动暂停正在播放的画面，点击程序坞 (Dock) 或菜单栏图标即可恢复"
                      : "最小化到系统托盘后会自动暂停正在播放的画面，单击托盘图标即可恢复"
                  }
                  right={
                    <select
                      value={settings.closeBehavior ?? "ask"}
                      onChange={(e) =>
                        void updateSettings({
                          closeBehavior: e.target.value as
                            | "ask"
                            | "minimize_to_tray"
                            | "exit",
                        })
                      }
                      className="rounded-lg border border-white/10 bg-zinc-900 px-3 py-1.5 text-xs text-zinc-100 outline-none focus:border-white/25"
                    >
                      <option value="ask">每次询问（推荐）</option>
                      <option value="minimize_to_tray">
                        {IS_MACOS ? "隐藏至菜单栏 / 程序坞待命" : "最小化到系统托盘"}
                      </option>
                      <option value="exit">直接退出程序</option>
                    </select>
                  }
                />

                <SettingsRow
                  label="启动时自动检查更新"
                  desc="应用启动后在后台静默对比 GitHub 最新正式版，有更新时轻提示"
                  right={
                    <ToggleSwitch
                      checked={settings.autoCheckUpdates ?? true}
                      onChange={(v) =>
                        void updateSettings({ autoCheckUpdates: v })
                      }
                    />
                  }
                />
              </SettingsGroup>

              <SettingsGroup title="本地存储与磁盘缓存">
                <SettingsRow
                  label="图片、缩略图与外挂字幕缓存"
                  desc={`当前占用 ${formatBytes(
                    cacheSizeBytes
                  )} · 超出 512 MB 时按最近最少使用 (LRU) 自动清理`}
                  right={
                    <button
                      type="button"
                      onClick={() => void clearCache()}
                      className="rounded-lg border border-white/10 bg-white/[0.05] px-3.5 py-1.5 text-xs font-medium text-zinc-200 transition-colors hover:bg-white/[0.11] hover:text-white"
                    >
                      立即清理缓存
                    </button>
                  }
                />
              </SettingsGroup>

              <SettingsGroup title="跨设备端到端加密云同步 (ChaCha20-Poly1305)">
                <SettingsRow
                  label="云端同步后端"
                  desc="将服务器配置、多线路、IPTV 直播源、WebDAV 挂载源、快捷键、跳片头规则与历史在本地口令加密后同步至 WebDAV / 私有 Gist / S3-R2"
                  right={
                    <select
                      value={settings.cloudSync?.provider ?? "webdav"}
                      onChange={(e) =>
                        void updateSettings({
                          cloudSync: {
                            enabled: true,
                            provider: e.target.value as
                              | "webdav"
                              | "gist"
                              | "s3_url",
                            endpoint: settings.cloudSync?.endpoint ?? "",
                            username: settings.cloudSync?.username ?? null,
                            gistId: settings.cloudSync?.gistId ?? null,
                            autoSyncOnStartup:
                              settings.cloudSync?.autoSyncOnStartup ?? false,
                            lastSyncMs: settings.cloudSync?.lastSyncMs ?? null,
                            lastSyncStatus:
                              settings.cloudSync?.lastSyncStatus ?? null,
                            secretToken:
                              settings.cloudSync?.secretToken ?? null,
                            passphrase: settings.cloudSync?.passphrase ?? null,
                          },
                        })
                      }
                      className="rounded-lg border border-white/10 bg-zinc-900 px-3 py-1.5 text-xs text-zinc-100 outline-none focus:border-white/25"
                    >
                      <option value="webdav">WebDAV (NAS / Alist / 坚果云)</option>
                      <option value="gist">GitHub 私有 Gist</option>
                      <option value="s3_url">S3 / Cloudflare R2 对象 URL</option>
                    </select>
                  }
                />

                {(settings.cloudSync?.provider ?? "webdav") !== "gist" ? (
                  <SettingsRow
                    label={
                      (settings.cloudSync?.provider ?? "webdav") === "webdav"
                        ? "WebDAV 同步目录或文件 URL"
                        : "S3 / R2 预签名或对象 URL"
                    }
                    desc="WebDAV 填写目录地址时将自动读写 lumina_sync_v1.enc.json"
                    right={
                      <input
                        type="text"
                        placeholder="https://dav.example.com/lumina/"
                        value={settings.cloudSync?.endpoint ?? ""}
                        onChange={(e) =>
                          void updateSettings({
                            cloudSync: {
                              ...(settings.cloudSync ?? {
                                enabled: true,
                                provider: "webdav",
                                endpoint: "",
                                autoSyncOnStartup: false,
                              }),
                              enabled: true,
                              endpoint: e.target.value,
                            },
                          })
                        }
                        className="w-60 rounded-lg border border-white/10 bg-black/45 px-3 py-1.5 text-xs text-white placeholder-zinc-600 outline-none focus:border-white/30"
                      />
                    }
                  />
                ) : (
                  <SettingsRow
                    label="私有 Gist ID（首次上传可留空自动创建）"
                    desc="在其他设备填入同一 Gist ID 即可解密拉取全部配置"
                    right={
                      <input
                        type="text"
                        placeholder="留空自动新建私有 Gist"
                        value={settings.cloudSync?.gistId ?? ""}
                        onChange={(e) =>
                          void updateSettings({
                            cloudSync: {
                              ...(settings.cloudSync ?? {
                                enabled: true,
                                provider: "gist",
                                endpoint: "",
                                autoSyncOnStartup: false,
                              }),
                              enabled: true,
                              gistId: e.target.value.trim() || null,
                            },
                          })
                        }
                        className="w-60 rounded-lg border border-white/10 bg-black/45 px-3 py-1.5 font-mono text-xs text-white placeholder-zinc-600 outline-none focus:border-white/30"
                      />
                    }
                  />
                )}

                {(settings.cloudSync?.provider ?? "webdav") === "webdav" && (
                  <SettingsRow
                    label="WebDAV 用户名"
                    desc="选填，配合下方密码使用 HTTP Basic 鉴权"
                    right={
                      <input
                        type="text"
                        placeholder="选填"
                        value={settings.cloudSync?.username ?? ""}
                        onChange={(e) =>
                          void updateSettings({
                            cloudSync: {
                              ...(settings.cloudSync ?? {
                                enabled: true,
                                provider: "webdav",
                                endpoint: "",
                                autoSyncOnStartup: false,
                              }),
                              enabled: true,
                              username: e.target.value.trim() || null,
                            },
                          })
                        }
                        className="w-60 rounded-lg border border-white/10 bg-black/45 px-3 py-1.5 text-xs text-white placeholder-zinc-600 outline-none focus:border-white/30"
                      />
                    }
                  />
                )}

                <SettingsRow
                  label={
                    (settings.cloudSync?.provider ?? "webdav") === "gist"
                      ? "GitHub PAT (需 gist 权限)"
                      : (settings.cloudSync?.provider ?? "webdav") === "webdav"
                      ? "WebDAV 密码"
                      : "Authorization Token（可选）"
                  }
                  desc={
                    IS_MACOS
                      ? "通过 macOS 登录钥匙串加密保存在本机，永不随快照上传"
                      : "通过 Windows DPAPI 加密保存在本机，永不随快照上传"
                  }
                  right={
                    <SecretInput
                      placeholder="输入访问凭证"
                      value={settings.cloudSync?.secretToken ?? ""}
                      revealed={Boolean(revealedSecrets.syncToken)}
                      onToggleReveal={() => toggleRevealSecret("syncToken")}
                      onChange={(val) =>
                        void updateSettings({
                          cloudSync: {
                            ...(settings.cloudSync ?? {
                              enabled: true,
                              provider: "webdav",
                              endpoint: "",
                              autoSyncOnStartup: false,
                            }),
                            enabled: true,
                            secretToken: val || null,
                          },
                        })
                      }
                    />
                  }
                />

                <SettingsRow
                  label="端到端加密口令 (Passphrase)"
                  desc="经 PBKDF2-HMAC-SHA256 (12万次迭代) 派生主密钥；请妥善牢记，所有设备保持一致"
                  right={
                    <SecretInput
                      placeholder="至少 4 位加密口令"
                      value={settings.cloudSync?.passphrase ?? ""}
                      revealed={Boolean(revealedSecrets.syncPass)}
                      onToggleReveal={() => toggleRevealSecret("syncPass")}
                      onChange={(val) =>
                        void updateSettings({
                          cloudSync: {
                            ...(settings.cloudSync ?? {
                              enabled: true,
                              provider: "webdav",
                              endpoint: "",
                              autoSyncOnStartup: false,
                            }),
                            enabled: true,
                            passphrase: val || null,
                          },
                        })
                      }
                    />
                  }
                />

                <SettingsRow
                  label="启动时静默拉取云端更新"
                  desc="打开 Lumina 时自动解密拉取并按时间戳无冲突合并最新配置"
                  right={
                    <ToggleSwitch
                      checked={settings.cloudSync?.autoSyncOnStartup ?? false}
                      onChange={(v) =>
                        void updateSettings({
                          cloudSync: {
                            ...(settings.cloudSync ?? {
                              enabled: true,
                              provider: "webdav",
                              endpoint: "",
                              autoSyncOnStartup: false,
                            }),
                            enabled: true,
                            autoSyncOnStartup: v,
                          },
                        })
                      }
                    />
                  }
                />

                <SettingsRow
                  label="停播与变更后静默增量上云"
                  desc="停止播放或新增存储源后自动执行 4 秒防抖合并并加密推送快照，告别手动点击上传"
                  right={
                    <ToggleSwitch
                      checked={settings.cloudSync?.autoPushOnChange ?? false}
                      onChange={(v) =>
                        void updateSettings({
                          cloudSync: {
                            ...(settings.cloudSync ?? {
                              enabled: true,
                              provider: "webdav",
                              endpoint: "",
                              autoSyncOnStartup: false,
                            }),
                            enabled: true,
                            autoPushOnChange: v,
                          },
                        })
                      }
                    />
                  }
                />

                <div className="flex flex-wrap items-center justify-between gap-3 px-4 py-3.5">
                  <div className="flex items-center gap-2 text-[11px] text-zinc-400">
                    <Cloud className="h-3.5 w-3.5 text-zinc-500" />
                    <span>
                      {settings.cloudSync?.lastSyncStatus
                        ? `上次同步：${settings.cloudSync.lastSyncStatus}`
                        : "尚未执行过云端同步"}
                    </span>
                  </div>
                  <div className="flex items-center gap-2">
                    <button
                      type="button"
                      onClick={() => void useAppStore.getState().cloudSyncPull(false)}
                      className="inline-flex items-center gap-1.5 rounded-lg border border-white/10 bg-white/[0.05] px-3 py-1.5 text-xs font-medium text-zinc-200 hover:bg-white/[0.12] hover:text-white"
                    >
                      <CloudDownload className="h-3.5 w-3.5" />
                      <span>拉取并合并</span>
                    </button>
                    <button
                      type="button"
                      onClick={() => void useAppStore.getState().cloudSyncPush()}
                      className="inline-flex items-center gap-1.5 rounded-lg bg-white px-3.5 py-1.5 text-xs font-semibold text-zinc-950 hover:bg-zinc-200"
                    >
                      <CloudUpload className="h-3.5 w-3.5" />
                      <span>加密上传快照</span>
                    </button>
                  </div>
                </div>
              </SettingsGroup>

              <SettingsGroup title="第三方追剧进度自动打卡 (Trakt.tv & Bangumi 番组计划)">
                <SettingsRow
                  label="启用 Trakt.tv 自动打卡"
                  desc="影片或单集播放进度达到 85% 以上停止播放时，自动通过 Trakt REST API v2 记录已看"
                  right={
                    <ToggleSwitch
                      checked={settings.scrobble?.traktEnabled ?? false}
                      onChange={(v) =>
                        void updateSettings({
                          scrobble: {
                            traktEnabled: v,
                            traktClientId:
                              settings.scrobble?.traktClientId ?? null,
                            traktAccessToken:
                              settings.scrobble?.traktAccessToken ?? null,
                            bangumiEnabled:
                              settings.scrobble?.bangumiEnabled ?? false,
                            bangumiAccessToken:
                              settings.scrobble?.bangumiAccessToken ?? null,
                          },
                        })
                      }
                    />
                  }
                />
                {(settings.scrobble?.traktEnabled ?? false) && (
                  <>
                    <SettingsRow
                      label="Trakt Client ID"
                      desc="在 trakt.tv/oauth/applications 创建应用的 Client ID"
                      right={
                        <input
                          type="text"
                          placeholder="Trakt Client ID"
                          value={settings.scrobble?.traktClientId ?? ""}
                          onChange={(e) =>
                            void updateSettings({
                              scrobble: {
                                traktEnabled: true,
                                traktClientId: e.target.value.trim() || null,
                                traktAccessToken:
                                  settings.scrobble?.traktAccessToken ?? null,
                                bangumiEnabled:
                                  settings.scrobble?.bangumiEnabled ?? false,
                                bangumiAccessToken:
                                  settings.scrobble?.bangumiAccessToken ?? null,
                              },
                            })
                          }
                          className="w-60 rounded-lg border border-white/10 bg-black/45 px-3 py-1.5 font-mono text-xs text-white placeholder-zinc-600 outline-none focus:border-white/30"
                        />
                      }
                    />
                    <SettingsRow
                      label="Trakt OAuth Access Token"
                      desc="本机密钥库加密存储，永不明文落盘"
                      right={
                        <SecretInput
                          placeholder="Bearer Access Token"
                          value={settings.scrobble?.traktAccessToken ?? ""}
                          revealed={Boolean(revealedSecrets.traktToken)}
                          onToggleReveal={() => toggleRevealSecret("traktToken")}
                          onChange={(val) =>
                            void updateSettings({
                              scrobble: {
                                traktEnabled: true,
                                traktClientId:
                                  settings.scrobble?.traktClientId ?? null,
                                traktAccessToken: val || null,
                                bangumiEnabled:
                                  settings.scrobble?.bangumiEnabled ?? false,
                                bangumiAccessToken:
                                  settings.scrobble?.bangumiAccessToken ?? null,
                              },
                            })
                          }
                        />
                      }
                    />
                  </>
                )}

                <SettingsRow
                  label="启用 Bangumi (番组计划) 自动点格子"
                  desc="番剧或剧集播放达 85% 时自动检索 Bangumi API v0 并将对应章节标记为「看过」"
                  right={
                    <ToggleSwitch
                      checked={settings.scrobble?.bangumiEnabled ?? false}
                      onChange={(v) =>
                        void updateSettings({
                          scrobble: {
                            traktEnabled:
                              settings.scrobble?.traktEnabled ?? false,
                            traktClientId:
                              settings.scrobble?.traktClientId ?? null,
                            traktAccessToken:
                              settings.scrobble?.traktAccessToken ?? null,
                            bangumiEnabled: v,
                            bangumiAccessToken:
                              settings.scrobble?.bangumiAccessToken ?? null,
                          },
                        })
                      }
                    />
                  }
                />
                {(settings.scrobble?.bangumiEnabled ?? false) && (
                  <SettingsRow
                    label="Bangumi Personal Access Token"
                    desc="前往 next.bgm.tv/demo/access-token 生成个人令牌（本机加密存储）"
                    right={
                      <SecretInput
                        placeholder="Bangumi Access Token"
                        value={settings.scrobble?.bangumiAccessToken ?? ""}
                        revealed={Boolean(revealedSecrets.bgmToken)}
                        onToggleReveal={() => toggleRevealSecret("bgmToken")}
                        onChange={(val) =>
                          void updateSettings({
                            scrobble: {
                              traktEnabled:
                                settings.scrobble?.traktEnabled ?? false,
                              traktClientId:
                                settings.scrobble?.traktClientId ?? null,
                              traktAccessToken:
                                settings.scrobble?.traktAccessToken ?? null,
                              bangumiEnabled: true,
                              bangumiAccessToken: val || null,
                            },
                          })
                        }
                      />
                    }
                  />
                )}
              </SettingsGroup>
            </>
          )}

          {/* TAB 1.5: FAMILY & PARENT CATEGORY FILTER */}
          {activeTab === "family" && (
            <FamilyContentFilterSection
              activeServerId={activeServerId}
              contentFilter={
                settings.contentFilter ?? {
                  enabled: false,
                  defaultEnabledOnSync: false,
                  hideAdultContent: true,
                  hiddenLibraryIds: [],
                  hiddenIptvGroups: [],
                  hiddenSourceIds: [],
                  blockedCategories: [],
                }
              }
              hasPin={contentFilterHasPin}
              onSave={saveContentFilter}
              showToast={showToast}
            />
          )}

          {/* TAB 2: PLAYBACK & AV */}
          {activeTab === "playback" && (
            <>
              <SettingsGroup title="视频渲染与 HDR 管线">
                <SettingsRow
                  label="HDR 色彩输出策略"
                  desc={`当前显示器：${monitorHdr.monitorName} · ${monitorHdr.colorSpaceLabel}`}
                  right={
                    <select
                      value={settings.hdrMode}
                      onChange={(e) =>
                        void updateSettings({
                          hdrMode: e.target.value as
                            | "auto"
                            | "passthrough"
                            | "tonemap_sdr",
                        })
                      }
                      className="rounded-lg border border-white/10 bg-zinc-900 px-3 py-1.5 text-xs text-zinc-100 outline-none focus:border-white/25"
                    >
                      <option value="auto">自动（联动系统 HDR 开关）</option>
                      <option value="passthrough">始终 HDR10 PQ 直通</option>
                      <option value="tonemap_sdr">始终动态映射至 SDR</option>
                    </select>
                  }
                />

                <SettingsRow
                  label="硬件解码引擎"
                  desc={
                    IS_MACOS
                      ? "Apple VideoToolbox 媒体引擎支持 HEVC / AV1 / ProRes 10-bit 零拷贝硬解与超低功耗续航"
                      : "D3D11VA 在 Windows 10/11 下与 gpu-next 10-bit 零拷贝管线兼容性最佳"
                  }
                  right={
                    <select
                      value={
                        IS_MACOS &&
                        (settings.hwdecMode === "d3d11va" ||
                          settings.hwdecMode === "nvdec")
                          ? "videotoolbox"
                          : settings.hwdecMode
                      }
                      onChange={(e) =>
                        void updateSettings({
                          hwdecMode: e.target.value as
                            | "d3d11va"
                            | "nvdec"
                            | "videotoolbox"
                            | "auto-safe"
                            | "no",
                        })
                      }
                      className="rounded-lg border border-white/10 bg-zinc-900 px-3 py-1.5 text-xs text-zinc-100 outline-none focus:border-white/25"
                    >
                      {IS_MACOS ? (
                        <>
                          <option value="videotoolbox">
                            VideoToolbox 原生媒体引擎 (推荐)
                          </option>
                          <option value="auto-safe">自动安全探测</option>
                          <option value="no">纯 CPU 软件解码</option>
                        </>
                      ) : (
                        <>
                          <option value="d3d11va">D3D11VA 原生硬解 (推荐)</option>
                          <option value="nvdec">NVIDIA NVDEC</option>
                          <option value="auto-safe">自动安全探测</option>
                          <option value="no">纯 CPU 软件解码</option>
                        </>
                      )}
                    </select>
                  }
                />

                {IS_MACOS && (
                  <SettingsRow
                    label="macOS 视频渲染后端"
                    desc="默认采用同窗 64-bit Float Apple EDR 管线；Metal / MoltenVK gpu-next 模式将在内置库支持时启用并自动回退保障零异常（重启生效）"
                    right={
                      <select
                        value={settings.macosRenderBackend ?? "auto"}
                        onChange={(e) =>
                          void updateSettings({
                            macosRenderBackend: e.target.value as
                              | "auto"
                              | "metal_gpu_next"
                              | "opengl_edr",
                          })
                        }
                        className="rounded-lg border border-white/10 bg-zinc-900 px-3 py-1.5 text-xs text-zinc-100 outline-none focus:border-white/25"
                      >
                        <option value="auto">自动（推荐 · Apple EDR 零拷贝）</option>
                        <option value="metal_gpu_next">
                          Metal / MoltenVK gpu-next（实验性，自动回退）
                        </option>
                        <option value="opengl_edr">
                          OpenGL 64-bit Float EDR（兼容模式）
                        </option>
                      </select>
                    }
                  />
                )}
              </SettingsGroup>

              <SettingsGroup title="音频输出">
                <SettingsRow
                  label={
                    IS_MACOS
                      ? "CoreAudio 独占采样率直通 (Hog Mode)"
                      : "HDMI 源码独占透传 (WASAPI Exclusive)"
                  }
                  desc={
                    IS_MACOS
                      ? "独占音频设备并自动匹配原始采样率与 AC3/E-AC3 直通，适合外置 USB DAC 或功放"
                      : "向功放或回音壁直通输出 Dolby TrueHD / Atmos / DTS-HD MA 原始比特流"
                  }
                  right={
                    <ToggleSwitch
                      checked={settings.audioExclusivePassthrough}
                      onChange={(v) =>
                        void updateSettings({ audioExclusivePassthrough: v })
                      }
                    />
                  }
                />

                <SettingsRow
                  label="夜间人声动态增强"
                  desc="平衡爆炸音效与轻声对白的音量落差（开启独占源码透传时自动旁路）"
                  right={
                    <ToggleSwitch
                      disabled={settings.audioExclusivePassthrough}
                      checked={settings.audioNightMode}
                      onChange={(v) =>
                        void updateSettings({ audioNightMode: v })
                      }
                    />
                  }
                />
              </SettingsGroup>

              <SettingsGroup title="播放交互">
                <SettingsRow
                  label="跳过片头策略"
                  desc="优先读取 Emby/Jellyfin 章节标记，亦支持在剧集详情页设定单剧跳过秒数"
                  right={
                    <select
                      value={settings.skipIntroMode}
                      onChange={(e) =>
                        void updateSettings({
                          skipIntroMode: e.target.value as
                            | "auto"
                            | "button"
                            | "off",
                        })
                      }
                      className="rounded-lg border border-white/10 bg-zinc-900 px-3 py-1.5 text-xs text-zinc-100 outline-none focus:border-white/25"
                    >
                      <option value="button">浮现「跳过片头」胶囊按钮</option>
                      <option value="auto">自动无感跳过（支持一键撤销）</option>
                      <option value="off">关闭</option>
                    </select>
                  }
                />

                <SettingsRow
                  label="长按快进倍速"
                  desc={`按住「${formatShortcutDisplay(
                    resolvedBindings.seekForwardHold
                  )}」键期间的临时播放倍速，松开即刻恢复原速`}
                  right={
                    <select
                      value={settings.holdSpeedMultiplier}
                      onChange={(e) =>
                        void updateSettings({
                          holdSpeedMultiplier: Number(e.target.value),
                        })
                      }
                      className="rounded-lg border border-white/10 bg-zinc-900 px-3 py-1.5 text-xs text-zinc-100 outline-none focus:border-white/25"
                    >
                      <option value={2.0}>2.0×</option>
                      <option value={2.5}>2.5×</option>
                      <option value={3.0}>3.0×</option>
                      <option value={4.0}>4.0×</option>
                    </select>
                  }
                />
              </SettingsGroup>

              <SettingsGroup title="超分着色器与专家模式 (mpv.conf)">
                <SettingsRow
                  label="默认 GLSL 超分与画质增强"
                  desc="播放期间亦可在右下角「音画与超分」抽屉一键热切换"
                  right={
                    <select
                      value={settings.shaderPreset}
                      onChange={(e) =>
                        void updateSettings({
                          shaderPreset: e.target.value as
                            | "off"
                            | "anime4k_fast"
                            | "anime4k_hq"
                            | "fsrcnnx_like"
                            | "deband_cinema"
                            | "custom",
                        })
                      }
                      className="rounded-lg border border-white/10 bg-zinc-900 px-3 py-1.5 text-xs text-zinc-100 outline-none focus:border-white/25"
                    >
                      <option value="off">关闭（原画直出）</option>
                      <option value="anime4k_fast">Anime4K 轻量清晰</option>
                      <option value="anime4k_hq">Anime4K 高质还原 + 去色带</option>
                      <option value="fsrcnnx_like">电影超分 (AMD CAS 自适应锐化)</option>
                      <option value="deband_cinema">影院去色带增强</option>
                      <option value="custom">自定义 .glsl 着色器列表</option>
                    </select>
                  }
                />

                <div className="px-4 py-3.5">
                  <div className="mb-1.5 flex items-center justify-between">
                    <div>
                      <div className="font-medium text-zinc-100">
                        自定义 mpv.conf 覆盖参数
                      </div>
                      <div className="mt-0.5 text-[11px] text-zinc-500">
                        每行一条 key=value（如 scale=ewa_lanczossharp、dither-depth=auto）；自动拦截 vo / wid / script 等影响合成与安全的键。运行时可热更新项立即生效，初始化项重启生效。
                      </div>
                    </div>
                  </div>
                  <textarea
                    rows={4}
                    spellCheck={false}
                    placeholder={`# 示例（每行一条 mpv 选项）：\n# scale=ewa_lanczossharp\n# dither-depth=auto\n# deband-iterations=2`}
                    value={settings.customMpvConf ?? ""}
                    onChange={(e) =>
                      void updateSettings({ customMpvConf: e.target.value })
                    }
                    className="mt-2 w-full rounded-xl border border-white/10 bg-black/45 p-3 font-mono text-[11.5px] leading-relaxed text-zinc-100 placeholder-zinc-600 outline-none focus:border-white/30"
                  />
                </div>
              </SettingsGroup>
            </>
          )}

          {/* TAB 3: NETWORK & PROXY */}
          {activeTab === "network" && (
            <>
              <div className="flex items-center justify-between rounded-xl border border-white/[0.07] bg-[#121217] px-4 py-3.5">
                <div>
                  <div className="flex items-center gap-2 text-[13px] font-medium text-white">
                    <span
                      className={`h-2 w-2 rounded-full ${
                        proxyStatus.effectiveProxyUrl
                          ? "bg-emerald-400"
                          : "bg-zinc-500"
                      }`}
                    />
                    <span>
                      {proxyStatus.effectiveProxyUrl
                        ? `代理转发已生效：${proxyStatus.summaryLabel}`
                        : "当前为直连模式（未走代理）"}
                    </span>
                  </div>
                  <div className="mt-1 text-[11px] text-zinc-500">
                    内置流中继支持 Emby/Alist 302 跨域重定向鉴权剥离、纯 SOCKS5
                    隧道桥接与 IPv6/局域网直播源自动直连绕过
                  </div>
                </div>
                <button
                  type="button"
                  onClick={() => void refreshProxyStatus()}
                  className="inline-flex flex-shrink-0 items-center gap-1.5 rounded-lg border border-white/10 bg-white/[0.04] px-3 py-1.5 text-xs text-zinc-300 transition-colors hover:bg-white/[0.1] hover:text-white"
                >
                  <RefreshCw className="h-3.5 w-3.5" />
                  <span>刷新检测</span>
                </button>
              </div>

              <SettingsGroup title="代理分流配置">
                <SettingsRow
                  label="代理连接模式"
                  desc={
                    IS_MACOS
                      ? "自动读取 macOS 系统网络代理 (ClashX / Surge / Sing-box)，或单独指定代理端口"
                      : "跟随 Windows 系统代理，或为 Lumina 单独指定本地代理客户端端口"
                  }
                  right={
                    <select
                      value={settings.proxyMode}
                      onChange={(e) =>
                        void updateSettings({
                          proxyMode: e.target.value as
                            | "system"
                            | "custom"
                            | "direct",
                        })
                      }
                      className="rounded-lg border border-white/10 bg-zinc-900 px-3 py-1.5 text-xs text-zinc-100 outline-none focus:border-white/25"
                    >
                      <option value="system">跟随系统代理</option>
                      <option value="custom">手动指定代理地址</option>
                      <option value="direct">强制直连（绕过所有代理）</option>
                    </select>
                  }
                />

                {settings.proxyMode === "custom" && (
                  <SettingsRow
                    label="自定义代理地址"
                    desc="支持 HTTP 与纯 SOCKS5 协议（如 http://127.0.0.1:7897 或 socks5://127.0.0.1:1080）"
                    right={
                      <input
                        type="text"
                        placeholder="http://127.0.0.1:7897"
                        value={settings.customProxyUrl}
                        onChange={(e) =>
                          void updateSettings({
                            customProxyUrl: e.target.value,
                          })
                        }
                        className="w-56 rounded-lg border border-white/10 bg-black/45 px-3 py-1.5 text-xs text-white outline-none focus:border-white/30"
                      />
                    }
                  />
                )}
              </SettingsGroup>

              <SettingsGroup title="流媒体缓冲">
                <SettingsRow
                  label="内存预读环形缓冲容量"
                  desc="调大缓冲可显著提升 4K 原盘高码率流与跨洋 302 网盘拖动响应速度"
                  right={
                    <select
                      value={settings.bufferSizeMb}
                      onChange={(e) =>
                        void updateSettings({
                          bufferSizeMb: Number(e.target.value),
                        })
                      }
                      className="rounded-lg border border-white/10 bg-zinc-900 px-3 py-1.5 text-xs text-zinc-100 outline-none focus:border-white/25"
                    >
                      <option value={128}>128 MB（轻量）</option>
                      <option value={256}>256 MB（均衡推荐）</option>
                      <option value={512}>512 MB（4K 原盘增强）</option>
                    </select>
                  }
                />
              </SettingsGroup>
            </>
          )}

          {/* TAB 4: SUBTITLES, DANMAKU & SCRAPER */}
          {activeTab === "subtitles" && (
            <>
              <SettingsGroup title="字幕渲染与 HDR 护眼压制">
                <SettingsRow
                  label="HDR 字幕峰值亮度"
                  desc="限制 HDR10 直通模式下字幕白电平尼特数，避免暗场字幕刺眼"
                  right={
                    <select
                      value={settings.hdrSubtitlePeakNits}
                      onChange={(e) =>
                        void updateSettings({
                          hdrSubtitlePeakNits: Number(e.target.value),
                        })
                      }
                      className="rounded-lg border border-white/10 bg-zinc-900 px-3 py-1.5 text-xs text-zinc-100 outline-none focus:border-white/25"
                    >
                      <option value={80}>80 nits（暗房柔和）</option>
                      <option value={120}>120 nits（影院舒适）</option>
                      <option value={150}>150 nits（推荐均衡）</option>
                      <option value={203}>203 nits（ITU 参考白）</option>
                      <option value={300}>300 nits（高亮）</option>
                    </select>
                  }
                />

                <SettingsRow
                  label="PGS 图形字幕灰阶柔化"
                  desc="对蓝光原盘内封 PGS (.sup) 位图字幕应用亮度钳制与去饱和处理"
                  right={
                    <ToggleSwitch
                      checked={settings.pgsHdrGrayDimming}
                      onChange={(v) =>
                        void updateSettings({ pgsHdrGrayDimming: v })
                      }
                    />
                  }
                />

                <SettingsRow
                  label="全局字幕缩放比例"
                  desc="同时作用于 ASS / SRT 文本字幕与图形字幕"
                  right={
                    <select
                      value={settings.subtitleScale}
                      onChange={(e) =>
                        void updateSettings({
                          subtitleScale: Number(e.target.value),
                        })
                      }
                      className="rounded-lg border border-white/10 bg-zinc-900 px-3 py-1.5 text-xs text-zinc-100 outline-none focus:border-white/25"
                    >
                      <option value={0.8}>80%</option>
                      <option value={0.9}>90%</option>
                      <option value={1.0}>100%（标准）</option>
                      <option value={1.15}>115%</option>
                      <option value={1.3}>130%</option>
                    </select>
                  }
                />
              </SettingsGroup>

              <SettingsGroup title="弹幕网关与鉴权">
                <SettingsRow
                  label="弹幕源接口地址"
                  desc="默认连接弹弹 Play 官方源，也可填入自建兼容 /api/v2 的弹幕聚合服务"
                  right={
                    <input
                      type="text"
                      placeholder="https://api.dandanplay.net"
                      value={settings.danmakuApiBaseUrl ?? ""}
                      onChange={(e) =>
                        void updateSettings({
                          danmakuApiBaseUrl: e.target.value,
                        })
                      }
                      onBlur={(e) => {
                        if (!e.target.value.trim()) {
                          void updateSettings({
                            danmakuApiBaseUrl: "https://api.dandanplay.net",
                          });
                        }
                      }}
                      className="w-56 rounded-lg border border-white/10 bg-black/45 px-3 py-1.5 text-xs text-white placeholder-zinc-600 outline-none focus:border-white/30"
                    />
                  }
                />

                <SettingsRow
                  label="弹弹 Play 开放平台签名"
                  desc="选填，配置 AppId 与 AppSecret 后自动生成 X-Signature SHA-256 鉴权头"
                  right={
                    <div className="flex items-center gap-1.5">
                      <input
                        type="text"
                        placeholder="AppId"
                        value={settings.danmakuAppId ?? ""}
                        onChange={(e) =>
                          void updateSettings({
                            danmakuAppId: e.target.value.trim() || null,
                          })
                        }
                        className="w-24 rounded-lg border border-white/10 bg-black/45 px-2.5 py-1.5 text-xs text-white placeholder-zinc-600 outline-none focus:border-white/30"
                      />
                      <SecretInput
                        placeholder="AppSecret"
                        value={settings.danmakuAppSecret ?? ""}
                        revealed={Boolean(revealedSecrets.danmakuSecret)}
                        onToggleReveal={() =>
                          toggleRevealSecret("danmakuSecret")
                        }
                        onChange={(val) =>
                          void updateSettings({
                            danmakuAppSecret: val.trim() || null,
                          })
                        }
                        widthClass="w-36"
                      />
                    </div>
                  }
                />
              </SettingsGroup>

              <SettingsGroup
                title={
                  IS_MACOS
                    ? "外部刮削与在线字幕密钥（macOS 钥匙串加密存储）"
                    : "外部刮削与在线字幕密钥（Windows DPAPI 加密存储）"
                }
              >
                <SettingsRow
                  label="TMDB API Key / Read Token"
                  desc="用于 WebDAV 与本地/SMB 挂载目录自动刮削海报墙与中文简介"
                  right={
                    <SecretInput
                      placeholder="选填 v3 Key 或 v4 Token"
                      value={settings.tmdbApiKey ?? ""}
                      revealed={Boolean(revealedSecrets.tmdb)}
                      onToggleReveal={() => toggleRevealSecret("tmdb")}
                      onChange={(val) =>
                        void updateSettings({
                          tmdbApiKey: val.trim() || null,
                        })
                      }
                    />
                  }
                />

                <SettingsRow
                  label="OpenSubtitles API Key"
                  desc="配置后支持按视频首尾 64KB MovieHash 精准检索多语种在线字幕"
                  right={
                    <SecretInput
                      placeholder="选填 REST API v1 Key"
                      value={settings.opensubtitlesApiKey ?? ""}
                      revealed={Boolean(revealedSecrets.opensubs)}
                      onToggleReveal={() => toggleRevealSecret("opensubs")}
                      onChange={(val) =>
                        void updateSettings({
                          opensubtitlesApiKey: val.trim() || null,
                        })
                      }
                    />
                  }
                />

                <SettingsRow
                  label="Assrt 射手网（伪）Token"
                  desc="配置后可在播放抽屉中额外检索中文精校 ASS 特效字幕"
                  right={
                    <SecretInput
                      placeholder="选填 API Token"
                      value={settings.assrtApiToken ?? ""}
                      revealed={Boolean(revealedSecrets.assrt)}
                      onToggleReveal={() => toggleRevealSecret("assrt")}
                      onChange={(val) =>
                        void updateSettings({
                          assrtApiToken: val.trim() || null,
                        })
                      }
                    />
                  }
                />
              </SettingsGroup>
            </>
          )}

          {/* TAB 5: CUSTOM KEYBOARD SHORTCUTS */}
          {activeTab === "shortcuts" && (
            <>
              <div className="flex flex-wrap items-center justify-between gap-3 rounded-xl border border-white/[0.07] bg-[#121217] px-4 py-3">
                <div className="text-zinc-400">
                  点击右侧键位胶囊即可录制新快捷键；录制时按{" "}
                  <kbd className="rounded bg-white/10 px-1.5 py-0.5 text-zinc-200">
                    Backspace
                  </kbd>{" "}
                  可解绑，按{" "}
                  <kbd className="rounded bg-white/10 px-1.5 py-0.5 text-zinc-200">
                    Esc
                  </kbd>{" "}
                  取消。遇到冲突键位会自动迁移。
                </div>

                {hasCustomBindings && (
                  <button
                    type="button"
                    onClick={() => {
                      setRecordingAction(null);
                      void updateSettings({ keybindings: {} });
                      showToast("已恢复全部默认快捷键");
                    }}
                    className="inline-flex flex-shrink-0 items-center gap-1.5 rounded-lg border border-white/10 bg-white/[0.05] px-3 py-1.5 text-xs font-medium text-zinc-200 transition-colors hover:bg-white/[0.12] hover:text-white"
                  >
                    <RotateCcw className="h-3.5 w-3.5" />
                    <span>恢复全部默认</span>
                  </button>
                )}
              </div>

              {shortcutCategories.map((cat) => (
                <SettingsGroup key={cat} title={cat}>
                  {SHORTCUT_DEFINITIONS.filter((d) => d.category === cat).map(
                    (def) => {
                      const currentKey = resolvedBindings[def.id];
                      const isRecording = recordingAction === def.id;
                      const isModified = currentKey !== def.defaultKey;

                      return (
                        <SettingsRow
                          key={def.id}
                          label={def.label}
                          desc={def.desc}
                          right={
                            <div className="flex items-center gap-1.5">
                              {isModified && !isRecording && (
                                <button
                                  type="button"
                                  onClick={() => {
                                    const next = {
                                      ...resolvedBindings,
                                      [def.id]: def.defaultKey,
                                    };
                                    void updateSettings({ keybindings: next });
                                  }}
                                  className="rounded-md p-1.5 text-zinc-500 transition-colors hover:bg-white/[0.06] hover:text-zinc-200"
                                  title={`重置为默认 (${formatShortcutDisplay(
                                    def.defaultKey
                                  )})`}
                                >
                                  <RotateCcw className="h-3 w-3" />
                                </button>
                              )}

                              <button
                                type="button"
                                onClick={() =>
                                  setRecordingAction(
                                    isRecording ? null : def.id
                                  )
                                }
                                className={`min-w-[96px] rounded-lg border px-3 py-1.5 text-center text-[11.5px] font-medium transition-colors ${
                                  isRecording
                                    ? "border-white bg-white text-zinc-950"
                                    : currentKey
                                    ? "border-white/12 bg-black/45 text-zinc-100 hover:border-white/30"
                                    : "border-dashed border-white/12 bg-transparent text-zinc-500 hover:border-white/25 hover:text-zinc-300"
                                }`}
                              >
                                {isRecording
                                  ? "请按下新按键..."
                                  : formatShortcutDisplay(currentKey)}
                              </button>
                            </div>
                          }
                        />
                      );
                    }
                  )}
                </SettingsGroup>
              ))}
            </>
          )}

          {/* TAB 6: ABOUT & GITHUB ONLINE UPDATE */}
          {activeTab === "about" && (
            <>
              <div className="rounded-xl border border-white/[0.07] bg-[#121217] p-5">
                <div className="flex flex-wrap items-start justify-between gap-4">
                  <div className="flex items-center gap-3.5">
                    <img
                      src="/app-icon.png"
                      alt="Lumina"
                      className="h-12 w-12 rounded-xl object-cover ring-1 ring-white/12"
                    />
                    <div>
                      <div className="flex items-center gap-2">
                        <h2 className="text-base font-bold text-white">
                          Lumina Emby Player
                        </h2>
                        <span className="rounded-md border border-white/12 bg-white/[0.05] px-2 py-0.5 font-mono text-[11px] text-zinc-300">
                          v{updateCheckResult?.currentVersion ?? "0.2.0"}
                        </span>
                      </div>
                      <p className="mt-1 text-xs text-zinc-400">
                        {IS_MACOS
                          ? "macOS 原生 Metal / VideoToolbox · Liquid Retina XDR (EDR) 直连媒体播放器"
                          : "Windows 原生 Direct3D 11 10-bit HDR 直连媒体播放器"}
                      </p>
                    </div>
                  </div>

                  <div className="flex flex-wrap items-center gap-2">
                    <button
                      type="button"
                      disabled={updateChecking || updateApplying}
                      onClick={() => void checkForUpdates(false)}
                      className="inline-flex items-center gap-1.5 rounded-lg border border-white/12 bg-white/[0.06] px-3.5 py-2 text-xs font-medium text-zinc-100 transition-colors hover:bg-white/[0.12] disabled:opacity-50"
                    >
                      {updateChecking ? (
                        <Loader2 className="h-3.5 w-3.5 animate-spin" />
                      ) : (
                        <RefreshCw className="h-3.5 w-3.5" />
                      )}
                      <span>{updateChecking ? "正在检查..." : "检查更新"}</span>
                    </button>

                    <button
                      type="button"
                      onClick={() =>
                        openExternal(
                          "https://github.com/zodiacdevelop/lumina-emby-player"
                        )
                      }
                      className="inline-flex items-center gap-1.5 rounded-lg border border-white/10 bg-transparent px-3 py-2 text-xs text-zinc-400 transition-colors hover:bg-white/[0.05] hover:text-zinc-100"
                    >
                      <ExternalLink className="h-3.5 w-3.5" />
                      <span>GitHub 仓库</span>
                    </button>
                  </div>
                </div>

                {/* GitHub Update Result Card */}
                {updateCheckResult && (
                  <div className="mt-5 rounded-xl border border-white/[0.07] bg-black/35 p-4">
                    <div className="flex flex-wrap items-center justify-between gap-3">
                      <div className="flex items-center gap-2">
                        {updateCheckResult.hasUpdate ? (
                          <span className="rounded-full bg-emerald-500/20 px-2.5 py-0.5 text-[11px] font-semibold text-emerald-300 ring-1 ring-emerald-400/30">
                            发现新版本 v{updateCheckResult.latestVersion}
                          </span>
                        ) : (
                          <span className="inline-flex items-center gap-1 rounded-full bg-white/[0.07] px-2.5 py-0.5 text-[11px] font-medium text-zinc-300">
                            <Check className="h-3 w-3 text-emerald-400" />
                            当前已是最新版本
                          </span>
                        )}
                        <span className="font-medium text-zinc-200">
                          {updateCheckResult.releaseTitle}
                        </span>
                      </div>

                      {updateCheckResult.assetName && (
                        <div className="flex items-center gap-2 text-[11px] text-zinc-500">
                          <span>
                            {updateCheckResult.installMode === "nsis"
                              ? "NSIS 安装包"
                              : updateCheckResult.installMode === "macos_app"
                              ? "macOS 热更新包"
                              : updateCheckResult.installMode === "macos_dmg"
                              ? "macOS DMG 镜像"
                              : "便携版更新包"}
                          </span>
                          {updateCheckResult.assetSizeBytes > 0 && (
                            <span>
                              · {formatBytes(updateCheckResult.assetSizeBytes)}
                            </span>
                          )}
                          {updateCheckResult.expectedSha256 && (
                            <span
                              className="inline-flex items-center gap-1 text-emerald-400/90"
                              title={`SHA-256: ${updateCheckResult.expectedSha256}`}
                            >
                              <ShieldCheck className="h-3.5 w-3.5" />
                              SHA-256 签名就绪
                            </span>
                          )}
                        </div>
                      )}
                    </div>

                    {updateCheckResult.releaseNotes && (
                      <pre className="mt-3 max-h-44 overflow-y-auto whitespace-pre-wrap rounded-lg border border-white/[0.05] bg-black/40 p-3 font-sans text-[11.5px] leading-relaxed text-zinc-300">
                        {updateCheckResult.releaseNotes}
                      </pre>
                    )}

                    {/* Active Download & Verification Progress */}
                    {updateApplying && updateProgress && (
                      <div className="mt-4 space-y-1.5">
                        <div className="flex items-center justify-between text-[11px] text-zinc-300">
                          <span>{updateProgress.message}</span>
                          <span className="tabular-nums text-zinc-400">
                            {updateProgress.stage === "downloading"
                              ? updateProgress.totalBytes > 0
                                ? `${updatePct}% · ${formatBytes(
                                    updateProgress.downloadedBytes
                                  )} / ${formatBytes(
                                    updateProgress.totalBytes
                                  )} · ${formatNetSpeed(updateProgress.speedBps)}`
                                : updateProgress.downloadedBytes > 0
                                ? `${formatBytes(
                                    updateProgress.downloadedBytes
                                  )} · ${formatNetSpeed(updateProgress.speedBps)}`
                                : ""
                              : ""}
                          </span>
                        </div>
                        <div className="h-1.5 w-full overflow-hidden rounded-full bg-white/10">
                          <div
                            style={{
                              width: `${
                                updateProgress.stage === "downloading"
                                  ? updateProgress.totalBytes > 0
                                    ? updatePct
                                    : 35
                                  : 100
                              }%`,
                            }}
                            className={`h-full rounded-full bg-white transition-[width] duration-200 ${
                              updateProgress.stage === "downloading" &&
                              updateProgress.totalBytes === 0
                                ? "animate-pulse"
                                : ""
                            }`}
                          />
                        </div>
                      </div>
                    )}

                    {updateCheckResult.hasUpdate && (
                      <div className="mt-4 flex flex-wrap items-center gap-2.5">
                        {updateCheckResult.assetDownloadUrl &&
                        updateCheckResult.expectedSha256 &&
                        /^[0-9a-fA-F]{64}$/.test(
                          updateCheckResult.expectedSha256.trim()
                        ) ? (
                          <button
                            type="button"
                            disabled={updateApplying}
                            onClick={() => void applyGithubUpdate()}
                            className="inline-flex items-center gap-2 rounded-lg bg-white px-4 py-2 text-xs font-semibold text-zinc-950 transition-colors hover:bg-zinc-200 disabled:opacity-50"
                          >
                            {updateApplying ? (
                              <Loader2 className="h-3.5 w-3.5 animate-spin" />
                            ) : (
                              <Download className="h-3.5 w-3.5" />
                            )}
                            <span>
                              {updateApplying
                                ? "正在下载并校验更新..."
                                : updateCheckResult.installMode === "macos_dmg"
                                ? "下载并打开 DMG 更新镜像"
                                : updateCheckResult.installMode === "nsis"
                                ? "下载并启动安装程序"
                                : "一键下载并重启更新"}
                            </span>
                          </button>
                        ) : updateCheckResult.assetDownloadUrl ? (
                          <span className="text-[11.5px] text-zinc-400">
                            该版本缺少 SHA-256 校验签名，请前往 Release 详情页核对下载
                          </span>
                        ) : (
                          <span className="text-[11.5px] text-zinc-400">
                            该版本暂未附带当前平台与架构的自动更新包，可前往详情页手动获取
                          </span>
                        )}

                        <button
                          type="button"
                          onClick={() =>
                            openExternal(updateCheckResult.htmlUrl)
                          }
                          className="inline-flex items-center gap-1.5 rounded-lg border border-white/12 bg-white/[0.05] px-3.5 py-2 text-xs text-zinc-200 transition-colors hover:bg-white/[0.11]"
                        >
                          <ExternalLink className="h-3.5 w-3.5" />
                          <span>查看 Release 详情页</span>
                        </button>
                      </div>
                    )}
                  </div>
                )}
              </div>

              <SettingsGroup title="运行环境诊断">
                <SettingsRow
                  label="libmpv 渲染内核"
                  desc={
                    mpvAvailable
                      ? mpvDllPath ||
                        (IS_MACOS
                          ? "已加载动态库 (vo=gpu-next / Metal · VideoToolbox)"
                          : "已加载动态库 (vo=gpu-next / d3d11)")
                      : IS_MACOS
                      ? "未检测到 libmpv.2.dylib（内置 Frameworks 或执行 brew install mpv 即可启用）"
                      : "未检测到 libmpv-2.dll，请确认位于程序同级或 resources 目录"
                  }
                  right={
                    <span
                      className={`rounded-full px-2.5 py-0.5 text-[11px] font-medium ${
                        mpvAvailable
                          ? "bg-emerald-500/15 text-emerald-300 ring-1 ring-emerald-400/25"
                          : "bg-rose-500/15 text-rose-300 ring-1 ring-rose-400/25"
                      }`}
                    >
                      {mpvAvailable ? "已就绪" : "未加载"}
                    </span>
                  }
                />

                <SettingsRow
                  label={
                    IS_MACOS ? "显示器 EDR / XDR 色彩空间" : "显示器 DXGI 色彩空间"
                  }
                  desc={`${monitorHdr.monitorName} · 峰值亮度 ${Math.round(
                    monitorHdr.maxLuminanceNits
                  )} nits`}
                  right={
                    <span className="font-mono text-[11.5px] text-zinc-300">
                      {monitorHdr.colorSpaceLabel}
                    </span>
                  }
                />
              </SettingsGroup>
            </>
          )}
        </div>
      </div>
    </div>
  );
};

const PRESET_FILTER_CATEGORIES = [
  "恐怖",
  "惊悚",
  "血腥",
  "成人",
  "情色",
  "动漫",
  "二次元",
  "选秀",
  "购物",
  "测试",
];

const FamilyContentFilterSection: React.FC<{
  activeServerId: string | null;
  contentFilter: NonNullable<import("../types/emby").PlayerSettings["contentFilter"]>;
  hasPin: boolean;
  onSave: (
    payload: import("../types/emby").ContentFilterUpdatePayload
  ) => Promise<void>;
  showToast: (msg: string) => void;
}> = ({ activeServerId, contentFilter, hasPin, onSave, showToast }) => {
  const [catalog, setCatalog] = useState<ContentFilterCatalogPayload | null>(
    null
  );
  const [loadingCatalog, setLoadingCatalog] = useState(false);

  const [unlockedPin, setUnlockedPin] = useState<string | null>(null);
  const [pinInput, setPinInput] = useState("");
  const [verifyingPin, setVerifyingPin] = useState(false);

  const [enabled, setEnabled] = useState(contentFilter.enabled);
  const [defaultEnabledOnSync, setDefaultEnabledOnSync] = useState(
    contentFilter.defaultEnabledOnSync
  );
  const [hideAdultContent, setHideAdultContent] = useState(
    contentFilter.hideAdultContent
  );
  const [hiddenLibraryIds, setHiddenLibraryIds] = useState<string[]>(
    contentFilter.hiddenLibraryIds
  );
  const [hiddenIptvGroups, setHiddenIptvGroups] = useState<string[]>(
    contentFilter.hiddenIptvGroups
  );
  const [hiddenSourceIds, setHiddenSourceIds] = useState<string[]>(
    contentFilter.hiddenSourceIds
  );
  const [blockedCategories, setBlockedCategories] = useState<string[]>(
    contentFilter.blockedCategories
  );
  const [customTagInput, setCustomTagInput] = useState("");
  const [newPinInput, setNewPinInput] = useState("");
  const [saving, setSaving] = useState(false);

  const isLocked = hasPin && unlockedPin === null;

  useEffect(() => {
    setEnabled(contentFilter.enabled);
    setDefaultEnabledOnSync(contentFilter.defaultEnabledOnSync);
    setHideAdultContent(contentFilter.hideAdultContent);
    setHiddenLibraryIds(contentFilter.hiddenLibraryIds ?? []);
    setHiddenIptvGroups(contentFilter.hiddenIptvGroups ?? []);
    setHiddenSourceIds(contentFilter.hiddenSourceIds ?? []);
    setBlockedCategories(contentFilter.blockedCategories ?? []);
  }, [contentFilter]);

  useEffect(() => {
    if (isLocked) return;
    let cancelled = false;
    setLoadingCatalog(true);
    void invoke<ContentFilterCatalogPayload>("get_content_filter_catalog", {
      serverId: activeServerId,
    })
      .then((res) => {
        if (!cancelled) setCatalog(res);
      })
      .catch(() => {})
      .finally(() => {
        if (!cancelled) setLoadingCatalog(false);
      });
    return () => {
      cancelled = true;
    };
  }, [activeServerId, isLocked]);

  const handleUnlock = async () => {
    const clean = pinInput.trim();
    if (!clean) return;
    setVerifyingPin(true);
    try {
      const ok = await invoke<boolean>("verify_content_filter_pin", {
        pin: clean,
      });
      if (ok) {
        setUnlockedPin(clean);
        setPinInput("");
      } else {
        showToast("管理密码错误，请重试");
      }
    } catch (err) {
      showToast(String(err));
    } finally {
      setVerifyingPin(false);
    }
  };

  const toggleItemInList = (
    list: string[],
    setter: React.Dispatch<React.SetStateAction<string[]>>,
    value: string
  ) => {
    if (list.includes(value)) {
      setter(list.filter((x) => x !== value));
    } else {
      setter([...list, value]);
    }
  };

  const addCustomCategory = () => {
    const clean = customTagInput.trim();
    if (!clean) return;
    if (
      !blockedCategories.some((x) => x.toLowerCase() === clean.toLowerCase())
    ) {
      setBlockedCategories([...blockedCategories, clean]);
    }
    setCustomTagInput("");
  };

  const persistChanges = async (opts?: { clearPin?: boolean }) => {
    const cleanNewPin = newPinInput.trim();
    if (
      !opts?.clearPin &&
      cleanNewPin &&
      (!/^\d{4,8}$/.test(cleanNewPin))
    ) {
      showToast("管理密码需为 4 至 8 位数字");
      return;
    }
    setSaving(true);
    try {
      await onSave({
        enabled,
        defaultEnabledOnSync,
        hideAdultContent,
        hiddenLibraryIds,
        hiddenIptvGroups,
        hiddenSourceIds,
        blockedCategories,
        currentPin: unlockedPin,
        newPin: opts?.clearPin ? null : cleanNewPin || null,
        clearPin: Boolean(opts?.clearPin),
      });
      if (opts?.clearPin) {
        setUnlockedPin(null);
        setNewPinInput("");
        showToast("已移除分类过滤管理密码并应用最新规则");
      } else {
        if (cleanNewPin) {
          setUnlockedPin(cleanNewPin);
          setNewPinInput("");
        }
        showToast(
          enabled
            ? "已启用并更新家庭与长辈分类过滤规则"
            : "已保存分类过滤配置（当前本机未启用）"
        );
      }
    } catch (err) {
      showToast(String(err));
    } finally {
      setSaving(false);
    }
  };

  if (isLocked) {
    return (
      <SettingsGroup title="家庭与长辈分类过滤（已锁定）">
        <div className="flex flex-col items-center justify-center gap-4 px-6 py-10 text-center">
          <div className="flex h-11 w-11 items-center justify-center rounded-2xl bg-white/[0.06] text-zinc-200 ring-1 ring-white/10">
            <Lock className="h-5 w-5" />
          </div>
          <div>
            <div className="text-sm font-semibold text-white">
              家庭分类过滤已受管理密码保护
            </div>
            <p className="mt-1 max-w-md text-xs leading-relaxed text-zinc-400">
              为防止家中长辈或儿童误触开关或看到已隐藏的分类名称，请输入 4–8 位数字管理密码解锁后再查看或调整过滤列表。
            </p>
          </div>
          <div className="flex items-center gap-2">
            <input
              type="password"
              inputMode="numeric"
              maxLength={8}
              placeholder="输入 4-8 位数字密码"
              value={pinInput}
              onChange={(e) => setPinInput(e.target.value)}
              onKeyDown={(e) => {
                if (e.key === "Enter") void handleUnlock();
              }}
              className="w-44 rounded-lg border border-white/12 bg-black/50 px-3 py-1.5 text-center font-mono text-xs tracking-widest text-white placeholder-zinc-600 outline-none focus:border-white/30"
            />
            <button
              type="button"
              disabled={verifyingPin || pinInput.trim().length < 4}
              onClick={() => void handleUnlock()}
              className="inline-flex items-center gap-1.5 rounded-lg bg-white px-4 py-1.5 text-xs font-semibold text-zinc-950 hover:bg-zinc-200 disabled:opacity-40"
            >
              <Unlock className="h-3.5 w-3.5" />
              <span>解锁配置</span>
            </button>
          </div>
        </div>
      </SettingsGroup>
    );
  }

  return (
    <>
      <SettingsGroup title="家庭与长辈模式总开关">
        <SettingsRow
          label="在本机启用分类与媒体库过滤"
          desc="开启后将从首页焦点横幅、继续观看、最近添加、侧边栏媒体库、全局搜索、相似推荐、电视直播与外部存储中彻底隐藏所选分类"
          right={<ToggleSwitch checked={enabled} onChange={setEnabled} />}
        />

        <SettingsRow
          label="自动屏蔽 18+ / 成人分级与敏感标签"
          desc="自动拦截 NC-17 / R-18 / X / Adult / NSFW / 18+ / 成人 / 情色 / 伦理 等分级与流派标签（无需逐个手动勾选）"
          right={
            <ToggleSwitch
              checked={hideAdultContent}
              onChange={setHideAdultContent}
            />
          }
        />

        <SettingsRow
          label="云同步至新设备时默认开启过滤"
          desc="给父母的客厅电视 (Apple TV / Android TV)、iPad 或电脑拉取加密云同步配置时，自动在新设备上激活下方过滤列表"
          right={
            <ToggleSwitch
              checked={defaultEnabledOnSync}
              onChange={setDefaultEnabledOnSync}
            />
          }
        />
      </SettingsGroup>

      <SettingsGroup title="隐藏指定的媒体库、直播分组与挂载源">
        <div className="space-y-3 px-4 py-3.5">
          <div className="flex items-center justify-between">
            <div>
              <div className="text-[13px] font-medium text-zinc-100">
                隐藏 Emby / Jellyfin 媒体库视图
              </div>
              <div className="mt-0.5 text-[11.5px] text-zinc-500">
                点选要对家人隐藏的媒体库（红色高亮代表已隐藏，其下所有影片均不会出现在首页或搜索中）
              </div>
            </div>
            {loadingCatalog && (
              <Loader2 className="h-3.5 w-3.5 animate-spin text-zinc-400" />
            )}
          </div>
          {catalog && catalog.libraries.length > 0 ? (
            <div className="flex flex-wrap gap-2">
              {catalog.libraries.map((lib) => {
                const hidden = hiddenLibraryIds.includes(lib.Id);
                return (
                  <button
                    key={lib.Id}
                    type="button"
                    onClick={() =>
                      toggleItemInList(
                        hiddenLibraryIds,
                        setHiddenLibraryIds,
                        lib.Id
                      )
                    }
                    className={`inline-flex items-center gap-1.5 rounded-full px-3 py-1 text-xs font-medium transition-colors ${
                      hidden
                        ? "bg-rose-500/20 text-rose-200 ring-1 ring-rose-400/35"
                        : "bg-white/[0.05] text-zinc-300 ring-1 ring-white/10 hover:bg-white/[0.1]"
                    }`}
                  >
                    {hidden ? (
                      <EyeOff className="h-3 w-3 text-rose-300" />
                    ) : (
                      <Check className="h-3 w-3 text-emerald-400" />
                    )}
                    <span>{lib.Name}</span>
                    <span className="text-[10px] opacity-70">
                      {hidden ? "已隐藏" : "显示"}
                    </span>
                  </button>
                );
              })}
            </div>
          ) : (
            <div className="text-[11.5px] text-zinc-500">
              {activeServerId
                ? "暂未读取到媒体库列表（请确认服务器在线）"
                : "连接媒体服务器后可在此勾选需要隐藏的媒体库"}
            </div>
          )}
        </div>

        <div className="space-y-3 px-4 py-3.5">
          <div>
            <div className="text-[13px] font-medium text-zinc-100">
              隐藏 IPTV 电视直播分组
            </div>
            <div className="mt-0.5 text-[11.5px] text-zinc-500">
              过滤父母不需要看到的直播频道分组（如购物台、测试源或特定地区频道）
            </div>
          </div>
          {catalog && catalog.iptvGroups.length > 0 ? (
            <div className="flex flex-wrap gap-2">
              {catalog.iptvGroups.map((grp) => {
                const hidden = hiddenIptvGroups.includes(grp);
                return (
                  <button
                    key={grp}
                    type="button"
                    onClick={() =>
                      toggleItemInList(
                        hiddenIptvGroups,
                        setHiddenIptvGroups,
                        grp
                      )
                    }
                    className={`inline-flex items-center gap-1.5 rounded-full px-3 py-1 text-xs font-medium transition-colors ${
                      hidden
                        ? "bg-rose-500/20 text-rose-200 ring-1 ring-rose-400/35"
                        : "bg-white/[0.05] text-zinc-300 ring-1 ring-white/10 hover:bg-white/[0.1]"
                    }`}
                  >
                    {hidden ? (
                      <EyeOff className="h-3 w-3 text-rose-300" />
                    ) : (
                      <Check className="h-3 w-3 text-emerald-400" />
                    )}
                    <span>{grp}</span>
                  </button>
                );
              })}
            </div>
          ) : (
            <div className="text-[11.5px] text-zinc-500">
              导入 M3U / TXT 直播源后可在此一键勾选需要隐藏的直播分组
            </div>
          )}
        </div>

        <div className="space-y-3 px-4 py-3.5">
          <div>
            <div className="text-[13px] font-medium text-zinc-100">
              隐藏外部 WebDAV / 本地挂载存储源
            </div>
            <div className="mt-0.5 text-[11.5px] text-zinc-500">
              隐藏私人网盘或指定挂载目录，避免出现在外部片源海报墙与全局搜索中
            </div>
          </div>
          {catalog && catalog.externalSources.length > 0 ? (
            <div className="flex flex-wrap gap-2">
              {catalog.externalSources.map((src) => {
                const hidden = hiddenSourceIds.includes(src.id);
                return (
                  <button
                    key={src.id}
                    type="button"
                    onClick={() =>
                      toggleItemInList(
                        hiddenSourceIds,
                        setHiddenSourceIds,
                        src.id
                      )
                    }
                    className={`inline-flex items-center gap-1.5 rounded-full px-3 py-1 text-xs font-medium transition-colors ${
                      hidden
                        ? "bg-rose-500/20 text-rose-200 ring-1 ring-rose-400/35"
                        : "bg-white/[0.05] text-zinc-300 ring-1 ring-white/10 hover:bg-white/[0.1]"
                    }`}
                  >
                    {hidden ? (
                      <EyeOff className="h-3 w-3 text-rose-300" />
                    ) : (
                      <Check className="h-3 w-3 text-emerald-400" />
                    )}
                    <span>{src.name}</span>
                  </button>
                );
              })}
            </div>
          ) : (
            <div className="text-[11.5px] text-zinc-500">
              当前暂无已挂载的 WebDAV 或本地媒体目录
            </div>
          )}
        </div>
      </SettingsGroup>

      <SettingsGroup title="按流派 / 题材关键词过滤">
        <div className="space-y-3 px-4 py-3.5">
          <div>
            <div className="text-[13px] font-medium text-zinc-100">
              屏蔽指定分类标签或关键词
            </div>
            <div className="mt-0.5 text-[11.5px] text-zinc-500">
              匹配媒体库名、影片流派 (Genres)、分级、直播分组及外部目录标题；点击下方常用标签或输入自定义词条
            </div>
          </div>

          <div className="flex flex-wrap gap-1.5">
            {PRESET_FILTER_CATEGORIES.map((tag) => {
              const active = blockedCategories.some(
                (x) => x.toLowerCase() === tag.toLowerCase()
              );
              return (
                <button
                  key={tag}
                  type="button"
                  onClick={() => {
                    if (active) {
                      setBlockedCategories(
                        blockedCategories.filter(
                          (x) => x.toLowerCase() !== tag.toLowerCase()
                        )
                      );
                    } else {
                      setBlockedCategories([...blockedCategories, tag]);
                    }
                  }}
                  className={`rounded-full px-2.5 py-1 text-[11.5px] font-medium transition-colors ${
                    active
                      ? "bg-rose-500/20 text-rose-200 ring-1 ring-rose-400/35"
                      : "bg-white/[0.04] text-zinc-400 ring-1 ring-white/10 hover:text-zinc-200"
                  }`}
                >
                  {active ? `已屏蔽 · ${tag}` : `+ ${tag}`}
                </button>
              );
            })}
          </div>

          {blockedCategories.length > 0 && (
            <div className="flex flex-wrap gap-1.5 pt-1">
              {blockedCategories.map((tag) => (
                <span
                  key={tag}
                  className="inline-flex items-center gap-1 rounded-md bg-white/[0.07] px-2 py-0.5 text-[11px] text-zinc-200 ring-1 ring-white/10"
                >
                  <span>{tag}</span>
                  <button
                    type="button"
                    onClick={() =>
                      setBlockedCategories(
                        blockedCategories.filter((x) => x !== tag)
                      )
                    }
                    className="text-zinc-400 hover:text-white"
                  >
                    <X className="h-3 w-3" />
                  </button>
                </span>
              ))}
            </div>
          )}

          <div className="flex items-center gap-2 pt-1">
            <input
              type="text"
              placeholder="输入自定义屏蔽分类或关键词（回车添加）"
              value={customTagInput}
              onChange={(e) => setCustomTagInput(e.target.value)}
              onKeyDown={(e) => {
                if (e.key === "Enter") {
                  e.preventDefault();
                  addCustomCategory();
                }
              }}
              className="w-72 rounded-lg border border-white/10 bg-black/45 px-3 py-1.5 text-xs text-white placeholder-zinc-600 outline-none focus:border-white/30"
            />
            <button
              type="button"
              onClick={addCustomCategory}
              className="inline-flex items-center gap-1 rounded-lg border border-white/10 bg-white/[0.06] px-3 py-1.5 text-xs text-zinc-200 hover:bg-white/[0.12]"
            >
              <Plus className="h-3.5 w-3.5" />
              <span>添加词条</span>
            </button>
          </div>
        </div>
      </SettingsGroup>

      <SettingsGroup title="分类过滤管理密码（防误触与隐藏分类名称）">
        <SettingsRow
          label={hasPin ? "修改管理密码（已启用硬件加密 PIN 锁）" : "设置 4–8 位数字管理密码（推荐）"}
          desc="启用后进入本页需先验证密码，既可防止父母误关过滤开关，也不会在设置页暴露任何已隐藏的分类名称（密码仅使用本机硬件密钥库加密保存）"
          right={
            <div className="flex items-center gap-2">
              <input
                type="password"
                inputMode="numeric"
                maxLength={8}
                placeholder={hasPin ? "留空保持原密码" : "选填 4-8 位数字"}
                value={newPinInput}
                onChange={(e) => setNewPinInput(e.target.value)}
                className="w-40 rounded-lg border border-white/10 bg-black/45 px-2.5 py-1.5 font-mono text-xs text-white placeholder-zinc-600 outline-none focus:border-white/30"
              />
              {hasPin && (
                <button
                  type="button"
                  disabled={saving}
                  onClick={() => void persistChanges({ clearPin: true })}
                  className="rounded-lg border border-rose-400/25 bg-rose-500/10 px-2.5 py-1.5 text-xs text-rose-200 hover:bg-rose-500/20"
                >
                  清除密码
                </button>
              )}
            </div>
          }
        />

        <div className="flex items-center justify-between gap-3 px-4 py-3.5">
          <div className="text-[11px] text-zinc-400">
            修改后点击右侧保存即可立即刷新首页推荐、媒体库、电视直播与外部存储视图
          </div>
          <div className="flex items-center gap-2">
            {hasPin && unlockedPin && (
              <button
                type="button"
                onClick={() => setUnlockedPin(null)}
                className="inline-flex items-center gap-1.5 rounded-lg border border-white/10 bg-white/[0.05] px-3 py-1.5 text-xs text-zinc-300 hover:bg-white/[0.1]"
              >
                <Lock className="h-3.5 w-3.5" />
                <span>重新锁定</span>
              </button>
            )}
            <button
              type="button"
              disabled={saving}
              onClick={() => void persistChanges()}
              className="inline-flex items-center gap-1.5 rounded-lg bg-white px-4 py-1.5 text-xs font-semibold text-zinc-950 hover:bg-zinc-200 disabled:opacity-50"
            >
              {saving ? (
                <Loader2 className="h-3.5 w-3.5 animate-spin" />
              ) : (
                <ShieldCheck className="h-3.5 w-3.5" />
              )}
              <span>保存并立即生效</span>
            </button>
          </div>
        </div>
      </SettingsGroup>
    </>
  );
};

const SettingsGroup: React.FC<{
  title: string;
  children: React.ReactNode;
}> = ({ title, children }) => (
  <section>
    <h2 className="mb-2 px-1 text-[11.5px] font-medium text-zinc-500">
      {title}
    </h2>
    <div className="divide-y divide-white/[0.05] overflow-hidden rounded-xl border border-white/[0.06] bg-[#121217]">
      {children}
    </div>
  </section>
);

const SettingsRow: React.FC<{
  label: string;
  desc?: string;
  right: React.ReactNode;
}> = ({ label, desc, right }) => (
  <div className="flex flex-wrap items-center justify-between gap-4 px-4 py-3.5 sm:flex-nowrap">
    <div className="min-w-0">
      <div className="text-[13px] font-medium text-zinc-100">{label}</div>
      {desc && (
        <div className="mt-0.5 text-[11.5px] leading-relaxed text-zinc-500">
          {desc}
        </div>
      )}
    </div>
    <div className="flex-shrink-0">{right}</div>
  </div>
);

const SecretInput: React.FC<{
  value: string;
  placeholder: string;
  revealed: boolean;
  onToggleReveal: () => void;
  onChange: (next: string) => void;
  widthClass?: string;
}> = ({
  value,
  placeholder,
  revealed,
  onToggleReveal,
  onChange,
  widthClass = "w-52",
}) => (
  <div className={`relative flex items-center ${widthClass}`}>
    <input
      type={revealed ? "text" : "password"}
      placeholder={placeholder}
      value={value}
      onChange={(e) => onChange(e.target.value)}
      className="w-full rounded-lg border border-white/10 bg-black/45 py-1.5 pl-2.5 pr-7 text-xs text-white placeholder-zinc-600 outline-none focus:border-white/30"
    />
    <button
      type="button"
      onClick={onToggleReveal}
      className="absolute right-1.5 rounded p-1 text-zinc-500 hover:text-zinc-200"
      title={revealed ? "隐藏密钥" : "显示密钥"}
    >
      {revealed ? (
        <EyeOff className="h-3.5 w-3.5" />
      ) : (
        <Eye className="h-3.5 w-3.5" />
      )}
    </button>
  </div>
);

const ToggleSwitch: React.FC<{
  checked: boolean;
  disabled?: boolean;
  onChange: (next: boolean) => void;
}> = ({ checked, disabled, onChange }) => (
  <button
    type="button"
    role="switch"
    aria-checked={checked}
    disabled={disabled}
    onClick={() => onChange(!checked)}
    className={`relative inline-flex h-5 w-9 items-center rounded-full transition-colors duration-200 disabled:opacity-35 ${
      checked ? "bg-white" : "bg-white/15"
    }`}
  >
    <span
      className={`inline-block h-3.5 w-3.5 transform rounded-full transition-transform duration-200 ${
        checked ? "translate-x-4.5 bg-zinc-950" : "translate-x-1 bg-zinc-300"
      }`}
    />
  </button>
);
