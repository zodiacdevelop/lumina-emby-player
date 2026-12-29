import React from "react";
import { X } from "lucide-react";
import { useShallow } from "zustand/react/shallow";
import { useMpvStore } from "../../stores/useMpvStore";
import { IS_MACOS } from "../../utils/platform";
import { formatNetSpeed } from "../../types/emby";

interface PlayerStatsPanelProps {
  audioExclusivePassthrough: boolean;
  onClose: () => void;
}

export const PlayerStatsPanel: React.FC<PlayerStatsPanelProps> = ({
  audioExclusivePassthrough,
  onClose,
}) => {
  const stats = useMpvStore(
    useShallow((s) => {
      const t = s.telemetry;
      if (!t) return null;
      return {
        hdrPipelineLabel: t.hdrPipelineLabel,
        monitorColorSpace: t.monitorHdr.colorSpaceLabel,
        videoCodec: t.videoCodec,
        videoWidth: t.videoWidth,
        videoHeight: t.videoHeight,
        fps: t.fps,
        hwdecCurrent: t.hwdecCurrent,
        audioCodec: t.audioCodec,
        cacheDurationSec: t.cacheDurationSec,
        cacheSpeedBps: t.cacheSpeedBps,
        droppedFrames: t.droppedFrames,
      };
    })
  );

  if (!stats) return null;

  return (
    <div
      onClick={(e) => e.stopPropagation()}
      onDoubleClick={(e) => e.stopPropagation()}
      className="glass-panel absolute left-6 top-18 z-30 w-88 rounded-2xl p-4 text-xs text-zinc-300"
    >
      <div className="mb-2.5 flex items-center justify-between border-b border-white/[0.08] pb-2">
        <span className="font-semibold text-white">播放信息</span>
        <button
          type="button"
          onClick={onClose}
          className="text-zinc-500 hover:text-white"
        >
          <X className="h-3.5 w-3.5" />
        </button>
      </div>
      <div className="space-y-1.5 font-mono text-[11px]">
        <StatsLine label="色彩输出" value={stats.hdrPipelineLabel} />
        <StatsLine label="显示器" value={stats.monitorColorSpace} />
        <StatsLine
          label="视频"
          value={`${stats.videoCodec || "-"} · ${stats.videoWidth}×${
            stats.videoHeight
          } @ ${stats.fps.toFixed(2)} fps`}
        />
        <StatsLine
          label="硬解"
          value={`${stats.hwdecCurrent || "SW"} (${
            IS_MACOS ? "VideoToolbox · libmpv" : "D3D11 gpu-next"
          })`}
        />
        <StatsLine
          label="音频"
          value={`${stats.audioCodec || "-"} · ${
            audioExclusivePassthrough ? "Exclusive" : "PCM"
          }`}
        />
        <StatsLine
          label="网络缓冲"
          value={`${stats.cacheDurationSec.toFixed(1)}s · ${formatNetSpeed(
            stats.cacheSpeedBps
          )}`}
        />
        <StatsLine label="丢帧" value={String(stats.droppedFrames)} />
      </div>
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
