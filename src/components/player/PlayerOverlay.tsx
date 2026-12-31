import React, { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { getCurrentWindow } from "@tauri-apps/api/window";
import {
  Activity,
  ArrowLeft,
  Camera,
  Captions,
  ChevronDown,
  ChevronUp,
  Copy,
  FastForward,
  FolderOpen,
  Gauge,
  Headphones,
  Heart,
  ListVideo,
  Loader2,
  LogOut,
  Maximize,
  Maximize2,
  MessageSquareText,
  Minimize,
  Minus,
  Pause,
  PictureInPicture2,
  Play,
  Radio,
  RefreshCw,
  Rewind,
  SkipForward,
  SlidersHorizontal,
  Volume2,
  VolumeX,
  X,
} from "lucide-react";
import { useShallow } from "zustand/react/shallow";
import {
  type ActivePlaybackContext,
  useAppStore,
} from "../../stores/useAppStore";
import { useMpvStore } from "../../stores/useMpvStore";
import {
  type EmbyMediaItem,
  type PlayerSettings,
  formatClock,
  formatNetSpeed,
} from "../../types/emby";
import {
  IS_MACOS,
  REVEAL_IN_FILE_MANAGER_LABEL,
  handlePlatformWindowDragMouseDown,
} from "../../utils/platform";
import {
  formatShortcutDisplay,
  isBaseKeyReleaseForBinding,
  matchesShortcut,
  resolveKeybindings,
} from "../../utils/shortcuts";
import {
  ContextMenu,
  type ContextMenuEntry,
} from "../common/ContextMenu";
import { DanmakuCanvas } from "./DanmakuCanvas";
import { CustomTimelineScrubber } from "./CustomTimelineScrubber";
import { type DrawerTab, PlayerDrawers } from "./PlayerDrawers";
import { PlayerStatsPanel } from "./PlayerStatsPanel";

interface HudPillData {
  icon: "ff" | "rw" | "vol" | "mute" | "speed";
  label: string;
}

type AspectPresetId = "auto" | "fill" | "16:9" | "21:9" | "4:3";

const ConnectedDanmakuLayer: React.FC<{ settings: PlayerSettings }> = ({
  settings,
}) => {
  const danmakuComments = useAppStore((s) => s.danmakuComments);
  const { timePos, paused, speed } = useMpvStore(
    useShallow((s) => ({
      timePos: s.telemetry?.timePos ?? 0,
      paused: s.telemetry?.paused ?? false,
      speed: s.telemetry?.speed ?? 1.0,
    }))
  );

  return (
    <DanmakuCanvas
      comments={danmakuComments}
      timePos={timePos}
      paused={paused}
      playbackSpeed={speed}
      settings={settings}
    />
  );
};

const ConnectedTimelineScrubber: React.FC<{
  activePlayback: ActivePlaybackContext;
  fallbackDurationSec: number;
  introRange: { start: number; end: number } | null;
}> = ({ activePlayback, fallbackDurationSec, introRange }) => {
  const { timePos, rawDuration, bufferedDurationSec, videoWidth, videoHeight } =
    useMpvStore(
      useShallow((s) => ({
        timePos: s.telemetry?.timePos ?? 0,
        rawDuration: s.telemetry?.duration ?? 0,
        bufferedDurationSec: s.telemetry?.cacheDurationSec ?? 0,
        videoWidth: s.telemetry?.videoWidth,
        videoHeight: s.telemetry?.videoHeight,
      }))
    );

  const duration = rawDuration > 0.5 ? rawDuration : fallbackDurationSec;
  const { item, session } = activePlayback;

  return (
    <CustomTimelineScrubber
      mediaKey={`${activePlayback.mode}_${item.Id}_${session.mediaSourceId}`}
      timePos={timePos}
      duration={duration}
      bufferedDurationSec={bufferedDurationSec}
      videoWidth={videoWidth}
      videoHeight={videoHeight}
      chapters={
        session.chapters && session.chapters.length > 0
          ? session.chapters
          : item.Chapters ?? []
      }
      introRange={introRange}
      trickplay={activePlayback.trickplay}
      onSeekCommit={(targetSec) => {
        void invoke("mpv_seek", {
          positionSec: targetSec,
          relative: false,
        });
        const isPaused = useMpvStore.getState().telemetry?.paused ?? false;
        void invoke("report_playback_heartbeat", {
          positionSec: targetSec,
          isPaused,
          eventName: "TimeUpdate",
        });
      }}
    />
  );
};

const ConnectedBufferingIndicator: React.FC = () => {
  const { buffering, cacheSpeedBps } = useMpvStore(
    useShallow((s) => {
      const b = s.telemetry?.buffering ?? false;
      return {
        buffering: b,
        cacheSpeedBps: b ? s.telemetry?.cacheSpeedBps ?? 0 : 0,
      };
    })
  );

  if (!buffering) return null;

  return (
    <div className="pointer-events-none absolute left-1/2 top-1/2 z-30 flex -translate-x-1/2 -translate-y-1/2 flex-col items-center gap-2 rounded-2xl border border-white/10 bg-black/70 px-5 py-3.5 backdrop-blur-xl">
      <Loader2 className="h-5 w-5 animate-spin text-white" />
      <span className="text-xs tabular-nums text-zinc-300">
        缓冲中 · {formatNetSpeed(cacheSpeedBps)}
      </span>
    </div>
  );
};

const ConnectedHeaderStreamStatus: React.FC<{ visible: boolean }> = ({
  visible,
}) => {
  const { hdrPipelineLabel, cacheSpeedBps } = useMpvStore(
    useShallow((s) => ({
      hdrPipelineLabel: s.telemetry?.hdrPipelineLabel ?? "DirectPlay",
      cacheSpeedBps: visible ? s.telemetry?.cacheSpeedBps ?? 0 : 0,
    }))
  );

  return (
    <div className="flex items-center gap-2 text-[11px] tabular-nums text-zinc-400">
      <span>{hdrPipelineLabel}</span>
      {visible && cacheSpeedBps > 0 && (
        <span>· {formatNetSpeed(cacheSpeedBps)}</span>
      )}
    </div>
  );
};

const ConnectedSkipCapsule: React.FC<{
  mode: ActivePlaybackContext["mode"];
  serverId: string;
  mediaId: string;
  seriesId?: string | null;
  skipIntroMode: PlayerSettings["skipIntroMode"];
  introRange: { start: number; end: number } | null;
  rawCreditsStartSec: number | null | undefined;
  fallbackDurationSec: number;
  nextEpisode: EmbyMediaItem | null;
  onPlayNextEpisode: (ep: EmbyMediaItem) => void;
  showToast: (msg: string, actionLabel?: string, onAction?: () => void) => void;
}> = ({
  mode,
  serverId,
  mediaId,
  seriesId,
  skipIntroMode,
  introRange,
  rawCreditsStartSec,
  fallbackDurationSec,
  nextEpisode,
  onPlayNextEpisode,
  showToast,
}) => {
  const [introAutoSkipped, setIntroAutoSkipped] = useState(false);
  const prefetchedNextIdRef = useRef<string | null>(null);

  useEffect(() => {
    setIntroAutoSkipped(false);
  }, [mediaId]);

  const { secBucket, durationBucket } = useMpvStore(
    useShallow((s) => ({
      secBucket: Math.floor(s.telemetry?.timePos ?? 0),
      durationBucket: Math.floor(s.telemetry?.duration ?? 0),
    }))
  );

  const duration =
    durationBucket > 0 ? durationBucket : Math.floor(fallbackDurationSec);

  const creditsStartSec = useMemo(() => {
    if (rawCreditsStartSec == null || duration <= 0) return null;
    return rawCreditsStartSec < 0
      ? Math.max(0, duration + rawCreditsStartSec)
      : rawCreditsStartSec;
  }, [rawCreditsStartSec, duration]);

  const inIntroWindow =
    introRange != null &&
    secBucket >= introRange.start &&
    secBucket < introRange.end - 1.5;

  const inCreditsWindow =
    creditsStartSec != null &&
    duration > 60 &&
    secBucket >= creditsStartSec &&
    nextEpisode != null;

  // Pre-resolve next episode PlaybackInfo & 302 CDN redirect in the last 2 minutes (or credits window)
  const nearEpisodeEnd =
    mode === "server" &&
    nextEpisode != null &&
    duration > 90 &&
    (inCreditsWindow || duration - secBucket <= 120);

  useEffect(() => {
    if (!nearEpisodeEnd || !nextEpisode) return;
    if (prefetchedNextIdRef.current === nextEpisode.Id) return;
    prefetchedNextIdRef.current = nextEpisode.Id;
    void invoke("prefetch_next_episode", {
      serverId,
      itemId: nextEpisode.Id,
      seriesId: nextEpisode.SeriesId ?? seriesId ?? null,
    }).catch(() => {});
  }, [nearEpisodeEnd, nextEpisode, serverId, seriesId]);

  useEffect(() => {
    if (
      skipIntroMode === "auto" &&
      inIntroWindow &&
      introRange &&
      !introAutoSkipped
    ) {
      setIntroAutoSkipped(true);
      const prevTime = useMpvStore.getState().telemetry?.timePos ?? secBucket;
      void invoke("mpv_seek", {
        positionSec: introRange.end,
        relative: false,
      });
      showToast("已跳过片头", "撤销", () => {
        void invoke("mpv_seek", { positionSec: prevTime, relative: false });
      });
    }
  }, [
    inIntroWindow,
    introRange,
    introAutoSkipped,
    skipIntroMode,
    secBucket,
    showToast,
  ]);

  if (inIntroWindow && skipIntroMode === "button" && introRange) {
    return (
      <button
        type="button"
        onClick={(e) => {
          e.stopPropagation();
          void invoke("mpv_seek", {
            positionSec: introRange.end,
            relative: false,
          });
        }}
        onDoubleClick={(e) => e.stopPropagation()}
        className="glass-capsule absolute bottom-28 right-8 z-30 flex items-center gap-2 rounded-full px-4 py-2 text-xs font-medium text-white transition-colors hover:bg-white/20"
      >
        <FastForward className="h-3.5 w-3.5" />
        <span>跳过片头</span>
      </button>
    );
  }

  if (inCreditsWindow && nextEpisode) {
    return (
      <button
        type="button"
        onClick={(e) => {
          e.stopPropagation();
          onPlayNextEpisode(nextEpisode);
        }}
        onDoubleClick={(e) => e.stopPropagation()}
        className="glass-capsule absolute bottom-28 right-8 z-30 flex items-center gap-2 rounded-full px-4 py-2 text-xs font-medium text-white transition-colors hover:bg-white/20"
      >
        <SkipForward className="h-3.5 w-3.5" />
        <span>
          下一集 · {nextEpisode.IndexNumber}. {nextEpisode.Name}
        </span>
      </button>
    );
  }

  return null;
};

export const PlayerOverlay: React.FC = () => {
  const {
    activePlayback,
    settings,
    playMedia,
    playExternalMedia,
    playLiveChannel,
    toggleIptvFavorite,
    openAndPlayLocalVideo,
    closePlayback,
    requestWindowClose,
    updateSettings,
    showToast,
  } = useAppStore(
    useShallow((s) => ({
      activePlayback: s.activePlayback,
      settings: s.settings,
      playMedia: s.playMedia,
      playExternalMedia: s.playExternalMedia,
      playLiveChannel: s.playLiveChannel,
      toggleIptvFavorite: s.toggleIptvFavorite,
      openAndPlayLocalVideo: s.openAndPlayLocalVideo,
      closePlayback: s.closePlayback,
      requestWindowClose: s.requestWindowClose,
      updateSettings: s.updateSettings,
      showToast: s.showToast,
    }))
  );

  const { paused, volume, muted, speed } = useMpvStore(
    useShallow((s) => ({
      paused: s.telemetry?.paused ?? false,
      volume: s.telemetry?.volume ?? 100,
      muted: s.telemetry?.muted ?? false,
      speed: s.telemetry?.speed ?? 1.0,
    }))
  );

  const bindings = useMemo(
    () => resolveKeybindings(settings.keybindings),
    [settings.keybindings]
  );

  const [hudVisible, setHudVisible] = useState(true);
  const [isFullscreen, setIsFullscreen] = useState(false);
  const [isMiniPlayer, setIsMiniPlayer] = useState(false);
  const [drawer, setDrawer] = useState<DrawerTab>(null);
  const [showStatsHud, setShowStatsHud] = useState(false);
  const [holdingFastSpeed, setHoldingFastSpeed] = useState(false);
  const [aspectMode, setAspectMode] = useState<AspectPresetId>("auto");
  const [stageMenu, setStageMenu] = useState<{ x: number; y: number } | null>(
    null
  );
  const [centerFeedback, setCenterFeedback] = useState<"play" | "pause" | null>(
    null
  );
  const [hudPill, setHudPill] = useState<HudPillData | null>(null);

  const hideTimerRef = useRef<number | null>(null);
  const holdTimerRef = useRef<number | null>(null);
  const singleClickTimerRef = useRef<number | null>(null);
  const feedbackTimerRef = useRef<number | null>(null);
  const hudPillTimerRef = useRef<number | null>(null);
  const normalSpeedBeforeHoldRef = useRef<number>(1.0);
  const lastMouseScreenPosRef = useRef<{ x: number; y: number } | null>(null);
  const holdingFastRef = useRef<boolean>(false);
  const holdKeyCodeRef = useRef<string | null>(null);
  const suppressMouseWakeUntilRef = useRef<number>(0);
  const dragCleanupRef = useRef<(() => void) | null>(null);

  // Hover lock refs so control bar NEVER auto-hides while cursor rests inside controls/drawers/menu
  const pointerInControlsRef = useRef<boolean>(false);
  const drawerRef = useRef<DrawerTab>(null);
  drawerRef.current = drawer;
  const stageMenuOpenRef = useRef<boolean>(false);
  stageMenuOpenRef.current = stageMenu != null;

  const syncLiveChromeHover = useCallback((): boolean => {
    if (!pointerInControlsRef.current) return false;
    if (
      typeof document !== "undefined" &&
      !stageMenuOpenRef.current &&
      !document.querySelector("[data-player-chrome='true']:hover")
    ) {
      pointerInControlsRef.current = false;
      return false;
    }
    return true;
  }, []);

  const fallbackDurationSec =
    activePlayback?.session.durationSec &&
    activePlayback.session.durationSec > 0.5
      ? activePlayback.session.durationSec
      : (activePlayback?.item.RunTimeTicks ?? 0) / 10_000_000;

  const flashHudPill = useCallback((pill: HudPillData) => {
    setHudPill(pill);
    if (hudPillTimerRef.current) {
      window.clearTimeout(hudPillTimerRef.current);
    }
    hudPillTimerRef.current = window.setTimeout(() => {
      setHudPill(null);
    }, 900);
  }, []);

  const flashCenterFeedback = useCallback((kind: "play" | "pause") => {
    setCenterFeedback(kind);
    if (feedbackTimerRef.current) {
      window.clearTimeout(feedbackTimerRef.current);
    }
    feedbackTimerRef.current = window.setTimeout(() => {
      setCenterFeedback(null);
    }, 450);
  }, []);

  const triggerTogglePause = useCallback(() => {
    void invoke<boolean>("mpv_toggle_pause").then((nowPaused) => {
      flashCenterFeedback(nowPaused ? "pause" : "play");
      void invoke("report_playback_heartbeat", {
        positionSec: useMpvStore.getState().telemetry?.timePos ?? 0,
        isPaused: nowPaused,
        eventName: nowPaused ? "Pause" : "Unpause",
      });
    });
  }, [flashCenterFeedback]);

  const scheduleHudAutoHide = useCallback(() => {
    if (hideTimerRef.current) {
      window.clearTimeout(hideTimerRef.current);
      hideTimerRef.current = null;
    }
    if (
      syncLiveChromeHover() ||
      drawerRef.current != null ||
      stageMenuOpenRef.current
    ) {
      return;
    }
    hideTimerRef.current = window.setTimeout(() => {
      hideTimerRef.current = null;
      if (
        !syncLiveChromeHover() &&
        !drawerRef.current &&
        !stageMenuOpenRef.current
      ) {
        setHudVisible(false);
      }
    }, 2600);
  }, [syncLiveChromeHover]);

  const wakeHud = useCallback(() => {
    setHudVisible(true);
    scheduleHudAutoHide();
  }, [scheduleHudAutoHide]);

  const handleControlsHoverChange = useCallback(
    (inside: boolean) => {
      pointerInControlsRef.current = inside;
      if (inside) {
        if (hideTimerRef.current) {
          window.clearTimeout(hideTimerRef.current);
          hideTimerRef.current = null;
        }
        setHudVisible(true);
      } else {
        scheduleHudAutoHide();
      }
    },
    [scheduleHudAutoHide]
  );

  const handlePhysicalMouseMove = useCallback(
    (e: React.MouseEvent) => {
      const prev = lastMouseScreenPosRef.current;
      lastMouseScreenPosRef.current = { x: e.screenX, y: e.screenY };
      if (holdingFastRef.current) return;
      if (performance.now() < suppressMouseWakeUntilRef.current) return;
      if (syncLiveChromeHover()) {
        setHudVisible(true);
        return;
      }
      if (!prev) return;
      const dist = Math.hypot(e.screenX - prev.x, e.screenY - prev.y);
      if (dist < 6) return;
      wakeHud();
    },
    [syncLiveChromeHover, wakeHud]
  );

  useEffect(() => {
    let disposed = false;
    const appWin = getCurrentWindow();
    const unlistenFsProm = listen<boolean>("fullscreen-changed", (ev) => {
      if (!disposed) setIsFullscreen(ev.payload);
    });
    const unlistenMiniProm = listen<boolean>("mini-player-changed", (ev) => {
      if (!disposed) {
        setIsMiniPlayer(ev.payload);
        if (ev.payload) {
          setDrawer(null);
          setShowStatsHud(false);
        }
      }
    });
    let unlistenResize: (() => void) | undefined;
    let settleTimerA: number | undefined;
    let settleTimerB: number | undefined;

    if (IS_MACOS) {
      const syncNativeFs = () => {
        if (disposed) return;
        void appWin
          .isFullscreen()
          .then((fs) => {
            if (!disposed) setIsFullscreen(fs);
          })
          .catch(() => {});
      };
      void appWin
        .onResized(() => {
          if (disposed) return;
          syncNativeFs();
          if (settleTimerA != null) window.clearTimeout(settleTimerA);
          if (settleTimerB != null) window.clearTimeout(settleTimerB);
          settleTimerA = window.setTimeout(syncNativeFs, 260);
          settleTimerB = window.setTimeout(syncNativeFs, 720);
        })
        .then((fn) => {
          if (disposed) {
            fn();
          } else {
            unlistenResize = fn;
          }
        });
    }

    return () => {
      disposed = true;
      if (dragCleanupRef.current) {
        dragCleanupRef.current();
        dragCleanupRef.current = null;
      }
      if (trackpadSeekTimerRef.current != null) {
        window.clearTimeout(trackpadSeekTimerRef.current);
        trackpadSeekTimerRef.current = null;
      }
      void unlistenFsProm.then((fn) => fn());
      void unlistenMiniProm.then((fn) => fn());
      if (unlistenResize) unlistenResize();
      if (settleTimerA != null) window.clearTimeout(settleTimerA);
      if (settleTimerB != null) window.clearTimeout(settleTimerB);
    };
  }, []);

  useEffect(() => {
    if (singleClickTimerRef.current != null) {
      window.clearTimeout(singleClickTimerRef.current);
      singleClickTimerRef.current = null;
    }
    if (holdTimerRef.current != null) {
      window.clearTimeout(holdTimerRef.current);
      holdTimerRef.current = null;
    }
    holdingFastRef.current = false;
    holdKeyCodeRef.current = null;
    setHoldingFastSpeed(false);

    if (!activePlayback) {
      setIsFullscreen(false);
      setIsMiniPlayer(false);
      setStageMenu(null);
      setDrawer(null);
      pointerInControlsRef.current = false;
      return;
    }
    if (activePlayback.mode === "live") {
      setDrawer((prev) =>
        prev === "subtitles" || prev === "danmaku" || prev === "source"
          ? null
          : prev
      );
    }
    setAspectMode("auto");
    setStageMenu(null);
    void invoke<boolean>("get_player_fullscreen")
      .then((fs) => setIsFullscreen(fs))
      .catch(() => {});
    wakeHud();
  }, [
    activePlayback?.item.Id,
    activePlayback?.mode,
    activePlayback?.session.mediaSourceId,
    !!activePlayback,
  ]);

  useEffect(() => {
    syncLiveChromeHover();
    if (!drawer && !stageMenu) {
      scheduleHudAutoHide();
    } else if (hideTimerRef.current) {
      window.clearTimeout(hideTimerRef.current);
      hideTimerRef.current = null;
    }
  }, [
    drawer,
    stageMenu,
    showStatsHud,
    isFullscreen,
    syncLiveChromeHover,
    scheduleHudAutoHide,
  ]);

  const isLiveMode = activePlayback?.mode === "live";
  const liveCtx = activePlayback?.liveContext ?? null;

  const hasEpisodeList =
    activePlayback != null &&
    !isLiveMode &&
    (activePlayback.item.Type === "Episode" ||
      activePlayback.episodeQueue.length > 0);

  const visibleEpisodeQueue = useMemo(() => {
    if (!activePlayback) return [];
    if (
      activePlayback.mode === "external" &&
      activePlayback.selectedSeasonId
    ) {
      return activePlayback.episodeQueue.filter(
        (ep) => ep.SeasonId === activePlayback.selectedSeasonId
      );
    }
    return activePlayback.episodeQueue;
  }, [activePlayback]);

  const nextEpisode = useMemo(() => {
    if (
      !activePlayback ||
      isLiveMode ||
      activePlayback.episodeQueue.length === 0
    ) {
      return null;
    }
    const idx = activePlayback.episodeQueue.findIndex(
      (e) => e.Id === activePlayback.item.Id
    );
    return idx >= 0 && idx + 1 < activePlayback.episodeQueue.length
      ? activePlayback.episodeQueue[idx + 1]
      : null;
  }, [activePlayback, isLiveMode]);

  const handlePlayQueuedEpisode = useCallback(
    (ep: EmbyMediaItem) => {
      if (!activePlayback) return;
      if (activePlayback.mode === "external" && activePlayback.externalGroup) {
        void playExternalMedia(activePlayback.externalGroup.id, ep.Id, false);
      } else {
        void playMedia(ep, {
          serverIdOverride: activePlayback.serverId,
          episodeQueue: activePlayback.episodeQueue,
          seasons: activePlayback.seasons,
        });
      }
    },
    [activePlayback, playExternalMedia, playMedia]
  );

  const stepLiveChannel = useCallback(
    (delta: -1 | 1) => {
      if (!liveCtx || liveCtx.channelList.length <= 1) return;
      const idx = liveCtx.channelList.findIndex(
        (c) => c.id === liveCtx.channel.id
      );
      const nextIdx =
        idx < 0
          ? 0
          : (idx + delta + liveCtx.channelList.length) %
            liveCtx.channelList.length;
      const target = liveCtx.channelList[nextIdx];
      if (target) {
        void playLiveChannel(target, 0, liveCtx.channelList);
      }
    },
    [liveCtx, playLiveChannel]
  );

  const applyAspectPreset = useCallback(
    (preset: AspectPresetId) => {
      setAspectMode(preset);
      const mapping: Record<AspectPresetId, { aspect: string; panscan: number }> =
        {
          auto: { aspect: "-1", panscan: 0 },
          fill: { aspect: "-1", panscan: 1.0 },
          "16:9": { aspect: "16:9", panscan: 0 },
          "21:9": { aspect: "21:9", panscan: 0 },
          "4:3": { aspect: "4:3", panscan: 0 },
        };
      const cfg = mapping[preset];
      void invoke("mpv_set_aspect_and_panscan", cfg).catch(() => {});
    },
    []
  );

  const introRange = useMemo(() => {
    const seg = activePlayback?.session.segments;
    if (!seg || seg.introEndSec == null) return null;
    const start = seg.introStartSec ?? 0;
    const end = seg.introEndSec;
    return end > start ? { start, end } : null;
  }, [activePlayback]);

  useEffect(() => {
    if (!activePlayback) return;
    const timer = window.setInterval(() => {
      const st = useMpvStore.getState().telemetry;
      if (st && st.playing && !(document.hidden && st.paused)) {
        void invoke("report_playback_heartbeat", {
          positionSec: st.timePos,
          isPaused: st.paused,
          eventName: "TimeUpdate",
        });
      }
    }, 10000);
    return () => window.clearInterval(timer);
  }, [activePlayback?.session.playSessionId]);

  useEffect(() => {
    if (!activePlayback) return;
    let disposed = false;
    let unlisten: (() => void) | undefined;
    void getCurrentWindow()
      .onDragDropEvent((event) => {
        if (disposed) return;
        if (event.payload.type === "drop") {
          const paths = event.payload.paths;
          const subFile = paths.find((p) =>
            /\.(ass|ssa|srt|vtt|sup|sub)$/i.test(p)
          );
          if (subFile) {
            void invoke("mpv_add_local_subtitle", { filePath: subFile })
              .then(() =>
                showToast(`已加载字幕：${subFile.split(/[\\/]/).pop()}`)
              )
              .catch((err) => showToast(`字幕加载失败: ${String(err)}`));
            return;
          }
          const videoFile = paths.find((p) =>
            /\.(mkv|mp4|m4v|mov|avi|ts|m2ts|mts|webm|flv|wmv|mpg|mpeg|rmvb|iso)$/i.test(
              p
            )
          );
          if (videoFile) {
            void openAndPlayLocalVideo(videoFile, false);
          }
        }
      })
      .then((fn) => {
        if (disposed) {
          fn();
        } else {
          unlisten = fn;
        }
      });
    return () => {
      disposed = true;
      if (unlisten) unlisten();
    };
  }, [activePlayback?.item.Id, openAndPlayLocalVideo, showToast]);

  const toggleFullscreen = useCallback(async () => {
    const nextFs = await invoke<boolean>("toggle_player_fullscreen");
    setIsFullscreen(nextFs);
  }, []);

  const toggleMiniPlayer = useCallback(async () => {
    const nextMini = await invoke<boolean>("toggle_mini_player");
    setIsMiniPlayer(nextMini);
    if (nextMini) {
      setDrawer(null);
      setShowStatsHud(false);
    }
  }, []);

  const exitFullscreenExplicit = useCallback(async () => {
    const nextFs = await invoke<boolean>("set_player_fullscreen", {
      fullscreen: false,
    });
    setIsFullscreen(nextFs);
  }, []);

  const handleExitPlayer = useCallback(async () => {
    if (singleClickTimerRef.current != null) {
      window.clearTimeout(singleClickTimerRef.current);
      singleClickTimerRef.current = null;
    }
    setStageMenu(null);
    setDrawer(null);
    pointerInControlsRef.current = false;
    await invoke<boolean>("set_player_fullscreen", {
      fullscreen: false,
    }).catch(() => {});
    setIsFullscreen(false);
    await closePlayback();
  }, [closePlayback]);

  const handleStageClick = (e: React.MouseEvent) => {
    if (e.button !== 0) return;

    if (stageMenu) {
      setStageMenu(null);
      return;
    }

    if (e.detail >= 2) {
      if (singleClickTimerRef.current != null) {
        window.clearTimeout(singleClickTimerRef.current);
        singleClickTimerRef.current = null;
      }
      void toggleFullscreen();
      return;
    }

    if (drawer) {
      setDrawer(null);
      wakeHud();
      return;
    }

    if (singleClickTimerRef.current != null) {
      window.clearTimeout(singleClickTimerRef.current);
    }
    singleClickTimerRef.current = window.setTimeout(() => {
      singleClickTimerRef.current = null;
      triggerTogglePause();
      wakeHud();
    }, 200);
  };

  useEffect(() => {
    if (!activePlayback) return;

    const onKeyDown = (e: KeyboardEvent) => {
      if (e.isComposing || e.keyCode === 229) return;
      if (useAppStore.getState().showCloseConfirmModal) return;
      const target = e.target as HTMLElement | null;
      const tag = target?.tagName;
      if (
        tag === "INPUT" ||
        tag === "TEXTAREA" ||
        tag === "SELECT" ||
        target?.isContentEditable
      ) {
        return;
      }

      const liveSt = useMpvStore.getState().telemetry;
      const liveTime = liveSt?.timePos ?? 0;
      const liveDur =
        liveSt?.duration && liveSt.duration > 0.5
          ? liveSt.duration
          : fallbackDurationSec;
      const liveSpeed = liveSt?.speed ?? 1.0;
      const liveVol = liveSt?.volume ?? 100;
      const liveSubDelay = liveSt?.subDelay ?? 0;

      const rawCred = activePlayback.session.segments.creditsStartSec;
      const credStart =
        rawCred == null || liveDur <= 0
          ? null
          : rawCred < 0
          ? Math.max(0, liveDur + rawCred)
          : rawCred;
      const liveInIntro =
        introRange != null &&
        liveTime >= introRange.start &&
        liveTime < introRange.end - 1.5;
      const liveInCredits =
        credStart != null &&
        liveDur > 60 &&
        liveTime >= credStart &&
        nextEpisode != null;

      // System Escape handling
      if (e.key === "Escape") {
        e.preventDefault();
        if (stageMenu) {
          setStageMenu(null);
        } else if (drawer) {
          setDrawer(null);
        } else {
          void invoke<boolean>("get_player_fullscreen")
            .then((realFs) => {
              if (realFs || isFullscreen) {
                void exitFullscreenExplicit();
              } else {
                void handleExitPlayer();
              }
            })
            .catch(() => {
              if (isFullscreen) {
                void exitFullscreenExplicit();
              } else {
                void handleExitPlayer();
              }
            });
        }
        return;
      }

      if (e.key === "Enter") {
        if (liveInIntro && introRange && settings.skipIntroMode !== "off") {
          e.preventDefault();
          void invoke("mpv_seek", {
            positionSec: introRange.end,
            relative: false,
          });
          return;
        }
        if (liveInCredits && nextEpisode) {
          e.preventDefault();
          handlePlayQueuedEpisode(nextEpisode);
          return;
        }
      }

      if (isLiveMode && e.key === "PageUp") {
        e.preventDefault();
        stepLiveChannel(-1);
        return;
      }
      if (isLiveMode && e.key === "PageDown") {
        e.preventDefault();
        stepLiveChannel(1);
        return;
      }

      if (matchesShortcut(e, bindings.togglePlay)) {
        e.preventDefault();
        triggerTogglePause();
        return;
      }

      if (matchesShortcut(e, bindings.seekForwardHold)) {
        if (isLiveMode) return;
        e.preventDefault();
        suppressMouseWakeUntilRef.current = performance.now() + 350;
        if (e.repeat) return;
        holdKeyCodeRef.current = e.code || null;
        normalSpeedBeforeHoldRef.current = liveSpeed;
        holdTimerRef.current = window.setTimeout(() => {
          holdTimerRef.current = null;
          holdingFastRef.current = true;
          suppressMouseWakeUntilRef.current = performance.now() + 350;
          setHoldingFastSpeed(true);
          if (isFullscreen && !drawer) {
            if (hideTimerRef.current) window.clearTimeout(hideTimerRef.current);
            setHudVisible(false);
          }
          void invoke("mpv_set_speed", {
            speed: settings.holdSpeedMultiplier || 2.5,
          });
        }, 190);
        return;
      }

      if (matchesShortcut(e, bindings.seekBackward)) {
        if (isLiveMode) return;
        e.preventDefault();
        suppressMouseWakeUntilRef.current = performance.now() + 300;
        const target = Math.max(0, liveTime - 5);
        flashHudPill({ icon: "rw", label: `-5s · ${formatClock(target)}` });
        void invoke("mpv_seek", { positionSec: -5, relative: true });
        return;
      }

      if (matchesShortcut(e, bindings.volumeUp)) {
        e.preventDefault();
        const nextVol = Math.min(150, Math.round(liveVol + 5));
        flashHudPill({ icon: "vol", label: `${nextVol}%` });
        void invoke("mpv_set_volume", { volume: nextVol, muted: false });
        return;
      }

      if (matchesShortcut(e, bindings.volumeDown)) {
        e.preventDefault();
        const nextVol = Math.max(0, Math.round(liveVol - 5));
        flashHudPill({
          icon: nextVol === 0 ? "mute" : "vol",
          label: `${nextVol}%`,
        });
        void invoke("mpv_set_volume", { volume: nextVol, muted: false });
        return;
      }

      if (matchesShortcut(e, bindings.toggleMute)) {
        e.preventDefault();
        const nextMuted = !(liveSt?.muted ?? false);
        flashHudPill({
          icon: nextMuted ? "mute" : "vol",
          label: nextMuted ? "静音" : `${Math.round(liveVol)}%`,
        });
        void invoke("mpv_set_volume", { volume: liveVol, muted: nextMuted });
        return;
      }

      if (matchesShortcut(e, bindings.toggleFullscreen) || e.key === "F11") {
        e.preventDefault();
        void toggleFullscreen();
        return;
      }

      if (matchesShortcut(e, bindings.toggleMiniPlayer)) {
        e.preventDefault();
        void toggleMiniPlayer();
        return;
      }

      if (matchesShortcut(e, bindings.toggleEpisodes)) {
        if (hasEpisodeList || isLiveMode) {
          e.preventDefault();
          setDrawer((d) => (d === "episodes" ? null : "episodes"));
        }
        return;
      }

      if (matchesShortcut(e, bindings.speedDown)) {
        e.preventDefault();
        const nextSpd = Math.max(
          0.5,
          Math.round((liveSpeed - 0.25) * 100) / 100
        );
        flashHudPill({ icon: "speed", label: `${nextSpd}×` });
        void invoke("mpv_set_speed", { speed: nextSpd });
        return;
      }

      if (matchesShortcut(e, bindings.speedUp)) {
        e.preventDefault();
        const nextSpd = Math.min(
          4.0,
          Math.round((liveSpeed + 0.25) * 100) / 100
        );
        flashHudPill({ icon: "speed", label: `${nextSpd}×` });
        void invoke("mpv_set_speed", { speed: nextSpd });
        return;
      }

      if (matchesShortcut(e, bindings.speedReset)) {
        e.preventDefault();
        flashHudPill({ icon: "speed", label: "1×" });
        void invoke("mpv_set_speed", { speed: 1.0 });
        return;
      }

      if (matchesShortcut(e, bindings.framePrev)) {
        e.preventDefault();
        void invoke("mpv_frame_step", { backward: true });
        return;
      }

      if (matchesShortcut(e, bindings.frameNext)) {
        e.preventDefault();
        void invoke("mpv_frame_step", { backward: false });
        return;
      }

      if (matchesShortcut(e, bindings.subDelayMinus)) {
        e.preventDefault();
        const nextDelay = Math.round((liveSubDelay - 0.1) * 10) / 10;
        void invoke("mpv_set_sub_delay", { delaySec: nextDelay });
        showToast(`字幕偏移 ${nextDelay >= 0 ? "+" : ""}${nextDelay}s`);
        return;
      }

      if (matchesShortcut(e, bindings.subDelayPlus)) {
        e.preventDefault();
        const nextDelay = Math.round((liveSubDelay + 0.1) * 10) / 10;
        void invoke("mpv_set_sub_delay", { delaySec: nextDelay });
        showToast(`字幕偏移 ${nextDelay >= 0 ? "+" : ""}${nextDelay}s`);
        return;
      }

      if (matchesShortcut(e, bindings.toggleDanmaku)) {
        e.preventDefault();
        void updateSettings({ danmakuEnabled: !settings.danmakuEnabled });
        return;
      }

      if (matchesShortcut(e, bindings.toggleStats) || e.key === "Tab") {
        e.preventDefault();
        setShowStatsHud((v) => !v);
        return;
      }

      if (matchesShortcut(e, bindings.takeScreenshot)) {
        e.preventDefault();
        const titleForShot =
          activePlayback.item.SeriesName || activePlayback.item.Name;
        void invoke<string>("mpv_take_screenshot", {
          includeSubtitles: true,
          mediaTitle: titleForShot,
        })
          .then((saved) =>
            showToast("已保存无损截图", "打开目录", () => {
              void invoke("reveal_in_explorer", { path: saved });
            })
          )
          .catch((err) => showToast(`截图失败: ${String(err)}`));
      }
    };

    const onKeyUp = (e: KeyboardEvent) => {
      const releasedHoldKey =
        isBaseKeyReleaseForBinding(e, bindings.seekForwardHold) ||
        (holdKeyCodeRef.current != null && e.code === holdKeyCodeRef.current) ||
        (IS_MACOS &&
          e.key === "Meta" &&
          Boolean(bindings.seekForwardHold?.includes("Ctrl")));

      if (
        !isLiveMode &&
        releasedHoldKey &&
        (holdTimerRef.current != null || holdingFastRef.current)
      ) {
        holdKeyCodeRef.current = null;
        suppressMouseWakeUntilRef.current = performance.now() + 350;
        if (holdTimerRef.current != null) {
          window.clearTimeout(holdTimerRef.current);
          holdTimerRef.current = null;
          const liveNow = useMpvStore.getState().telemetry?.timePos ?? 0;
          flashHudPill({
            icon: "ff",
            label: `+5s · ${formatClock(liveNow + 5)}`,
          });
          void invoke("mpv_seek", { positionSec: 5, relative: true });
        } else {
          holdingFastRef.current = false;
          setHoldingFastSpeed(false);
          void invoke("mpv_set_speed", {
            speed: normalSpeedBeforeHoldRef.current || 1.0,
          });
        }
      }
    };

    const onWindowBlur = () => {
      holdKeyCodeRef.current = null;
      if (holdTimerRef.current != null) {
        window.clearTimeout(holdTimerRef.current);
        holdTimerRef.current = null;
      }
      if (holdingFastRef.current) {
        holdingFastRef.current = false;
        setHoldingFastSpeed(false);
        void invoke("mpv_set_speed", {
          speed: normalSpeedBeforeHoldRef.current || 1.0,
        });
      }
    };

    window.addEventListener("keydown", onKeyDown);
    window.addEventListener("keyup", onKeyUp);
    window.addEventListener("blur", onWindowBlur);
    return () => {
      window.removeEventListener("keydown", onKeyDown);
      window.removeEventListener("keyup", onKeyUp);
      window.removeEventListener("blur", onWindowBlur);
    };
  }, [
    activePlayback,
    bindings,
    drawer,
    stageMenu,
    isFullscreen,
    isLiveMode,
    hasEpisodeList,
    introRange,
    fallbackDurationSec,
    nextEpisode,
    settings,
    triggerTogglePause,
    toggleFullscreen,
    toggleMiniPlayer,
    exitFullscreenExplicit,
    handleExitPlayer,
    handlePlayQueuedEpisode,
    stepLiveChannel,
    flashHudPill,
    showToast,
    updateSettings,
  ]);

  const wheelVolumeAccumRef = useRef(0);
  const trackpadSeekAccumRef = useRef(0);
  const trackpadSeekTimerRef = useRef<number | null>(null);
  const trackpadMomentumCooldownUntilRef = useRef(0);
  const trackpadLastCommitAbsXRef = useRef(0);
  const pinchCooldownUntilRef = useRef(0);
  const chromeVisible =
    Boolean(activePlayback) &&
    (hudVisible || !!drawer || !!stageMenu) &&
    !(isFullscreen && holdingFastSpeed && !drawer && !stageMenu);

  // Sync native macOS Traffic Lights visibility with HUD auto-hide during windowed playback
  // (Declared unconditionally BEFORE early return to strictly satisfy React 19 Rules of Hooks!)
  useEffect(() => {
    if (!IS_MACOS || !activePlayback) return;
    void invoke("set_player_chrome_visible", { visible: chromeVisible }).catch(
      () => {}
    );
    return () => {
      void invoke("set_player_chrome_visible", { visible: true }).catch(
        () => {}
      );
    };
  }, [chromeVisible, Boolean(activePlayback)]);

  if (!activePlayback) return null;

  const { item, session } = activePlayback;
  const appWin = getCurrentWindow();

  const titleText =
    item.Type === "Episode" && item.SeriesName
      ? `${item.SeriesName} · S${String(item.ParentIndexNumber ?? 1).padStart(
          2,
          "0"
        )}E${String(item.IndexNumber ?? 1).padStart(2, "0")} ${item.Name}`
      : item.Name;

  const speedBadgeText = `${Number(speed.toFixed(2))}×`;

  const activePill: HudPillData | null = holdingFastSpeed
    ? { icon: "ff", label: `${settings.holdSpeedMultiplier}×` }
    : hudPill;

  // Build redesigned right-click context menu entries on demand when stageMenu is open
  const stageContextEntries: ContextMenuEntry[] = (() => {
    if (!stageMenu) return [];
    const liveTracks = useMpvStore.getState().telemetry?.tracks ?? [];
    const currSub = liveTracks.find((t) => t.trackType === "sub" && t.selected);
    const currAudio = liveTracks.find(
      (t) => t.trackType === "audio" && t.selected
    );

    const entries: ContextMenuEntry[] = [
      {
        id: "play_pause",
        label: paused ? "继续播放" : "暂停播放",
        icon: paused ? (
          <Play className="h-3.5 w-3.5" />
        ) : (
          <Pause className="h-3.5 w-3.5" />
        ),
        shortcut: formatShortcutDisplay(bindings.togglePlay),
        onSelect: () => triggerTogglePause(),
      },
      {
        id: "toggle_mini",
        label: isMiniPlayer ? "还原标准窗口" : "迷你置顶画中画 (PiP)",
        icon: <PictureInPicture2 className="h-3.5 w-3.5" />,
        shortcut: formatShortcutDisplay(bindings.toggleMiniPlayer),
        onSelect: () => void toggleMiniPlayer(),
      },
      {
        id: "toggle_fs",
        label: isFullscreen ? "退出全屏模式" : "进入全屏模式",
        icon: isFullscreen ? (
          <Minimize className="h-3.5 w-3.5" />
        ) : (
          <Maximize className="h-3.5 w-3.5" />
        ),
        shortcut: formatShortcutDisplay(bindings.toggleFullscreen),
        onSelect: () => void toggleFullscreen(),
      },
    ];

    if (nextEpisode && !isLiveMode) {
      entries.push({
        id: "next_ep",
        label: "播放下一集",
        sublabel: `${nextEpisode.IndexNumber ?? ""}. ${nextEpisode.Name}`,
        icon: <SkipForward className="h-3.5 w-3.5" />,
        onSelect: () => handlePlayQueuedEpisode(nextEpisode),
      });
    }

    entries.push({ kind: "divider", id: "div_1" });

    entries.push({
      kind: "pills",
      id: "aspect_pills",
      label: "画面比例与裁切",
      options: (
        [
          { id: "auto", label: "适应" },
          { id: "fill", label: "铺满" },
          { id: "16:9", label: "16:9" },
          { id: "21:9", label: "21:9" },
          { id: "4:3", label: "4:3" },
        ] as const
      ).map((opt) => ({
        id: opt.id,
        label: opt.label,
        active: aspectMode === opt.id,
        onSelect: () => applyAspectPreset(opt.id),
      })),
    });

    if (!isLiveMode) {
      entries.push({
        kind: "pills",
        id: "speed_pills",
        label: "播放倍速",
        options: [0.75, 1.0, 1.25, 1.5, 2.0].map((spd) => ({
          id: `spd_${spd}`,
          label: `${spd}×`,
          active: Math.abs(speed - spd) < 0.04,
          onSelect: () => void invoke("mpv_set_speed", { speed: spd }),
        })),
      });
    }

    entries.push({ kind: "divider", id: "div_2" });

    if (hasEpisodeList || (isLiveMode && liveCtx && liveCtx.channelList.length > 0)) {
      entries.push({
        id: "open_episodes",
        label: isLiveMode ? "频道切换列表" : "选集与分季列表",
        icon: isLiveMode ? (
          <Radio className="h-3.5 w-3.5" />
        ) : (
          <ListVideo className="h-3.5 w-3.5" />
        ),
        shortcut: formatShortcutDisplay(bindings.toggleEpisodes),
        onSelect: () => setDrawer("episodes"),
      });
    }

    if (!isLiveMode) {
      entries.push({
        id: "open_subs",
        label: "字幕轨道与在线搜索",
        sublabel: currSub
          ? `当前：${currSub.title || currSub.lang || `轨道 ${currSub.id}`}`
          : "当前未开启字幕",
        icon: <Captions className="h-3.5 w-3.5" />,
        onSelect: () => setDrawer("subtitles"),
      });
    }

    entries.push({
      id: "open_audio",
      label: "音轨、延迟与输出模式",
      sublabel: currAudio
        ? `当前：${currAudio.title || currAudio.lang || `音轨 ${currAudio.id}`}`
        : undefined,
      icon: <Headphones className="h-3.5 w-3.5" />,
      onSelect: () => setDrawer("audio"),
    });

    entries.push({
      id: "open_video_eq",
      label: "超分滤镜、色彩与截图",
      sublabel:
        settings.shaderPreset !== "off"
          ? `着色器：${settings.shaderPreset}`
          : undefined,
      icon: <SlidersHorizontal className="h-3.5 w-3.5" />,
      onSelect: () => setDrawer("video"),
    });

    entries.push({
      id: "quick_screenshot",
      label: "无损画面截图 (PNG)",
      icon: <Camera className="h-3.5 w-3.5" />,
      shortcut: formatShortcutDisplay(bindings.takeScreenshot),
      onSelect: () => {
        void invoke<string>("mpv_take_screenshot", {
          includeSubtitles: true,
          mediaTitle: item.SeriesName || item.Name,
        })
          .then((saved) =>
            showToast("已保存无损截图", "打开目录", () => {
              void invoke("reveal_in_explorer", { path: saved });
            })
          )
          .catch((err) => showToast(`截图失败: ${String(err)}`));
      },
    });

    if (!isLiveMode) {
      entries.push({
        id: "toggle_dm",
        label: "弹幕显示",
        icon: <MessageSquareText className="h-3.5 w-3.5" />,
        checked: settings.danmakuEnabled,
        shortcut: formatShortcutDisplay(bindings.toggleDanmaku),
        onSelect: () =>
          void updateSettings({ danmakuEnabled: !settings.danmakuEnabled }),
      });
    }

    entries.push({ kind: "divider", id: "div_3" });

    if (activePlayback.mode === "local") {
      entries.push({
        id: "reveal_local",
        label: REVEAL_IN_FILE_MANAGER_LABEL,
        icon: <FolderOpen className="h-3.5 w-3.5" />,
        onSelect: () => {
          void invoke("reveal_in_explorer", {
            path: session.directStreamUrl,
          }).catch((err) => showToast(String(err)));
        },
      });
    } else {
      entries.push({
        id: "copy_time",
        label: isLiveMode ? "复制当前频道名称" : "复制影片名称与当前时间点",
        icon: <Copy className="h-3.5 w-3.5" />,
        onSelect: () => {
          const nowPos = useMpvStore.getState().telemetry?.timePos ?? 0;
          const text = isLiveMode
            ? titleText
            : `${titleText} @ ${formatClock(nowPos)}`;
          void navigator.clipboard?.writeText(text);
          showToast(`已复制：${text}`);
        },
      });
    }

    entries.push({
      id: "toggle_stats",
      label: "播放技术信息面板",
      icon: <Activity className="h-3.5 w-3.5" />,
      checked: showStatsHud,
      shortcut: formatShortcutDisplay(bindings.toggleStats),
      onSelect: () => setShowStatsHud((v) => !v),
    });

    entries.push({
      id: "exit_player",
      label: "退出播放返回媒体库",
      icon: <LogOut className="h-3.5 w-3.5" />,
      shortcut: "Esc",
      onSelect: () => void handleExitPlayer(),
    });

    return entries;
  })();

  return (
    <div
      onMouseMove={handlePhysicalMouseMove}
      onClick={handleStageClick}
      onContextMenu={(e) => {
        e.preventDefault();
        e.stopPropagation();
        setHudVisible(true);
        setStageMenu({ x: e.clientX, y: e.clientY });
      }}
      onWheel={(e) => {
        if (drawer || stageMenu) return;

        // 1. Trackpad pinch-to-zoom (WKWebView/Chromium delivers pinch as wheel + ctrlKey) -> toggle aspect fill/auto
        if (e.ctrlKey && Math.abs(e.deltaY) > 1.5) {
          e.preventDefault();
          const now = performance.now();
          if (now > pinchCooldownUntilRef.current) {
            pinchCooldownUntilRef.current = now + 550;
            const nextAspect: AspectPresetId =
              e.deltaY < 0 ? "fill" : "auto";
            applyAspectPreset(nextAspect);
            flashHudPill({
              icon: "speed",
              label: nextAspect === "fill" ? "画幅：铺满裁切" : "画幅：原始适应",
            });
          }
          return;
        }

        // 2. macOS / Precision Touchpad two-finger horizontal swipe -> smooth debounced timeline scrub
        // Absorbs macOS decaying inertia/momentum tail after commit so seeks never overshoot or fire twice.
        if (
          !isLiveMode &&
          e.deltaMode === 0 &&
          Math.abs(e.deltaX) > Math.abs(e.deltaY) * 1.4 &&
          Math.abs(e.deltaX) >= 2
        ) {
          e.preventDefault();
          const now = performance.now();
          const absX = Math.abs(e.deltaX);

          // Absorb post-commit decaying momentum unless user starts a deliberate new swipe impulse
          if (
            trackpadSeekTimerRef.current == null &&
            now < trackpadMomentumCooldownUntilRef.current &&
            absX <= Math.max(8.5, trackpadLastCommitAbsXRef.current * 1.35)
          ) {
            trackpadLastCommitAbsXRef.current = absX;
            return;
          }

          // Ignore sub-4px decaying tail once a swipe is already queued so commit fires crisply on finger lift
          if (trackpadSeekTimerRef.current != null && absX < 4.0) {
            trackpadLastCommitAbsXRef.current = absX;
            return;
          }

          trackpadLastCommitAbsXRef.current = absX;
          trackpadSeekAccumRef.current += e.deltaX * 0.12;
          const liveNow = useMpvStore.getState().telemetry?.timePos ?? 0;
          const liveDur =
            useMpvStore.getState().telemetry?.duration || fallbackDurationSec;
          const deltaRounded = Math.round(trackpadSeekAccumRef.current);
          const previewTarget = Math.max(
            0,
            liveDur > 0
              ? Math.min(liveDur, liveNow + deltaRounded)
              : liveNow + deltaRounded
          );
          if (deltaRounded !== 0) {
            flashHudPill({
              icon: deltaRounded > 0 ? "ff" : "rw",
              label: `${deltaRounded > 0 ? "+" : ""}${deltaRounded}s · ${formatClock(
                previewTarget
              )}`,
            });
          }
          if (trackpadSeekTimerRef.current != null) {
            window.clearTimeout(trackpadSeekTimerRef.current);
          }
          trackpadSeekTimerRef.current = window.setTimeout(() => {
            trackpadSeekTimerRef.current = null;
            const commitDelta = Math.round(trackpadSeekAccumRef.current);
            trackpadSeekAccumRef.current = 0;
            trackpadMomentumCooldownUntilRef.current = performance.now() + 420;
            if (Math.abs(commitDelta) >= 1) {
              void invoke("mpv_seek", {
                positionSec: commitDelta,
                relative: true,
              });
            }
          }, 140);
          return;
        }

        // 3. Vertical scroll -> volume control
        let stepDelta = 0;
        if (e.deltaMode === 0 && Math.abs(e.deltaY) < 48) {
          // Continuous high-frequency MacBook Magic Trackpad / Precision Touchpad scroll
          wheelVolumeAccumRef.current += -e.deltaY * 0.32;
          stepDelta = Math.trunc(wheelVolumeAccumRef.current);
          if (stepDelta === 0) return;
          wheelVolumeAccumRef.current -= stepDelta;
        } else {
          // Discrete notched mouse wheel
          wheelVolumeAccumRef.current = 0;
          stepDelta = e.deltaY < 0 ? 5 : -5;
        }
        const liveVol = useMpvStore.getState().telemetry?.volume ?? volume;
        const nextVol = Math.max(
          0,
          Math.min(150, Math.round(liveVol + stepDelta))
        );
        void invoke("mpv_set_volume", {
          volume: nextVol,
          muted: false,
        });
        flashHudPill({
          icon: nextVol === 0 ? "mute" : "vol",
          label: `${nextVol}%`,
        });
      }}
      className={`fixed inset-0 z-40 select-none overflow-hidden bg-transparent ${
        chromeVisible ? "cursor-default" : "cursor-none"
      }`}
    >
      <ConnectedDanmakuLayer settings={settings} />

      {centerFeedback && (
        <div className="pointer-events-none absolute left-1/2 top-1/2 z-30 flex h-16 w-16 -translate-x-1/2 -translate-y-1/2 items-center justify-center rounded-full bg-black/55 text-white ring-1 ring-white/15 backdrop-blur-xl">
          {centerFeedback === "pause" ? (
            <Pause className="h-7 w-7 fill-white" />
          ) : (
            <Play className="ml-0.5 h-7 w-7 fill-white" />
          )}
        </div>
      )}

      {activePill && (
        <div className="pointer-events-none absolute left-1/2 top-8 z-30 flex -translate-x-1/2 items-center gap-2 rounded-full border border-white/12 bg-black/70 px-3.5 py-1.5 text-xs font-medium tabular-nums text-white backdrop-blur-xl">
          {activePill.icon === "ff" && <FastForward className="h-3.5 w-3.5" />}
          {activePill.icon === "rw" && <Rewind className="h-3.5 w-3.5" />}
          {activePill.icon === "vol" && <Volume2 className="h-3.5 w-3.5" />}
          {activePill.icon === "mute" && <VolumeX className="h-3.5 w-3.5" />}
          {activePill.icon === "speed" && <Gauge className="h-3.5 w-3.5" />}
          <span>{activePill.label}</span>
        </div>
      )}

      <ConnectedBufferingIndicator />

      {showStatsHud && (
        <div
          data-player-chrome="true"
          onMouseEnter={() => handleControlsHoverChange(true)}
          onMouseLeave={() => handleControlsHoverChange(false)}
        >
          <PlayerStatsPanel
            audioExclusivePassthrough={settings.audioExclusivePassthrough}
            onClose={() => setShowStatsHud(false)}
          />
        </div>
      )}

      {!isLiveMode && (
        <div
          data-player-chrome="true"
          onMouseEnter={() => handleControlsHoverChange(true)}
          onMouseLeave={() => handleControlsHoverChange(false)}
        >
          <ConnectedSkipCapsule
            mode={activePlayback.mode}
            serverId={activePlayback.serverId}
            mediaId={item.Id}
            seriesId={item.SeriesId}
            skipIntroMode={settings.skipIntroMode}
            introRange={introRange}
            rawCreditsStartSec={session.segments.creditsStartSec}
            fallbackDurationSec={fallbackDurationSec}
            nextEpisode={nextEpisode}
            onPlayNextEpisode={handlePlayQueuedEpisode}
            showToast={showToast}
          />
        </div>
      )}

      {/* Top Header Bar (hover-locked so fullscreen cursor on top bar never auto-hides!) */}
      <div
        data-player-chrome="true"
        onMouseEnter={() => handleControlsHoverChange(true)}
        onMouseLeave={() => handleControlsHoverChange(false)}
        onClick={(e) => e.stopPropagation()}
        onDoubleClick={(e) => {
          e.stopPropagation();
          if (IS_MACOS) return;
          if (
            !isFullscreen &&
            !(e.target as HTMLElement).closest("button")
          ) {
            void appWin.toggleMaximize();
          }
        }}
        onContextMenu={(e) => {
          e.preventDefault();
          e.stopPropagation();
        }}
        onMouseDown={(e) => {
          if (dragCleanupRef.current) {
            dragCleanupRef.current();
            dragCleanupRef.current = null;
          }
          handlePlatformWindowDragMouseDown(e, {
            isFullscreen,
            onCleanupRegister: (fn) => {
              dragCleanupRef.current = fn;
            },
          });
        }}
        className={`absolute inset-x-0 top-0 z-20 flex items-center justify-between bg-gradient-to-b from-black/75 via-black/30 to-transparent pt-3.5 pb-10 pr-6 transition-opacity duration-250 ${
          IS_MACOS && !isFullscreen ? "pl-[84px]" : "pl-6"
        } ${
          chromeVisible ? "opacity-100" : "pointer-events-none opacity-0"
        }`}
      >
        <div className="flex min-w-0 items-center gap-3">
          <button
            type="button"
            onClick={() => void handleExitPlayer()}
            className="flex h-8 w-8 flex-shrink-0 items-center justify-center rounded-full bg-white/10 text-white backdrop-blur-md transition-colors hover:bg-white/20"
            title="返回 (Esc)"
          >
            <ArrowLeft className="h-4 w-4" />
          </button>
          <div className="min-w-0">
            <div className="truncate text-[13.5px] font-semibold text-white drop-shadow">
              {titleText}
            </div>
            <ConnectedHeaderStreamStatus visible={chromeVisible} />
          </div>
        </div>

        <div className="flex flex-shrink-0 items-center gap-2">
          <button
            type="button"
            onClick={() => void toggleMiniPlayer()}
            className={`flex h-7.5 items-center gap-1.5 rounded-full px-3 text-xs font-medium backdrop-blur-md transition-colors ${
              isMiniPlayer
                ? "bg-white text-zinc-950"
                : "bg-white/10 text-zinc-300 hover:bg-white/20 hover:text-white"
            }`}
            title={`迷你置顶画中画 (${formatShortcutDisplay(
              bindings.toggleMiniPlayer
            )})`}
          >
            <PictureInPicture2 className="h-3.5 w-3.5" />
            {!isMiniPlayer && <span>画中画</span>}
          </button>

          {!isMiniPlayer && (
            <button
              type="button"
              onClick={() => setShowStatsHud(!showStatsHud)}
              className={`flex h-7.5 items-center gap-1.5 rounded-full px-3 text-xs font-medium backdrop-blur-md transition-colors ${
                showStatsHud
                  ? "bg-white text-zinc-950"
                  : "bg-white/10 text-zinc-300 hover:bg-white/20 hover:text-white"
              }`}
            >
              <Activity className="h-3.5 w-3.5" />
              <span>信息</span>
            </button>
          )}

          {isFullscreen ? (
            <button
              type="button"
              onClick={() => void exitFullscreenExplicit()}
              className="flex h-7.5 items-center gap-1.5 rounded-full bg-white/10 px-3 text-xs font-medium text-zinc-200 backdrop-blur-md transition-colors hover:bg-white/20 hover:text-white"
              title="退出全屏 (Esc)"
            >
              <Minimize className="h-3.5 w-3.5" />
              <span>退出全屏</span>
            </button>
          ) : IS_MACOS ? (
            <button
              type="button"
              onClick={() => void toggleFullscreen()}
              className="flex h-7.5 items-center gap-1.5 rounded-full bg-white/10 px-3 text-xs font-medium text-zinc-200 backdrop-blur-md transition-colors hover:bg-white/20 hover:text-white"
              title="进入全屏"
            >
              <Maximize className="h-3.5 w-3.5" />
              <span>全屏</span>
            </button>
          ) : (
            <div className="ml-1 flex items-center rounded-full border border-white/[0.08] bg-black/35 p-0.5 backdrop-blur-md">
              <button
                type="button"
                onClick={() => void appWin.minimize()}
                className="flex h-6.5 w-7.5 items-center justify-center rounded-full text-zinc-300 transition-colors hover:bg-white/12 hover:text-white"
              >
                <Minus className="h-3.5 w-3.5" />
              </button>
              <button
                type="button"
                onClick={() => void appWin.toggleMaximize()}
                className="flex h-6.5 w-7.5 items-center justify-center rounded-full text-zinc-300 transition-colors hover:bg-white/12 hover:text-white"
              >
                <Maximize2 className="h-3 w-3" />
              </button>
              <button
                type="button"
                onClick={() => void requestWindowClose()}
                className="flex h-6.5 w-7.5 items-center justify-center rounded-full text-zinc-300 transition-colors hover:bg-rose-500 hover:text-white"
              >
                <X className="h-3.5 w-3.5" />
              </button>
            </div>
          )}
        </div>
      </div>

      {/* Bottom Floating Capsule Bar (hover-locked so fullscreen cursor in control bar never auto-hides!) */}
      <div
        data-player-chrome="true"
        onMouseEnter={() => handleControlsHoverChange(true)}
        onMouseLeave={() => handleControlsHoverChange(false)}
        onClick={(e) => e.stopPropagation()}
        onDoubleClick={(e) => e.stopPropagation()}
        onContextMenu={(e) => {
          e.preventDefault();
          e.stopPropagation();
        }}
        className={`absolute inset-x-0 bottom-6 z-20 mx-auto max-w-4xl px-6 transition-opacity duration-250 ${
          chromeVisible ? "opacity-100" : "pointer-events-none opacity-0"
        }`}
      >
        <div className="glass-capsule rounded-2xl px-5 py-3.5">
          {isLiveMode && liveCtx ? (
            <div className="mb-3 flex flex-wrap items-center justify-between gap-3 border-b border-white/[0.07] pb-2.5 text-xs">
              <div className="flex min-w-0 items-center gap-2.5">
                <span className="inline-flex items-center gap-1.5 rounded-full bg-emerald-500/15 px-2.5 py-0.5 text-[11px] font-semibold text-emerald-300 ring-1 ring-emerald-400/25">
                  <span className="h-1.5 w-1.5 rounded-full bg-emerald-400" />
                  LIVE
                </span>
                <span className="truncate font-medium text-zinc-100">
                  {liveCtx.channel.epg
                    ? `${liveCtx.channel.epg.nowTitle} (${liveCtx.channel.epg.nowStartLabel}-${liveCtx.channel.epg.nowEndLabel})`
                    : `${liveCtx.channel.group} · 实时直播流`}
                </span>
              </div>

              <div className="flex flex-shrink-0 items-center gap-1.5">
                {liveCtx.channel.sources.length > 1 &&
                  liveCtx.channel.sources.map((src, sIdx) => (
                    <button
                      key={`${src.label}_${sIdx}`}
                      type="button"
                      onClick={() =>
                        void playLiveChannel(
                          liveCtx.channel,
                          sIdx,
                          liveCtx.channelList
                        )
                      }
                      className={`rounded-full px-2.5 py-0.5 text-[11px] font-medium transition-colors ${
                        sIdx === liveCtx.sourceIndex
                          ? "bg-white text-zinc-950"
                          : "bg-white/[0.07] text-zinc-300 hover:bg-white/[0.15]"
                      }`}
                    >
                      {src.label}
                    </button>
                  ))}

                <button
                  type="button"
                  onClick={() =>
                    void playLiveChannel(
                      liveCtx.channel,
                      liveCtx.sourceIndex,
                      liveCtx.channelList
                    )
                  }
                  className="inline-flex items-center gap-1 rounded-full bg-white/[0.07] px-2.5 py-0.5 text-[11px] text-zinc-300 transition-colors hover:bg-white/[0.15] hover:text-white"
                  title="重新连接当前直播流"
                >
                  <RefreshCw className="h-3 w-3" />
                  <span>重连</span>
                </button>
              </div>
            </div>
          ) : (
            <ConnectedTimelineScrubber
              activePlayback={activePlayback}
              fallbackDurationSec={fallbackDurationSec}
              introRange={introRange}
            />
          )}

          <div className="grid grid-cols-[1fr_auto_1fr] items-center gap-2">
            {/* Left: Volume */}
            <div className="flex items-center gap-2 justify-self-start">
              <button
                type="button"
                onClick={() =>
                  void invoke("mpv_set_volume", { volume, muted: !muted })
                }
                className="rounded-full p-1.5 text-zinc-300 hover:bg-white/10 hover:text-white"
              >
                {muted || volume === 0 ? (
                  <VolumeX className="h-4 w-4 text-zinc-400" />
                ) : (
                  <Volume2 className="h-4 w-4" />
                )}
              </button>
              <input
                type="range"
                min={0}
                max={150}
                value={muted ? 0 : volume}
                onChange={(e) =>
                  void invoke("mpv_set_volume", {
                    volume: Number(e.target.value),
                    muted: false,
                  })
                }
                className="h-1 w-20 cursor-pointer accent-white"
              />
              <span className="w-9 text-[11px] tabular-nums text-zinc-400">
                {muted ? "静音" : `${Math.round(volume)}%`}
              </span>
            </div>

            {/* Center: Transport */}
            <div className="flex items-center gap-3 justify-self-center">
              {isLiveMode && liveCtx ? (
                <>
                  <button
                    type="button"
                    disabled={liveCtx.channelList.length <= 1}
                    onClick={() => stepLiveChannel(-1)}
                    className="rounded-full p-2 text-zinc-300 hover:bg-white/10 hover:text-white disabled:opacity-30"
                    title="上一频道 (PageUp)"
                  >
                    <ChevronUp className="h-4 w-4" />
                  </button>

                  <button
                    type="button"
                    onClick={() => triggerTogglePause()}
                    className="flex h-10 w-10 items-center justify-center rounded-full bg-white text-zinc-950 shadow-md transition-transform hover:scale-105 active:scale-95"
                  >
                    {paused ? (
                      <Play className="ml-0.5 h-4 w-4 fill-zinc-950" />
                    ) : (
                      <Pause className="h-4 w-4 fill-zinc-950" />
                    )}
                  </button>

                  <button
                    type="button"
                    disabled={liveCtx.channelList.length <= 1}
                    onClick={() => stepLiveChannel(1)}
                    className="rounded-full p-2 text-zinc-300 hover:bg-white/10 hover:text-white disabled:opacity-30"
                    title="下一频道 (PageDown)"
                  >
                    <ChevronDown className="h-4 w-4" />
                  </button>

                  {liveCtx.channel.subscriptionId !== "direct" && (
                    <button
                      type="button"
                      onClick={() =>
                        void toggleIptvFavorite(liveCtx.channel.id)
                      }
                      className="rounded-full p-2 text-zinc-300 hover:bg-white/10 hover:text-white"
                      title={
                        liveCtx.channel.isFavorite ? "取消收藏频道" : "收藏频道"
                      }
                    >
                      <Heart
                        className={`h-4 w-4 ${
                          liveCtx.channel.isFavorite ? "fill-white" : ""
                        }`}
                      />
                    </button>
                  )}
                </>
              ) : (
                <>
                  <button
                    type="button"
                    onClick={() =>
                      void invoke("mpv_seek", {
                        positionSec: -10,
                        relative: true,
                      })
                    }
                    className="rounded-full px-2 py-1 text-xs font-medium tabular-nums text-zinc-300 hover:bg-white/10 hover:text-white"
                  >
                    -10s
                  </button>

                  <button
                    type="button"
                    onClick={() => triggerTogglePause()}
                    className="flex h-10 w-10 items-center justify-center rounded-full bg-white text-zinc-950 shadow-md transition-transform hover:scale-105 active:scale-95"
                  >
                    {paused ? (
                      <Play className="ml-0.5 h-4 w-4 fill-zinc-950" />
                    ) : (
                      <Pause className="h-4 w-4 fill-zinc-950" />
                    )}
                  </button>

                  <button
                    type="button"
                    onClick={() =>
                      void invoke("mpv_seek", {
                        positionSec: 10,
                        relative: true,
                      })
                    }
                    className="rounded-full px-2 py-1 text-xs font-medium tabular-nums text-zinc-300 hover:bg-white/10 hover:text-white"
                  >
                    +10s
                  </button>

                  {nextEpisode && (
                    <button
                      type="button"
                      onClick={() => handlePlayQueuedEpisode(nextEpisode)}
                      className="rounded-full p-1.5 text-zinc-300 hover:bg-white/10 hover:text-white"
                      title={`下一集：${nextEpisode.Name}`}
                    >
                      <SkipForward className="h-4 w-4" />
                    </button>
                  )}
                </>
              )}
            </div>

            {/* Right: Feature Controls */}
            <div className="flex items-center gap-1 justify-self-end">
              {isLiveMode && liveCtx && liveCtx.channelList.length > 0 && (
                <button
                  type="button"
                  onClick={() =>
                    setDrawer(drawer === "episodes" ? null : "episodes")
                  }
                  className={`flex items-center gap-1 rounded-full px-2.5 py-1.5 text-xs font-medium transition-colors ${
                    drawer === "episodes"
                      ? "bg-white text-zinc-950"
                      : "text-zinc-300 hover:bg-white/10 hover:text-white"
                  }`}
                  title={`频道列表 (${formatShortcutDisplay(
                    bindings.toggleEpisodes
                  )})`}
                >
                  <Radio className="h-3.5 w-3.5" />
                  <span className="hidden md:inline">频道</span>
                </button>
              )}

              {hasEpisodeList && (
                <button
                  type="button"
                  onClick={() =>
                    setDrawer(drawer === "episodes" ? null : "episodes")
                  }
                  className={`flex items-center gap-1 rounded-full px-2.5 py-1.5 text-xs font-medium transition-colors ${
                    drawer === "episodes"
                      ? "bg-white text-zinc-950"
                      : "text-zinc-300 hover:bg-white/10 hover:text-white"
                  }`}
                  title={`选集 (${formatShortcutDisplay(
                    bindings.toggleEpisodes
                  )})`}
                >
                  <ListVideo className="h-3.5 w-3.5" />
                  <span className="hidden md:inline">选集</span>
                </button>
              )}

              {!isLiveMode && (
                <button
                  type="button"
                  onClick={() =>
                    setDrawer(drawer === "danmaku" ? null : "danmaku")
                  }
                  className={`flex items-center gap-1 rounded-full px-2.5 py-1.5 text-xs font-medium transition-colors ${
                    drawer === "danmaku"
                      ? "bg-white text-zinc-950"
                      : settings.danmakuEnabled
                      ? "bg-white/14 text-white hover:bg-white/20"
                      : "text-zinc-500 hover:bg-white/10 hover:text-zinc-300"
                  }`}
                  title={`弹幕 (${formatShortcutDisplay(
                    bindings.toggleDanmaku
                  )})`}
                >
                  <MessageSquareText className="h-3.5 w-3.5" />
                  <span className="hidden md:inline">弹幕</span>
                </button>
              )}

              {!isLiveMode && (
                <button
                  type="button"
                  onClick={() =>
                    setDrawer(drawer === "subtitles" ? null : "subtitles")
                  }
                  className={`flex items-center gap-1 rounded-full px-2.5 py-1.5 text-xs font-medium transition-colors ${
                    drawer === "subtitles"
                      ? "bg-white text-zinc-950"
                      : "text-zinc-300 hover:bg-white/10 hover:text-white"
                  }`}
                  title="字幕"
                >
                  <Captions className="h-4 w-4" />
                  <span className="hidden md:inline">字幕</span>
                </button>
              )}

              <button
                type="button"
                onClick={() => setDrawer(drawer === "audio" ? null : "audio")}
                className={`flex items-center gap-1 rounded-full px-2 py-1.5 text-xs font-medium transition-colors ${
                  drawer === "audio"
                    ? "bg-white text-zinc-950"
                    : "text-zinc-300 hover:bg-white/10 hover:text-white"
                }`}
                title="音频与同步偏移"
              >
                <Headphones className="h-3.5 w-3.5" />
              </button>

              <button
                type="button"
                onClick={() => setDrawer(drawer === "video" ? null : "video")}
                className={`flex items-center gap-1 rounded-full px-2 py-1.5 text-xs font-medium transition-colors ${
                  drawer === "video"
                    ? "bg-white text-zinc-950"
                    : settings.shaderPreset !== "off"
                    ? "bg-white/14 text-white hover:bg-white/20"
                    : "text-zinc-300 hover:bg-white/10 hover:text-white"
                }`}
                title="超分着色器、色彩与无损截图"
              >
                <SlidersHorizontal className="h-3.5 w-3.5" />
              </button>

              {!isLiveMode && (
                <button
                  type="button"
                  onClick={() =>
                    setDrawer(drawer === "source" ? null : "source")
                  }
                  className={`flex w-[64px] items-center justify-center rounded-full py-1.5 text-xs font-medium tabular-nums transition-colors ${
                    drawer === "source"
                      ? "bg-white text-zinc-950"
                      : "text-zinc-300 hover:bg-white/10 hover:text-white"
                  }`}
                  title="倍速与版本"
                >
                  <span>{speedBadgeText}</span>
                </button>
              )}

              <button
                type="button"
                onClick={() => void toggleFullscreen()}
                className="rounded-full p-1.5 text-zinc-300 hover:bg-white/10 hover:text-white"
                title={`全屏 (${formatShortcutDisplay(
                  bindings.toggleFullscreen
                )})`}
              >
                {isFullscreen ? (
                  <Minimize className="h-4 w-4" />
                ) : (
                  <Maximize className="h-4 w-4" />
                )}
              </button>
            </div>
          </div>
        </div>
      </div>

      {drawer && (
        <div
          data-player-chrome="true"
          onMouseEnter={() => handleControlsHoverChange(true)}
          onMouseLeave={() => handleControlsHoverChange(false)}
        >
          <PlayerDrawers
            drawer={drawer}
            activePlayback={activePlayback}
            visibleEpisodeQueue={visibleEpisodeQueue}
            onClose={() => setDrawer(null)}
            onPlayQueuedEpisode={handlePlayQueuedEpisode}
          />
        </div>
      )}

      {stageMenu && (
        <ContextMenu
          x={stageMenu.x}
          y={stageMenu.y}
          entries={stageContextEntries}
          onClose={() => setStageMenu(null)}
          onPointerPresenceChange={handleControlsHoverChange}
        />
      )}
    </div>
  );
};
