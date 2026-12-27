import React, { useEffect, useMemo, useRef, useState } from "react";
import { type EmbyChapterInfo, formatClock } from "../../types/emby";

interface CustomTimelineScrubberProps {
  timePos: number;
  duration: number;
  bufferedDurationSec: number;
  chapters: EmbyChapterInfo[];
  introRange: { start: number; end: number } | null;
  onSeekCommit: (targetSec: number) => void;
}

export const CustomTimelineScrubber: React.FC<CustomTimelineScrubberProps> = ({
  timePos,
  duration,
  bufferedDurationSec,
  chapters,
  introRange,
  onSeekCommit,
}) => {
  const trackRef = useRef<HTMLDivElement | null>(null);
  const [draggingSec, setDraggingSec] = useState<number | null>(null);
  const [hoverInfo, setHoverInfo] = useState<{
    ratio: number;
    sec: number;
  } | null>(null);
  const [optimisticSeek, setOptimisticSeek] = useState<{
    sec: number;
    expiresAt: number;
  } | null>(null);

  const [showTotalDuration, setShowTotalDuration] = useState<boolean>(() => {
    try {
      return localStorage.getItem("lumina_time_mode") === "total";
    } catch {
      return false;
    }
  });

  const safeDuration = Number.isFinite(duration) && duration > 0 ? duration : 0;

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
    e.currentTarget.setPointerCapture(e.pointerId);
    const { ratio, sec } = calcRatioAndSec(e.clientX);
    setDraggingSec(sec);
    setHoverInfo({ ratio, sec });
  };

  const handlePointerMove = (e: React.PointerEvent<HTMLDivElement>) => {
    if (safeDuration <= 0) return;
    const { ratio, sec } = calcRatioAndSec(e.clientX);
    setHoverInfo({ ratio, sec });
    if (draggingSec != null) {
      setDraggingSec(sec);
    }
  };

  const finishPointerDrag = (e: React.PointerEvent<HTMLDivElement>) => {
    if (draggingSec == null) return;
    e.stopPropagation();
    if (e.currentTarget.hasPointerCapture(e.pointerId)) {
      e.currentTarget.releasePointerCapture(e.pointerId);
    }
    const { sec } = calcRatioAndSec(e.clientX);
    setDraggingSec(null);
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

  return (
    <div className="mb-2.5 flex items-center gap-3.5 text-xs font-medium tabular-nums text-zinc-400">
      <span className="min-w-[4.4rem] flex-shrink-0 whitespace-nowrap text-right text-zinc-200">
        {formatClock(displayTime)}
      </span>

      <div
        ref={trackRef}
        onPointerDown={handlePointerDown}
        onPointerMove={handlePointerMove}
        onPointerUp={finishPointerDrag}
        onPointerCancel={finishPointerDrag}
        onPointerLeave={() => {
          if (draggingSec == null) setHoverInfo(null);
        }}
        className="group relative flex h-6 flex-1 cursor-pointer touch-none items-center select-none"
      >
        {hoverInfo && safeDuration > 0 && (
          <div
            style={{
              left: `${Math.min(94, Math.max(6, hoverInfo.ratio * 100))}%`,
            }}
            className="pointer-events-none absolute -top-8 -translate-x-1/2 whitespace-nowrap rounded-lg border border-white/12 bg-zinc-950/90 px-2.5 py-1 text-[11px] font-medium text-white shadow-xl backdrop-blur-md"
          >
            {hoverChapterName ? `${hoverChapterName} · ` : ""}
            {formatClock(hoverInfo.sec)}
          </div>
        )}

        <div
          className={`relative w-full overflow-hidden rounded-full bg-white/18 transition-all duration-150 ${
            draggingSec != null ? "h-2" : "h-1 group-hover:h-2"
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
            className={`pointer-events-none absolute top-1/2 h-3 w-3 -translate-x-1/2 -translate-y-1/2 rounded-full bg-white shadow-md transition-transform duration-150 ${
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
