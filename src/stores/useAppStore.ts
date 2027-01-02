import { create } from "zustand";
import { invoke } from "@tauri-apps/api/core";
import type {
  BootstrapPayload,
  ClientIdentityConfig,
  CloudSyncOutcome,
  ContentFilterSaveResult,
  ContentFilterUpdatePayload,
  DanmakuComment,
  DanmakuEpisodeCandidate,
  DanmakuLoadResult,
  DownloadTask,
  EmbyMediaItem,
  ExternalPlaybackLaunchResult,
  ExternalSourcesPayload,
  ExternalStorageSource,
  HomeDashboardData,
  LiveChannel,
  LiveSubscription,
  LiveTvStatePayload,
  LocalPlaybackLaunchResult,
  LocalPlaybackRecord,
  MonitorHdrInfo,
  PlayerSettings,
  ProxyStatusInfo,
  PublicServerProfile,
  ResolvedPlaybackSession,
  RoutePingResult,
  ScrapedMediaGroup,
  SeriesSkipRule,
  TmdbMatchCandidate,
  TrickplayMeta,
  UpdateCheckResult,
  UpdateProgressEvent,
} from "../types/emby";
import { useMpvStore } from "./useMpvStore";

export type SettingsTabId =
  | "general"
  | "family"
  | "playback"
  | "network"
  | "subtitles"
  | "shortcuts"
  | "about";

let danmakuRequestSeq = 0;
let dashboardRequestSeq = 0;
let playbackLaunchSeq = 0;
const VALID_SHA256_HEX_RE = /^[0-9a-fA-F]{64}$/;

export type ViewRoute =
  | { kind: "home" }
  | { kind: "library"; libraryId: string; libraryName: string }
  | { kind: "favorites" }
  | { kind: "detail"; itemId: string }
  | { kind: "downloads" }
  | { kind: "livetv" }
  | { kind: "sources" }
  | { kind: "sourceDetail"; groupId: string }
  | { kind: "settings" };

export interface LivePlaybackContext {
  channel: LiveChannel;
  sourceIndex: number;
  channelList: LiveChannel[];
}

export interface ActivePlaybackContext {
  mode: "server" | "local" | "external" | "live";
  serverId: string;
  item: EmbyMediaItem;
  seasons: EmbyMediaItem[];
  selectedSeasonId: string;
  episodeQueue: EmbyMediaItem[];
  episodesLoading?: boolean;
  session: ResolvedPlaybackSession;
  trickplay?: TrickplayMeta | null;
  externalGroup?: ScrapedMediaGroup | null;
  externalEpisodeId?: string | null;
  liveContext?: LivePlaybackContext | null;
}

export interface ToastNotice {
  id: number;
  message: string;
  actionLabel?: string;
  onAction?: () => void;
}

function makeSyntheticMediaItem(params: {
  id: string;
  name: string;
  type: "Movie" | "Episode";
  seriesName?: string;
  seasonNumber?: number;
  episodeNumber?: number;
  overview?: string | null;
  year?: number | null;
  durationSec?: number;
}): EmbyMediaItem {
  return {
    Id: params.id,
    Name: params.name,
    Type: params.type,
    SeriesName: params.seriesName,
    ParentIndexNumber: params.seasonNumber,
    IndexNumber: params.episodeNumber,
    Overview: params.overview ?? undefined,
    ProductionYear: params.year ?? undefined,
    RunTimeTicks:
      params.durationSec && params.durationSec > 0
        ? Math.round(params.durationSec * 10_000_000)
        : undefined,
    ImageTags: {},
    BackdropImageTags: [],
    UserData: {
      PlaybackPositionTicks: 0,
      PlayCount: 0,
      IsFavorite: false,
      Played: false,
    },
    MediaSources: [],
    Chapters: [],
    People: [],
  };
}

interface AppStoreState {
  initialized: boolean;
  servers: PublicServerProfile[];
  activeServerId: string | null;
  settings: PlayerSettings;
  contentFilterHasPin: boolean;
  proxyStatus: ProxyStatusInfo;
  seriesSkipRules: Record<string, SeriesSkipRule>;
  localHistory: LocalPlaybackRecord[];
  downloads: DownloadTask[];
  pendingSyncCount: number;
  mpvAvailable: boolean;
  mpvDllPath: string | null;
  monitorHdr: MonitorHdrInfo;
  cacheSizeBytes: number;

  // IPTV Live State
  liveSubscriptions: LiveSubscription[];
  liveChannels: LiveChannel[];
  liveGroups: string[];

  // External Storage (WebDAV / Local / SMB + TMDB) State
  externalSources: ExternalStorageSource[];
  scrapedGroups: ScrapedMediaGroup[];
  externalScanning: boolean;

  // Navigation & UI state
  currentRoute: ViewRoute;
  historyStack: ViewRoute[];
  sidebarCollapsed: boolean;
  showAddServerModal: boolean;
  showRouteSwitcherModal: boolean;
  showSearchModal: boolean;
  showCloseConfirmModal: boolean;
  settingsInitialTab: SettingsTabId;
  toast: ToastNotice | null;

  // GitHub Online Updater State
  updateCheckResult: UpdateCheckResult | null;
  updateChecking: boolean;
  updateApplying: boolean;
  updateProgress: UpdateProgressEvent | null;

  // In-memory LRU / Stale-While-Revalidate caches
  dashboardByServer: Record<string, HomeDashboardData>;
  dashboardLoading: boolean;
  dashboardError: string | null;

  // Active Playback & Danmaku
  activePlayback: ActivePlaybackContext | null;
  playbackClosedVersion: number;
  filterRevision: number;
  danmakuComments: DanmakuComment[];
  danmakuTitle: string;
  danmakuCandidates: DanmakuEpisodeCandidate[];
  danmakuLoading: boolean;

  // Actions
  bootstrap: () => Promise<void>;
  showToast: (message: string, actionLabel?: string, onAction?: () => void) => void;
  navigate: (route: ViewRoute) => void;
  goBack: () => void;
  setSidebarCollapsed: (collapsed: boolean) => void;
  setShowAddServerModal: (open: boolean) => void;
  setShowRouteSwitcherModal: (open: boolean) => void;
  setShowSearchModal: (open: boolean) => void;
  setShowCloseConfirmModal: (open: boolean) => void;
  openSettingsTab: (tab: SettingsTabId) => void;

  // Window Close & Tray Lifecycle
  requestWindowClose: () => Promise<void>;
  hideToTray: (rememberChoice: boolean) => Promise<void>;
  confirmQuitApp: (rememberChoice: boolean) => Promise<void>;

  // GitHub Online Updater
  checkForUpdates: (silent?: boolean) => Promise<UpdateCheckResult | null>;
  applyGithubUpdate: () => Promise<void>;
  setUpdateProgress: (progress: UpdateProgressEvent | null) => void;

  // Server & Route Management
  loginServer: (payload: {
    name: string;
    primaryUrl: string;
    serverType?: string;
    extraRoutes: { label: string; url: string }[];
    username: string;
    password: string;
    identity: ClientIdentityConfig;
  }) => Promise<void>;
  switchServer: (serverId: string) => Promise<void>;
  removeServer: (serverId: string) => Promise<void>;
  pingRoutes: (serverId: string) => Promise<RoutePingResult[]>;
  switchRoute: (serverId: string, routeId: string) => Promise<void>;
  addRoute: (serverId: string, label: string, url: string) => Promise<void>;
  updateServerIdentity: (serverId: string, identity: ClientIdentityConfig) => Promise<void>;

  // Dashboard & Settings
  loadDashboard: (forceRefresh?: boolean) => Promise<void>;
  updateSettings: (patch: Partial<PlayerSettings>) => Promise<void>;
  saveContentFilter: (payload: ContentFilterUpdatePayload) => Promise<void>;
  refreshProxyStatus: () => Promise<void>;
  saveSeriesSkip: (
    seriesId: string,
    introSkipSec: number,
    outroSkipSec: number
  ) => Promise<void>;
  clearCache: () => Promise<void>;

