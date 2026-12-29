import React, { useEffect, useRef } from "react";
import type { DanmakuComment, PlayerSettings } from "../../types/emby";

interface DanmakuCanvasProps {
  comments: DanmakuComment[];
  timePos: number;
  paused: boolean;
  playbackSpeed: number;
  settings: PlayerSettings;
}

interface ActiveBullet {
  key: string;
  text: string;
  color: string;
  mode: number;
  track: number;
  x: number;
  width: number;
  velocityPxPerSec: number;
  expireAt: number;
}

export const DanmakuCanvas: React.FC<DanmakuCanvasProps> = ({
  comments,
  timePos,
  paused,
  playbackSpeed,
  settings,
}) => {
  const canvasRef = useRef<HTMLCanvasElement | null>(null);

  // Synced timeline anchor for 120/144Hz sub-frame interpolation
  const anchorRef = useRef({
    mediaTime: timePos,
    perfNow: performance.now(),
    cursorIdx: 0,
  });
  const bulletsRef = useRef<ActiveBullet[]>([]);
  const prevOffsetRef = useRef<number>(settings.danmakuOffsetSec);
  const stateRef = useRef({
    comments,
    paused,
    playbackSpeed,
    settings,
  });
  stateRef.current = { comments, paused, playbackSpeed, settings };

  // Reset bullets when comment pool reloads
  useEffect(() => {
    bulletsRef.current = [];
    anchorRef.current.cursorIdx = findCommentIndex(
      comments,
      timePos - settings.danmakuOffsetSec
    );
  }, [comments]);

  // Update timeline anchor smoothly; reset cursor on user seek (>1.35s jump) or offset shift
  useEffect(() => {
    const prev = anchorRef.current;
    const now = performance.now();
    const offsetChanged = prevOffsetRef.current !== settings.danmakuOffsetSec;
    prevOffsetRef.current = settings.danmakuOffsetSec;

    const expected =
      prev.mediaTime +
      (paused ? 0 : ((now - prev.perfNow) / 1000) * playbackSpeed);

    if (Math.abs(timePos - expected) > 1.35) {
      // User seeked
      bulletsRef.current = [];
      anchorRef.current = {
        mediaTime: timePos,
        perfNow: now,
        cursorIdx: findCommentIndex(
          comments,
          timePos - settings.danmakuOffsetSec
        ),
      };
    } else {
      anchorRef.current.mediaTime = timePos;
      anchorRef.current.perfNow = now;
      if (offsetChanged) {
        anchorRef.current.cursorIdx = findCommentIndex(
          comments,
          timePos - settings.danmakuOffsetSec
        );
      }
    }
  }, [timePos, paused, playbackSpeed, comments, settings.danmakuOffsetSec]);

  const isActive = settings.danmakuEnabled && comments.length > 0;

  useEffect(() => {
    const canvas = canvasRef.current;
    if (!canvas) return;
    const ctx = canvas.getContext("2d");
    if (!ctx) return;

    const resize = () => {
      const dpr = window.devicePixelRatio || 1;
      const w = canvas.clientWidth;
      const h = canvas.clientHeight;
      canvas.width = Math.max(1, Math.floor(w * dpr));
      canvas.height = Math.max(1, Math.floor(h * dpr));
      ctx.setTransform(dpr, 0, 0, dpr, 0, 0);
      ctx.clearRect(0, 0, w, h);
    };
    resize();

    if (!isActive) {
      bulletsRef.current = [];
      return;
    }

    const ro = new ResizeObserver(() => resize());
    ro.observe(canvas);
    window.addEventListener("resize", resize);

    let rafId = 0;
    let lastFrameTs = performance.now();

    const renderFrame = (now: number) => {
      const dt = Math.min(0.1, Math.max(0, (now - lastFrameTs) / 1000));
      lastFrameTs = now;

      const {
        comments: pool,
        paused: isPaused,
        playbackSpeed: spd,
        settings: cfg,
      } = stateRef.current;

      const w = canvas.clientWidth;
      const h = canvas.clientHeight;
      ctx.clearRect(0, 0, w, h);

      if (!cfg.danmakuEnabled || pool.length === 0 || w < 40 || h < 40) {
        rafId = requestAnimationFrame(renderFrame);
        return;
      }

      const currentMediaSec =
        anchorRef.current.mediaTime +
        (isPaused
          ? 0
          : ((now - anchorRef.current.perfNow) / 1000) * spd) -
        cfg.danmakuOffsetSec;

      const fontSize = cfg.danmakuFontSize || 23;
      const lineHeight = Math.round(fontSize * 1.42);
      const maxTracks = Math.max(
        2,
        Math.floor((h * Math.min(1, Math.max(0.2, cfg.danmakuArea))) / lineHeight)
      );

      ctx.font = `600 ${fontSize}px "PingFang SC", "Microsoft YaHei UI", system-ui, sans-serif`;
      ctx.textBaseline = "top";
      ctx.globalAlpha = Math.min(1, Math.max(0.1, cfg.danmakuOpacity));
      ctx.lineJoin = "round";
      ctx.lineWidth = 2.6;
      ctx.strokeStyle = "rgba(0, 0, 0, 0.88)";

      // Spawn due comments
      let idx = anchorRef.current.cursorIdx;
      while (idx < pool.length && pool[idx].timeSec <= currentMediaSec) {
        const c = pool[idx];
        if (currentMediaSec - c.timeSec <= 1.2) {
          const textWidth = ctx.measureText(c.text).width;
          const track = allocateTrack(
            bulletsRef.current,
            c.mode,
            maxTracks,
            w,
            textWidth,
            now
          );
          if (track >= 0) {
            const durationSec = (7.8 / Math.max(0.5, cfg.danmakuSpeed)) * (w / 1280 + 0.35);
            const velocity =
              c.mode === 4 || c.mode === 5
                ? 0
                : (w + textWidth + 30) / Math.max(3.5, durationSec);
            bulletsRef.current.push({
              key: `${idx}_${now}`,
              text: c.text,
              color: c.colorHex || "#FFFFFF",
              mode: c.mode,
              track,
              x: c.mode === 4 || c.mode === 5 ? (w - textWidth) / 2 : w + 8,
              width: textWidth,
              velocityPxPerSec: velocity,
              expireAt: now + 4200,
            });
          }
        }
        idx++;
      }
      anchorRef.current.cursorIdx = idx;

      // Advance & draw active bullets
      const kept: ActiveBullet[] = [];
      for (const b of bulletsRef.current) {
        if (b.mode === 4 || b.mode === 5) {
          if (isPaused) {
            b.expireAt += dt * 1000;
          }
          if (now >= b.expireAt) continue;
          const y =
            b.mode === 5
              ? 16 + b.track * lineHeight
              : h - 72 - (b.track + 1) * lineHeight;
          ctx.strokeText(b.text, b.x, y);
          ctx.fillStyle = b.color;
          ctx.fillText(b.text, b.x, y);
          kept.push(b);
        } else {
          if (!isPaused) {
            b.x -= b.velocityPxPerSec * dt * spd;
          }
          if (b.x + b.width < -20) continue;
          const y = 16 + b.track * lineHeight;
          ctx.strokeText(b.text, b.x, y);
          ctx.fillStyle = b.color;
          ctx.fillText(b.text, b.x, y);
          kept.push(b);
        }
      }
      bulletsRef.current = kept;

      rafId = requestAnimationFrame(renderFrame);
    };

    rafId = requestAnimationFrame(renderFrame);
    return () => {
      cancelAnimationFrame(rafId);
      ro.disconnect();
      window.removeEventListener("resize", resize);
    };
  }, [isActive]);

  return (
    <canvas
      ref={canvasRef}
      className="pointer-events-none absolute inset-0 z-10 h-full w-full"
    />
  );
};

function findCommentIndex(pool: DanmakuComment[], targetSec: number): number {
  let lo = 0;
  let hi = pool.length;
  while (lo < hi) {
    const mid = (lo + hi) >>> 1;
    if (pool[mid].timeSec < targetSec) lo = mid + 1;
    else hi = mid;
  }
  return lo;
}

function allocateTrack(
  active: ActiveBullet[],
  mode: number,
  maxTracks: number,
  viewportW: number,
  _newWidth: number,
  now: number
): number {
  for (let t = 0; t < maxTracks; t++) {
    let blocked = false;
    for (const b of active) {
      if (b.track !== t) continue;
      if (mode === 4 || mode === 5) {
        if (b.mode === mode && b.expireAt > now) {
          blocked = true;
          break;
        }
      } else if (b.mode === 1) {
        if (b.x + b.width + 28 > viewportW) {
          blocked = true;
          break;
        }
      }
    }
    if (!blocked) return t;
  }
  return -1;
}
