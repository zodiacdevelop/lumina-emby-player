import { create } from "zustand";
import { invoke } from "@tauri-apps/api/core";
import type {
  BootstrapPayload,
  ClientIdentityConfig,
  DanmakuComment,
  DanmakuEpisodeCandidate,
  DanmakuLoadResult,
  EmbyMediaItem,
  HomeDashboardData,
  MonitorHdrInfo,
  MpvTelemetryState,
  PlayerSettings,
  ProxyStatusInfo,
  PublicServerProfile,
  ResolvedPlaybackSession,
  RoutePingResult,
  SeriesSkipRule,
} from "../types/emby";

export type ViewRoute =
  | { kind: "home" }
  | { kind: "library"; libraryId: string; libraryName: string }
  | { kind: "favorites" }
  | { kind: "detail"; itemId: string }
  | { kind: "settings" };

export interface ActivePlaybackContext {
  serverId: string;
  item: EmbyMediaItem;
  seasons: EmbyMediaItem[];
  selectedSeasonId: string;
  episodeQueue: EmbyMediaItem[];
  episodesLoading?: boolean;
  session: ResolvedPlaybackSession;
}

export interface ToastNotice {
  id: number;
  message: string;
  actionLabel?: string;
  onAction?: () => void;
}

interface AppStoreState {
  initialized: boolean;
  servers: PublicServerProfile[];
  activeServerId: string | null;
  settings: PlayerSettings;
  proxyStatus: ProxyStatusInfo;
  seriesSkipRules: Record<string, SeriesSkipRule>;
  mpvAvailable: boolean;
  mpvDllPath: string | null;
  monitorHdr: MonitorHdrInfo;
  cacheSizeBytes: number;

  // Navigation & UI state
  currentRoute: ViewRoute;
  historyStack: ViewRoute[];
  sidebarCollapsed: boolean;
  showAddServerModal: boolean;
  showRouteSwitcherModal: boolean;
  showSearchModal: boolean;
  toast: ToastNotice | null;

  // In-memory LRU / Stale-While-Revalidate caches
  dashboardByServer: Record<string, HomeDashboardData>;
  dashboardLoading: boolean;
  dashboardError: string | null;

  // Active Playback & Danmaku
  activePlayback: ActivePlaybackContext | null;
  playbackClosedVersion: number;
  mpvTelemetry: MpvTelemetryState | null;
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