  // Server Playback & Danmaku
  playMedia: (
    item: EmbyMediaItem,
    options?: {
      serverIdOverride?: string;
      mediaSourceId?: string;
      startFromBeginning?: boolean;
      overrideStartSec?: number;
      episodeQueue?: EmbyMediaItem[];
      seasons?: EmbyMediaItem[];
    }
  ) => Promise<void>;
  switchPlaybackSeason: (seasonId: string) => Promise<void>;
  closePlayback: () => Promise<void>;
  setMonitorHdr: (hdr: MonitorHdrInfo) => void;
  loadDanmakuByEpisode: (episodeId: number, titleLabel: string) => Promise<void>;

  // Standalone Local File Playback
  openAndPlayLocalVideo: (
    filePath?: string,
    startFromBeginning?: boolean
  ) => Promise<void>;
  removeLocalHistory: (filePath: string) => Promise<void>;

  // Offline Downloads
  setDownloadsSnapshot: (tasks: DownloadTask[]) => void;
  enqueueDownload: (
    itemId: string,
    mediaSourceId?: string,
    serverIdOverride?: string
  ) => Promise<void>;
  pauseDownload: (taskId: string) => Promise<void>;
  resumeDownload: (taskId: string) => Promise<void>;
  deleteDownload: (taskId: string) => Promise<void>;
  playOfflineTask: (task: DownloadTask) => Promise<void>;

  // IPTV Live Streams
  loadIptvState: () => Promise<void>;
  addOrRefreshIptvSubscription: (params: {
    existingId?: string | null;
    name: string;
    kind: "url" | "file" | "emby_livetv";
    sourceUrlOrPath: string;
    epgUrl?: string | null;
  }) => Promise<void>;
  removeIptvSubscription: (subscriptionId: string) => Promise<void>;
  toggleIptvFavorite: (channelId: string) => Promise<void>;
  refreshIptvEpg: () => Promise<void>;
  playLiveChannel: (
    channel: LiveChannel,
    sourceIndex?: number,
    channelList?: LiveChannel[]
  ) => Promise<void>;
  playDirectLiveUrl: (rawUrl: string, title?: string) => Promise<void>;

  // External Storage (WebDAV / Local / SMB) + TMDB Scraper
  loadExternalSources: () => Promise<void>;
  addExternalSource: (params: {
    name: string;
    kind: "webdav" | "openlist" | "smb" | "local_or_smb";
    endpoint: string;
    username?: string | null;
    password?: string | null;
  }) => Promise<void>;
  removeExternalSource: (sourceId: string) => Promise<void>;
  rescanExternalSource: (sourceId: string) => Promise<void>;
  rescrapeExternalTmdb: () => Promise<void>;
  applyExternalTmdbMatch: (
    groupId: string,
    candidate: TmdbMatchCandidate
  ) => Promise<void>;
  cloudSyncPush: () => Promise<void>;
  cloudSyncPull: (silent?: boolean) => Promise<void>;
  playExternalMedia: (
    groupId: string,
    episodeId?: string,
    startFromBeginning?: boolean
  ) => Promise<void>;
}

import {
  IS_MACOS,
  normalizeEmbyimgUrl,
} from "../utils/platform";

function normalizeLiveChannels(chs: LiveChannel[] | undefined): LiveChannel[] {
  return (chs ?? []).map((ch) => ({
    ...ch,
    logoUrl: normalizeEmbyimgUrl(ch.logoUrl),
  }));
}

function normalizeScrapedGroup(g: ScrapedMediaGroup): ScrapedMediaGroup {
  return {
    ...g,
    posterUrl: normalizeEmbyimgUrl(g.posterUrl),
    backdropUrl: normalizeEmbyimgUrl(g.backdropUrl),
  };
}

function normalizeScrapedGroups(
  groups: ScrapedMediaGroup[] | undefined
): ScrapedMediaGroup[] {
  return (groups ?? []).map(normalizeScrapedGroup);
}

let settingsSaveTimer: ReturnType<typeof setTimeout> | null = null;
let pendingProxyRefresh = false;
let settingsFlushInFlight: Promise<void> | null = null;

const DEBOUNCED_SETTING_KEYS = new Set<keyof PlayerSettings>([
  "customProxyUrl",
  "danmakuApiBaseUrl",
  "danmakuAppId",
  "danmakuAppSecret",
  "opensubtitlesApiKey",
  "assrtApiToken",
  "tmdbApiKey",
  "danmakuOpacity",
  "danmakuFontSize",
  "danmakuSpeed",
  "customMpvConf",
  "cloudSync",
]);

async function flushPendingSettings(): Promise<void> {
  if (settingsSaveTimer != null) {
    clearTimeout(settingsSaveTimer);
    settingsSaveTimer = null;
    const shouldRefreshProxy = pendingProxyRefresh;
    pendingProxyRefresh = false;
    const latest = useAppStore.getState().settings;
    const p = invoke("update_player_settings", { settings: latest })
      .then(async () => {
        if (shouldRefreshProxy) {
          const proxyStatus = await invoke<ProxyStatusInfo>("get_proxy_status");
          useAppStore.setState({ proxyStatus });
        }
      })
      .catch((err) => {
        useAppStore.getState().showToast(`保存设置失败: ${String(err)}`);
      })
      .finally(() => {
        if (settingsFlushInFlight === p) {
          settingsFlushInFlight = null;
        }
      });
    settingsFlushInFlight = p;
    await p;
    return;
  }
  if (settingsFlushInFlight) {
    await settingsFlushInFlight;
  }
}

const DEFAULT_SETTINGS: PlayerSettings = {
  proxyMode: "system",
  customProxyUrl: "http://127.0.0.1:7897",
  hdrMode: "auto",
  audioExclusivePassthrough: false,
  audioNightMode: false,
  hwdecMode: IS_MACOS ? "videotoolbox" : "d3d11va",
  macosRenderBackend: "auto",
  bufferSizeMb: 256,
  skipIntroMode: "button",
  holdSpeedMultiplier: 2.5,
  hdrSubtitlePeakNits: 150,
  pgsHdrGrayDimming: true,
  subtitleScale: 1.0,
  secondarySubPos: 8,
  secondarySubAssOverride: true,
  shaderPreset: "off",
  customShaderPaths: [],
  customMpvConf: "",
  danmakuEnabled: true,
  danmakuOpacity: 0.82,
  danmakuArea: 0.5,
  danmakuFontSize: 23,
  danmakuSpeed: 1.0,
  danmakuOffsetSec: 0,
  closeBehavior: "ask",
  autoCheckUpdates: true,
  keybindings: {},
  danmakuApiBaseUrl: "https://api.dandanplay.net",
  danmakuAppId: null,
  danmakuAppSecret: null,
  opensubtitlesApiKey: null,
  assrtApiToken: null,
  tmdbApiKey: null,
  cloudSync: {
    enabled: false,
    provider: "webdav",
    endpoint: "",
    username: null,
    gistId: null,
    autoSyncOnStartup: false,
    lastSyncMs: null,
    lastSyncStatus: null,
    secretToken: null,
    passphrase: null,
  },
  contentFilter: {
    enabled: false,
    defaultEnabledOnSync: false,
    hideAdultContent: true,
    hiddenLibraryIds: [],
    hiddenIptvGroups: [],
    hiddenSourceIds: [],
    blockedCategories: [],
  },
};

