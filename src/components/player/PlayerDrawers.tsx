import React, { useEffect, useRef, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { Check, Download, Layers, Loader2, Search, X } from "lucide-react";
import { useShallow } from "zustand/react/shallow";
import {
  type ActivePlaybackContext,
  useAppStore,
} from "../../stores/useAppStore";
import { useMpvStore } from "../../stores/useMpvStore";
import { IS_MACOS } from "../../utils/platform";
import {
  type DanmakuEpisodeCandidate,
  type EmbyMediaItem,
  type OnlineSubtitleCandidate,
  embyImageUrl,
  extractMediaBadges,
  formatDurationTicks,
  resolveBackdropUrl,
} from "../../types/emby";

export type DrawerTab =
  | "episodes"
  | "subtitles"
  | "audio"
  | "danmaku"
  | "source"
  | null;

interface PlayerDrawersProps {
  drawer: Exclude<DrawerTab, null>;
  activePlayback: ActivePlaybackContext;
  visibleEpisodeQueue: EmbyMediaItem[];
  onClose: () => void;
  onPlayQueuedEpisode: (ep: EmbyMediaItem) => void;
}

export const PlayerDrawers: React.FC<PlayerDrawersProps> = ({
  drawer,
  activePlayback,
  visibleEpisodeQueue,
  onClose,
  onPlayQueuedEpisode,
}) => {
  const {
    settings,
    danmakuTitle,
    danmakuCandidates,
    danmakuLoading,
    playMedia,
    playLiveChannel,
    switchPlaybackSeason,
    updateSettings,
    loadDanmakuByEpisode,
    showToast,
  } = useAppStore(
    useShallow((s) => ({
      settings: s.settings,
      danmakuTitle: s.danmakuTitle,
      danmakuCandidates: s.danmakuCandidates,
      danmakuLoading: s.danmakuLoading,
      playMedia: s.playMedia,
      playLiveChannel: s.playLiveChannel,
      switchPlaybackSeason: s.switchPlaybackSeason,
      updateSettings: s.updateSettings,
      loadDanmakuByEpisode: s.loadDanmakuByEpisode,
      showToast: s.showToast,
    }))
  );

  const { tracks, subDelay, speed } = useMpvStore(
    useShallow((s) => ({
      tracks: s.telemetry?.tracks ?? [],
      subDelay: s.telemetry?.subDelay ?? 0,
      speed: s.telemetry?.speed ?? 1.0,
    }))
  );

  const [liveGroupFilter, setLiveGroupFilter] = useState<string>("__all");
  const [dmSearchInput, setDmSearchInput] = useState(
    () => activePlayback.item.SeriesName || activePlayback.item.Name
  );
  const [dmSearchResults, setDmSearchResults] = useState<
    DanmakuEpisodeCandidate[]
  >([]);
  const [dmSearching, setDmSearching] = useState(false);

  const [onlineSubs, setOnlineSubs] = useState<OnlineSubtitleCandidate[]>([]);
  const [subSearching, setSubSearching] = useState(false);
  const [mountingSubId, setMountingSubId] = useState<string | null>(null);

  const activeEpisodeRef = useRef<HTMLButtonElement | null>(null);

  const { item, session } = activePlayback;
  const isLiveMode = activePlayback.mode === "live";
  const liveCtx = activePlayback.liveContext ?? null;

  useEffect(() => {
    setOnlineSubs([]);
    setDmSearchResults([]);
    setDmSearchInput(item.SeriesName || item.Name);
  }, [item.Id, item.Name, item.SeriesName]);

  useEffect(() => {
    if (drawer === "episodes") {
      const timer = window.setTimeout(() => {
        activeEpisodeRef.current?.scrollIntoView({
          block: "center",
          behavior: "smooth",
        });
      }, 60);
      return () => window.clearTimeout(timer);
    }
  }, [drawer, activePlayback.selectedSeasonId, item.Id]);

  const audioTracks = tracks.filter((t) => t.trackType === "audio");
  const subTracks = tracks.filter((t) => t.trackType === "sub");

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
        showToast("未找到匹配字幕，可在设置中配置 OpenSubtitles / Assrt 密钥或直接拖入本地字幕");
      }
    } catch (err) {
      showToast(`字幕搜索失败: ${String(err)}`);
    } finally {
      setSubSearching(false);
    }
  };

  return (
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
          onClick={onClose}
          className="rounded-md p-1 text-zinc-500 hover:bg-white/10 hover:text-white"
        >
          <X className="h-3.5 w-3.5" />
        </button>
      </div>

      <div className="flex-1 space-y-3.5 overflow-y-auto pr-1 text-xs no-scrollbar">
        {/* LIVE CHANNELS */}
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

        {/* EPISODES */}
        {drawer === "episodes" && !isLiveMode && (
          <>
            {activePlayback.seasons.length > 1 && (
              <div className="flex gap-1.5 overflow-x-auto pb-1 no-scrollbar">
                {activePlayback.seasons.map((s) => {
                  const activeSeason = s.Id === activePlayback.selectedSeasonId;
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
              <div className="py-12 text-center text-zinc-500">暂无剧集</div>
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
                          onPlayQueuedEpisode(ep);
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
                          {ep.IndexNumber != null ? `${ep.IndexNumber}. ` : ""}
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
                  {t.selected && <Check className="h-3.5 w-3.5 flex-shrink-0" />}
                </button>
              ))}
            </div>

            <div className="rounded-xl bg-white/[0.04] p-3">
              <div className="mb-2 flex items-center justify-between">
                <span className="text-zinc-400">时间偏移</span>
                <span className="font-mono text-zinc-200">
                  {subDelay.toFixed(1)} s
                </span>
              </div>
              <div className="grid grid-cols-3 gap-1.5">
                <button
                  type="button"
                  onClick={() =>
                    void invoke("mpv_set_sub_delay", {
                      delaySec: Math.round((subDelay - 0.2) * 10) / 10,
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
                      delaySec: Math.round((subDelay + 0.2) * 10) / 10,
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
                  onChange={(v) => void updateSettings({ pgsHdrGrayDimming: v })}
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
                      onClick={() => void updateSettings({ subtitleScale: sc })}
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
                      disabled={mountingSubId !== null}
                      onClick={async () => {
                        setMountingSubId(cand.id);
                        try {
                          await invoke("download_and_mount_online_subtitle", {
                            serverId: activePlayback.serverId,
                            candidate: cand,
                          });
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
                  {t.selected && <Check className="h-3.5 w-3.5 flex-shrink-0" />}
                </button>
              ))}
            </div>

            <div className="space-y-3 rounded-xl bg-white/[0.04] p-3">
              <div className="flex items-center justify-between">
                <div>
                  <div className="font-medium text-zinc-200">源码独占透传</div>
                  <div className="text-[10.5px] text-zinc-500">
                    {IS_MACOS
                      ? "CoreAudio Hog Mode (AC3 / E-AC3)"
                      : "WASAPI Exclusive (TrueHD / DTS)"}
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
                  <div className="font-medium text-zinc-200">夜间人声增强</div>
                  <div className="text-[10.5px] text-zinc-500">
                    平衡音量动态落差
                  </div>
                </div>
                <DrawerSwitch
                  disabled={settings.audioExclusivePassthrough}
                  checked={settings.audioNightMode}
                  onChange={(v) => void updateSettings({ audioNightMode: v })}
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
                      onClick={() => void updateSettings({ danmakuArea: a.v })}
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
                          Math.round((settings.danmakuOffsetSec - 0.5) * 10) /
                          10,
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
                          Math.round((settings.danmakuOffsetSec + 0.5) * 10) /
                          10,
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
              <form
                onSubmit={async (e) => {
                  e.preventDefault();
                  if (dmSearching || !dmSearchInput.trim()) return;
                  setDmSearching(true);
                  try {
                    const list = await invoke<DanmakuEpisodeCandidate[]>(
                      "search_danmaku_episodes",
                      { keyword: dmSearchInput }
                    );
                    setDmSearchResults(list);
                  } catch (err) {
                    showToast(String(err));
                  } finally {
                    setDmSearching(false);
                  }
                }}
                className="flex gap-1.5"
              >
                <input
                  type="text"
                  value={dmSearchInput}
                  onChange={(e) => setDmSearchInput(e.target.value)}
                  placeholder="搜索弹幕剧集..."
                  className="flex-1 rounded-lg border border-white/10 bg-black/40 px-2.5 py-1.5 text-white outline-none"
                />
                <button
                  type="submit"
                  disabled={dmSearching}
                  className="rounded-lg bg-white/14 px-3 py-1.5 font-medium text-white hover:bg-white/22"
                >
                  {dmSearching ? "..." : "搜索"}
                </button>
              </form>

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
                            const currTime =
                              useMpvStore.getState().telemetry?.timePos ?? 0;
                            void playMedia(item, {
                              mediaSourceId: ms.Id,
                              overrideStartSec: currTime,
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
  );
};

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
