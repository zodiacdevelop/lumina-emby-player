import React, { useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import {
  Check,
  Copy,
  Download,
  FileVideo,
  FolderOpen,
  Pause,
  Play,
  RotateCcw,
  Trash2,
} from "lucide-react";
import { useShallow } from "zustand/react/shallow";
import { useAppStore } from "../stores/useAppStore";
import { REVEAL_IN_FILE_MANAGER_LABEL } from "../utils/platform";
import {
  type DownloadTask,
  type LocalPlaybackRecord,
  formatBytes,
  formatClock,
  formatNetSpeed,
  resolvePosterUrl,
} from "../types/emby";
import {
  ContextMenu,
  type ContextMenuEntry,
} from "../components/common/ContextMenu";

export const DownloadsPage: React.FC = () => {
  const {
    downloads,
    localHistory,
    pendingSyncCount,
    openAndPlayLocalVideo,
    removeLocalHistory,
    pauseDownload,
    resumeDownload,
    deleteDownload,
    playOfflineTask,
    showToast,
  } = useAppStore(
    useShallow((s) => ({
      downloads: s.downloads,
      localHistory: s.localHistory,
      pendingSyncCount: s.pendingSyncCount,
      openAndPlayLocalVideo: s.openAndPlayLocalVideo,
      removeLocalHistory: s.removeLocalHistory,
      pauseDownload: s.pauseDownload,
      resumeDownload: s.resumeDownload,
      deleteDownload: s.deleteDownload,
      playOfflineTask: s.playOfflineTask,
      showToast: s.showToast,
    }))
  );

  const [ctxMenu, setCtxMenu] = useState<{
    x: number;
    y: number;
    entries: ContextMenuEntry[];
  } | null>(null);

  const openTaskContextMenu = (e: React.MouseEvent, task: DownloadTask) => {
    e.preventDefault();
    e.stopPropagation();
    const entries: ContextMenuEntry[] = [];
    if (task.status === "completed") {
      entries.push({
        id: "play_dl",
        label: "播放已缓存影片",
        icon: <Play className="h-3.5 w-3.5" />,
        onSelect: () => void playOfflineTask(task),
      });
    } else if (task.status === "downloading" || task.status === "queued") {
      entries.push({
        id: "pause_dl",
        label: "暂停下载",
        icon: <Pause className="h-3.5 w-3.5" />,
        onSelect: () => void pauseDownload(task.id),
      });
    } else {
      entries.push({
        id: "resume_dl",
        label: "继续下载",
        icon: <RotateCcw className="h-3.5 w-3.5" />,
        onSelect: () => void resumeDownload(task.id),
      });
    }
    entries.push({
      id: "reveal_dl",
      label: REVEAL_IN_FILE_MANAGER_LABEL,
      icon: <FolderOpen className="h-3.5 w-3.5" />,
      onSelect: () => {
        const target =
          task.status === "completed"
            ? task.localFilePath
            : `${task.localFilePath}.part`;
        void invoke("reveal_in_explorer", { path: target }).catch((err) =>
          showToast(String(err))
        );
      },
    });
    entries.push({ kind: "divider", id: "div" });
    entries.push({
      id: "del_dl",
      label: "删除离线缓存文件",
      icon: <Trash2 className="h-3.5 w-3.5" />,
      danger: true,
      onSelect: () => void deleteDownload(task.id),
    });
    setCtxMenu({ x: e.clientX, y: e.clientY, entries });
  };

  const openLocalRecordMenu = (
    e: React.MouseEvent,
    rec: LocalPlaybackRecord
  ) => {
    e.preventDefault();
    e.stopPropagation();
    const entries: ContextMenuEntry[] = [
      {
        id: "play_rec",
        label: rec.positionSec > 5 ? "继续播放" : "立即播放",
        icon: <Play className="h-3.5 w-3.5" />,
        onSelect: () => void openAndPlayLocalVideo(rec.filePath, false),
      },
    ];
    if (rec.positionSec > 5) {
      entries.push({
        id: "restart_rec",
        label: "从头开始播放",
        icon: <RotateCcw className="h-3.5 w-3.5" />,
        onSelect: () => void openAndPlayLocalVideo(rec.filePath, true),
      });
    }
    entries.push({
      id: "reveal_rec",
      label: REVEAL_IN_FILE_MANAGER_LABEL,
      icon: <FolderOpen className="h-3.5 w-3.5" />,
      onSelect: () => {
        void invoke("reveal_in_explorer", { path: rec.filePath }).catch((err) =>
          showToast(String(err))
        );
      },
    });
    entries.push({
      id: "copy_path",
      label: "复制文件完整路径",
      icon: <Copy className="h-3.5 w-3.5" />,
      onSelect: () => {
        void navigator.clipboard?.writeText(rec.filePath);
        showToast("已复制文件路径");
      },
    });
    entries.push({ kind: "divider", id: "div" });
    entries.push({
      id: "remove_rec",
      label: "从播放记录中移除",
      icon: <Trash2 className="h-3.5 w-3.5" />,
      danger: true,
      onSelect: () => void removeLocalHistory(rec.filePath),
    });
    setCtxMenu({ x: e.clientX, y: e.clientY, entries });
  };

  return (
    <div className="mx-auto max-w-5xl space-y-10 px-8 pt-14 pb-16">
      <div className="flex flex-wrap items-end justify-between gap-4">
        <div>
          <h1 className="text-xl font-bold tracking-tight text-white">
            本地与离线缓存
          </h1>
          <p className="mt-1 text-xs text-zinc-400">
            直接打开电脑本地视频（支持将文件拖入窗口），或管理已离线缓存的媒体服剧集
            {pendingSyncCount > 0
              ? ` · 待联网同步进度 ${pendingSyncCount} 项`
              : ""}
          </p>
        </div>

        <button
          type="button"
          onClick={() => void openAndPlayLocalVideo()}
          className="inline-flex items-center gap-2 rounded-full bg-white px-4 py-2 text-xs font-semibold text-zinc-950 transition-colors hover:bg-zinc-200"
        >
          <FolderOpen className="h-3.5 w-3.5" />
          <span>打开本地视频</span>
        </button>
      </div>

      {/* Offline Downloads Section */}
      <section className="space-y-3">
        <div className="flex items-center justify-between">
          <h2 className="text-xs font-medium text-zinc-400">
            离线下载队列 ({downloads.length})
          </h2>
        </div>

        {downloads.length === 0 ? (
          <div className="flex flex-col items-center justify-center rounded-xl border border-white/[0.06] bg-[#121217] py-12 text-center">
            <Download className="mb-2.5 h-5 w-5 text-zinc-500" />
            <div className="text-xs font-medium text-zinc-300">
              暂无离线缓存任务
            </div>
            <div className="mt-1 text-[11.5px] text-zinc-500">
              可在任意电影或剧集详情页点击「离线缓存」下载到本地，断网亦可秒开播放
            </div>
          </div>
        ) : (
          <div className="divide-y divide-white/[0.05] overflow-hidden rounded-xl border border-white/[0.06] bg-[#121217]">
            {downloads.map((task) => {
              const poster = resolvePosterUrl(
                task.serverId,
                task.itemSnapshot,
                220
              );
              const pct =
                task.totalBytes > 0
                  ? Math.min(
                      100,
                      Math.round((task.downloadedBytes / task.totalBytes) * 100)
                    )
                  : task.status === "completed"
                  ? 100
                  : 0;

              return (
                <div
                  key={task.id}
                  onContextMenu={(e) => openTaskContextMenu(e, task)}
                  className="flex items-center gap-4 px-4 py-3.5 transition-colors hover:bg-white/[0.02]"
                >
                  <div className="h-14 w-10 flex-shrink-0 overflow-hidden rounded-md bg-zinc-900 ring-1 ring-white/10">
                    {poster ? (
                      <img
                        src={poster}
                        alt={task.title}
                        className="h-full w-full object-cover"
                      />
                    ) : (
                      <div className="flex h-full w-full items-center justify-center text-zinc-600">
                        <FileVideo className="h-4 w-4" />
                      </div>
                    )}
                  </div>

                  <div className="min-w-0 flex-1">
                    <div className="flex items-center gap-2">
                      <span className="truncate text-[13px] font-medium text-zinc-100">
                        {task.title}
                      </span>
                      {task.subtitleLabel && (
                        <span className="truncate text-xs text-zinc-400">
                          {task.subtitleLabel}
                        </span>
                      )}
                    </div>

                    <div className="mt-1.5 flex items-center gap-3 text-[11px] text-zinc-500">
                      {task.status === "completed" && (
                        <span className="inline-flex items-center gap-1 text-emerald-400">
                          <Check className="h-3 w-3" /> 已缓存 ·{" "}
                          {formatBytes(
                            task.downloadedBytes || task.totalBytes
                          )}
                        </span>
                      )}
                      {task.status === "downloading" && (
                        <span className="text-zinc-300">
                          下载中 {pct}% · {formatBytes(task.downloadedBytes)} /{" "}
                          {task.totalBytes > 0
                            ? formatBytes(task.totalBytes)
                            : "未知"}{" "}
                          · {formatNetSpeed(task.speedBps)}
                        </span>
                      )}
                      {task.status === "queued" && <span>排队等待中</span>}
                      {task.status === "paused" && (
                        <span>
                          已暂停 · {formatBytes(task.downloadedBytes)}
                          {task.totalBytes > 0
                            ? ` / ${formatBytes(task.totalBytes)}`
                            : ""}
                        </span>
                      )}
                      {task.status === "failed" && (
                        <span className="text-rose-400">
                          失败：{task.errorMsg || "网络中断"}
                        </span>
                      )}
                    </div>

                    {(task.status === "downloading" ||
                      task.status === "paused" ||
                      task.status === "queued") && (
                      <div className="mt-2 h-1 w-full max-w-md overflow-hidden rounded-full bg-white/10">
                        <div
                          style={{ width: `${pct}%` }}
                          className="h-full rounded-full bg-white transition-[width] duration-300"
                        />
                      </div>
                    )}
                  </div>

                  <div className="flex flex-shrink-0 items-center gap-1.5">
                    {task.status === "completed" && (
                      <button
                        type="button"
                        onClick={() => void playOfflineTask(task)}
                        className="inline-flex items-center gap-1.5 rounded-full bg-white px-3.5 py-1.5 text-xs font-semibold text-zinc-950 transition-colors hover:bg-zinc-200"
                      >
                        <Play className="h-3 w-3 fill-zinc-950" />
                        <span>播放</span>
                      </button>
                    )}

                    {(task.status === "downloading" ||
                      task.status === "queued") && (
                      <button
                        type="button"
                        onClick={() => void pauseDownload(task.id)}
                        className="rounded-lg border border-white/10 bg-white/[0.04] p-2 text-zinc-300 transition-colors hover:bg-white/[0.1] hover:text-white"
                        title="暂停"
                      >
                        <Pause className="h-3.5 w-3.5" />
                      </button>
                    )}

                    {(task.status === "paused" || task.status === "failed") && (
                      <button
                        type="button"
                        onClick={() => void resumeDownload(task.id)}
                        className="rounded-lg border border-white/10 bg-white/[0.04] p-2 text-zinc-300 transition-colors hover:bg-white/[0.1] hover:text-white"
                        title="继续下载"
                      >
                        <RotateCcw className="h-3.5 w-3.5" />
                      </button>
                    )}

                    <button
                      type="button"
                      onClick={() => void deleteDownload(task.id)}
                      className="rounded-lg p-2 text-zinc-500 transition-colors hover:bg-rose-500/15 hover:text-rose-300"
                      title="删除离线文件"
                    >
                      <Trash2 className="h-3.5 w-3.5" />
                    </button>
                  </div>
                </div>
              );
            })}
          </div>
        )}
      </section>

      {/* Recent Local Video Playback History */}
      <section className="space-y-3">
        <h2 className="text-xs font-medium text-zinc-400">
          最近本地播放 ({localHistory.length})
        </h2>

        {localHistory.length === 0 ? (
          <div className="flex flex-col items-center justify-center rounded-xl border border-dashed border-white/[0.08] bg-white/[0.015] py-10 text-center">
            <FileVideo className="mb-2 h-5 w-5 text-zinc-500" />
            <div className="text-xs text-zinc-400">
              将任意 <code className="text-zinc-300">.mkv / .mp4 / .ts / .iso</code>{" "}
              视频直接拖入窗口即可播放，自动匹配弹幕并记忆播放进度
            </div>
          </div>
        ) : (
          <div className="divide-y divide-white/[0.05] overflow-hidden rounded-xl border border-white/[0.06] bg-[#121217]">
            {localHistory.map((rec) => {
              const pct =
                rec.durationSec > 0
                  ? Math.min(
                      100,
                      Math.round((rec.positionSec / rec.durationSec) * 100)
                    )
                  : 0;
              return (
                <div
                  key={rec.filePath}
                  onContextMenu={(e) => openLocalRecordMenu(e, rec)}
                  className="flex items-center justify-between gap-4 px-4 py-3 transition-colors hover:bg-white/[0.02]"
                >
                  <div className="min-w-0 flex-1">
                    <div className="truncate text-[13px] font-medium text-zinc-100">
                      {rec.fileName}
                    </div>
                    <div className="mt-0.5 flex items-center gap-2 truncate text-[11px] text-zinc-500">
                      {rec.positionSec > 3 && (
                        <span className="text-zinc-300">
                          观看至 {formatClock(rec.positionSec)}
                          {rec.durationSec > 0
                            ? ` / ${formatClock(rec.durationSec)} (${pct}%)`
                            : ""}
                        </span>
                      )}
                      {rec.fileSize > 0 && (
                        <span>· {formatBytes(rec.fileSize)}</span>
                      )}
                      <span className="truncate">· {rec.filePath}</span>
                    </div>
                  </div>

                  <div className="flex flex-shrink-0 items-center gap-1.5">
                    <button
                      type="button"
                      onClick={() =>
                        void openAndPlayLocalVideo(rec.filePath, false)
                      }
                      className="inline-flex items-center gap-1.5 rounded-full border border-white/12 bg-white/[0.06] px-3.5 py-1.5 text-xs font-medium text-white transition-colors hover:bg-white hover:text-zinc-950"
                    >
                      <Play className="h-3 w-3 fill-current" />
                      <span>{rec.positionSec > 5 ? "继续播放" : "播放"}</span>
                    </button>
                    <button
                      type="button"
                      onClick={() => void removeLocalHistory(rec.filePath)}
                      className="rounded-lg p-2 text-zinc-500 transition-colors hover:bg-white/[0.06] hover:text-zinc-300"
                      title="移除记录"
                    >
                      <Trash2 className="h-3.5 w-3.5" />
                    </button>
                  </div>
                </div>
              );
            })}
          </div>
        )}
      </section>

      {ctxMenu && (
        <ContextMenu
          x={ctxMenu.x}
          y={ctxMenu.y}
          entries={ctxMenu.entries}
          onClose={() => setCtxMenu(null)}
        />
      )}
    </div>
  );
};