export const useAppStore = create<AppStoreState>((set, get) => ({
  initialized: false,
  servers: [],
  activeServerId: null,
  settings: DEFAULT_SETTINGS,
  contentFilterHasPin: false,
  proxyStatus: {
    mode: "system",
    effectiveProxyUrl: null,
    systemProxyDetected: null,
    summaryLabel: "系统代理检测中",
  },
  seriesSkipRules: {},
  localHistory: [],
  downloads: [],
  pendingSyncCount: 0,
  mpvAvailable: false,
  mpvDllPath: null,
  monitorHdr: {
    hdrActive: false,
    maxLuminanceNits: 250,
    minLuminanceNits: 0.1,
    maxFullFrameNits: 250,
    monitorName: "Display",
    colorSpaceLabel: "SDR",
  },
  cacheSizeBytes: 0,

  liveSubscriptions: [],
  liveChannels: [],
  liveGroups: [],

  externalSources: [],
  scrapedGroups: [],
  externalScanning: false,

  currentRoute: { kind: "home" },
  historyStack: [],
  sidebarCollapsed: false,
  showAddServerModal: false,
  showRouteSwitcherModal: false,
  showSearchModal: false,
  showCloseConfirmModal: false,
  settingsInitialTab: "general",
  toast: null,

  updateCheckResult: null,
  updateChecking: false,
  updateApplying: false,
  updateProgress: null,

  dashboardByServer: {},
  dashboardLoading: false,
  dashboardError: null,

  activePlayback: null,
  playbackClosedVersion: 0,
  filterRevision: 0,
  danmakuComments: [],
  danmakuTitle: "",
  danmakuCandidates: [],
  danmakuLoading: false,

  bootstrap: async () => {
    try {
      const [data, iptvData, extData] = await Promise.all([
        invoke<BootstrapPayload>("get_bootstrap_state"),
        invoke<LiveTvStatePayload>("get_iptv_state").catch(() => ({
          subscriptions: [],
          channels: [],
          groups: [],
        })),
        invoke<ExternalSourcesPayload>("get_external_sources_state").catch(() => ({
          sources: [],
          groups: [],
        })),
      ]);

      const normalizedSettings: PlayerSettings = {
        ...DEFAULT_SETTINGS,
        ...data.settings,
        hwdecMode:
          IS_MACOS &&
          (data.settings.hwdecMode === "d3d11va" ||
            data.settings.hwdecMode === "nvdec")
            ? "videotoolbox"
            : !IS_MACOS && data.settings.hwdecMode === "videotoolbox"
            ? "d3d11va"
            : data.settings.hwdecMode,
      };

      const normalizedChannels = normalizeLiveChannels(iptvData.channels);
      const normalizedGroups = normalizeScrapedGroups(extData.groups);

      set({
        initialized: true,
        servers: data.servers,
        activeServerId: data.activeServerId ?? data.servers[0]?.id ?? null,
        settings: normalizedSettings,
        contentFilterHasPin: Boolean(data.contentFilterHasPin),
        proxyStatus: data.proxyStatus,
        seriesSkipRules: data.seriesSkipRules,
        localHistory: data.localHistory ?? [],
        downloads: data.downloads ?? [],
        pendingSyncCount: data.pendingSyncCount ?? 0,
        mpvAvailable: data.mpvAvailable,
        mpvDllPath: data.mpvDllPath ?? null,
        monitorHdr: data.monitorHdr,
        cacheSizeBytes: data.cacheSizeBytes,
        liveSubscriptions: iptvData.subscriptions,
        liveChannels: normalizedChannels,
        liveGroups: iptvData.groups,
        externalSources: extData.sources,
        scrapedGroups: normalizedGroups,
        showAddServerModal: false,
      });

      if (data.startupVideoPath) {
        void get().openAndPlayLocalVideo(data.startupVideoPath, false);
      } else if (data.activeServerId || data.servers[0]?.id) {
        void get().loadDashboard(true);
      }

      const mergedSettings = { ...DEFAULT_SETTINGS, ...data.settings };
      if (mergedSettings.autoCheckUpdates) {
        setTimeout(() => {
          void get().checkForUpdates(true);
        }, 3500);
      }
      if (
        mergedSettings.cloudSync?.enabled &&
        mergedSettings.cloudSync?.autoSyncOnStartup &&
        mergedSettings.cloudSync?.passphrase
      ) {
        setTimeout(() => {
          void get().cloudSyncPull(true);
        }, 1800);
      }
    } catch (err) {
      set({ initialized: true });
      get().showToast(`初始化失败: ${String(err)}`);
    }
  },

  showToast: (message, actionLabel, onAction) => {
    const id = Date.now();
    set({ toast: { id, message, actionLabel, onAction } });
    setTimeout(() => {
      if (get().toast?.id === id) {
        set({ toast: null });
      }
    }, 4500);
  },

  navigate: (route) => {
    const curr = get().currentRoute;
    const same =
      curr.kind === route.kind &&
      JSON.stringify(curr) === JSON.stringify(route);
    if (same) return;
    set((s) => ({
      historyStack: [...s.historyStack.slice(-24), s.currentRoute],
      currentRoute: route,
    }));
  },

  goBack: () => {
    const stack = get().historyStack;
    if (stack.length === 0) {
      set({ currentRoute: { kind: "home" } });
      return;
    }
    const prev = stack[stack.length - 1];
    set({
      currentRoute: prev,
      historyStack: stack.slice(0, -1),
    });
  },

  setSidebarCollapsed: (collapsed) => set({ sidebarCollapsed: collapsed }),
  setShowAddServerModal: (open) => set({ showAddServerModal: open }),
  setShowRouteSwitcherModal: (open) => set({ showRouteSwitcherModal: open }),
  setShowSearchModal: (open) => set({ showSearchModal: open }),
  setShowCloseConfirmModal: (open) => set({ showCloseConfirmModal: open }),
  openSettingsTab: (tab) => {
    set({ settingsInitialTab: tab });
    get().navigate({ kind: "settings" });
  },

  requestWindowClose: async () => {
    await flushPendingSettings();
    const behavior = get().settings.closeBehavior ?? "ask";
    if (behavior === "minimize_to_tray") {
      await get().hideToTray(false);
    } else if (behavior === "exit") {
      await get().confirmQuitApp(false);
    } else {
      set({ showCloseConfirmModal: true });
    }
  },

  hideToTray: async (rememberChoice) => {
    set({ showCloseConfirmModal: false });
    await flushPendingSettings();
    try {
      const nextSettings = await invoke<PlayerSettings>("hide_to_tray", {
        rememberChoice,
      });
      set({ settings: { ...DEFAULT_SETTINGS, ...nextSettings } });
    } catch (err) {
      get().showToast(`最小化至托盘失败: ${String(err)}`);
    }
  },

  confirmQuitApp: async (rememberChoice) => {
    set({ showCloseConfirmModal: false });
    await flushPendingSettings();
    await invoke("confirm_quit_app", { rememberChoice });
  },

  checkForUpdates: async (silent = false) => {
    if (get().updateChecking) return get().updateCheckResult;
    await flushPendingSettings();
    set({ updateChecking: true });
    try {
      const res = await invoke<UpdateCheckResult>("check_github_update");
      set({ updateCheckResult: res, updateChecking: false });
      if (res.hasUpdate && silent) {
        get().showToast(
          `发现新版本 v${res.latestVersion}`,
          "前往更新",
          () => get().openSettingsTab("about")
        );
      } else if (!silent && !res.hasUpdate) {
        get().showToast(`当前已是最新版本 (v${res.currentVersion})`);
      }
      return res;
    } catch (err) {
      set({ updateChecking: false });
      if (!silent) {
        get().showToast(String(err));
      }
      return null;
    }
  },

  applyGithubUpdate: async () => {
    const info = get().updateCheckResult;
    if (!info || !info.assetDownloadUrl || !info.assetName) {
      get().showToast(
        IS_MACOS
          ? "当前 Release 暂未包含适配本机 Mac 架构的更新包，请前往 GitHub Release 查看"
          : "未找到可用的 Windows 安装包资产，请前往 GitHub Release 页面手动下载"
      );
      return;
    }
    if (
      !info.expectedSha256 ||
      !VALID_SHA256_HEX_RE.test(info.expectedSha256.trim())
    ) {
      get().showToast(
        "该版本缺少有效的 SHA-256 校验签名，请前往 Release 详情页核对下载"
      );
      return;
    }
    if (get().updateApplying) return;
    set({
      updateApplying: true,
      updateProgress: {
        stage: "downloading",
        downloadedBytes: 0,
        totalBytes: info.assetSizeBytes,
        speedBps: 0,
        message: "正在连接 GitHub 下载节点...",
      },
    });
    try {
      const outcome = await invoke<string>("download_and_apply_github_update", {
        request: {
          assetName: info.assetName,
          downloadUrl: info.assetDownloadUrl,
          expectedSha256: info.expectedSha256 ?? null,
          installMode: info.installMode,
        },
      });
      if (outcome === "mounted_dmg") {
        set({ updateApplying: false, updateProgress: null });
        get().showToast(
          "已下载并打开 DMG 安装镜像，请在访达中将 Lumina 拖入 Applications 完成更新"
        );
      }
    } catch (err) {
      set({ updateApplying: false, updateProgress: null });
      get().showToast(`更新失败: ${String(err)}`);
    }
  },

  setUpdateProgress: (progress) => set({ updateProgress: progress }),

  loginServer: async (payload) => {
    await flushPendingSettings();
    const profile = await invoke<PublicServerProfile>("login_emby_server", {
      payload,
    });
    set((s) => {
      const exists = s.servers.some((srv) => srv.id === profile.id);
      return {
        servers: exists
          ? s.servers.map((srv) => (srv.id === profile.id ? profile : srv))
          : [...s.servers, profile],
        activeServerId: profile.id,
        showAddServerModal: false,
        currentRoute: { kind: "home" },
        historyStack: [],
      };
    });
    const kindLabel =
      profile.serverType === "jellyfin" ? "Jellyfin" : "Emby";
    get().showToast(`已连接 ${kindLabel} 服务器：${profile.name}`);
    await get().loadDashboard(true);
  },

  switchServer: async (serverId) => {
    const profile = await invoke<PublicServerProfile>("switch_active_server", {
      serverId,
    });
    set({
      activeServerId: profile.id,
      currentRoute: { kind: "home" },
      historyStack: [],
    });
    void get().loadDashboard(false);
  },

  removeServer: async (serverId) => {
    const nextActive = await invoke<string | null>("remove_server", {
      serverId,
    });
    set((s) => {
      const nextServers = s.servers.filter((srv) => srv.id !== serverId);
      const copyDash = { ...s.dashboardByServer };
      delete copyDash[serverId];
      return {
        servers: nextServers,
        activeServerId: nextActive ?? nextServers[0]?.id ?? null,
        dashboardByServer: copyDash,
        filterRevision: s.filterRevision + 1,
        currentRoute: { kind: "home" },
      };
    });
    if (get().activeServerId) {
      void get().loadDashboard(true);
    }
  },

  pingRoutes: async (serverId) => {
    await flushPendingSettings();
    const res = await invoke<RoutePingResult[]>("ping_server_routes", {
      serverId,
    });
    set((s) => ({
      servers: s.servers.map((srv) =>
        srv.id !== serverId
          ? srv
          : {
              ...srv,
              routes: srv.routes.map((r) => {
                const hit = res.find((p) => p.routeId === r.id);
                return hit ? { ...r, lastPingMs: hit.latencyMs ?? null } : r;
              }),
            }
      ),
    }));
    return res;
  },

  switchRoute: async (serverId, routeId) => {
    const updated = await invoke<PublicServerProfile>("switch_server_route", {
      serverId,
      routeId,
    });
    set((s) => ({
      servers: s.servers.map((srv) => (srv.id === serverId ? updated : srv)),
    }));
    const routeName =
      updated.routes.find((r) => r.id === routeId)?.label ?? "新线路";
    get().showToast(`已切换至「${routeName}」`);
    void get().loadDashboard(true);
  },

  addRoute: async (serverId, label, url) => {
    const updated = await invoke<PublicServerProfile>("add_server_route", {
      serverId,
      label,
      url,
    });
    set((s) => ({
      servers: s.servers.map((srv) => (srv.id === serverId ? updated : srv)),
    }));
    get().showToast("已添加备用接入线路");
  },

  updateServerIdentity: async (serverId, identity) => {
    const updated = await invoke<PublicServerProfile>(
      "update_server_identity",
      {
        serverId,
        identity,
      }
    );
    set((s) => ({
      servers: s.servers.map((srv) => (srv.id === serverId ? updated : srv)),
    }));
    get().showToast("已更新客户端标识策略");
  },

  loadDashboard: async (forceRefresh = false) => {
    const serverId = get().activeServerId;
    if (!serverId) return;

    const cached = get().dashboardByServer[serverId];
    if (cached && !forceRefresh) {
      void invoke<HomeDashboardData>("fetch_home_dashboard", { serverId })
        .then((fresh) => {
          set((s) => ({
            dashboardByServer: { ...s.dashboardByServer, [serverId]: fresh },
          }));
        })
        .catch(() => {});
      return;
    }

    const reqSeq = ++dashboardRequestSeq;
    set({ dashboardLoading: !cached, dashboardError: null });
    try {
      const data = await invoke<HomeDashboardData>("fetch_home_dashboard", {
        serverId,
      });
      set((s) => ({
        ...(reqSeq === dashboardRequestSeq && s.activeServerId === serverId
          ? { dashboardLoading: false, dashboardError: null }
          : {}),
        dashboardByServer: { ...s.dashboardByServer, [serverId]: data },
      }));
    } catch (err) {
      if (reqSeq === dashboardRequestSeq && get().activeServerId === serverId) {
        set({
          dashboardLoading: false,
          dashboardError: String(err),
        });
      }
    }
  },

  updateSettings: async (patch) => {
    const prev = get().settings;
    const proxyChanged =
      ("proxyMode" in patch && patch.proxyMode !== prev.proxyMode) ||
      ("customProxyUrl" in patch &&
        patch.customProxyUrl !== prev.customProxyUrl);
    if (proxyChanged) {
      pendingProxyRefresh = true;
    }

    const merged = { ...prev, ...patch };
    set({ settings: merged });

    const patchKeys = Object.keys(patch) as (keyof PlayerSettings)[];
    const shouldDebounce =
      patchKeys.length > 0 &&
      patchKeys.every((k) => DEBOUNCED_SETTING_KEYS.has(k));

    if (settingsSaveTimer != null) {
      clearTimeout(settingsSaveTimer);
      settingsSaveTimer = null;
    }

    const persistNow = () => {
      const shouldRefreshProxy = pendingProxyRefresh;
      pendingProxyRefresh = false;
      const latest = get().settings;
      const p = invoke("update_player_settings", { settings: latest })
        .then(async () => {
          if (shouldRefreshProxy) {
            const proxyStatus =
              await invoke<ProxyStatusInfo>("get_proxy_status");
            set({ proxyStatus });
          }
        })
        .catch((err) => {
          get().showToast(`保存设置失败: ${String(err)}`);
        })
        .finally(() => {
          if (settingsFlushInFlight === p) {
            settingsFlushInFlight = null;
          }
        });
      settingsFlushInFlight = p;
      return p;
    };

    if (shouldDebounce) {
      settingsSaveTimer = setTimeout(() => {
        settingsSaveTimer = null;
        void persistNow();
      }, 180);
    } else {
      await persistNow();
    }
  },

  saveContentFilter: async (payload) => {
    await flushPendingSettings();
    const res = await invoke<ContentFilterSaveResult>(
      "save_content_filter_settings",
      { payload }
    );
    const currRoute = get().currentRoute;
    const shouldRedirectHome =
      payload.enabled &&
      currRoute.kind === "library" &&
      payload.hiddenLibraryIds.includes(currRoute.libraryId);

    set((s) => ({
      settings: { ...DEFAULT_SETTINGS, ...res.settings },
      contentFilterHasPin: res.hasPin,
      localHistory: res.localHistory ?? s.localHistory,
      downloads: res.downloads ?? s.downloads,
      dashboardByServer: {},
      filterRevision: s.filterRevision + 1,
      ...(shouldRedirectHome ? { currentRoute: { kind: "home" } } : {}),
    }));

    await Promise.all([
      get().loadDashboard(true),
      get().loadIptvState(),
      get().loadExternalSources(),
    ]);
  },

  refreshProxyStatus: async () => {
    await flushPendingSettings();
    try {
      const proxyStatus = await invoke<ProxyStatusInfo>("get_proxy_status");
      set({ proxyStatus });
    } catch {
      // ignore
    }
  },

  saveSeriesSkip: async (seriesId, introSkipSec, outroSkipSec) => {
    const serverId = get().activeServerId;
    if (!serverId) return;
    const rules = await invoke<Record<string, SeriesSkipRule>>(
      "save_series_skip_rule",
      {
        serverId,
        seriesId,
        introSkipSec,
        outroSkipSec,
      }
    );
    set({ seriesSkipRules: rules });
    get().showToast("已保存本剧片头/片尾跳过规则");
  },

  clearCache: async () => {
    const bytes = await invoke<number>("clear_local_cache");
    set({ cacheSizeBytes: bytes });
    get().showToast("已清理本地海报、缩略图与字幕缓存");
  },

  playMedia: async (item, options) => {
    const serverId = options?.serverIdOverride ?? get().activeServerId;
    if (!serverId) return;
    await flushPendingSettings();

    try {
      // If user quick-plays a Series card directly from Home/Library/Search, resolve its target episode first!
      if (item.Type === "Series") {
        const res = await invoke<{
          seasons: EmbyMediaItem[];
          episodes: EmbyMediaItem[];
        }>("fetch_series_seasons_episodes", {
          serverId,
          seriesId: item.Id,
          seasonId: null,
        });
        const targetEp =
          res.episodes.find((ep) => ep.UserData?.PlaybackPositionTicks > 0) ??
          res.episodes.find((ep) => !ep.UserData?.Played) ??
          res.episodes[0];
        if (!targetEp) {
          get().showToast("该剧集下暂无可播放的单集");
          return;
        }
        await get().playMedia(targetEp, {
          ...options,
          serverIdOverride: serverId,
          seasons: res.seasons,
          episodeQueue: res.episodes,
        });
        return;
      }

      const launchSeq = ++playbackLaunchSeq;
      const prevPb = get().activePlayback;
      const inheritedSeasons =
        options?.seasons ??
        (prevPb &&
        prevPb.mode === "server" &&
        prevPb.item.SeriesId &&
        prevPb.item.SeriesId === item.SeriesId
          ? prevPb.seasons
          : []);
      const inheritedQueue =
        options?.episodeQueue && options.episodeQueue.length > 0
          ? options.episodeQueue
          : prevPb &&
            prevPb.mode === "server" &&
            prevPb.item.SeriesId &&
            prevPb.item.SeriesId === item.SeriesId
          ? prevPb.episodeQueue
          : [];

      const session = await invoke<ResolvedPlaybackSession>("start_playback", {
        serverId,
        itemId: item.Id,
        seriesId: item.SeriesId ?? (item.Type === "Series" ? item.Id : null),
        mediaSourceId: options?.mediaSourceId ?? null,
        startFromBeginning: options?.startFromBeginning ?? false,
        overrideStartSec: options?.overrideStartSec ?? null,
      });
      if (launchSeq !== playbackLaunchSeq) return;

      document.documentElement.setAttribute("data-playing", "true");
      useMpvStore
        .getState()
        .primePlaybackSession(session.startPositionSec, session.durationSec);
      const osTitle =
        item.Type === "Episode" && item.IndexNumber != null
          ? `S${String(item.ParentIndexNumber ?? 1).padStart(2, "0")}E${String(
              item.IndexNumber
            ).padStart(2, "0")} · ${item.Name}`
          : item.Name;
      const osArtist =
        item.SeriesName ??
        get().servers.find((s) => s.id === serverId)?.name ??
        null;
      void invoke("update_os_now_playing", {
        title: osTitle,
        artist: osArtist,
        durationSec: session.durationSec,
      }).catch(() => {});
      set({
        activePlayback: {
          mode: "server",
          serverId,
          item,
          seasons: inheritedSeasons,
          selectedSeasonId: item.SeasonId ?? inheritedSeasons[0]?.Id ?? "",
          episodeQueue: inheritedQueue,
          episodesLoading:
            item.Type === "Episode" &&
            !!item.SeriesId &&
            inheritedQueue.length === 0,
          session,
          trickplay: null,
        },
        danmakuComments: [],
        danmakuTitle: "正在匹配弹弹 Play 弹幕库...",
        danmakuCandidates: [],
        danmakuLoading: true,
      });

      // Resolve Trickplay thumbnails asynchronously without delaying playback start
      void invoke<TrickplayMeta>("fetch_trickplay_info", {
        serverId,
        itemId: item.Id,
        mediaSourceId: session.mediaSourceId,
      })
        .then((tp) => {
          const curr = get().activePlayback;
          if (curr && curr.mode === "server" && curr.item.Id === item.Id) {
            set({ activePlayback: { ...curr, trickplay: tp } });
          }
        })
        .catch(() => {});

      if (
        item.Type === "Episode" &&
        item.SeriesId &&
        (inheritedQueue.length === 0 || inheritedSeasons.length === 0)
      ) {
        void invoke<{ seasons: EmbyMediaItem[]; episodes: EmbyMediaItem[] }>(
          "fetch_series_seasons_episodes",
          {
            serverId,
            seriesId: item.SeriesId,
            seasonId: item.SeasonId ?? null,
          }
        )
          .then((res) => {
            const curr = get().activePlayback;
            if (curr && curr.mode === "server" && curr.item.Id === item.Id) {
              set({
                activePlayback: {
                  ...curr,
                  seasons: res.seasons,
                  selectedSeasonId: item.SeasonId ?? res.seasons[0]?.Id ?? "",
                  episodeQueue:
                    curr.episodeQueue.length > 0
                      ? curr.episodeQueue
                      : res.episodes,
                  episodesLoading: false,
                },
              });
            }
          })
          .catch(() => {
            const curr = get().activePlayback;
            if (curr && curr.item.Id === item.Id) {
              set({ activePlayback: { ...curr, episodesLoading: false } });
            }
          });
      }

      const seriesTitle = item.SeriesName || item.Name;
      const seasonNumber = item.ParentIndexNumber ?? null;
      const episodeNumber =
        item.Type === "Episode" ? item.IndexNumber ?? null : null;
      const reqSeq = ++danmakuRequestSeq;

      void invoke<DanmakuLoadResult>("auto_load_danmaku", {
        title: seriesTitle,
        seasonNumber,
        episodeNumber,
        fileName: session.fileName ?? null,
        fileSize: session.fileSize ?? null,
        streamUrl: session.directStreamUrl,
        userAgent: session.userAgent,
      })
        .then((res) => {
          if (reqSeq !== danmakuRequestSeq) return;
          set({
            danmakuLoading: false,
            danmakuComments: res.comments,
            danmakuTitle: res.matched
              ? `${res.matchedTitle} (${res.count} 条)`
              : res.matchedTitle,
            danmakuCandidates: res.candidates,
          });
        })
        .catch(() => {
          if (reqSeq !== danmakuRequestSeq) return;
          set({
            danmakuLoading: false,
            danmakuTitle: "弹幕服务暂不可达，可稍后手动搜索",
          });
        });
    } catch (err) {
      document.documentElement.removeAttribute("data-playing");
      get().showToast(`启动播放失败: ${String(err)}`);
    }
  },

  switchPlaybackSeason: async (seasonId) => {
    const pb = get().activePlayback;
    if (!pb || pb.selectedSeasonId === seasonId) return;

    if (pb.mode === "external" && pb.externalGroup) {
      set({
        activePlayback: { ...pb, selectedSeasonId: seasonId },
      });
      return;
    }

    if (!pb.item.SeriesId) return;
    set({
      activePlayback: {
        ...pb,
        selectedSeasonId: seasonId,
        episodesLoading: true,
      },
    });

    try {
      const res = await invoke<{
        seasons: EmbyMediaItem[];
        episodes: EmbyMediaItem[];
      }>("fetch_series_seasons_episodes", {
        serverId: pb.serverId,
        seriesId: pb.item.SeriesId,
        seasonId,
      });
      const latest = get().activePlayback;
      if (latest && latest.selectedSeasonId === seasonId) {
        set({
          activePlayback: {
            ...latest,
            seasons: res.seasons.length > 0 ? res.seasons : latest.seasons,
            episodeQueue: res.episodes,
            episodesLoading: false,
          },
        });
      }
    } catch (err) {
      const latest = get().activePlayback;
      if (latest) {
        set({ activePlayback: { ...latest, episodesLoading: false } });
      }
      get().showToast(`加载分季剧集失败: ${String(err)}`);
    }
  },

  closePlayback: async () => {
    ++playbackLaunchSeq;
    ++danmakuRequestSeq;
    const prevMode = get().activePlayback?.mode;
    const finalPos = useMpvStore.getState().telemetry?.timePos ?? null;
    document.documentElement.removeAttribute("data-playing");
    set({
      activePlayback: null,
      danmakuComments: [],
    });
    try {
      await invoke("stop_and_close_playback", { finalPositionSec: finalPos });
    } catch {
      // ignore
    } finally {
      set((s) => ({ playbackClosedVersion: s.playbackClosedVersion + 1 }));
      if (prevMode === "local") {
        void invoke<BootstrapPayload>("get_bootstrap_state")
          .then((b) => set({ localHistory: b.localHistory }))
          .catch(() => {});
      } else if (prevMode === "external") {
        void get().loadExternalSources();
      } else if (prevMode === "server") {
        void get().loadDashboard(true);
        void invoke<DownloadTask[]>("list_downloads")
          .then((d) => set({ downloads: d }))
          .catch(() => {});
      }
    }
  },

  setMonitorHdr: (hdr) => set({ monitorHdr: hdr }),

  loadDanmakuByEpisode: async (episodeId, titleLabel) => {
    set({ danmakuLoading: true });
    try {
      const res = await invoke<DanmakuLoadResult>("load_danmaku_by_episode_id", {
        episodeId,
        titleLabel,
      });
      set({
        danmakuLoading: false,
        danmakuComments: res.comments,
        danmakuTitle: `${res.matchedTitle} (${res.count} 条)`,
      });
      get().showToast(`已装载 ${res.count} 条弹幕`);
    } catch (err) {
      set({ danmakuLoading: false });
      get().showToast(`加载弹幕失败: ${String(err)}`);
    }
  },

  // ==========================================================================
  // Standalone Local Video Playback
  // ==========================================================================
  openAndPlayLocalVideo: async (filePath, startFromBeginning = false) => {
    await flushPendingSettings();
    try {
      let targetPath = filePath;
      if (!targetPath) {
        const picked = await invoke<string | null>("pick_local_video_file");
        if (!picked) return;
        targetPath = picked;
      }

      const launchSeq = ++playbackLaunchSeq;
      const launched = await invoke<LocalPlaybackLaunchResult>(
        "start_local_file_playback",
        {
          filePath: targetPath,
          startFromBeginning,
        }
      );
      if (launchSeq !== playbackLaunchSeq) return;

      const cleanTitle = launched.fileName.replace(/\.[^.]+$/, "");
      const syntheticItem = makeSyntheticMediaItem({
        id: `local_${launched.filePath}`,
        name: cleanTitle,
        type: "Movie",
      });

      const syntheticSession: ResolvedPlaybackSession = {
        playSessionId: "local",
        mediaSourceId: "local",
        directStreamUrl: launched.filePath,
        userAgent: "LuminaLocal/1.0",
        startPositionSec: launched.startPositionSec,
        durationSec: 0,
        fileName: launched.fileName,
        fileSize: launched.fileSize,
        mediaSources: [],
        externalSubtitles: [],
        chapters: [],
        segments: {},
      };

      document.documentElement.setAttribute("data-playing", "true");
      useMpvStore
        .getState()
        .primePlaybackSession(launched.startPositionSec, 0);
      void invoke("update_os_now_playing", {
        title: cleanTitle,
        artist: "本地视频文件",
        durationSec: 0,
      }).catch(() => {});
      set({
        localHistory: launched.localHistory,
        activePlayback: {
          mode: "local",
          serverId: "__local",
          item: syntheticItem,
          seasons: [],
          selectedSeasonId: "",
          episodeQueue: [],
          session: syntheticSession,
          trickplay: null,
        },
        danmakuComments: [],
        danmakuTitle: "正在通过本地文件前 16MB 特征哈希匹配弹幕...",
        danmakuCandidates: [],
        danmakuLoading: true,
      });

      const reqSeq = ++danmakuRequestSeq;
      void invoke<DanmakuLoadResult>("auto_load_danmaku", {
        title: cleanTitle,
        seasonNumber: null,
        episodeNumber: null,
        fileName: launched.fileName,
        fileSize: launched.fileSize,
        streamUrl: launched.filePath,
        userAgent: null,
      })
        .then((res) => {
          if (reqSeq !== danmakuRequestSeq) return;
          set({
            danmakuLoading: false,
            danmakuComments: res.comments,
            danmakuTitle: res.matched
              ? `${res.matchedTitle} (${res.count} 条)`
              : res.matchedTitle,
            danmakuCandidates: res.candidates,
          });
        })
        .catch(() => {
          if (reqSeq !== danmakuRequestSeq) return;
          set({
            danmakuLoading: false,
            danmakuTitle: "未匹配到本地视频弹幕，可手动按片名搜索",
          });
        });
    } catch (err) {
      document.documentElement.removeAttribute("data-playing");
      get().showToast(`打开本地视频失败: ${String(err)}`);
    }
  },

  removeLocalHistory: async (filePath) => {
    const next = await invoke<LocalPlaybackRecord[]>(
      "remove_local_history_item",
      { filePath }
    );
    set({ localHistory: next });
  },

  // ==========================================================================
  // Offline Downloads
  // ==========================================================================
  setDownloadsSnapshot: (tasks) => set({ downloads: tasks }),

  enqueueDownload: async (itemId, mediaSourceId, serverIdOverride) => {
    const serverId = serverIdOverride ?? get().activeServerId;
    if (!serverId) return;
    try {
      const task = await invoke<DownloadTask>("enqueue_offline_download", {
        serverId,
        itemId,
        mediaSourceId: mediaSourceId ?? null,
      });
      const all = await invoke<DownloadTask[]>("list_downloads");
      set({ downloads: all });
      if (task.status === "completed") {
        get().showToast("该影片已完成离线缓存");
      } else {
        get().showToast(`已加入离线缓存队列：${task.title}`);
      }
    } catch (err) {
      get().showToast(`添加离线缓存失败: ${String(err)}`);
    }
  },

  pauseDownload: async (taskId) => {
    const tasks = await invoke<DownloadTask[]>("pause_offline_download", {
      taskId,
    });
    set({ downloads: tasks });
  },

  resumeDownload: async (taskId) => {
    const tasks = await invoke<DownloadTask[]>("resume_offline_download", {
      taskId,
    });
    set({ downloads: tasks });
  },

  deleteDownload: async (taskId) => {
    const tasks = await invoke<DownloadTask[]>("delete_offline_download", {
      taskId,
    });
    set({ downloads: tasks });
    get().showToast("已删除离线缓存文件");
  },

  playOfflineTask: async (task) => {
    await get().playMedia(task.itemSnapshot, {
      serverIdOverride: task.serverId,
      mediaSourceId: task.mediaSourceId,
    });
  },

  // ==========================================================================
  // IPTV Live TV
  // ==========================================================================
  loadIptvState: async () => {
    const res = await invoke<LiveTvStatePayload>("get_iptv_state");
    set({
      liveSubscriptions: res.subscriptions,
      liveChannels: normalizeLiveChannels(res.channels),
      liveGroups: res.groups,
    });
  },

  addOrRefreshIptvSubscription: async (params) => {
    await flushPendingSettings();
    const res = await invoke<LiveTvStatePayload>(
      "add_or_refresh_iptv_subscription",
      {
        existingId: params.existingId ?? null,
        name: params.name,
        kind: params.kind,
        sourceUrlOrPath: params.sourceUrlOrPath,
        epgUrl: params.epgUrl ?? null,
      }
    );
    const channels = normalizeLiveChannels(res.channels);
    set({
      liveSubscriptions: res.subscriptions,
      liveChannels: channels,
      liveGroups: res.groups,
    });
    get().showToast(`直播源已更新，共 ${channels.length} 个聚合频道`);
  },

  removeIptvSubscription: async (subscriptionId) => {
    const res = await invoke<LiveTvStatePayload>("remove_iptv_subscription", {
      subscriptionId,
    });
    set({
      liveSubscriptions: res.subscriptions,
      liveChannels: normalizeLiveChannels(res.channels),
      liveGroups: res.groups,
    });
    get().showToast("已移除直播订阅源");
  },

  toggleIptvFavorite: async (channelId) => {
    const res = await invoke<LiveTvStatePayload>("toggle_iptv_favorite", {
      channelId,
    });
    const channels = normalizeLiveChannels(res.channels);
    set((s) => {
      const updatedCurr =
        s.activePlayback?.mode === "live" && s.activePlayback.liveContext
          ? {
              ...s.activePlayback,
              liveContext: {
                ...s.activePlayback.liveContext,
                channel:
                  channels.find(
                    (c) => c.id === s.activePlayback!.liveContext!.channel.id
                  ) ?? s.activePlayback.liveContext.channel,
                channelList: channels,
              },
            }
          : s.activePlayback;
      return {
        liveSubscriptions: res.subscriptions,
        liveChannels: channels,
        liveGroups: res.groups,
        activePlayback: updatedCurr,
      };
    });
  },

  refreshIptvEpg: async () => {
    const res = await invoke<LiveTvStatePayload>("refresh_iptv_epg");
    set({
      liveSubscriptions: res.subscriptions,
      liveChannels: normalizeLiveChannels(res.channels),
      liveGroups: res.groups,
    });
    get().showToast("已刷新电子节目单 (EPG)");
  },

  playLiveChannel: async (channel, sourceIndex = 0, channelList) => {
    await flushPendingSettings();
    const safeIdx = Math.min(
      Math.max(0, sourceIndex),
      Math.max(0, channel.sources.length - 1)
    );
    const src = channel.sources[safeIdx];
    if (!src) {
      get().showToast("当前频道没有有效播放源");
      return;
    }

    const launchSeq = ++playbackLaunchSeq;
    try {
      await invoke("start_live_channel_playback", {
        url: src.url,
        userAgent: src.userAgent ?? null,
        referrer: src.referrer ?? null,
      });
      if (launchSeq !== playbackLaunchSeq) return;

      const syntheticItem = makeSyntheticMediaItem({
        id: `live_${channel.id}`,
        name: channel.name,
        type: "Movie",
        overview: channel.epg?.nowTitle ?? undefined,
      });

      const syntheticSession: ResolvedPlaybackSession = {
        playSessionId: "live",
        mediaSourceId: src.label,
        directStreamUrl: src.url,
        userAgent: src.userAgent ?? "LuminaIPTV/1.0",
        startPositionSec: 0,
        durationSec: 0,
        fileName: src.label,
        fileSize: null,
        mediaSources: [],
        externalSubtitles: [],
        chapters: [],
        segments: {},
      };

      ++danmakuRequestSeq;
      document.documentElement.setAttribute("data-playing", "true");
      useMpvStore.getState().primePlaybackSession(0, 0);
      void invoke("update_os_now_playing", {
        title: channel.name,
        artist: channel.epg?.nowTitle
          ? `${channel.group} · ${channel.epg.nowTitle}`
          : channel.group,
        durationSec: 0,
      }).catch(() => {});
      set({
        activePlayback: {
          mode: "live",
          serverId: "__live",
          item: syntheticItem,
          seasons: [],
          selectedSeasonId: "",
          episodeQueue: [],
          session: syntheticSession,
          trickplay: null,
          liveContext: {
            channel,
            sourceIndex: safeIdx,
            channelList: channelList ?? get().liveChannels,
          },
        },
        danmakuComments: [],
        danmakuTitle: "直播模式",
        danmakuCandidates: [],
        danmakuLoading: false,
      });
    } catch (err) {
      document.documentElement.removeAttribute("data-playing");
      get().showToast(`直播频道连接失败: ${String(err)}`);
    }
  },

  playDirectLiveUrl: async (rawUrl, title = "自定义直播流") => {
    const u = rawUrl.trim();
    if (!u) return;
    const tempCh: LiveChannel = {
      id: "direct_stream",
      subscriptionId: "direct",
      name: title.trim() || "自定义直播流",
      group: "直链播放",
      sources: [
        {
          label: "直连源",
          url: u,
          isIpv6: u.includes("["),
          isLan: false,
        },
      ],
      isFavorite: false,
    };
    await get().playLiveChannel(tempCh, 0, get().liveChannels);
  },

  // ==========================================================================
  // External Storage (WebDAV / Local / SMB) + Built-in TMDB Scraper
  // ==========================================================================
  loadExternalSources: async () => {
    const res = await invoke<ExternalSourcesPayload>(
      "get_external_sources_state"
    );
    set({
      externalSources: res.sources,
      scrapedGroups: normalizeScrapedGroups(res.groups),
    });
  },

  addExternalSource: async (params) => {
    await flushPendingSettings();
    set({ externalScanning: true });
    try {
      const res = await invoke<ExternalSourcesPayload>("add_external_source", {
        name: params.name,
        kind: params.kind,
        endpoint: params.endpoint,
        username: params.username ?? null,
        password: params.password ?? null,
      });
      const groups = normalizeScrapedGroups(res.groups);
      set({
        externalSources: res.sources,
        scrapedGroups: groups,
        externalScanning: false,
      });
      const baseMsg = `已扫描并归类 ${groups.length} 部影视条目`;
      get().showToast(
        res.scanNotice ? `${baseMsg}（${res.scanNotice}）` : baseMsg
      );
    } catch (err) {
      set({ externalScanning: false });
      throw err;
    }
  },

  removeExternalSource: async (sourceId) => {
    const res = await invoke<ExternalSourcesPayload>("remove_external_source", {
      sourceId,
    });
    set({
      externalSources: res.sources,
      scrapedGroups: normalizeScrapedGroups(res.groups),
    });
    get().showToast("已移除外部存储源");
  },

  rescanExternalSource: async (sourceId) => {
    set({ externalScanning: true });
    try {
      const res = await invoke<ExternalSourcesPayload>(
        "rescan_external_source",
        { sourceId }
      );
      set({
        externalSources: res.sources,
        scrapedGroups: normalizeScrapedGroups(res.groups),
        externalScanning: false,
      });
      get().showToast(
        res.scanNotice ?? "已完成目录重新扫描与增量元数据更新"
      );
    } catch (err) {
      set({ externalScanning: false });
      get().showToast(`扫描失败: ${String(err)}`);
    }
  },

  rescrapeExternalTmdb: async () => {
    await flushPendingSettings();
    set({ externalScanning: true });
    try {
      const res = await invoke<ExternalSourcesPayload>(
        "rescrape_external_sources_tmdb"
      );
      set({
        externalSources: res.sources,
        scrapedGroups: normalizeScrapedGroups(res.groups),
        externalScanning: false,
      });
      get().showToast("已完成 TMDB 海报墙刮削更新");
    } catch (err) {
      set({ externalScanning: false });
      get().showToast(String(err));
    }
  },

  applyExternalTmdbMatch: async (groupId, candidate) => {
    try {
      const res = await invoke<ExternalSourcesPayload>(
        "apply_external_tmdb_match",
        { groupId, candidate }
      );
      set({
        externalSources: res.sources,
        scrapedGroups: normalizeScrapedGroups(res.groups),
      });
      get().showToast(`已修正匹配为「${candidate.title}」`);
    } catch (err) {
      get().showToast(`修正匹配失败: ${String(err)}`);
    }
  },

  cloudSyncPush: async () => {
    await flushPendingSettings();
    try {
      const outcome = await invoke<CloudSyncOutcome>("cloud_sync_push");
      const fresh = await invoke<BootstrapPayload>("get_bootstrap_state");
      set({
        settings: { ...DEFAULT_SETTINGS, ...fresh.settings },
      });
      get().showToast(outcome.message);
    } catch (err) {
      get().showToast(`加密上传失败: ${String(err)}`);
    }
  },

  cloudSyncPull: async (silent = false) => {
    await flushPendingSettings();
    try {
      const outcome = await invoke<CloudSyncOutcome>("cloud_sync_pull");
      const [fresh, iptvData, extData] = await Promise.all([
        invoke<BootstrapPayload>("get_bootstrap_state"),
        invoke<LiveTvStatePayload>("get_iptv_state"),
        invoke<ExternalSourcesPayload>("get_external_sources_state"),
      ]);
      set((s) => ({
        servers: fresh.servers,
        activeServerId: fresh.activeServerId ?? fresh.servers[0]?.id ?? null,
        settings: { ...DEFAULT_SETTINGS, ...fresh.settings },
        contentFilterHasPin: Boolean(fresh.contentFilterHasPin),
        dashboardByServer: {},
        filterRevision: s.filterRevision + 1,
        seriesSkipRules: fresh.seriesSkipRules,
        localHistory: fresh.localHistory ?? [],
        downloads: fresh.downloads ?? [],
        liveSubscriptions: iptvData.subscriptions,
        liveChannels: normalizeLiveChannels(iptvData.channels),
        liveGroups: iptvData.groups,
        externalSources: extData.sources,
        scrapedGroups: normalizeScrapedGroups(extData.groups),
      }));
      if (!silent) {
        get().showToast(outcome.message);
      }
      if (fresh.activeServerId || fresh.servers[0]?.id) {
        void get().loadDashboard(true);
      }
    } catch (err) {
      if (!silent) {
        get().showToast(`拉取同步失败: ${String(err)}`);
      }
    }
  },

  playExternalMedia: async (groupId, episodeId, startFromBeginning = false) => {
    await flushPendingSettings();
    const launchSeq = ++playbackLaunchSeq;
    try {
      const launched = await invoke<ExternalPlaybackLaunchResult>(
        "start_external_source_playback",
        {
          groupId,
          episodeId: episodeId ?? null,
          startFromBeginning,
        }
      );
      if (launchSeq !== playbackLaunchSeq) return;

      const group = normalizeScrapedGroup(launched.group);
      const { episode } = launched;
      const isTv = group.mediaType === "tv";

      const syntheticItem = makeSyntheticMediaItem({
        id: episode.id,
        name: isTv ? episode.title : group.title,
        type: isTv ? "Episode" : "Movie",
        seriesName: isTv ? group.title : undefined,
        seasonNumber: episode.seasonNumber,
        episodeNumber: episode.episodeNumber,
        overview: group.overview,
        year: group.year,
        durationSec: episode.durationSec,
      });

      const seasonNums = Array.from(
        new Set(group.episodes.map((e) => e.seasonNumber))
      ).sort((a, b) => a - b);

      const syntheticSeasons: EmbyMediaItem[] = seasonNums.map((sn) =>
        makeSyntheticMediaItem({
          id: `season_${sn}`,
          name: `第 ${sn} 季`,
          type: "Movie",
        })
      );

      const syntheticQueue: EmbyMediaItem[] = group.episodes.map((ep) => ({
        ...makeSyntheticMediaItem({
          id: ep.id,
          name: ep.fileName,
          type: "Episode",
          seriesName: group.title,
          seasonNumber: ep.seasonNumber,
          episodeNumber: ep.episodeNumber,
          durationSec: ep.durationSec,
        }),
        SeasonId: `season_${ep.seasonNumber}`,
      }));

      const syntheticSession: ResolvedPlaybackSession = {
        playSessionId: "external",
        mediaSourceId: episode.id,
        directStreamUrl: launched.streamUrlOrPath,
        userAgent: "Infuse-Direct/8.0.6",
        startPositionSec: launched.startPositionSec,
        durationSec: episode.durationSec,
        fileName: episode.fileName,
        fileSize: episode.fileSize,
        mediaSources: [],
        externalSubtitles: [],
        chapters: [],
        segments: {},
      };

      document.documentElement.setAttribute("data-playing", "true");
      useMpvStore
        .getState()
        .primePlaybackSession(launched.startPositionSec, episode.durationSec);
      void invoke("update_os_now_playing", {
        title: isTv ? `${episode.title} · ${episode.fileName}` : group.title,
        artist: isTv ? group.title : group.sourceName,
        durationSec: episode.durationSec,
      }).catch(() => {});
      set({
        activePlayback: {
          mode: "external",
          serverId: "__external",
          item: syntheticItem,
          seasons: isTv ? syntheticSeasons : [],
          selectedSeasonId: `season_${episode.seasonNumber}`,
          episodeQueue: isTv ? syntheticQueue : [],
          session: syntheticSession,
          trickplay: null,
          externalGroup: group,
          externalEpisodeId: episode.id,
        },
        danmakuComments: [],
        danmakuTitle: "正在匹配弹弹 Play 弹幕库...",
        danmakuCandidates: [],
        danmakuLoading: true,
      });

      const reqSeq = ++danmakuRequestSeq;
      void invoke<DanmakuLoadResult>("auto_load_danmaku", {
        title: group.title,
        seasonNumber: isTv ? episode.seasonNumber : null,
        episodeNumber: isTv ? episode.episodeNumber : null,
        fileName: episode.fileName,
        fileSize: episode.fileSize,
        streamUrl: launched.streamUrlOrPath,
        userAgent: "Infuse-Direct/8.0.6",
      })
        .then((res) => {
          if (reqSeq !== danmakuRequestSeq) return;
          set({
            danmakuLoading: false,
            danmakuComments: res.comments,
            danmakuTitle: res.matched
              ? `${res.matchedTitle} (${res.count} 条)`
              : res.matchedTitle,
            danmakuCandidates: res.candidates,
          });
        })
        .catch(() => {
          if (reqSeq !== danmakuRequestSeq) return;
          set({
            danmakuLoading: false,
            danmakuTitle: "未自动匹配到弹幕，可手动按片名搜索",
          });
        });
    } catch (err) {
      document.documentElement.removeAttribute("data-playing");
      get().showToast(`播放挂载媒体失败: ${String(err)}`);
    }
  },
}));
