import React, { useEffect, useMemo, useRef, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import {
  Check,
  Download,
  FastForward,
  Heart,
  Loader2,
  Play,
  RotateCcw,
  User,
  X,
} from "lucide-react";
import { useShallow } from "zustand/react/shallow";
import { useAppStore } from "../stores/useAppStore";
import {
  type EmbyMediaItem,
  embyImageUrl,
  extractMediaBadges,
  formatDurationTicks,
  resolveBackdropUrl,
  resolveLogoUrl,
  resolvePosterUrl,
} from "../types/emby";

interface SeasonsAndEpisodesPayload {
  seasons: EmbyMediaItem[];
  episodes: EmbyMediaItem[];
}

export const DetailPage: React.FC<{ itemId: string }> = ({ itemId }) => {
  const {
    activeServerId,
    downloads,
    seriesSkipRules,
    playbackClosedVersion,
    playMedia,
    enqueueDownload,
    loadDashboard,
    navigate,
    saveSeriesSkip,
    showToast,
  } = useAppStore(
    useShallow((s) => ({
      activeServerId: s.activeServerId,
      downloads: s.downloads,
      seriesSkipRules: s.seriesSkipRules,
      playbackClosedVersion: s.playbackClosedVersion,
      playMedia: s.playMedia,
      enqueueDownload: s.enqueueDownload,
      loadDashboard: s.loadDashboard,
      navigate: s.navigate,
      saveSeriesSkip: s.saveSeriesSkip,
      showToast: s.showToast,
    }))
  );

  const [item, setItem] = useState<EmbyMediaItem | null>(null);
  const [loading, setLoading] = useState(true);
  const [selectedSourceId, setSelectedSourceId] = useState<string>("");
  const rootRef = useRef<HTMLDivElement | null>(null);

  const [seasons, setSeasons] = useState<EmbyMediaItem[]>([]);
  const [selectedSeasonId, setSelectedSeasonId] = useState<string>("");
  const [episodes, setEpisodes] = useState<EmbyMediaItem[]>([]);
  const [episodesLoading, setEpisodesLoading] = useState(false);
  const seasonReqSeqRef = useRef(0);

  const [showSkipEditor, setShowSkipEditor] = useState(false);
  const [introSecInput, setIntroSecInput] = useState(85);
  const [outroSecInput, setOutroSecInput] = useState(90);

  const [similarItems, setSimilarItems] = useState<EmbyMediaItem[]>([]);
  const [collectionItems, setCollectionItems] = useState<EmbyMediaItem[]>([]);
  const [activePersonModal, setActivePersonModal] = useState<{
    id: string;
    name: string;
    role?: string;
    loading: boolean;
    credits: EmbyMediaItem[];
  } | null>(null);

  useEffect(() => {
    const mainEl = rootRef.current?.closest("main");
    if (mainEl) {
      mainEl.scrollTop = 0;
    }
  }, [itemId]);

  useEffect(() => {
    if (!activeServerId) return;
    let cancelled = false;
    const isInitialLoad = !item || item.Id !== itemId;
    if (isInitialLoad) {
      ++seasonReqSeqRef.current;
      setLoading(true);
      setSeasons([]);
      setSelectedSeasonId("");
      setEpisodes([]);
      setSimilarItems([]);
      setCollectionItems([]);
      setActivePersonModal(null);
      setShowSkipEditor(false);
    }
    void invoke<EmbyMediaItem>("fetch_item_detail", {
      serverId: activeServerId,
      itemId,
    })
      .then((detail) => {
        if (cancelled) return;
        setItem(detail);
        setSelectedSourceId((prev) =>
          prev && detail.MediaSources?.some((m) => m.Id === prev)
            ? prev
            : detail.MediaSources?.[0]?.Id ?? ""
        );

        const skipKey = `${activeServerId}:${detail.Id}`;
        const existingRule = seriesSkipRules[skipKey];
        setIntroSecInput(existingRule?.introSkipSec ?? 85);
        setOutroSecInput(existingRule?.outroSkipSec ?? 90);

        if (detail.Type === "BoxSet") {
          void invoke<EmbyMediaItem[]>("fetch_collection_items", {
            serverId: activeServerId,
            collectionId: detail.Id,
          })
            .then((list) => {
              if (!cancelled) setCollectionItems(list);
            })
            .catch(() => {});
        } else {
          void invoke<EmbyMediaItem[]>("fetch_similar_items", {
            serverId: activeServerId,
            itemId: detail.Id,
          })
            .then((list) => {
              if (!cancelled) setSimilarItems(list);
            })
            .catch(() => {});
        }

        if (detail.Type === "Series") {
          if (isInitialLoad) setEpisodesLoading(true);
          const keepSeason = isInitialLoad ? null : selectedSeasonId || null;
          void invoke<SeasonsAndEpisodesPayload>(
            "fetch_series_seasons_episodes",
            {
              serverId: activeServerId,
              seriesId: detail.Id,
              seasonId: keepSeason,
            }
          )
            .then((res) => {
              if (cancelled) return;
              setSeasons(res.seasons);
              setSelectedSeasonId(keepSeason ?? res.seasons[0]?.Id ?? "");
              setEpisodes(res.episodes);
            })
            .finally(() => {
              if (!cancelled) setEpisodesLoading(false);
            });
        }
      })
      .catch((err) => {
        if (!cancelled) showToast(`加载失败: ${String(err)}`);
      })
      .finally(() => {
        if (!cancelled) setLoading(false);
      });

    return () => {
      cancelled = true;
    };
  }, [activeServerId, itemId, playbackClosedVersion]);

  const handleSelectSeason = async (seasonId: string) => {
    if (!activeServerId || !item || seasonId === selectedSeasonId) return;
    const seq = ++seasonReqSeqRef.current;
    setSelectedSeasonId(seasonId);
    setEpisodesLoading(true);
    try {
      const res = await invoke<SeasonsAndEpisodesPayload>(
        "fetch_series_seasons_episodes",
        {
          serverId: activeServerId,
          seriesId: item.Id,
          seasonId,
        }
      );
      if (seq === seasonReqSeqRef.current) {
        setEpisodes(res.episodes);
      }
    } catch (err) {
      if (seq === seasonReqSeqRef.current) {
        showToast(`加载分季剧集失败: ${String(err)}`);
      }
    } finally {
      if (seq === seasonReqSeqRef.current) {
        setEpisodesLoading(false);
      }
    }
  };

  const targetEpisode = useMemo(() => {
    if (!item || item.Type !== "Series" || episodes.length === 0) return null;
    return (
      episodes.find((ep) => ep.UserData?.PlaybackPositionTicks > 0) ??
      episodes.find((ep) => !ep.UserData?.Played) ??
      episodes[0]
    );
  }, [item, episodes]);

  if (!activeServerId) return null;

  if (loading || !item) {
    return (
      <div ref={rootRef} className="flex h-full items-center justify-center">
        <Loader2 className="h-6 w-6 animate-spin text-zinc-500" />
      </div>
    );
  }

  const backdrop = resolveBackdropUrl(activeServerId, item, 1920);
  const logo = resolveLogoUrl(activeServerId, item, 720);
  const poster = resolvePosterUrl(activeServerId, item, 520);

  const activeSource =
    item.MediaSources?.find((m) => m.Id === selectedSourceId) ??
    item.MediaSources?.[0] ??
    targetEpisode?.MediaSources?.[0];
  const badges = extractMediaBadges(activeSource);

  const resumeTicks =
    item.Type === "Series"
      ? targetEpisode?.UserData?.PlaybackPositionTicks ?? 0
      : item.UserData?.PlaybackPositionTicks ?? 0;
  const totalTicks =
    item.Type === "Series"
      ? targetEpisode?.RunTimeTicks ?? item.RunTimeTicks ?? 0
      : item.RunTimeTicks ?? 0;
  const remainingMin =
    resumeTicks > 0 && totalTicks > resumeTicks
      ? Math.max(1, Math.round((totalTicks - resumeTicks) / 10_000_000 / 60))
      : 0;

  const primaryCtaLabel = (() => {
    if (item.Type === "Series") {
      if (!targetEpisode) return "加载中...";
      const epNum = targetEpisode.IndexNumber ?? 1;
      return resumeTicks > 0
        ? `继续 第 ${epNum} 集 · 剩 ${remainingMin} 分钟`
        : `播放 第 ${epNum} 集`;
    }
    return resumeTicks > 0 ? `继续播放 · 剩 ${remainingMin} 分钟` : "播放";
  })();

  const metaParts: string[] = [];
  if (item.ProductionYear) metaParts.push(String(item.ProductionYear));
  if (item.RunTimeTicks) metaParts.push(formatDurationTicks(item.RunTimeTicks));
  if (item.OfficialRating) metaParts.push(item.OfficialRating);
  if (item.CommunityRating) {
    metaParts.push(`★ ${item.CommunityRating.toFixed(1)}`);
  }
  if (item.Genres && item.Genres.length > 0) {
    metaParts.push(item.Genres.slice(0, 3).join(" / "));
  }

  const handleTogglePlayed = async () => {
    const next = !item.UserData.Played;
    try {
      await invoke("toggle_item_played", {
        serverId: activeServerId,
        itemId: item.Id,
        played: next,
      });
      setItem({
        ...item,
        UserData: { ...item.UserData, Played: next },
      });
      void loadDashboard(false);
    } catch (err) {
      showToast(`更新观看状态失败: ${String(err)}`);
    }
  };

  const handleToggleFavorite = async () => {
    const next = !item.UserData.IsFavorite;
    try {
      await invoke("toggle_item_favorite", {
        serverId: activeServerId,
        itemId: item.Id,
        favorite: next,
      });
      setItem({
        ...item,
        UserData: { ...item.UserData, IsFavorite: next },
      });
      void loadDashboard(false);
    } catch (err) {
      showToast(`更新收藏状态失败: ${String(err)}`);
    }
  };

  return (
    <div ref={rootRef} className="pb-16">
      {/* Edge-to-Edge Full-Bleed Fanart Backdrop */}
      <div className="relative min-h-[480px] w-full overflow-hidden">
        {backdrop && (
          <img
            src={backdrop}
            alt={item.Name}
            className="absolute inset-0 h-full w-full object-cover object-center opacity-70"
          />
        )}
        <div className="absolute inset-0 bg-gradient-to-t from-[#0b0b0e] via-[#0b0b0e]/65 to-black/25" />
        <div className="absolute inset-0 bg-gradient-to-r from-[#0b0b0e]/95 via-[#0b0b0e]/55 to-transparent" />

        <div className="relative z-10 flex flex-col md:flex-row items-end gap-8 px-8 pt-28 pb-6">
          {poster && (
            <div className="hidden md:block w-48 flex-shrink-0 overflow-hidden rounded-xl shadow-[0_24px_56px_rgba(0,0,0,0.85)] ring-1 ring-white/12">
              <img
                src={poster}
                alt={item.Name}
                className="aspect-[2/3] w-full object-cover"
              />
            </div>
          )}

          <div className="flex-1">
            {logo ? (
              <img
                src={logo}
                alt={item.Name}
                className="mb-3.5 max-h-22 max-w-md object-contain object-left drop-shadow-[0_8px_24px_rgba(0,0,0,0.85)]"
              />
            ) : (
              <h1 className="mb-2 text-3xl sm:text-4xl font-bold tracking-tight text-white">
                {item.Name}
              </h1>
            )}

            {item.OriginalTitle && item.OriginalTitle !== item.Name && (
              <div className="mb-2 text-xs text-zinc-400">
                {item.OriginalTitle}
              </div>
            )}

            {/* Clean Apple TV Metadata Line */}
            {metaParts.length > 0 && (
              <div className="mb-3 text-xs font-medium text-zinc-300">
                {metaParts.join("  ·  ")}
              </div>
            )}

            {/* Monochrome Engraved Spec Micro-Badges */}
            {badges.length > 0 && (
              <div className="mb-4 flex flex-wrap items-center gap-1.5">
                {badges.map((b) => (
                  <span
                    key={b}
                    className="rounded border border-white/15 bg-white/[0.04] px-1.5 py-0.5 text-[10.5px] font-medium tracking-wide text-zinc-300"
                  >
                    {b}
                  </span>
                ))}
              </div>
            )}

            {item.Overview && (
              <p className="max-w-2xl text-[13px] leading-relaxed text-zinc-300/90">
                {item.Overview}
              </p>
            )}

            {/* Action Bar */}
            <div className="mt-6 flex flex-wrap items-center gap-2.5">
              <button
                type="button"
                disabled={item.Type === "Series" && !targetEpisode}
                onClick={() => {
                  if (item.Type === "Series" && targetEpisode) {
                    void playMedia(targetEpisode, {
                      episodeQueue: episodes,
                      seasons,
                    });
                  } else {
                    void playMedia(item, {
                      mediaSourceId: selectedSourceId || undefined,
                    });
                  }
                }}
                className="inline-flex items-center gap-2 rounded-full bg-white px-6 py-2.5 text-[13px] font-semibold text-zinc-950 shadow-lg transition-colors hover:bg-zinc-200 disabled:opacity-50"
              >
                <Play className="h-3.5 w-3.5 fill-zinc-950" />
                <span>{primaryCtaLabel}</span>
              </button>

              {resumeTicks > 0 && (
                <button
                  type="button"
                  onClick={() => {
                    const target =
                      item.Type === "Series" && targetEpisode
                        ? targetEpisode
                        : item;
                    void playMedia(target, {
                      mediaSourceId: selectedSourceId || undefined,
                      startFromBeginning: true,
                      episodeQueue: item.Type === "Series" ? episodes : [],
                      seasons: item.Type === "Series" ? seasons : [],
                    });
                  }}
                  className="inline-flex items-center gap-1.5 rounded-full border border-white/12 bg-white/[0.07] px-4 py-2.5 text-xs font-medium text-zinc-200 backdrop-blur-md transition-colors hover:bg-white/[0.14]"
                >
                  <RotateCcw className="h-3.5 w-3.5" />
                  <span>从头播放</span>
                </button>
              )}

              {item.MediaSources && item.MediaSources.length > 1 && (
                <select
                  value={selectedSourceId}
                  onChange={(e) => setSelectedSourceId(e.target.value)}
                  className="h-9.5 max-w-52 rounded-full border border-white/12 bg-black/50 px-3.5 text-xs font-medium text-zinc-200 outline-none backdrop-blur-md hover:border-white/25"
                >
                  {item.MediaSources.map((ms, i) => (
                    <option
                      key={ms.Id}
                      value={ms.Id}
                      className="bg-zinc-900 text-white"
                    >
                      {ms.Name || `版本 ${i + 1}`} (
                      {extractMediaBadges(ms).slice(0, 2).join(" · ")})
                    </option>
                  ))}
                </select>
              )}

              <button
                type="button"
                onClick={() => void handleTogglePlayed()}
                className={`flex h-9.5 w-9.5 items-center justify-center rounded-full border transition-colors ${
                  item.UserData.Played
                    ? "border-white/30 bg-white/20 text-white"
                    : "border-white/12 bg-white/[0.07] text-zinc-300 hover:bg-white/[0.14]"
                }`}
                title={item.UserData.Played ? "标为未看" : "标为已看"}
              >
                <Check className="h-4 w-4" />
              </button>

              <button
                type="button"
                onClick={() => void handleToggleFavorite()}
                className={`flex h-9.5 w-9.5 items-center justify-center rounded-full border transition-colors ${
                  item.UserData.IsFavorite
                    ? "border-white/30 bg-white/20 text-white"
                    : "border-white/12 bg-white/[0.07] text-zinc-300 hover:bg-white/[0.14]"
                }`}
                title={item.UserData.IsFavorite ? "取消收藏" : "收藏"}
              >
                <Heart
                  className={`h-4 w-4 ${
                    item.UserData.IsFavorite ? "fill-white" : ""
                  }`}
                />
              </button>

              {(() => {
                const dlTargetId =
                  item.Type === "Series" ? targetEpisode?.Id : item.Id;
                const dlTask = dlTargetId
                  ? downloads.find(
                      (d) =>
                        d.serverId === activeServerId && d.itemId === dlTargetId
                    )
                  : undefined;
                if (!dlTargetId) return null;
                return (
                  <button
                    type="button"
                    onClick={() => {
                      if (dlTask) {
                        navigate({ kind: "downloads" });
                      } else {
                        void enqueueDownload(
                          dlTargetId,
                          item.Type === "Series"
                            ? undefined
                            : selectedSourceId || undefined
                        );
                      }
                    }}
                    className="inline-flex h-9.5 items-center gap-1.5 rounded-full border border-white/12 bg-white/[0.07] px-3.5 text-xs font-medium text-zinc-200 backdrop-blur-md transition-colors hover:bg-white/[0.14] hover:text-white"
                    title="下载到本地离线观看"
                  >
                    {dlTask?.status === "completed" ? (
                      <>
                        <Check className="h-3.5 w-3.5 text-emerald-400" />
                        <span>已离线缓存</span>
                      </>
                    ) : dlTask ? (
                      <>
                        <Download className="h-3.5 w-3.5" />
                        <span>
                          {dlTask.status === "downloading"
                            ? "下载中..."
                            : "查看队列"}
                        </span>
                      </>
                    ) : (
                      <>
                        <Download className="h-3.5 w-3.5" />
                        <span>离线缓存</span>
                      </>
                    )}
                  </button>
                );
              })()}

              {item.Type === "Series" && (
                <div className="relative">
                  <button
                    type="button"
                    onClick={() => setShowSkipEditor(!showSkipEditor)}
                    className="inline-flex h-9.5 items-center gap-1.5 rounded-full border border-white/12 bg-white/[0.07] px-3.5 text-xs font-medium text-zinc-300 backdrop-blur-md transition-colors hover:bg-white/[0.14] hover:text-white"
                  >
                    <FastForward className="h-3.5 w-3.5" />
                    <span>跳过设置</span>
                  </button>

                  {showSkipEditor && (
                    <div className="surface-modal absolute left-0 top-11 z-30 w-64 rounded-2xl p-4">
                      <div className="text-xs font-semibold text-white">
                        片头 / 片尾时长
                      </div>
                      <div className="mt-3 grid grid-cols-2 gap-2.5 text-xs">
                        <div>
                          <label className="mb-1 block text-zinc-400">
                            片头 (秒)
                          </label>
                          <input
                            type="number"
                            min={0}
                            max={300}
                            value={introSecInput}
                            onChange={(e) =>
                              setIntroSecInput(Number(e.target.value) || 0)
                            }
                            className="w-full rounded-lg border border-white/10 bg-black/40 px-2.5 py-1.5 text-white outline-none"
                          />
                        </div>
                        <div>
                          <label className="mb-1 block text-zinc-400">
                            片尾 (秒)
                          </label>
                          <input
                            type="number"
                            min={0}
                            max={300}
                            value={outroSecInput}
                            onChange={(e) =>
                              setOutroSecInput(Number(e.target.value) || 0)
                            }
                            className="w-full rounded-lg border border-white/10 bg-black/40 px-2.5 py-1.5 text-white outline-none"
                          />
                        </div>
                      </div>
                      <div className="mt-3 flex justify-end gap-2">
                        <button
                          type="button"
                          onClick={() => {
                            setIntroSecInput(0);
                            setOutroSecInput(0);
                            void saveSeriesSkip(item.Id, 0, 0);
                            setShowSkipEditor(false);
                          }}
                          className="rounded-lg px-2.5 py-1 text-xs text-zinc-400 hover:text-white"
                        >
                          重置
                        </button>
                        <button
                          type="button"
                          onClick={() => {
                            void saveSeriesSkip(
                              item.Id,
                              introSecInput,
                              outroSecInput
                            );
                            setShowSkipEditor(false);
                          }}
                          className="rounded-lg bg-white px-3 py-1 text-xs font-semibold text-zinc-950 hover:bg-zinc-200"
                        >
                          保存
                        </button>
                      </div>
                    </div>
                  )}
                </div>
              )}
            </div>
          </div>
        </div>
      </div>

      {/* Series Seasons & Episodes */}
      {item.Type === "Series" && (
        <section className="mt-6 px-8">
          {seasons.length > 0 && (
            <div className="mb-5 flex items-center gap-1.5 overflow-x-auto pb-1 no-scrollbar">
              {seasons.map((s) => {
                const active = s.Id === selectedSeasonId;
                return (
                  <button
                    key={s.Id}
                    type="button"
                    onClick={() => void handleSelectSeason(s.Id)}
                    className={`flex-shrink-0 rounded-full px-3.5 py-1.5 text-xs font-medium transition-colors ${
                      active
                        ? "bg-white text-zinc-950"
                        : "bg-white/[0.05] text-zinc-400 hover:bg-white/[0.1] hover:text-zinc-200"
                    }`}
                  >
                    {s.Name}
                  </button>
                );
              })}
            </div>
          )}

          {episodesLoading ? (
            <div className="flex h-40 items-center justify-center">
              <Loader2 className="h-5 w-5 animate-spin text-zinc-500" />
            </div>
          ) : (
            <div className="grid grid-cols-1 gap-4 sm:grid-cols-2 lg:grid-cols-3 xl:grid-cols-4">
              {episodes.map((ep) => {
                const still = ep.ImageTags?.Primary
                  ? embyImageUrl(
                      activeServerId,
                      ep.Id,
                      "Primary",
                      ep.ImageTags.Primary,
                      560
                    )
                  : backdrop;
                const epPct =
                  ep.UserData?.PlaybackPositionTicks && ep.RunTimeTicks
                    ? Math.min(
                        100,
                        (ep.UserData.PlaybackPositionTicks / ep.RunTimeTicks) *
                          100
                      )
                    : 0;
                return (
                  <div
                    key={ep.Id}
                    onClick={() =>
                      void playMedia(ep, { episodeQueue: episodes, seasons })
                    }
                    className="group cursor-pointer overflow-hidden rounded-xl border border-white/[0.06] bg-white/[0.02] transition-all hover:border-white/18 hover:bg-white/[0.04]"
                  >
                    <div className="relative aspect-video w-full overflow-hidden bg-zinc-900">
                      {still && (
                        <img
                          src={still}
                          alt={ep.Name}
                          loading="lazy"
                          className="h-full w-full object-cover transition-transform duration-300 group-hover:scale-[1.03]"
                        />
                      )}
                      <div className="absolute inset-0 flex items-center justify-center bg-black/25 opacity-0 transition-opacity group-hover:opacity-100">
                        <span className="flex h-10 w-10 items-center justify-center rounded-full bg-white/95 text-zinc-950 shadow-lg">
                          <Play className="ml-0.5 h-4 w-4 fill-zinc-950" />
                        </span>
                      </div>
                      {ep.UserData?.Played && epPct === 0 && (
                        <span className="absolute right-2 top-2 flex h-5 w-5 items-center justify-center rounded-full bg-black/65 text-zinc-100 ring-1 ring-white/15 backdrop-blur-md">
                          <Check className="h-3 w-3 stroke-[2.5]" />
                        </span>
                      )}
                      {epPct > 0 && (
                        <div className="absolute inset-x-0 bottom-0 h-1 bg-black/65">
                          <div
                            className="h-full bg-white/90"
                            style={{ width: `${epPct}%` }}
                          />
                        </div>
                      )}
                    </div>

                    <div className="p-3">
                      <div className="flex items-center justify-between gap-2">
                        <span className="truncate text-[12.5px] font-medium text-zinc-100">
                          {ep.IndexNumber != null ? `${ep.IndexNumber}. ` : ""}
                          {ep.Name}
                        </span>
                        <div className="flex flex-shrink-0 items-center gap-1.5">
                          {ep.RunTimeTicks && (
                            <span className="text-[11px] tabular-nums text-zinc-500">
                              {formatDurationTicks(ep.RunTimeTicks)}
                            </span>
                          )}
                          {(() => {
                            const epDl = downloads.find(
                              (d) =>
                                d.serverId === activeServerId &&
                                d.itemId === ep.Id
                            );
                            return (
                              <button
                                type="button"
                                onClick={(e) => {
                                  e.stopPropagation();
                                  if (epDl) {
                                    navigate({ kind: "downloads" });
                                  } else {
                                    void enqueueDownload(ep.Id);
                                  }
                                }}
                                className="rounded p-1 text-zinc-500 transition-colors hover:bg-white/10 hover:text-white"
                                title={
                                  epDl?.status === "completed"
                                    ? "已离线缓存"
                                    : "离线缓存本集"
                                }
                              >
                                {epDl?.status === "completed" ? (
                                  <Check className="h-3 w-3 text-emerald-400" />
                                ) : (
                                  <Download className="h-3 w-3" />
                                )}
                              </button>
                            );
                          })()}
                        </div>
                      </div>
                      {ep.Overview && (
                        <p className="mt-1 line-clamp-2 text-[11.5px] leading-relaxed text-zinc-500">
                          {ep.Overview}
                        </p>
                      )}
                    </div>
                  </div>
                );
              })}
            </div>
          )}
        </section>
      )}

      {/* BoxSet Collection Items */}
      {item.Type === "BoxSet" && collectionItems.length > 0 && (
        <section className="mt-8 px-8">
          <h2 className="mb-4 text-[15px] font-semibold text-zinc-200">
            合集影片 ({collectionItems.length})
          </h2>
          <div className="grid grid-cols-2 gap-4 sm:grid-cols-4 md:grid-cols-5 lg:grid-cols-6">
            {collectionItems.map((ci) => {
              const cp = resolvePosterUrl(activeServerId, ci, 360);
              return (
                <button
                  key={ci.Id}
                  type="button"
                  onClick={() => navigate({ kind: "detail", itemId: ci.Id })}
                  className="group text-left"
                >
                  <div className="aspect-[2/3] overflow-hidden rounded-xl bg-[#16161d] ring-1 ring-white/[0.08] transition-transform duration-200 group-hover:scale-[1.02] group-hover:ring-white/25">
                    {cp && (
                      <img
                        src={cp}
                        alt={ci.Name}
                        loading="lazy"
                        className="h-full w-full object-cover"
                      />
                    )}
                  </div>
                  <div className="mt-2 truncate text-xs font-medium text-zinc-200 group-hover:text-white">
                    {ci.Name}
                  </div>
                  {ci.ProductionYear && (
                    <div className="text-[11px] text-zinc-500">
                      {ci.ProductionYear}
                    </div>
                  )}
                </button>
              );
            })}
          </div>
        </section>
      )}

      {/* Cast & Crew */}
      {item.People && item.People.length > 0 && (
        <section className="mt-10 px-8">
          <h2 className="mb-4 text-[15px] font-semibold text-zinc-200">
            演职员
          </h2>
          <div className="flex gap-5 overflow-x-auto pb-2 no-scrollbar">
            {item.People.slice(0, 18).map((person, idx) => {
              const avatar =
                person.Id && person.PrimaryImageTag
                  ? embyImageUrl(
                      activeServerId,
                      person.Id,
                      "Primary",
                      person.PrimaryImageTag,
                      220
                    )
                  : null;
              return (
                <button
                  key={`${person.Name}_${idx}`}
                  type="button"
                  onClick={() => {
                    if (!person.Id) return;
                    setActivePersonModal({
                      id: person.Id,
                      name: person.Name,
                      role: person.Role,
                      loading: true,
                      credits: [],
                    });
                    void invoke<EmbyMediaItem[]>("fetch_person_credits", {
                      serverId: activeServerId,
                      personId: person.Id,
                    })
                      .then((credits) => {
                        setActivePersonModal((prev) =>
                          prev && prev.id === person.Id
                            ? { ...prev, loading: false, credits }
                            : prev
                        );
                      })
                      .catch((err) => {
                        showToast(`加载演职员作品失败: ${String(err)}`);
                        setActivePersonModal((prev) =>
                          prev && prev.id === person.Id
                            ? { ...prev, loading: false }
                            : prev
                        );
                      });
                  }}
                  className="group w-20 flex-shrink-0 text-center"
                  title={person.Id ? `查看 ${person.Name} 的相关作品` : undefined}
                >
                  <div className="mx-auto h-18 w-18 overflow-hidden rounded-full bg-white/[0.04] ring-1 ring-white/[0.08] transition-all group-hover:scale-105 group-hover:ring-white/30">
                    {avatar ? (
                      <img
                        src={avatar}
                        alt={person.Name}
                        loading="lazy"
                        className="h-full w-full object-cover"
                      />
                    ) : (
                      <div className="flex h-full w-full items-center justify-center text-zinc-600">
                        <User className="h-6 w-6" />
                      </div>
                    )}
                  </div>
                  <div className="mt-2 truncate text-xs font-medium text-zinc-300 group-hover:text-white">
                    {person.Name}
                  </div>
                  {person.Role && (
                    <div className="truncate text-[11px] text-zinc-500">
                      {person.Role}
                    </div>
                  )}
                </button>
              );
            })}
          </div>
        </section>
      )}

      {/* Similar Recommendations */}
      {similarItems.length > 0 && (
        <section className="mt-10 px-8">
          <h2 className="mb-4 text-[15px] font-semibold text-zinc-200">
            相似影片推荐
          </h2>
          <div className="flex gap-4 overflow-x-auto pb-2 no-scrollbar">
            {similarItems.map((sim) => {
              const sp = resolvePosterUrl(activeServerId, sim, 320);
              return (
                <button
                  key={sim.Id}
                  type="button"
                  onClick={() => navigate({ kind: "detail", itemId: sim.Id })}
                  className="group w-34 flex-shrink-0 text-left"
                >
                  <div className="aspect-[2/3] overflow-hidden rounded-xl bg-[#16161d] ring-1 ring-white/[0.08] transition-transform duration-200 group-hover:scale-[1.03] group-hover:ring-white/25">
                    {sp && (
                      <img
                        src={sp}
                        alt={sim.Name}
                        loading="lazy"
                        className="h-full w-full object-cover"
                      />
                    )}
                  </div>
                  <div className="mt-2 truncate text-xs font-medium text-zinc-200 group-hover:text-white">
                    {sim.Name}
                  </div>
                  <div className="text-[11px] text-zinc-500">
                    {sim.ProductionYear ?? ""}
                    {sim.CommunityRating
                      ? ` · ★ ${sim.CommunityRating.toFixed(1)}`
                      : ""}
                  </div>
                </button>
              );
            })}
          </div>
        </section>
      )}

      {/* Person Credits Modal */}
      {activePersonModal && (
        <div
          onClick={() => setActivePersonModal(null)}
          className="fixed inset-0 z-50 flex items-center justify-center bg-black/70 p-4 backdrop-blur-sm"
        >
          <div
            onClick={(e) => e.stopPropagation()}
            className="surface-modal flex max-h-[78vh] w-full max-w-3xl flex-col overflow-hidden rounded-2xl"
          >
            <div className="flex items-center justify-between border-b border-white/[0.07] px-5 py-4">
              <div>
                <h3 className="text-sm font-semibold text-white">
                  {activePersonModal.name} 的库内作品
                </h3>
                {activePersonModal.role && (
                  <p className="mt-0.5 text-xs text-zinc-400">
                    饰演 / 职位：{activePersonModal.role}
                  </p>
                )}
              </div>
              <button
                type="button"
                onClick={() => setActivePersonModal(null)}
                className="rounded-lg p-1.5 text-zinc-500 hover:bg-white/[0.08] hover:text-white"
              >
                <X className="h-4 w-4" />
              </button>
            </div>
            <div className="flex-1 overflow-y-auto p-5">
              {activePersonModal.loading ? (
                <div className="flex h-40 items-center justify-center">
                  <Loader2 className="h-5 w-5 animate-spin text-zinc-500" />
                </div>
              ) : activePersonModal.credits.length === 0 ? (
                <div className="py-14 text-center text-xs text-zinc-500">
                  当前媒体服暂未收录该演职员的其他影片
                </div>
              ) : (
                <div className="grid grid-cols-3 gap-4 sm:grid-cols-4 md:grid-cols-5">
                  {activePersonModal.credits.map((cr) => {
                    const cp = resolvePosterUrl(activeServerId, cr, 300);
                    return (
                      <button
                        key={cr.Id}
                        type="button"
                        onClick={() => {
                          setActivePersonModal(null);
                          navigate({ kind: "detail", itemId: cr.Id });
                        }}
                        className="group text-left"
                      >
                        <div className="aspect-[2/3] overflow-hidden rounded-xl bg-[#16161d] ring-1 ring-white/[0.08] transition-transform duration-200 group-hover:scale-[1.03] group-hover:ring-white/25">
                          {cp && (
                            <img
                              src={cp}
                              alt={cr.Name}
                              loading="lazy"
                              className="h-full w-full object-cover"
                            />
                          )}
                        </div>
                        <div className="mt-1.5 truncate text-xs font-medium text-zinc-200 group-hover:text-white">
                          {cr.Name}
                        </div>
                        {cr.ProductionYear && (
                          <div className="text-[11px] text-zinc-500">
                            {cr.ProductionYear}
                          </div>
                        )}
                      </button>
                    );
                  })}
                </div>
              )}
            </div>
          </div>
        </div>
      )}
    </div>
  );
};