  // Server & Route Management
  loginServer: (payload: {
    name: string;
    primaryUrl: string;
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
  refreshProxyStatus: () => Promise<void>;
  saveSeriesSkip: (
    seriesId: string,
    introSkipSec: number,
    outroSkipSec: number
  ) => Promise<void>;
  clearCache: () => Promise<void>;

  // Playback & Danmaku
  playMedia: (
    item: EmbyMediaItem,
    options?: {
      mediaSourceId?: string;
      startFromBeginning?: boolean;
      overrideStartSec?: number;
      episodeQueue?: EmbyMediaItem[];
      seasons?: EmbyMediaItem[];
    }
  ) => Promise<void>;
  switchPlaybackSeason: (seasonId: string) => Promise<void>;
  closePlayback: () => Promise<void>;
  setMpvTelemetry: (telemetry: MpvTelemetryState) => void;
  setMonitorHdr: (hdr: MonitorHdrInfo) => void;
  loadDanmakuByEpisode: (episodeId: number, titleLabel: string) => Promise<void>;
}

const DEFAULT_SETTINGS: PlayerSettings = {
  proxyMode: "system",
  customProxyUrl: "http://127.0.0.1:7897",
  hdrMode: "auto",
  audioExclusivePassthrough: false,
  audioNightMode: false,
  hwdecMode: "d3d11va",
  bufferSizeMb: 256,
  skipIntroMode: "button",
  holdSpeedMultiplier: 2.5,
  danmakuEnabled: true,
  danmakuOpacity: 0.82,
  danmakuArea: 0.5,
  danmakuFontSize: 23,
  danmakuSpeed: 1.0,
  danmakuOffsetSec: 0,
  assrtApiToken: null,
};

export const useAppStore = create<AppStoreState>((set, get) => ({
  initialized: false,
  servers: [],
  activeServerId: null,
  settings: DEFAULT_SETTINGS,
  proxyStatus: {
    mode: "system",
    effectiveProxyUrl: null,
    systemProxyDetected: null,
    summaryLabel: "系统代理检测中",
  },
  seriesSkipRules: {},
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

  currentRoute: { kind: "home" },
  historyStack: [],
  sidebarCollapsed: false,
  showAddServerModal: false,
  showRouteSwitcherModal: false,
  showSearchModal: false,
  toast: null,

  dashboardByServer: {},
  dashboardLoading: false,
  dashboardError: null,

  activePlayback: null,
  playbackClosedVersion: 0,
  mpvTelemetry: null,
  danmakuComments: [],
  danmakuTitle: "",
  danmakuCandidates: [],
  danmakuLoading: false,

  bootstrap: async () => {
    try {
      const data = await invoke<BootstrapPayload>("get_bootstrap_state");
      set({
        initialized: true,
        servers: data.servers,
        activeServerId: data.activeServerId ?? data.servers[0]?.id ?? null,
        settings: data.settings,
        proxyStatus: data.proxyStatus,
        seriesSkipRules: data.seriesSkipRules,
        mpvAvailable: data.mpvAvailable,
        mpvDllPath: data.mpvDllPath ?? null,
        monitorHdr: data.monitorHdr,
        cacheSizeBytes: data.cacheSizeBytes,
        showAddServerModal: data.servers.length === 0,
      });

      if (data.activeServerId || data.servers[0]?.id) {
        void get().loadDashboard(true);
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

  loginServer: async (payload) => {
    const profile = await invoke<PublicServerProfile>("login_emby_server", {
      payload,
    });
    set((s) => ({
      servers: [...s.servers, profile],
      activeServerId: profile.id,
      showAddServerModal: false,
      currentRoute: { kind: "home" },
      historyStack: [],
    }));
    get().showToast(`已成功连接 ${profile.name}`);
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
    const nextActive = await invoke<string | null>("remove_server", { serverId });
    set((s) => {
      const nextServers = s.servers.filter((srv) => srv.id !== serverId);
      const copyDash = { ...s.dashboardByServer };
      delete copyDash[serverId];
      return {
        servers: nextServers,
        activeServerId: nextActive ?? nextServers[0]?.id ?? null,
        dashboardByServer: copyDash,
        currentRoute: { kind: "home" },
      };
    });
    if (get().activeServerId) {
      void get().loadDashboard(true);
    }
  },

  pingRoutes: async (serverId) => {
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
    get().showToast(`已无感切换至「${routeName}」`);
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
    const updated = await invoke<PublicServerProfile>("update_server_identity", {
      serverId,
      identity,
    });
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
      // Stale-while-revalidate silent refresh
      void invoke<HomeDashboardData>("fetch_home_dashboard", { serverId })
        .then((fresh) => {
          set((s) => ({
            dashboardByServer: { ...s.dashboardByServer, [serverId]: fresh },
          }));
        })
        .catch(() => {});
      return;
    }

    set({ dashboardLoading: !cached, dashboardError: null });
    try {
      const data = await invoke<HomeDashboardData>("fetch_home_dashboard", {
        serverId,
      });
      set((s) => ({
        dashboardLoading: false,
        dashboardError: null,
        dashboardByServer: { ...s.dashboardByServer, [serverId]: data },
      }));
    } catch (err) {
      set({
        dashboardLoading: false,
        dashboardError: String(err),
      });
    }
  },

  updateSettings: async (patch) => {
    const merged = { ...get().settings, ...patch };
    set({ settings: merged });
    try {
      await invoke("update_player_settings", { settings: merged });
      const proxyStatus = await invoke<ProxyStatusInfo>("get_proxy_status");
      set({ proxyStatus });
    } catch (err) {
      get().showToast(`保存设置失败: ${String(err)}`);
    }
  },

  refreshProxyStatus: async () => {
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
    get().showToast("已记住本剧专属片头/片尾跳过规则");
  },

  clearCache: async () => {
    const bytes = await invoke<number>("clear_local_cache");
    set({ cacheSizeBytes: bytes });
    get().showToast("已清理本地海报与字幕缓存");
  },

  playMedia: async (item, options) => {
    const serverId = get().activeServerId;
    if (!serverId) return;

    try {
      const prevPb = get().activePlayback;
      const inheritedSeasons =
        options?.seasons ??
        (prevPb && prevPb.item.SeriesId && prevPb.item.SeriesId === item.SeriesId
          ? prevPb.seasons
          : []);
      const inheritedQueue =
        options?.episodeQueue && options.episodeQueue.length > 0
          ? options.episodeQueue
          : prevPb &&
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

      document.documentElement.setAttribute("data-playing", "true");
      set((s) => ({
        activePlayback: {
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
        },
        mpvTelemetry: s.mpvTelemetry
          ? {
              ...s.mpvTelemetry,
              playing: true,
              paused: false,
              buffering: true,
              timePos: session.startPositionSec,
              duration: session.durationSec,
              subDelay: 0,
              cacheDurationSec: 0,
              cacheSpeedBps: 0,
            }
          : null,
        danmakuComments: [],
        danmakuTitle: "正在匹配弹弹 Play 弹幕库...",
        danmakuCandidates: [],
        danmakuLoading: true,
      }));

      // Automatically load Seasons & Episodes for in-player Episode Switcher if not already loaded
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
            if (curr && curr.item.Id === item.Id) {
              set({
                activePlayback: {
                  ...curr,
                  seasons: res.seasons,
                  selectedSeasonId:
                    item.SeasonId ?? res.seasons[0]?.Id ?? "",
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
              set({
                activePlayback: { ...curr, episodesLoading: false },
              });
            }
          });
      }

      // Parallel automatic Danmaku matching
      const seriesTitle = item.SeriesName || item.Name;
      const seasonNumber = item.ParentIndexNumber ?? null;
      const episodeNumber =
        item.Type === "Episode" ? item.IndexNumber ?? null : null;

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
    if (!pb || !pb.item.SeriesId || pb.selectedSeasonId === seasonId) return;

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
    const finalPos = get().mpvTelemetry?.timePos ?? null;
    document.documentElement.removeAttribute("data-playing");
    set({
      activePlayback: null,
      danmakuComments: [],
    });
    try {
      await invoke("stop_and_close_playback", { finalPositionSec: finalPos });
    } catch {
      // ignore close errors
    } finally {
      set((s) => ({ playbackClosedVersion: s.playbackClosedVersion + 1 }));
      void get().loadDashboard(true);
    }
  },

  setMpvTelemetry: (telemetry) => set({ mpvTelemetry: telemetry }),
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
}));
