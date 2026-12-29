import React, { useEffect, useMemo, useRef, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { Loader2 } from "lucide-react";
import {
  type EmbyChapterInfo,
  type TrickplayMeta,
  formatClock,
} from "../../types/emby";
import { embyimgUrl } from "../../utils/platform";

interface CustomTimelineScrubberProps {
  mediaKey: string;
  timePos: number;
  duration: number;
  bufferedDurationSec: number;
  videoWidth?: number;
  videoHeight?: number;
  chapters: EmbyChapterInfo[];
  introRange: { start: number; end: number } | null;
  trickplay?: TrickplayMeta | null;
  onSeekCommit: (targetSec: number) => void;
}

function findBifFrameIndex(timestamps: number[], targetSec: number): number {
  if (timestamps.length === 0) return 0;
  let lo = 0;
  let hi = timestamps.length - 1;
  let ans = 0;
  while (lo <= hi) {
    const mid = (lo + hi) >> 1;
    if (timestamps[mid] <= targetSec) {
      ans = mid;
      lo = mid + 1;
    } else {
      hi = mid - 1;
    }
  }
  return ans;
}

export const CustomTimelineScrubber: React.FC<CustomTimelineScrubberProps> = ({
  mediaKey,
  timePos,
  duration,
  bufferedDurationSec,
  videoWidth,
  videoHeight,
  chapters,
  introRange,
  trickplay,
  onSeekCommit,
}) => {
  const trackRef = useRef<HTMLDivElement | null>(null);
  const isDraggingRef = useRef<boolean>(false);
  const [draggingSec, setDraggingSec] = useState<number | null>(null);
  const [hoverInfo, setHoverInfo] = useState<{
    ratio: number;
    sec: number;
  } | null>(null);
  const [optimisticSeek, setOptimisticSeek] = useState<{
    sec: number;
    expiresAt: number;
  } | null>(null);

  // Real-time client-side libmpv keyframe thumbnail preview state
  const [liveThumbUrl, setLiveThumbUrl] = useState<string | null>(null);
  const [liveThumbBusy, setLiveThumbBusy] = useState<boolean>(false);
  const thumbCacheRef = useRef<Map<number, string>>(new Map());
  const wantedJobRef = useRef<{
    sec: number;
    bucketSec: number;
    step: number;
    mediaKey: string;
  } | null>(null);
  const workerRunningRef = useRef<boolean>(false);
  const debounceTimerRef = useRef<number | null>(null);
  const mediaKeyRef = useRef<string>(mediaKey);

  const [showTotalDuration, setShowTotalDuration] = useState<boolean>(() => {
    try {
      return localStorage.getItem("lumina_time_mode") === "total";
    } catch {
      return false;
    }
  });

  const safeDuration = Number.isFinite(duration) && duration > 0 ? duration : 0;

  const hasServerTrickplay =
    trickplay != null &&
    ((trickplay.kind === "bif" && trickplay.frameCount > 0) ||
      (trickplay.kind === "tileGrid" &&
        trickplay.thumbnailCount > 0 &&
        trickplay.intervalMs > 0));

  const bucketStepSec = useMemo(() => {
    if (safeDuration <= 0) return 3;
    return Math.max(2, Math.min(8, Math.round(safeDuration / 360)));
  }, [safeDuration]);

  // Reset thumbnail URL cache when switching episodes / movies / media sources
  useEffect(() => {
    mediaKeyRef.current = mediaKey;
    thumbCacheRef.current.clear();
    wantedJobRef.current = null;
    setLiveThumbUrl(null);
    setLiveThumbBusy(false);
  }, [mediaKey]);

  // Single-flight latest-wins live keyframe thumbnail requester
  useEffect(() => {
    if (hasServerTrickplay || !hoverInfo || safeDuration <= 0) {
      wantedJobRef.current = null;
      if (debounceTimerRef.current != null) {
        window.clearTimeout(debounceTimerRef.current);
        debounceTimerRef.current = null;
      }
      return;
    }

    const bucketSec =
      Math.floor(hoverInfo.sec / bucketStepSec) * bucketStepSec;
    const cachedUrl = thumbCacheRef.current.get(bucketSec);
    if (cachedUrl) {
      wantedJobRef.current = null;
      setLiveThumbUrl(cachedUrl);
      setLiveThumbBusy(false);
      return;
    }

    wantedJobRef.current = {
      sec: hoverInfo.sec,
      bucketSec,
      step: bucketStepSec,
      mediaKey,
    };
    setLiveThumbBusy(true);

    const drainLoop = async () => {
      if (workerRunningRef.current) return;
      workerRunningRef.current = true;
      try {
        while (wantedJobRef.current != null) {
          const job = wantedJobRef.current;
          wantedJobRef.current = null;

          const hit = thumbCacheRef.current.get(job.bucketSec);
          if (hit) {
            if (mediaKeyRef.current === job.mediaKey) {
              setLiveThumbUrl(hit);
            }
            continue;
          }

          try {
            const key = await invoke<string | null>(
              "generate_timeline_thumbnail",
              {
                targetSec: job.sec,
                bucketStepSec: job.step,
              }
            );
            if (key && mediaKeyRef.current === job.mediaKey) {
              const url = embyimgUrl(
                `__live_thumb/${encodeURIComponent(key)}`
              );
              thumbCacheRef.current.set(job.bucketSec, url);
              setLiveThumbUrl(url);
            }
          } catch {
            // ignore transient decode cancellation
          }
        }
      } finally {
        workerRunningRef.current = false;
        setLiveThumbBusy(false);
      }
    };

    if (debounceTimerRef.current != null) {
      window.clearTimeout(debounceTimerRef.current);
    }
    debounceTimerRef.current = window.setTimeout(() => {
      debounceTimerRef.current = null;
      void drainLoop();
    }, 32);

    return () => {
      if (debounceTimerRef.current != null) {
        window.clearTimeout(debounceTimerRef.current);
        debounceTimerRef.current = null;
      }
    };
  }, [hoverInfo, safeDuration, bucketStepSec, hasServerTrickplay, mediaKey]);

  useEffect(() => {
    if (!optimisticSeek) return;
    if (
      Math.abs(timePos - optimisticSeek.sec) < 2.5 ||
      performance.now() >= optimisticSeek.expiresAt
    ) {
      setOptimisticSeek(null);
    }
  }, [timePos, optimisticSeek]);

  const displayTime = useMemo(() => {
    if (draggingSec != null) return draggingSec;
    if (optimisticSeek && performance.now() < optimisticSeek.expiresAt) {
      return optimisticSeek.sec;
    }
    return Math.max(0, timePos);
  }, [draggingSec, optimisticSeek, timePos]);

  const progressPct =
    safeDuration > 0
      ? Math.min(100, Math.max(0, (displayTime / safeDuration) * 100))
      : 0;

  const bufferedPct =
    safeDuration > 0
      ? Math.min(
          100,
          Math.max(
            progressPct,
            ((Math.max(0, timePos) + Math.max(0, bufferedDurationSec)) /
              safeDuration) *
              100
          )
        )
      : 0;

  const normalizedChapters = useMemo(() => {
    if (safeDuration <= 0 || !chapters || chapters.length === 0) return [];
    return chapters
      .map((ch) => ({
        sec: Math.max(0, ch.StartPositionTicks / 10_000_000),
        name: ch.Name?.trim() || "",
      }))
      .filter((c) => c.sec >= 0 && c.sec < safeDuration)
      .sort((a, b) => a.sec - b.sec);
  }, [chapters, safeDuration]);

  const hoverChapterName = useMemo(() => {
    if (!hoverInfo || normalizedChapters.length === 0) return "";
    let matched = "";
    for (const ch of normalizedChapters) {
      if (hoverInfo.sec >= ch.sec) {
        matched = ch.name;
      } else {
        break;
      }
    }
    return matched;
  }, [hoverInfo, normalizedChapters]);

  const previewDimensions = useMemo(() => {
    const w = 176;
    if (videoWidth && videoWidth > 0 && videoHeight && videoHeight > 0) {
      const h = Math.round((w * videoHeight) / videoWidth);
      return { w, h: Math.min(116, Math.max(74, h)) };
    }
    return { w, h: 99 };
  }, [videoWidth, videoHeight]);

  const hoverPreviewNode = useMemo(() => {
    if (!hoverInfo || safeDuration <= 0) return null;

    // 1. Server-provided .bif Trickplay
    if (trickplay?.kind === "bif" && trickplay.frameCount > 0) {
      const idx = findBifFrameIndex(trickplay.timestampsSec, hoverInfo.sec);
      const url = embyimgUrl(
        `__bif/${encodeURIComponent(trickplay.cacheKey)}/${idx}`
      );
      return (
        <div
          style={{
            width: `${previewDimensions.w}px`,
            height: `${previewDimensions.h}px`,
          }}
          className="mb-1.5 overflow-hidden rounded-lg bg-black"
        >
          <img
            src={url}
            alt=""
            className="h-full w-full object-cover"
            draggable={false}
          />
        </div>
      );
    }

    // 2. Server-provided Jellyfin TileGrid Trickplay
    if (
      trickplay?.kind === "tileGrid" &&
      trickplay.thumbnailCount > 0 &&
      trickplay.intervalMs > 0
    ) {
      const intervalSec = trickplay.intervalMs / 1000;
      const globalIdx = Math.min(
        trickplay.thumbnailCount - 1,
        Math.max(0, Math.floor(hoverInfo.sec / intervalSec))
      );
      const perTile = Math.max(1, trickplay.tileWidth * trickplay.tileHeight);
      const tileIdx = Math.floor(globalIdx / perTile);
      const inTileIdx = globalIdx % perTile;
      const col = inTileIdx % trickplay.tileWidth;
      const row = Math.floor(inTileIdx / trickplay.tileWidth);

      const dispW = previewDimensions.w;
      const dispH = Math.max(
        74,
        Math.round((dispW * trickplay.height) / Math.max(1, trickplay.width))
      );
      const tileUrl = embyimgUrl(
        `__jftile/${encodeURIComponent(
          trickplay.serverId
        )}/${encodeURIComponent(trickplay.itemId)}/${encodeURIComponent(
          trickplay.mediaSourceId
        )}/${trickplay.width}/${tileIdx}`
      );

      return (
        <div
          style={{
            width: `${dispW}px`,
            height: `${dispH}px`,
            backgroundImage: `url("${tileUrl}")`,
            backgroundRepeat: "no-repeat",
            backgroundSize: `${dispW * trickplay.tileWidth}px ${
              dispH * trickplay.tileHeight
            }px`,
            backgroundPosition: `-${col * dispW}px -${row * dispH}px`,
          }}
          className="mb-1.5 overflow-hidden rounded-lg bg-black"
        />
      );
    }

    // 3. Universal Real-Time libmpv Keyframe Preview (works on all 302 streams, WebDAV & local files!)
    return (
      <div
        style={{
          width: `${previewDimensions.w}px`,
          height: `${previewDimensions.h}px`,
        }}
        className="relative mb-1.5 overflow-hidden rounded-lg bg-zinc-900/95 ring-1 ring-white/[0.06]"
      >
        {liveThumbUrl ? (
          <img
            src={liveThumbUrl}
            alt=""
            className="h-full w-full object-cover"
            draggable={false}
          />
        ) : (
          <div className="flex h-full w-full items-center justify-center">
            <Loader2 className="h-4 w-4 animate-spin text-zinc-500" />
          </div>
        )}
        {liveThumbUrl && liveThumbBusy && (
          <div className="absolute right-1.5 top-1.5 rounded-full bg-black/55 p-0.5 backdrop-blur-sm">
            <Loader2 className="h-2.5 w-2.5 animate-spin text-white/80" />
          </div>
        )}
      </div>
    );
  }, [
    hoverInfo,
    safeDuration,
    trickplay,
    liveThumbUrl,
    liveThumbBusy,
    previewDimensions,
  ]);

  const calcRatioAndSec = (clientX: number) => {
    const el = trackRef.current;
    if (!el || safeDuration <= 0) return { ratio: 0, sec: 0 };
    const rect = el.getBoundingClientRect();
    if (rect.width <= 0) return { ratio: 0, sec: 0 };
    const ratio = Math.min(1, Math.max(0, (clientX - rect.left) / rect.width));
    return { ratio, sec: ratio * safeDuration };
  };

  const handlePointerDown = (e: React.PointerEvent<HTMLDivElement>) => {
    if (e.button !== 0 || safeDuration <= 0) return;
    e.stopPropagation();
    isDraggingRef.current = true;
    e.currentTarget.setPointerCapture(e.pointerId);
    const { ratio, sec } = calcRatioAndSec(e.clientX);
    setDraggingSec(sec);
    setHoverInfo({ ratio, sec });
  };

  const handlePointerMove = (e: React.PointerEvent<HTMLDivElement>) => {
    if (safeDuration <= 0) return;
    const { ratio, sec } = calcRatioAndSec(e.clientX);
    setHoverInfo({ ratio, sec });
    if (isDraggingRef.current) {
      setDraggingSec(sec);
    }
  };

  const finishPointerDrag = (e: React.PointerEvent<HTMLDivElement>) => {
    if (!isDraggingRef.current && draggingSec == null) return;
    e.stopPropagation();
    isDraggingRef.current = false;
    const rect = trackRef.current?.getBoundingClientRect();
    const insideTrack =
      rect != null &&
      e.clientX >= rect.left &&
      e.clientX <= rect.right &&
      e.clientY >= rect.top &&
      e.clientY <= rect.bottom;
    if (e.currentTarget.hasPointerCapture(e.pointerId)) {
      e.currentTarget.releasePointerCapture(e.pointerId);
    }
    const { sec } = calcRatioAndSec(e.clientX);
    setDraggingSec(null);
    if (!insideTrack || e.type === "pointercancel") {
      setHoverInfo(null);
    }
    setOptimisticSeek({
      sec,
      expiresAt: performance.now() + 1200,
    });
    onSeekCommit(sec);
  };

  const toggleRightTimeMode = () => {
    const next = !showTotalDuration;
    setShowTotalDuration(next);
    try {
      localStorage.setItem("lumina_time_mode", next ? "total" : "remaining");
    } catch {
      // ignore
    }
  };

  const rightTimeLabel =
    safeDuration <= 0
      ? "--:--"
      : showTotalDuration
      ? formatClock(safeDuration)
      : `-${formatClock(Math.max(0, safeDuration - displayTime))}`;

  const clampPct = Math.min(90, Math.max(10, (hoverInfo?.ratio ?? 0) * 100));

  return (
    <div className="mb-2.5 flex items-center gap-3.5 text-xs font-medium tabular-nums text-zinc-400">
      <span className="min-w-[4.4rem] flex-shrink-0 whitespace-nowrap text-right text-zinc-200">
        {formatClock(displayTime)}
      </span>

      <div
        ref={trackRef}
        onPointerEnter={(e) => {
          if (safeDuration <= 0) return;
          const { ratio, sec } = calcRatioAndSec(e.clientX);
          setHoverInfo({ ratio, sec });
        }}
        onPointerDown={handlePointerDown}
        onPointerMove={handlePointerMove}
        onPointerUp={finishPointerDrag}
        onPointerCancel={finishPointerDrag}
        onPointerLeave={() => {
          if (!isDraggingRef.current) {
            setHoverInfo(null);
          }
        }}
        className="group relative flex h-7 flex-1 cursor-pointer touch-none items-center select-none"
      >
        {hoverInfo && safeDuration > 0 && (
          <div
            style={{
              left: `${clampPct}%`,
            }}
            className="pointer-events-none absolute bottom-8 z-30 -translate-x-1/2 rounded-xl border border-white/14 bg-zinc-950/92 p-1.5 text-[11px] font-medium text-white shadow-[0_16px_40px_rgba(0,0,0,0.85)] backdrop-blur-md"
          >
            {hoverPreviewNode}
            <div className="flex items-center justify-center gap-1.5 px-1 text-center">
              {hoverChapterName && (
                <span className="max-w-[108px] truncate text-zinc-300">
                  {hoverChapterName} ·
                </span>
              )}
              <span className="tabular-nums font-semibold text-white">
                {formatClock(hoverInfo.sec)}
              </span>
            </div>
          </div>
        )}

        <div
          className={`relative w-full overflow-hidden rounded-full bg-white/18 transition-all duration-150 ${
            draggingSec != null ? "h-2" : "h-1.25 group-hover:h-2"
          }`}
        >
          {/* Buffered Ahead Bar */}
          <div
            style={{ width: `${bufferedPct}%` }}
            className="absolute inset-y-0 left-0 rounded-full bg-white/25 transition-[width] duration-200"
          />

          {/* Subtle Intro Segment */}
          {introRange && safeDuration > 0 && (
            <div
              style={{
                left: `${(introRange.start / safeDuration) * 100}%`,
                width: `${Math.max(
                  0.4,
                  ((introRange.end - introRange.start) / safeDuration) * 100
                )}%`,
              }}
              className="absolute inset-y-0 bg-white/35"
            />
          )}

          {/* Hover Ghost Position Indicator */}
          {hoverInfo && (
            <div
              style={{ width: `${hoverInfo.ratio * 100}%` }}
              className="pointer-events-none absolute inset-y-0 left-0 bg-white/20"
            />
          )}

          {/* Clean Apple TV / Infuse Pure White Progress Fill */}
          <div
            style={{ width: `${progressPct}%` }}
            className="absolute inset-y-0 left-0 rounded-full bg-white/95"
          />

          {/* Chapter Division Marks */}
          {normalizedChapters.slice(1).map((ch, i) => (
            <div
              key={`${ch.sec}_${i}`}
              style={{ left: `${(ch.sec / safeDuration) * 100}%` }}
              className="pointer-events-none absolute inset-y-0 w-[2px] -translate-x-1/2 bg-black/60"
            />
          ))}
        </div>

        {/* Minimalist Thumb */}
        {safeDuration > 0 && (
          <div
            style={{ left: `${progressPct}%` }}
            className={`pointer-events-none absolute top-1/2 h-3.25 w-3.25 -translate-x-1/2 -translate-y-1/2 rounded-full bg-white shadow-md transition-transform duration-150 ${
              draggingSec != null
                ? "scale-115"
                : "scale-0 group-hover:scale-100"
            }`}
          />
        )}
      </div>

      <button
        type="button"
        onClick={(e) => {
          e.stopPropagation();
          e.currentTarget.blur();
          toggleRightTimeMode();
        }}
        title="切换剩余时长 / 总时长"
        className="min-w-[4.75rem] flex-shrink-0 whitespace-nowrap text-left text-zinc-300 transition-colors hover:text-white"
      >
        {rightTimeLabel}
      </button>
    </div>
  );
};
