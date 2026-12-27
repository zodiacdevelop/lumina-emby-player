import React, { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { getCurrentWindow } from "@tauri-apps/api/window";
import {
  Activity,
  ArrowLeft,
  Captions,
  Check,
  ChevronDown,
  ChevronUp,
  Download,
  FastForward,
  Gauge,
  Headphones,
  Heart,
  Layers,
  ListVideo,
  Loader2,
  Maximize,
  Maximize2,
  MessageSquareText,
  Minimize,
  Minus,
  Pause,
  Play,
  Radio,
  RefreshCw,
  Rewind,
  Search,
  SkipForward,
  Volume2,
  VolumeX,
  X,
} from "lucide-react";
import { useAppStore } from "../../stores/useAppStore";
import {
  type DanmakuEpisodeCandidate,
  type OnlineSubtitleCandidate,
  embyImageUrl,
  extractMediaBadges,
  formatClock,
  formatDurationTicks,
  formatNetSpeed,
  resolveBackdropUrl,
} from "../../types/emby";
import { DanmakuCanvas } from "./DanmakuCanvas";
import { CustomTimelineScrubber } from "./CustomTimelineScrubber";

type DrawerTab = "episodes" | "subtitles" | "audio" | "danmaku" | "source" | null;

interface HudPillData {
  icon: "ff" | "rw" | "vol" | "mute" | "speed";
  label: string;
}

export const PlayerOverlay: React.FC = () => {
  const {
    activePlayback,
    mpvTelemetry,
    settings,
    danmakuComments,
    danmakuTitle,
    danmakuCandidates,
    danmakuLoading,
    playMedia,
    playExternalMedia,
    playLiveChannel,
    toggleIptvFavorite,
    openAndPlayLocalVideo,
    switchPlaybackSeason,
    closePlayback,
    updateSettings,
    loadDanmakuByEpisode,
    showToast,
  } = useAppStore();

  const [liveGroupFilter, setLiveGroupFilter] = useState<string>("__all");

  const [hudVisible, setHudVisible] = useState(true);
  const [isFullscreen, setIsFullscreen] = useState(false);
  const [drawer, setDrawer] = useState<DrawerTab>(null);
  const [showStatsHud, setShowStatsHud] = useState(false);
  const [holdingFastSpeed, setHoldingFastSpeed] = useState(false);
  const [introAutoSkipped, setIntroAutoSkipped] = useState(false);
  const [centerFeedback, setCenterFeedback] = useState<"play" | "pause" | null>(
    null
  );
  const [hudPill, setHudPill] = useState<HudPillData | null>(null);

  const [dmSearchInput, setDmSearchInput] = useState("");
  const [dmSearchResults, setDmSearchResults] = useState<
    DanmakuEpisodeCandidate[]
  >([]);
  const [dmSearching, setDmSearching] = useState(false);

  const [onlineSubs, setOnlineSubs] = useState<OnlineSubtitleCandidate[]>([]);
  const [subSearching, setSubSearching] = useState(false);
  const [mountingSubId, setMountingSubId] = useState<string | null>(null);

  const hideTimerRef = useRef<number | null>(null);
  const holdTimerRef = useRef<number | null>(null);
  const singleClickTimerRef = useRef<number | null>(null);
  const feedbackTimerRef = useRef<number | null>(null);
  const hudPillTimerRef = useRef<number | null>(null);
  const normalSpeedBeforeHoldRef = useRef<number>(1.0);
  const lastMouseScreenPosRef = useRef<{ x: number; y: number } | null>(null);
  const holdingFastRef = useRef<boolean>(false);
  const suppressMouseWakeUntilRef = useRef<number>(0);
  const activeEpisodeRef = useRef<HTMLButtonElement | null>(null);

  const timePos = mpvTelemetry?.timePos ?? 0;
  const duration =
    mpvTelemetry?.duration && mpvTelemetry.duration > 0.5
      ? mpvTelemetry.duration
      : activePlayback?.session.durationSec &&
        activePlayback.session.durationSec > 0.5
      ? activePlayback.session.durationSec
      : (activePlayback?.item.RunTimeTicks ?? 0) / 10_000_000;
  const paused = mpvTelemetry?.paused ?? false;
  const volume = mpvTelemetry?.volume ?? 100;
  const muted = mpvTelemetry?.muted ?? false;
  const speed = mpvTelemetry?.speed ?? 1.0;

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
        positionSec: useAppStore.getState().mpvTelemetry?.timePos ?? 0,
        isPaused: nowPaused,
        eventName: nowPaused ? "Pause" : "Unpause",
      });
    });
  }, [flashCenterFeedback]);

  const wakeHud = useCallback(() => {
    setHudVisible(true);
    if (hideTimerRef.current) window.clearTimeout(hideTimerRef.current);
    hideTimerRef.current = window.setTimeout(() => {
      if (!drawer) {
        setHudVisible(false);
      }
    }, 2600);
  }, [drawer]);

  const handlePhysicalMouseMove = useCallback(
    (e: React.MouseEvent) => {
      const prev = lastMouseScreenPosRef.current;
      lastMouseScreenPosRef.current = { x: e.screenX, y: e.screenY };
      if (holdingFastRef.current) return;
      if (performance.now() < suppressMouseWakeUntilRef.current) return;
      if (!prev) return;
      const dist = Math.hypot(e.screenX - prev.x, e.screenY - prev.y);
      if (dist < 6) return;
      wakeHud();
    },
    [wakeHud]
  );

  useEffect(() => {
    const unlistenProm = listen<boolean>("fullscreen-changed", (ev) => {
      setIsFullscreen(ev.payload);
    });
    return () => {
      void unlistenProm.then((fn) => fn());
    };
  }, []);

  useEffect(() => {
    if (!activePlayback) {
      setIsFullscreen(false);
      return;
    }
    void invoke<boolean>("get_player_fullscreen")
      .then((fs) => setIsFullscreen(fs))
      .catch(() => {});
    wakeHud();
    setIntroAutoSkipped(false);
    setOnlineSubs([]);
    setDmSearchResults([]);
    if (activePlayback) {
      setDmSearchInput(
        activePlayback.item.SeriesName || activePlayback.item.Name
      );
    }
  }, [activePlayback?.item.Id, !!activePlayback]);

  useEffect(() => {
    if (drawer === "episodes") {
      setTimeout(() => {
        activeEpisodeRef.current?.scrollIntoView({
          block: "center",
          behavior: "smooth",
        });
      }, 60);
    }
  }, [drawer, activePlayback?.selectedSeasonId, activePlayback?.item.Id]);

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
    (ep: (typeof visibleEpisodeQueue)[number]) => {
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

  const introRange = useMemo(() => {
    const seg = activePlayback?.session.segments;
    if (!seg || seg.introEndSec == null) return null;
    const start = seg.introStartSec ?? 0;
    const end = seg.introEndSec;
    return end > start ? { start, end } : null;
  }, [activePlayback]);

  const creditsStartSec = useMemo(() => {
    const raw = activePlayback?.session.segments.creditsStartSec;
    if (raw == null || duration <= 0) return null;
    return raw < 0 ? Math.max(0, duration + raw) : raw;
  }, [activePlayback, duration]);

  const inIntroWindow =
    introRange != null &&
    timePos >= introRange.start &&
    timePos < introRange.end - 1.5;

  const inCreditsWindow =
    creditsStartSec != null &&
    duration > 60 &&
    timePos >= creditsStartSec &&
    nextEpisode != null;

  useEffect(() => {
    if (
      settings.skipIntroMode === "auto" &&
      inIntroWindow &&
      introRange &&
      !introAutoSkipped
    ) {
      setIntroAutoSkipped(true);
      const prevTime = timePos;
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
    settings.skipIntroMode,
    timePos,
  ]);

  useEffect(() => {
    if (!activePlayback) return;
    const timer = window.setInterval(() => {
      const st = useAppStore.getState().mpvTelemetry;
      if (st && st.playing) {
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
    let unlisten: (() => void) | undefined;
    void getCurrentWindow()
      .onDragDropEvent((event) => {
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
        unlisten = fn;
      });
    return () => {
      if (unlisten) unlisten();
    };
  }, [activePlayback?.item.Id]);

  const toggleFullscreen = useCallback(async () => {
    const nextFs = await invoke<boolean>("toggle_player_fullscreen");
    setIsFullscreen(nextFs);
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
    setDrawer(null);
    await invoke<boolean>("set_player_fullscreen", {
      fullscreen: false,
    }).catch(() => {});
    setIsFullscreen(false);
    await closePlayback();
  }, [closePlayback]);

  const handleStageClick = (e: React.MouseEvent) => {
    if (e.button !== 0) return;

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
      const tag = (e.target as HTMLElement)?.tagName;
      if (tag === "INPUT" || tag === "TEXTAREA" || tag === "SELECT") return;

      const liveSt = useAppStore.getState().mpvTelemetry;
      const liveSpeed = liveSt?.speed ?? 1.0;
      const liveVol = liveSt?.volume ?? 100;
      const liveSubDelay = liveSt?.subDelay ?? 0;

      switch (e.key) {
        case " ":
          e.preventDefault();
          triggerTogglePause();
          break;
        case "Enter":
          if (inIntroWindow && introRange && settings.skipIntroMode !== "off") {
            e.preventDefault();
            void invoke("mpv_seek", {
              positionSec: introRange.end,
              relative: false,
            });
          } else if (inCreditsWindow && nextEpisode) {
            e.preventDefault();
            handlePlayQueuedEpisode(nextEpisode);
          }
          break;
        case "PageUp":
          if (isLiveMode) {
            e.preventDefault();
            stepLiveChannel(-1);
          }
          break;
        case "PageDown":
          if (isLiveMode) {
            e.preventDefault();
            stepLiveChannel(1);
          }
          break;
        case "ArrowRight":
          if (isLiveMode) break;
          e.preventDefault();
          suppressMouseWakeUntilRef.current = performance.now() + 350;
          if (e.repeat) return;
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
          break;
        case "ArrowLeft": {
          if (isLiveMode) break;
          e.preventDefault();
          suppressMouseWakeUntilRef.current = performance.now() + 300;
          const target = Math.max(0, (liveSt?.timePos ?? 0) - 5);
          flashHudPill({ icon: "rw", label: `-5s · ${formatClock(target)}` });
          void invoke("mpv_seek", { positionSec: -5, relative: true });
          break;
        }
        case "ArrowUp": {
          e.preventDefault();
          const nextVol = Math.min(150, Math.round(liveVol + 5));
          flashHudPill({ icon: "vol", label: `${nextVol}%` });
          void invoke("mpv_set_volume", {
            volume: nextVol,
            muted: false,
          });
          break;
        }
        case "ArrowDown": {
          e.preventDefault();
          const nextVol = Math.max(0, Math.round(liveVol - 5));
          flashHudPill({
            icon: nextVol === 0 ? "mute" : "vol",
            label: `${nextVol}%`,
          });
          void invoke("mpv_set_volume", {
            volume: nextVol,
            muted: false,
          });
          break;
        }
        case "m":
        case "M": {
          e.preventDefault();
          const nextMuted = !(liveSt?.muted ?? false);
          flashHudPill({
            icon: nextMuted ? "mute" : "vol",
            label: nextMuted ? "静音" : `${Math.round(liveVol)}%`,
          });
          void invoke("mpv_set_volume", {
            volume: liveVol,
            muted: nextMuted,
          });
          break;
        }
        case "f":
        case "F":
        case "F11":
          e.preventDefault();
          void toggleFullscreen();
          break;
        case "e":
        case "E":
          if (hasEpisodeList || isLiveMode) {
            e.preventDefault();
            setDrawer((d) => (d === "episodes" ? null : "episodes"));
          }
          break;
        case "Escape":
          e.preventDefault();
          if (drawer) {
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
          break;
        case "[": {
          const nextSpd = Math.max(
            0.5,
            Math.round((liveSpeed - 0.25) * 100) / 100
          );
          flashHudPill({ icon: "speed", label: `${nextSpd}×` });
          void invoke("mpv_set_speed", { speed: nextSpd });
          break;
        }
        case "]": {
          const nextSpd = Math.min(
            4.0,
            Math.round((liveSpeed + 0.25) * 100) / 100
          );
          flashHudPill({ icon: "speed", label: `${nextSpd}×` });
          void invoke("mpv_set_speed", { speed: nextSpd });
          break;
        }
        case ",":
          void invoke("mpv_frame_step", { backward: true });
          break;
        case ".":
          void invoke("mpv_frame_step", { backward: false });
          break;
        case "z":
        case "Z": {
          const nextDelay = Math.round((liveSubDelay - 0.1) * 10) / 10;
          void invoke("mpv_set_sub_delay", { delaySec: nextDelay });
          showToast(`字幕偏移 ${nextDelay >= 0 ? "+" : ""}${nextDelay}s`);
          break;
        }
        case "x":
        case "X": {
          const nextDelay = Math.round((liveSubDelay + 0.1) * 10) / 10;
          void invoke("mpv_set_sub_delay", { delaySec: nextDelay });
          showToast(`字幕偏移 ${nextDelay >= 0 ? "+" : ""}${nextDelay}s`);
          break;
        }
        case "d":
        case "D":
          void updateSettings({ danmakuEnabled: !settings.danmakuEnabled });
          break;
        case "Tab":
        case "i":
        case "I":
          e.preventDefault();
          setShowStatsHud((v) => !v);
          break;
      }
    };

    const onKeyUp = (e: KeyboardEvent) => {
      if (e.key === "ArrowRight" && !isLiveMode) {
        suppressMouseWakeUntilRef.current = performance.now() + 350;
        if (holdTimerRef.current != null) {
          window.clearTimeout(holdTimerRef.current);
          holdTimerRef.current = null;
          const liveNow = useAppStore.getState().mpvTelemetry?.timePos ?? 0;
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

    window.addEventListener("keydown", onKeyDown);
    window.addEventListener("keyup", onKeyUp);
    return () => {
      window.removeEventListener("keydown", onKeyDown);
      window.removeEventListener("keyup", onKeyUp);
    };
  }, [
    activePlayback,
    drawer,
    isFullscreen,
    isLiveMode,
    hasEpisodeList,
    inIntroWindow,
    introRange,
    inCreditsWindow,
    nextEpisode,
    settings,
    triggerTogglePause,
    toggleFullscreen,
    exitFullscreenExplicit,
    handleExitPlayer,
    handlePlayQueuedEpisode,
    stepLiveChannel,
    flashHudPill,
  ]);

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

  const audioTracks = (mpvTelemetry?.tracks ?? []).filter(
    (t) => t.trackType === "audio"
  );
  const subTracks = (mpvTelemetry?.tracks ?? []).filter(
    (t) => t.trackType === "sub"
  );

  const handleSearchOnlineSubs = async () => {
    setSubSearching(true);
    try {
      const list = await invoke<OnlineSubtitleCandidate[]>(
        "search_online_subtitles",
        {
          serverId: activePlayback.serverId,
          itemId: item.Id,
          title: item.SeriesName || item.Name,
          streamUrl: session.directStreamUrl,
          fileSize: session.fileSize ?? null,
        }
      );
      setOnlineSubs(list);
      if (list.length === 0) {
        showToast("未找到匹配字幕，可直接拖入本地字幕文件");
      }
    } catch (err) {
      showToast(`字幕搜索失败: ${String(err)}`);
    } finally {
      setSubSearching(false);
    }
  };

  const speedBadgeText = `${Number(speed.toFixed(2))}×`;
  const chromeVisible =
    (hudVisible || !!drawer) && !(isFullscreen && holdingFastSpeed && !drawer);

  const activePill: HudPillData | null = holdingFastSpeed
    ? { icon: "ff", label: `${settings.holdSpeedMultiplier}×` }
    : hudPill;

  return (
    <div
      onMouseMove={handlePhysicalMouseMove}
      onClick={handleStageClick}
      onWheel={(e) => {
        if (drawer) return;
        const delta = e.deltaY < 0 ? 5 : -5;
        const nextVol = Math.max(0, Math.min(150, Math.round(volume + delta)));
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
      <DanmakuCanvas
        comments={danmakuComments}
        timePos={timePos}
        paused={paused}
        playbackSpeed={speed}
        settings={settings}
      />

      {/* Center Play / Pause Feedback */}
      {centerFeedback && (
        <div className="pointer-events-none absolute left-1/2 top-1/2 z-30 flex h-16 w-16 -translate-x-1/2 -translate-y-1/2 items-center justify-center rounded-full bg-black/55 text-white ring-1 ring-white/15 backdrop-blur-xl">
          {centerFeedback === "pause" ? (
            <Pause className="h-7 w-7 fill-white" />
          ) : (
            <Play className="ml-0.5 h-7 w-7 fill-white" />
          )}
        </div>
      )}

      {/* Clean Monochrome SVG Top Feedback Pill (Zero Emojis!) */}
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

      {/* Buffering Indicator */}
      {mpvTelemetry?.buffering && (
        <div className="pointer-events-none absolute left-1/2 top-1/2 z-30 flex -translate-x-1/2 -translate-y-1/2 flex-col items-center gap-2 rounded-2xl border border-white/10 bg-black/70 px-5 py-3.5 backdrop-blur-xl">
          <Loader2 className="h-5 w-5 animate-spin text-white" />
          <span className="text-xs tabular-nums text-zinc-300">
            缓冲中 · {formatNetSpeed(mpvTelemetry.cacheSpeedBps)}
          </span>
        </div>
      )}

      {/* Clean Apple TV Style Playback Info Panel */}
      {showStatsHud && mpvTelemetry && (
        <div
          onClick={(e) => e.stopPropagation()}
          onDoubleClick={(e) => e.stopPropagation()}
          className="glass-panel absolute left-6 top-18 z-30 w-88 rounded-2xl p-4 text-xs text-zinc-300"
        >
          <div className="mb-2.5 flex items-center justify-between border-b border-white/[0.08] pb-2">
            <span className="font-semibold text-white">播放信息</span>
            <button
              type="button"
              onClick={() => setShowStatsHud(false)}
              className="text-zinc-500 hover:text-white"
            >
              <X className="h-3.5 w-3.5" />
            </button>
          </div>
          <div className="space-y-1.5 font-mono text-[11px]">
            <StatsLine label="色彩输出" value={mpvTelemetry.hdrPipelineLabel} />
            <StatsLine
              label="显示器"
              value={mpvTelemetry.monitorHdr.colorSpaceLabel}
            />
            <StatsLine
              label="视频"
              value={`${mpvTelemetry.videoCodec || "-"} · ${
                mpvTelemetry.videoWidth
              }×${mpvTelemetry.videoHeight} @ ${mpvTelemetry.fps.toFixed(
                2
              )} fps`}
            />
            <StatsLine
              label="硬解"
              value={`${mpvTelemetry.hwdecCurrent || "SW"} (D3D11 gpu-next)`}
            />
            <StatsLine
              label="音频"
              value={`${mpvTelemetry.audioCodec || "-"} · ${
                settings.audioExclusivePassthrough ? "Exclusive" : "PCM"
              }`}
            />
            <StatsLine
              label="网络缓冲"
              value={`${mpvTelemetry.cacheDurationSec.toFixed(
                1
              )}s · ${formatNetSpeed(mpvTelemetry.cacheSpeedBps)}`}
            />
            <StatsLine label="丢帧" value={String(mpvTelemetry.droppedFrames)} />
          </div>
        </div>
      )}

      {/* Skip Intro / Next Episode Floating Capsule */}
      {inIntroWindow && settings.skipIntroMode === "button" && introRange && (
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
      )}

      {inCreditsWindow && nextEpisode && (
        <button
          type="button"
          onClick={(e) => {
            e.stopPropagation();
            handlePlayQueuedEpisode(nextEpisode);
          }}
          onDoubleClick={(e) => e.stopPropagation()}
          className="glass-capsule absolute bottom-28 right-8 z-30 flex items-center gap-2 rounded-full px-4 py-2 text-xs font-medium text-white transition-colors hover:bg-white/20"
        >
          <SkipForward className="h-3.5 w-3.5" />
          <span>
            下一集 · {nextEpisode.IndexNumber}. {nextEpisode.Name}
          </span>
        </button>
      )}

      {/* Top Header Bar */}
      <div
        onClick={(e) => e.stopPropagation()}
        onDoubleClick={(e) => e.stopPropagation()}
        onMouseDown={(e) => {
          if (
            !isFullscreen &&
            e.button === 0 &&
            !(e.target as HTMLElement).closest("button")
          ) {
            if (e.detail === 2) {
              void appWin.toggleMaximize();
            } else {
              void appWin.startDragging();
            }
          }
        }}
        className={`absolute inset-x-0 top-0 z-20 flex items-center justify-between bg-gradient-to-b from-black/75 via-black/30 to-transparent px-6 pt-3.5 pb-10 transition-opacity duration-250 ${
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
            <div className="flex items-center gap-2 text-[11px] tabular-nums text-zinc-400">
              <span>{mpvTelemetry?.hdrPipelineLabel ?? "DirectPlay"}</span>
              {mpvTelemetry && mpvTelemetry.cacheSpeedBps > 0 && (
                <span>· {formatNetSpeed(mpvTelemetry.cacheSpeedBps)}</span>
              )}
            </div>
          </div>
        </div>

        <div className="flex flex-shrink-0 items-center gap-2">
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
                onClick={async () => {
                  await closePlayback();
                  await appWin.close();
                }}
                className="flex h-6.5 w-7.5 items-center justify-center rounded-full text-zinc-300 transition-colors hover:bg-rose-500 hover:text-white"
              >
                <X className="h-3.5 w-3.5" />
              </button>
            </div>
          )}
        </div>
      </div>

      {/* Bottom Floating Capsule Bar */}
      <div
        onClick={(e) => e.stopPropagation()}
        onDoubleClick={(e) => e.stopPropagation()}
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
            <CustomTimelineScrubber
              mediaKey={`${activePlayback.mode}_${item.Id}_${session.mediaSourceId}`}
              timePos={timePos}
              duration={duration}
              bufferedDurationSec={mpvTelemetry?.cacheDurationSec ?? 0}
              videoWidth={mpvTelemetry?.videoWidth}
              videoHeight={mpvTelemetry?.videoHeight}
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
                void invoke("report_playback_heartbeat", {
                  positionSec: targetSec,
                  isPaused: paused,
                  eventName: "TimeUpdate",
                });
              }}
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
                max={130}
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
                  title="频道列表 (E)"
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
                  title="选集 (E)"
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
                  title="弹幕 (D)"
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
                title="音频"
              >
                <Headphones className="h-3.5 w-3.5" />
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
                title="全屏 (F)"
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

      {/* Right Side Glass Drawer */}
      {drawer && (
        <div
          onClick={(e) => e.stopPropagation()}
          onDoubleClick={(e) => e.stopPropagation()}
          className={`glass-panel absolute bottom-26 right-6 top-16 z-30 flex flex-col overflow-hidden rounded-2xl p-4 ${
            drawer === "episodes" ? "w-92" : "w-84"
          }`}
        >
          <div className="mb-3 flex items-center justify-between border-b border-white/[0.07] pb-2.5">
            <h3 className="text-[13px] font-semibold text-white">
              {drawer === "episodes" &&
                (isLiveMode && liveCtx
                  ? `频道列表 (${liveCtx.channelList.length})`
                  : `选集 (${visibleEpisodeQueue.length})`)}
              {drawer === "subtitles" && "字幕"}
              {drawer === "audio" && "音频"}
              {drawer === "danmaku" && "弹幕"}
              {drawer === "source" && "倍速与版本"}
            </h3>
            <button
              type="button"
              onClick={() => setDrawer(null)}
              className="rounded-md p-1 text-zinc-500 hover:bg-white/10 hover:text-white"
            >
              <X className="h-3.5 w-3.5" />
            </button>
          </div>

          <div className="flex-1 space-y-3.5 overflow-y-auto pr-1 text-xs no-scrollbar">
            {/* EPISODES OR LIVE CHANNELS */}
            {drawer === "episodes" && isLiveMode && liveCtx && (
              <>
                {(() => {
                  const groups = Array.from(
                    new Set(liveCtx.channelList.map((c) => c.group))
                  );
                  const visibleChannels = liveCtx.channelList.filter(
                    (c) =>
                      liveGroupFilter === "__all" || c.group === liveGroupFilter
                  );
                  return (
                    <>
                      {groups.length > 1 && (
                        <div className="flex gap-1.5 overflow-x-auto pb-1 no-scrollbar">
                          <button
                            type="button"
                            onClick={() => setLiveGroupFilter("__all")}
                            className={`flex-shrink-0 rounded-full px-3 py-1 text-[11px] font-medium ${
                              liveGroupFilter === "__all"
                                ? "bg-white text-zinc-950"
                                : "bg-white/[0.06] text-zinc-300 hover:bg-white/12"
                            }`}
                          >
                            全部
                          </button>
                          {groups.map((g) => (
                            <button
                              key={g}
                              type="button"
                              onClick={() => setLiveGroupFilter(g)}
                              className={`flex-shrink-0 rounded-full px-3 py-1 text-[11px] font-medium ${
                                liveGroupFilter === g
                                  ? "bg-white text-zinc-950"
                                  : "bg-white/[0.06] text-zinc-300 hover:bg-white/12"
                              }`}
                            >
                              {g}
                            </button>
                          ))}
                        </div>
                      )}

                      <div className="space-y-1">
                        {visibleChannels.map((ch) => {
                          const isCurr = ch.id === liveCtx.channel.id;
                          return (
                            <button
                              key={ch.id}
                              ref={isCurr ? activeEpisodeRef : null}
                              type="button"
                              onClick={() => {
                                if (!isCurr) {
                                  void playLiveChannel(
                                    ch,
                                    0,
                                    liveCtx.channelList
                                  );
                                }
                              }}
                              className={`flex w-full items-center justify-between gap-2.5 rounded-xl px-3 py-2 text-left transition-colors ${
                                isCurr
                                  ? "bg-white/[0.14] text-white ring-1 ring-white/25"
                                  : "bg-white/[0.03] text-zinc-300 hover:bg-white/[0.08]"
                              }`}
                            >
                              <div className="min-w-0 flex-1">
                                <div className="truncate font-medium">
                                  {ch.name}
                                </div>
                                <div className="mt-0.5 truncate text-[10.5px] text-zinc-500">
                                  {ch.epg ? ch.epg.nowTitle : ch.group}
                                </div>
                              </div>
                              {isCurr && (
                                <span className="h-2 w-2 flex-shrink-0 rounded-full bg-emerald-400" />
                              )}
                            </button>
                          );
                        })}
                      </div>
                    </>
                  );
                })()}
              </>
            )}

            {drawer === "episodes" && !isLiveMode && (
              <>
                {activePlayback.seasons.length > 1 && (
                  <div className="flex gap-1.5 overflow-x-auto pb-1 no-scrollbar">
                    {activePlayback.seasons.map((s) => {
                      const activeSeason =
                        s.Id === activePlayback.selectedSeasonId;
                      return (
                        <button
                          key={s.Id}
                          type="button"
                          onClick={() => void switchPlaybackSeason(s.Id)}
                          className={`flex-shrink-0 rounded-full px-3 py-1 text-[11px] font-medium transition-colors ${
                            activeSeason
                              ? "bg-white text-zinc-950"
                              : "bg-white/[0.06] text-zinc-300 hover:bg-white/12"
                          }`}
                        >
                          {s.Name}
                        </button>
                      );
                    })}
                  </div>
                )}

                {activePlayback.episodesLoading ? (
                  <div className="flex h-40 items-center justify-center">
                    <Loader2 className="h-5 w-5 animate-spin text-zinc-500" />
                  </div>
                ) : visibleEpisodeQueue.length === 0 ? (
                  <div className="py-12 text-center text-zinc-500">
                    暂无剧集
                  </div>
                ) : (
                  <div className="space-y-1.5">
                    {visibleEpisodeQueue.map((ep) => {
                      const isCurrent = ep.Id === item.Id;
                      const isServerMode = activePlayback.mode === "server";
                      const thumb = isServerMode
                        ? ep.ImageTags?.Primary
                          ? embyImageUrl(
                              activePlayback.serverId,
                              ep.Id,
                              "Primary",
                              ep.ImageTags.Primary,
                              320
                            )
                          : resolveBackdropUrl(activePlayback.serverId, ep, 320)
                        : activePlayback.externalGroup?.backdropUrl ?? null;
                      const epPct =
                        ep.UserData?.PlaybackPositionTicks && ep.RunTimeTicks
                          ? Math.min(
                              100,
                              (ep.UserData.PlaybackPositionTicks /
                                ep.RunTimeTicks) *
                                100
                            )
                          : 0;

                      return (
                        <button
                          key={ep.Id}
                          ref={isCurrent ? activeEpisodeRef : null}
                          type="button"
                          onClick={() => {
                            if (!isCurrent) {
                              handlePlayQueuedEpisode(ep);
                            }
                          }}
                          className={`flex w-full items-center gap-3 rounded-xl p-2 text-left transition-colors ${
                            isCurrent
                              ? "bg-white/[0.12] ring-1 ring-white/25"
                              : "bg-white/[0.03] hover:bg-white/[0.07]"
                          }`}
                        >
                          <div className="relative aspect-video w-26 flex-shrink-0 overflow-hidden rounded-lg bg-zinc-900">
                            {thumb && (
                              <img
                                src={thumb}
                                alt={ep.Name}
                                loading="lazy"
                                className="h-full w-full object-cover"
                              />
                            )}
                            {isCurrent && (
                              <div className="absolute inset-0 flex items-center justify-center bg-black/55 text-[10px] font-medium text-white">
                                播放中
                              </div>
                            )}
                            {!isCurrent && ep.UserData?.Played && epPct === 0 && (
                              <span className="absolute right-1.5 top-1.5 flex h-4 w-4 items-center justify-center rounded-full bg-black/70 text-white">
                                <Check className="h-2.5 w-2.5 stroke-[2.5]" />
                              </span>
                            )}
                            {epPct > 0 && !isCurrent && (
                              <div className="absolute inset-x-0 bottom-0 h-0.5 bg-black/60">
                                <div
                                  className="h-full bg-white"
                                  style={{ width: `${epPct}%` }}
                                />
                              </div>
                            )}
                          </div>

                          <div className="min-w-0 flex-1">
                            <div
                              className={`line-clamp-1 font-medium ${
                                isCurrent ? "text-white" : "text-zinc-200"
                              }`}
                            >
                              {ep.IndexNumber != null
                                ? `${ep.IndexNumber}. `
                                : ""}
                              {ep.Name}
                            </div>
                            <div className="mt-0.5 text-[10.5px] text-zinc-500">
                              {formatDurationTicks(ep.RunTimeTicks)}
                            </div>
                          </div>
                        </button>
                      );
                    })}
                  </div>
                )}
              </>
            )}

            {/* SUBTITLES */}
            {drawer === "subtitles" && (
              <>
                <div className="space-y-1">
                  <button
                    type="button"
                    onClick={() =>
                      void invoke("mpv_select_track", {
                        trackType: "sub",
                        trackId: null,
                      })
                    }
                    className={`flex w-full items-center justify-between rounded-lg px-3 py-2 ${
                      subTracks.every((t) => !t.selected)
                        ? "bg-white/14 text-white"
                        : "bg-white/[0.03] text-zinc-400 hover:bg-white/[0.07]"
                    }`}
                  >
                    <span>关闭</span>
                    {subTracks.every((t) => !t.selected) && (
                      <Check className="h-3.5 w-3.5" />
                    )}
                  </button>

                  {subTracks.map((t) => (
                    <button
                      key={t.id}
                      type="button"
                      onClick={() =>
                        void invoke("mpv_select_track", {
                          trackType: "sub",
                          trackId: t.id,
                        })
                      }
                      className={`flex w-full items-center justify-between rounded-lg px-3 py-2 text-left ${
                        t.selected
                          ? "bg-white/14 text-white"
                          : "bg-white/[0.03] text-zinc-300 hover:bg-white/[0.07]"
                      }`}
                    >
                      <div className="min-w-0 pr-2">
                        <div className="truncate font-medium">
                          {t.title || t.lang || `轨道 ${t.id}`}
                        </div>
                        <div className="text-[10px] text-zinc-500">
                          {(t.codec || "SUB").toUpperCase()}{" "}
                          {t.external ? "· 外挂" : ""}
                        </div>
                      </div>
                      {t.selected && (
                        <Check className="h-3.5 w-3.5 flex-shrink-0" />
                      )}
                    </button>
                  ))}
                </div>

                <div className="rounded-xl bg-white/[0.04] p-3">
                  <div className="mb-2 flex items-center justify-between">
                    <span className="text-zinc-400">时间偏移</span>
                    <span className="font-mono text-zinc-200">
                      {(mpvTelemetry?.subDelay ?? 0).toFixed(1)} s
                    </span>
                  </div>
                  <div className="grid grid-cols-3 gap-1.5">
                    <button
                      type="button"
                      onClick={() =>
                        void invoke("mpv_set_sub_delay", {
                          delaySec:
                            Math.round(
                              ((mpvTelemetry?.subDelay ?? 0) - 0.2) * 10
                            ) / 10,
                        })
                      }
                      className="rounded-md bg-white/[0.08] py-1.5 hover:bg-white/[0.15]"
                    >
                      -0.2s
                    </button>
                    <button
                      type="button"
                      onClick={() =>
                        void invoke("mpv_set_sub_delay", { delaySec: 0 })
                      }
                      className="rounded-md bg-white/[0.08] py-1.5 hover:bg-white/[0.15]"
                    >
                      重置
                    </button>
                    <button
                      type="button"
                      onClick={() =>
                        void invoke("mpv_set_sub_delay", {
                          delaySec:
                            Math.round(
                              ((mpvTelemetry?.subDelay ?? 0) + 0.2) * 10
                            ) / 10,
                        })
                      }
                      className="rounded-md bg-white/[0.08] py-1.5 hover:bg-white/[0.15]"
                    >
                      +0.2s
                    </button>
                  </div>
                </div>

                <div className="space-y-2.5 rounded-xl bg-white/[0.04] p-3">
                  <div>
                    <div className="mb-1.5 flex items-center justify-between text-zinc-400">
                      <span>HDR 字幕亮度</span>
                      <span className="font-mono text-zinc-200">
                        {settings.hdrSubtitlePeakNits} nits
                      </span>
                    </div>
                    <div className="grid grid-cols-4 gap-1">
                      {[80, 120, 150, 203].map((nits) => (
                        <button
                          key={nits}
                          type="button"
                          onClick={() =>
                            void updateSettings({ hdrSubtitlePeakNits: nits })
                          }
                          className={`rounded-md py-1 text-[11px] font-medium tabular-nums ${
                            settings.hdrSubtitlePeakNits === nits
                              ? "bg-white text-zinc-950"
                              : "bg-white/[0.07] text-zinc-300 hover:bg-white/[0.14]"
                          }`}
                        >
                          {nits}
                        </button>
                      ))}
                    </div>
                  </div>

                  <div className="flex items-center justify-between border-t border-white/[0.06] pt-2">
                    <span className="text-zinc-400">PGS 图形字幕柔化</span>
                    <DrawerSwitch
                      checked={settings.pgsHdrGrayDimming}
                      onChange={(v) =>
                        void updateSettings({ pgsHdrGrayDimming: v })
                      }
                    />
                  </div>

                  <div className="border-t border-white/[0.06] pt-2">
                    <div className="mb-1.5 flex items-center justify-between text-zinc-400">
                      <span>字幕缩放</span>
                      <span className="font-mono text-zinc-200">
                        {Math.round(settings.subtitleScale * 100)}%
                      </span>
                    </div>
                    <div className="grid grid-cols-4 gap-1">
                      {[0.8, 1.0, 1.15, 1.3].map((sc) => (
                        <button
                          key={sc}
                          type="button"
                          onClick={() =>
                            void updateSettings({ subtitleScale: sc })
                          }
                          className={`rounded-md py-1 text-[11px] font-medium tabular-nums ${
                            Math.abs(settings.subtitleScale - sc) < 0.02
                              ? "bg-white text-zinc-950"
                              : "bg-white/[0.07] text-zinc-300 hover:bg-white/[0.14]"
                          }`}
                        >
                          {Math.round(sc * 100)}%
                        </button>
                      ))}
                    </div>
                  </div>
                </div>

                <div className="border-t border-white/[0.07] pt-3">
                  <button
                    type="button"
                    disabled={subSearching}
                    onClick={() => void handleSearchOnlineSubs()}
                    className="flex w-full items-center justify-center gap-2 rounded-lg bg-white/12 py-2 font-medium text-white hover:bg-white/20"
                  >
                    {subSearching ? (
                      <Loader2 className="h-3.5 w-3.5 animate-spin" />
                    ) : (
                      <Search className="h-3.5 w-3.5" />
                    )}
                    <span>{subSearching ? "搜索中..." : "在线搜索字幕"}</span>
                  </button>

                  {onlineSubs.length > 0 && (
                    <div className="mt-2 space-y-1">
                      {onlineSubs.map((cand) => (
                        <button
                          key={`${cand.source}_${cand.id}`}
                          type="button"
                          disabled={mountingSubId === cand.id}
                          onClick={async () => {
                            setMountingSubId(cand.id);
                            try {
                              await invoke(
                                "download_and_mount_online_subtitle",
                                {
                                  serverId: activePlayback.serverId,
                                  candidate: cand,
                                }
                              );
                              showToast(`已加载：${cand.name}`);
                            } catch (err) {
                              showToast(`加载失败: ${String(err)}`);
                            } finally {
                              setMountingSubId(null);
                            }
                          }}
                          className="flex w-full items-center justify-between rounded-lg bg-white/[0.04] px-2.5 py-2 text-left hover:bg-white/[0.09]"
                        >
                          <span className="line-clamp-1 pr-2 text-zinc-300">
                            {cand.name}
                          </span>
                          {mountingSubId === cand.id ? (
                            <Loader2 className="h-3.5 w-3.5 flex-shrink-0 animate-spin text-zinc-400" />
                          ) : (
                            <Download className="h-3.5 w-3.5 flex-shrink-0 text-zinc-400" />
                          )}
                        </button>
                      ))}
                    </div>
                  )}
                </div>
              </>
            )}

            {/* AUDIO */}
            {drawer === "audio" && (
              <>
                <div className="space-y-1">
                  {audioTracks.map((t) => (
                    <button
                      key={t.id}
                      type="button"
                      onClick={() =>
                        void invoke("mpv_select_track", {
                          trackType: "audio",
                          trackId: t.id,
                        })
                      }
                      className={`flex w-full items-center justify-between rounded-lg px-3 py-2 text-left ${
                        t.selected
                          ? "bg-white/14 text-white"
                          : "bg-white/[0.03] text-zinc-300 hover:bg-white/[0.07]"
                      }`}
                    >
                      <div className="min-w-0 pr-2">
                        <div className="truncate font-medium">
                          {t.title || t.lang || `音轨 ${t.id}`}
                        </div>
                        <div className="text-[10px] text-zinc-500">
                          {(t.codec || "AUDIO").toUpperCase()}
                          {t.channels ? ` · ${t.channels}ch` : ""}
                        </div>
                      </div>
                      {t.selected && (
                        <Check className="h-3.5 w-3.5 flex-shrink-0" />
                      )}
                    </button>
                  ))}
                </div>

                <div className="space-y-3 rounded-xl bg-white/[0.04] p-3">
                  <div className="flex items-center justify-between">
                    <div>
                      <div className="font-medium text-zinc-200">
                        源码独占透传
                      </div>
                      <div className="text-[10.5px] text-zinc-500">
                        WASAPI Exclusive (TrueHD / DTS)
                      </div>
                    </div>
                    <DrawerSwitch
                      checked={settings.audioExclusivePassthrough}
                      onChange={(v) =>
                        void updateSettings({ audioExclusivePassthrough: v })
                      }
                    />
                  </div>

                  <div className="flex items-center justify-between border-t border-white/[0.06] pt-2.5">
                    <div>
                      <div className="font-medium text-zinc-200">
                        夜间人声增强
                      </div>
                      <div className="text-[10.5px] text-zinc-500">
                        平衡音量动态落差
                      </div>
                    </div>
                    <DrawerSwitch
                      disabled={settings.audioExclusivePassthrough}
                      checked={settings.audioNightMode}
                      onChange={(v) =>
                        void updateSettings({ audioNightMode: v })
                      }
                    />
                  </div>
                </div>
              </>
            )}

            {/* DANMAKU */}
            {drawer === "danmaku" && (
              <>
                <div className="flex items-center justify-between rounded-xl bg-white/[0.04] px-3 py-2.5">
                  <div className="min-w-0 pr-2">
                    <div className="font-medium text-white">弹幕显示</div>
                    <div className="truncate text-[10.5px] text-zinc-500">
                      {danmakuLoading ? "匹配中..." : danmakuTitle}
                    </div>
                  </div>
                  <DrawerSwitch
                    checked={settings.danmakuEnabled}
                    onChange={(v) => void updateSettings({ danmakuEnabled: v })}
                  />
                </div>

                <div className="space-y-3 rounded-xl bg-white/[0.04] p-3">
                  <div>
                    <div className="mb-1 flex justify-between text-zinc-400">
                      <span>不透明度</span>
                      <span className="text-zinc-200">
                        {Math.round(settings.danmakuOpacity * 100)}%
                      </span>
                    </div>
                    <input
                      type="range"
                      min={0.15}
                      max={1}
                      step={0.05}
                      value={settings.danmakuOpacity}
                      onChange={(e) =>
                        void updateSettings({
                          danmakuOpacity: Number(e.target.value),
                        })
                      }
                      className="h-1 w-full accent-white"
                    />
                  </div>

                  <div>
                    <div className="mb-1.5 text-zinc-400">显示区域</div>
                    <div className="grid grid-cols-4 gap-1 rounded-lg bg-black/35 p-0.5">
                      {[
                        { v: 0.25, l: "1/4" },
                        { v: 0.5, l: "半屏" },
                        { v: 0.75, l: "3/4" },
                        { v: 1.0, l: "全屏" },
                      ].map((a) => (
                        <button
                          key={a.v}
                          type="button"
                          onClick={() =>
                            void updateSettings({ danmakuArea: a.v })
                          }
                          className={`rounded-md py-1 text-[11px] font-medium ${
                            settings.danmakuArea === a.v
                              ? "bg-white/16 text-white"
                              : "text-zinc-500 hover:text-zinc-300"
                          }`}
                        >
                          {a.l}
                        </button>
                      ))}
                    </div>
                  </div>

                  <div className="grid grid-cols-2 gap-3">
                    <div>
                      <div className="mb-1 flex justify-between text-zinc-400">
                        <span>字号</span>
                        <span className="text-zinc-200">
                          {settings.danmakuFontSize}
                        </span>
                      </div>
                      <input
                        type="range"
                        min={16}
                        max={36}
                        step={1}
                        value={settings.danmakuFontSize}
                        onChange={(e) =>
                          void updateSettings({
                            danmakuFontSize: Number(e.target.value),
                          })
                        }
                        className="h-1 w-full accent-white"
                      />
                    </div>
                    <div>
                      <div className="mb-1 flex justify-between text-zinc-400">
                        <span>速度</span>
                        <span className="text-zinc-200">
                          {settings.danmakuSpeed.toFixed(1)}×
                        </span>
                      </div>
                      <input
                        type="range"
                        min={0.6}
                        max={1.8}
                        step={0.1}
                        value={settings.danmakuSpeed}
                        onChange={(e) =>
                          void updateSettings({
                            danmakuSpeed: Number(e.target.value),
                          })
                        }
                        className="h-1 w-full accent-white"
                      />
                    </div>
                  </div>

                  <div className="flex items-center justify-between pt-1">
                    <span className="text-zinc-400">
                      偏移 ({settings.danmakuOffsetSec >= 0 ? "+" : ""}
                      {settings.danmakuOffsetSec.toFixed(1)}s)
                    </span>
                    <div className="flex gap-1">
                      <button
                        type="button"
                        onClick={() =>
                          void updateSettings({
                            danmakuOffsetSec:
                              Math.round(
                                (settings.danmakuOffsetSec - 0.5) * 10
                              ) / 10,
                          })
                        }
                        className="rounded bg-white/[0.08] px-2 py-0.5 hover:bg-white/[0.16]"
                      >
                        -0.5s
                      </button>
                      <button
                        type="button"
                        onClick={() =>
                          void updateSettings({ danmakuOffsetSec: 0 })
                        }
                        className="rounded bg-white/[0.08] px-2 py-0.5 hover:bg-white/[0.16]"
                      >
                        0
                      </button>
                      <button
                        type="button"
                        onClick={() =>
                          void updateSettings({
                            danmakuOffsetSec:
                              Math.round(
                                (settings.danmakuOffsetSec + 0.5) * 10
                              ) / 10,
                          })
                        }
                        className="rounded bg-white/[0.08] px-2 py-0.5 hover:bg-white/[0.16]"
                      >
                        +0.5s
                      </button>
                    </div>
                  </div>
                </div>

                <div className="border-t border-white/[0.07] pt-3">
                  <div className="flex gap-1.5">
                    <input
                      type="text"
                      value={dmSearchInput}
                      onChange={(e) => setDmSearchInput(e.target.value)}
                      placeholder="搜索弹幕剧集..."
                      className="flex-1 rounded-lg border border-white/10 bg-black/40 px-2.5 py-1.5 text-white outline-none"
                    />
                    <button
                      type="button"
                      disabled={dmSearching}
                      onClick={async () => {
                        setDmSearching(true);
                        try {
                          const list = await invoke<DanmakuEpisodeCandidate[]>(
                            "search_danmaku_episodes",
                            { keyword: dmSearchInput }
                          );
                          setDmSearchResults(list);
                        } finally {
                          setDmSearching(false);
                        }
                      }}
                      className="rounded-lg bg-white/14 px-3 py-1.5 font-medium text-white hover:bg-white/22"
                    >
                      {dmSearching ? "..." : "搜索"}
                    </button>
                  </div>

                  <div className="mt-2 max-h-44 space-y-1 overflow-y-auto pr-1">
                    {(dmSearchResults.length > 0
                      ? dmSearchResults
                      : danmakuCandidates
                    )
                      .slice(0, 40)
                      .map((ep) => (
                        <button
                          key={ep.episodeId}
                          type="button"
                          onClick={() =>
                            void loadDanmakuByEpisode(
                              ep.episodeId,
                              `${ep.animeTitle} · ${ep.episodeTitle}`
                            )
                          }
                          className="w-full truncate rounded-lg bg-white/[0.03] px-2.5 py-1.5 text-left text-[11px] text-zinc-400 hover:bg-white/[0.1] hover:text-white"
                        >
                          {ep.animeTitle} · {ep.episodeTitle}
                        </button>
                      ))}
                  </div>
                </div>
              </>
            )}

            {/* SOURCE & SPEED */}
            {drawer === "source" && (
              <>
                <div>
                  <div className="mb-2 text-[11px] text-zinc-400">倍速</div>
                  <div className="grid grid-cols-3 gap-1.5">
                    {[0.75, 1.0, 1.25, 1.5, 2.0, 3.0].map((s) => (
                      <button
                        key={s}
                        type="button"
                        onClick={() => void invoke("mpv_set_speed", { speed: s })}
                        className={`rounded-lg py-2 font-medium tabular-nums ${
                          Math.abs(speed - s) < 0.03
                            ? "bg-white text-zinc-950"
                            : "bg-white/[0.05] text-zinc-300 hover:bg-white/[0.12]"
                        }`}
                      >
                        {s}×
                      </button>
                    ))}
                  </div>
                </div>

                {session.mediaSources.length > 0 && (
                  <div className="border-t border-white/[0.07] pt-3">
                    <div className="mb-2 flex items-center gap-1.5 text-[11px] text-zinc-400">
                      <Layers className="h-3.5 w-3.5" />
                      版本
                    </div>
                    <div className="space-y-1.5">
                      {session.mediaSources.map((ms, i) => {
                        const isCurr = ms.Id === session.mediaSourceId;
                        return (
                          <button
                            key={ms.Id}
                            type="button"
                            onClick={() => {
                              if (!isCurr) {
                                void playMedia(item, {
                                  mediaSourceId: ms.Id,
                                  overrideStartSec: timePos,
                                  episodeQueue: activePlayback.episodeQueue,
                                  seasons: activePlayback.seasons,
                                });
                              }
                            }}
                            className={`w-full rounded-xl p-2.5 text-left ${
                              isCurr
                                ? "bg-white/14 text-white"
                                : "bg-white/[0.04] text-zinc-300 hover:bg-white/[0.09]"
                            }`}
                          >
                            <div className="flex items-center justify-between font-medium">
                              <span className="truncate">
                                {ms.Name || `版本 ${i + 1}`}
                              </span>
                              {isCurr && <Check className="h-3.5 w-3.5" />}
                            </div>
                            <div className="mt-1 text-[10.5px] text-zinc-500">
                              {extractMediaBadges(ms).join(" · ")}
                            </div>
                          </button>
                        );
                      })}
                    </div>
                  </div>
                )}
              </>
            )}
          </div>
        </div>
      )}
    </div>
  );
};

const StatsLine: React.FC<{ label: string; value: string }> = ({
  label,
  value,
}) => (
  <div className="flex justify-between gap-3">
    <span className="flex-shrink-0 text-zinc-500">{label}</span>
    <span className="truncate text-right text-zinc-200">{value}</span>
  </div>
);

const DrawerSwitch: React.FC<{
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
    className={`relative inline-flex h-4.5 w-8 items-center rounded-full transition-colors disabled:opacity-35 ${
      checked ? "bg-white" : "bg-white/15"
    }`}
  >
    <span
      className={`inline-block h-3 w-3 transform rounded-full transition-transform ${
        checked ? "translate-x-4 bg-zinc-950" : "translate-x-1 bg-zinc-300"
      }`}
    />
  </button>
);
