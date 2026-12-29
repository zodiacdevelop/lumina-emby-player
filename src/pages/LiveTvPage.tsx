import React, { useEffect, useMemo, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import {
  Copy,
  FolderOpen,
  Heart,
  Loader2,
  Play,
  Plus,
  Radio,
  RefreshCw,
  Search,
  Trash2,
  Tv,
  X,
} from "lucide-react";
import { useShallow } from "zustand/react/shallow";
import { useAppStore } from "../stores/useAppStore";
import { IS_MACOS } from "../utils/platform";
import type { LiveChannel } from "../types/emby";
import {
  ContextMenu,
  type ContextMenuEntry,
} from "../components/common/ContextMenu";

export const LiveTvPage: React.FC = () => {
  const {
    servers,
    activeServerId,
    liveSubscriptions,
    liveChannels,
    liveGroups,
    addOrRefreshIptvSubscription,
    removeIptvSubscription,
    toggleIptvFavorite,
    refreshIptvEpg,
    playLiveChannel,
    playDirectLiveUrl,
    showToast,
  } = useAppStore(
    useShallow((s) => ({
      servers: s.servers,
      activeServerId: s.activeServerId,
      liveSubscriptions: s.liveSubscriptions,
      liveChannels: s.liveChannels,
      liveGroups: s.liveGroups,
      addOrRefreshIptvSubscription: s.addOrRefreshIptvSubscription,
      removeIptvSubscription: s.removeIptvSubscription,
      toggleIptvFavorite: s.toggleIptvFavorite,
      refreshIptvEpg: s.refreshIptvEpg,
      playLiveChannel: s.playLiveChannel,
      playDirectLiveUrl: s.playDirectLiveUrl,
      showToast: s.showToast,
    }))
  );

  const [selectedGroup, setSelectedGroup] = useState<string>("__all");
  const [searchQuery, setSearchQuery] = useState("");
  const [showAddModal, setShowAddModal] = useState(false);
  const [showDirectBar, setShowDirectBar] = useState(false);
  const [directUrl, setDirectUrl] = useState("");
  const [refreshingId, setRefreshingId] = useState<string | null>(null);
  const [channelMenu, setChannelMenu] = useState<{
    x: number;
    y: number;
    channel: LiveChannel;
  } | null>(null);

  // Add subscription modal form
  const [subKind, setSubKind] = useState<"url" | "file" | "emby_livetv">("url");
  const [subName, setSubName] = useState("");
  const [subSource, setSubSource] = useState("");
  const [subEpgUrl, setSubEpgUrl] = useState("");
  const [submitting, setSubmitting] = useState(false);

  useEffect(() => {
    if (!showAddModal) return;
    const onKeyDown = (e: KeyboardEvent) => {
      if (e.key === "Escape" && !submitting) {
        e.preventDefault();
        setShowAddModal(false);
      }
    };
    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, [showAddModal, submitting]);

  const favoriteCount = useMemo(
    () => liveChannels.filter((c) => c.isFavorite).length,
    [liveChannels]
  );

  const filteredChannels = useMemo(() => {
    const kw = searchQuery.trim().toLowerCase();
    return liveChannels.filter((ch) => {
      if (selectedGroup === "__fav" && !ch.isFavorite) return false;
      if (
        selectedGroup !== "__all" &&
        selectedGroup !== "__fav" &&
        ch.group !== selectedGroup
      ) {
        return false;
      }
      if (!kw) return true;
      return (
        ch.name.toLowerCase().includes(kw) ||
        ch.group.toLowerCase().includes(kw) ||
        (ch.epg?.nowTitle.toLowerCase().includes(kw) ?? false)
      );
    });
  }, [liveChannels, selectedGroup, searchQuery]);

  const handlePickLocalPlaylist = async () => {
    const picked = await invoke<string | null>("pick_local_playlist_file");
    if (picked) {
      setSubSource(picked);
      if (!subName.trim()) {
        const fname = picked.split(/[\\/]/).pop()?.replace(/\.[^.]+$/, "") ?? "";
        setSubName(fname);
      }
    }
  };

  const handleAddSubmit = async (e: React.FormEvent) => {
    e.preventDefault();
    const targetSrc =
      subKind === "emby_livetv"
        ? subSource || activeServerId || servers[0]?.id || ""
        : subSource.trim();

    if (!targetSrc) {
      showToast("请填写或选择直播源地址");
      return;
    }

    setSubmitting(true);
    try {
      await addOrRefreshIptvSubscription({
        name:
          subName.trim() ||
          (subKind === "emby_livetv" ? "媒体服电视直播" : "M3U 直播源"),
        kind: subKind,
        sourceUrlOrPath: targetSrc,
        epgUrl: subEpgUrl.trim() || null,
      });
      setShowAddModal(false);
      setSubName("");
      setSubSource("");
      setSubEpgUrl("");
    } catch (err) {
      showToast(`导入直播源失败: ${String(err)}`);
    } finally {
      setSubmitting(false);
    }
  };

  const handleRefreshSub = async (subId: string) => {
    const sub = liveSubscriptions.find((s) => s.id === subId);
    if (!sub) return;
    setRefreshingId(subId);
    try {
      await addOrRefreshIptvSubscription({
        existingId: sub.id,
        name: sub.name,
        kind: sub.kind as "url" | "file" | "emby_livetv",
        sourceUrlOrPath: sub.sourceUrlOrPath,
        epgUrl: sub.epgUrl ?? null,
      });
    } catch (err) {
      showToast(`刷新失败: ${String(err)}`);
    } finally {
      setRefreshingId(null);
    }
  };

  return (
    <div className="px-8 pt-14 pb-16">
      {/* Header */}
      <div className="flex flex-wrap items-end justify-between gap-4">
        <div>
          <h1 className="text-xl font-bold tracking-tight text-white">
            电视直播
          </h1>
          <p className="mt-1 text-xs text-zinc-400">
            支持 M3U / TXT 订阅源、同名频道多线路聚合、XMLTV 节目单及 IPv6 /
            内网智能直连
          </p>
        </div>

        <div className="flex flex-wrap items-center gap-2">
          <button
            type="button"
            onClick={() => setShowDirectBar((v) => !v)}
            className="rounded-full border border-white/10 bg-white/[0.04] px-3.5 py-1.5 text-xs font-medium text-zinc-200 transition-colors hover:bg-white/[0.09] hover:text-white"
          >
            单链直播
          </button>

          {liveSubscriptions.some((s) => s.epgUrl) && (
            <button
              type="button"
              onClick={() => void refreshIptvEpg()}
              className="inline-flex items-center gap-1.5 rounded-full border border-white/10 bg-white/[0.04] px-3.5 py-1.5 text-xs font-medium text-zinc-200 transition-colors hover:bg-white/[0.09] hover:text-white"
            >
              <RefreshCw className="h-3 w-3" />
              <span>刷新节目单</span>
            </button>
          )}

          <button
            type="button"
            onClick={() => setShowAddModal(true)}
            className="inline-flex items-center gap-1.5 rounded-full bg-white px-4 py-1.5 text-xs font-semibold text-zinc-950 transition-colors hover:bg-zinc-200"
          >
            <Plus className="h-3.5 w-3.5" />
            <span>添加直播源</span>
          </button>
        </div>
      </div>

      {/* Quick Direct Stream URL Bar */}
      {showDirectBar && (
        <form
          onSubmit={(e) => {
            e.preventDefault();
            if (directUrl.trim()) {
              void playDirectLiveUrl(directUrl.trim());
            }
          }}
          className="mt-4 flex items-center gap-2 rounded-xl border border-white/[0.07] bg-[#121217] p-2.5"
        >
          <input
            type="text"
            placeholder="粘贴 .m3u8 / .flv / .ts / rtsp:// 直播流地址即点即播"
            value={directUrl}
            onChange={(e) => setDirectUrl(e.target.value)}
            className="flex-1 bg-transparent px-2.5 py-1 text-xs text-white placeholder-zinc-500 outline-none"
          />
          <button
            type="submit"
            className="inline-flex items-center gap-1.5 rounded-lg bg-white px-3.5 py-1.5 text-xs font-semibold text-zinc-950 hover:bg-zinc-200"
          >
            <Play className="h-3 w-3 fill-zinc-950" />
            <span>立即播放</span>
          </button>
        </form>
      )}

      {/* Active Subscriptions Strip */}
      {liveSubscriptions.length > 0 && (
        <div className="mt-5 flex flex-wrap items-center gap-2">
          {liveSubscriptions.map((sub) => (
            <div
              key={sub.id}
              className="inline-flex items-center gap-2 rounded-lg border border-white/[0.07] bg-[#121217] px-3 py-1.5 text-xs text-zinc-300"
            >
              <Radio className="h-3 w-3 text-emerald-400" />
              <span className="font-medium text-zinc-100">{sub.name}</span>
              <span className="text-zinc-500">{sub.channelCount} 台</span>
              <button
                type="button"
                onClick={() => void handleRefreshSub(sub.id)}
                className="rounded p-1 text-zinc-400 hover:bg-white/[0.08] hover:text-white"
                title="重新拉取直播源"
              >
                <RefreshCw
                  className={`h-3 w-3 ${
                    refreshingId === sub.id ? "animate-spin text-white" : ""
                  }`}
                />
              </button>
              <button
                type="button"
                onClick={() => void removeIptvSubscription(sub.id)}
                className="rounded p-1 text-zinc-500 hover:bg-rose-500/15 hover:text-rose-300"
                title="删除此源"
              >
                <Trash2 className="h-3 w-3" />
              </button>
            </div>
          ))}
        </div>
      )}

      {/* Empty State */}
      {liveChannels.length === 0 ? (
        <div className="mt-12 flex flex-col items-center justify-center rounded-2xl border border-white/[0.06] bg-[#121217] py-20 text-center">
          <Tv className="mb-3 h-7 w-7 text-zinc-500" />
          <div className="text-sm font-semibold text-zinc-200">
            尚未配置电视直播源
          </div>
          <p className="mt-1.5 max-w-md text-xs leading-relaxed text-zinc-500">
            支持导入在线 M3U / TXT 订阅链接、本地直播列表文件，或直接接入
            Emby / Jellyfin 服务端的 Live TV 频道。内置 4K HLG HDR 硬解与 IPv6
            自动直连分流。
          </p>
          <button
            type="button"
            onClick={() => setShowAddModal(true)}
            className="mt-5 inline-flex items-center gap-1.5 rounded-full bg-white px-5 py-2 text-xs font-semibold text-zinc-950 transition-colors hover:bg-zinc-200"
          >
            <Plus className="h-3.5 w-3.5" />
            <span>添加第一个直播源</span>
          </button>
        </div>
      ) : (
        <>
          {/* Filter Groups & Search Bar */}
          <div className="mt-6 flex flex-wrap items-center justify-between gap-3">
            <div className="flex flex-1 items-center gap-1.5 overflow-x-auto pb-1 no-scrollbar">
              <GroupTab
                active={selectedGroup === "__all"}
                label={`全部 (${liveChannels.length})`}
                onClick={() => setSelectedGroup("__all")}
              />
              {favoriteCount > 0 && (
                <GroupTab
                  active={selectedGroup === "__fav"}
                  label={`收藏 (${favoriteCount})`}
                  onClick={() => setSelectedGroup("__fav")}
                />
              )}
              {liveGroups.map((grp) => (
                <GroupTab
                  key={grp}
                  active={selectedGroup === grp}
                  label={grp}
                  onClick={() => setSelectedGroup(grp)}
                />
              ))}
            </div>

            <div className="relative w-56 flex-shrink-0">
              <Search className="pointer-events-none absolute left-3 top-1/2 h-3.5 w-3.5 -translate-y-1/2 text-zinc-500" />
              <input
                type="text"
                placeholder="筛选频道或节目..."
                value={searchQuery}
                onChange={(e) => setSearchQuery(e.target.value)}
                className="w-full rounded-full border border-white/10 bg-[#121217] py-1.5 pl-8 pr-3 text-xs text-white placeholder-zinc-500 outline-none focus:border-white/25"
              />
            </div>
          </div>

          {/* Channel Cards Grid */}
          <div className="mt-5 grid grid-cols-1 gap-3 sm:grid-cols-2 lg:grid-cols-3 xl:grid-cols-4">
            {filteredChannels.map((ch) => (
              <ChannelCard
                key={ch.id}
                channel={ch}
                onPlay={() => void playLiveChannel(ch, 0, filteredChannels)}
                onToggleFav={() => void toggleIptvFavorite(ch.id)}
                onContextMenu={(e) => {
                  e.preventDefault();
                  e.stopPropagation();
                  setChannelMenu({ x: e.clientX, y: e.clientY, channel: ch });
                }}
              />
            ))}
          </div>
        </>
      )}

      {/* Add Subscription Modal */}
      {showAddModal && (
        <div
          onClick={() => {
            if (!submitting) setShowAddModal(false);
          }}
          className="fixed inset-0 z-50 flex items-center justify-center bg-black/75 p-4 backdrop-blur-sm"
        >
          <div
            onClick={(e) => e.stopPropagation()}
            className="surface-modal relative w-full max-w-md rounded-2xl p-6"
          >
            <button
              type="button"
              onClick={() => setShowAddModal(false)}
              className="absolute right-4 top-4 rounded-lg p-1.5 text-zinc-500 hover:bg-white/[0.06] hover:text-zinc-200"
            >
              <X className="h-4 w-4" />
            </button>

            <h2 className="text-base font-semibold text-white">添加直播源</h2>
            <p className="mt-1 text-xs text-zinc-400">
              同名频道将自动合并为多线路备用源
            </p>

            <div className="mt-4 grid grid-cols-3 gap-1 rounded-lg bg-black/40 p-1 text-xs">
              <button
                type="button"
                onClick={() => {
                  setSubKind("url");
                  setSubSource("");
                }}
                className={`rounded-md py-1.5 font-medium transition-colors ${
                  subKind === "url"
                    ? "bg-white/[0.12] text-white"
                    : "text-zinc-400 hover:text-zinc-200"
                }`}
              >
                在线订阅链接
              </button>
              <button
                type="button"
                onClick={() => {
                  setSubKind("file");
                  setSubSource("");
                }}
                className={`rounded-md py-1.5 font-medium transition-colors ${
                  subKind === "file"
                    ? "bg-white/[0.12] text-white"
                    : "text-zinc-400 hover:text-zinc-200"
                }`}
              >
                本地列表文件
              </button>
              <button
                type="button"
                onClick={() => {
                  setSubKind("emby_livetv");
                  setSubSource(activeServerId ?? servers[0]?.id ?? "");
                }}
                className={`rounded-md py-1.5 font-medium transition-colors ${
                  subKind === "emby_livetv"
                    ? "bg-white/[0.12] text-white"
                    : "text-zinc-400 hover:text-zinc-200"
                }`}
              >
                媒体服 LiveTV
              </button>
            </div>

            <form onSubmit={handleAddSubmit} className="mt-4 space-y-3.5 text-xs">
              <div>
                <label className="mb-1.5 block text-zinc-400">名称备注</label>
                <input
                  type="text"
                  placeholder="例如：IPv6 高清直播"
                  value={subName}
                  onChange={(e) => setSubName(e.target.value)}
                  className="w-full rounded-lg border border-white/10 bg-black/35 px-3 py-2 text-white placeholder-zinc-600 outline-none focus:border-white/30"
                />
              </div>

              {subKind === "url" && (
                <div>
                  <label className="mb-1.5 block text-zinc-400">
                    M3U / TXT 订阅地址
                  </label>
                  <input
                    type="text"
                    placeholder="https://example.com/iptv.m3u"
                    value={subSource}
                    onChange={(e) => setSubSource(e.target.value)}
                    className="w-full rounded-lg border border-white/10 bg-black/35 px-3 py-2 text-white placeholder-zinc-600 outline-none focus:border-white/30"
                  />
                </div>
              )}

              {subKind === "file" && (
                <div>
                  <label className="mb-1.5 block text-zinc-400">
                    本地 M3U / M3U8 / TXT 文件
                  </label>
                  <div className="flex gap-2">
                    <input
                      type="text"
                      placeholder={
                        IS_MACOS
                          ? "/Users/you/Downloads/channels.m3u"
                          : "C:\\path\\to\\channels.m3u"
                      }
                      value={subSource}
                      onChange={(e) => setSubSource(e.target.value)}
                      className="flex-1 rounded-lg border border-white/10 bg-black/35 px-3 py-2 text-white placeholder-zinc-600 outline-none focus:border-white/30"
                    />
                    <button
                      type="button"
                      onClick={() => void handlePickLocalPlaylist()}
                      className="inline-flex items-center gap-1.5 rounded-lg border border-white/10 bg-white/[0.06] px-3 py-2 text-zinc-200 hover:bg-white/[0.12]"
                    >
                      <FolderOpen className="h-3.5 w-3.5" />
                      <span>浏览</span>
                    </button>
                  </div>
                </div>
              )}

              {subKind === "emby_livetv" && (
                <div>
                  <label className="mb-1.5 block text-zinc-400">
                    选择已连接的 Emby / Jellyfin 服务器
                  </label>
                  {servers.length === 0 ? (
                    <div className="rounded-lg border border-white/10 bg-black/30 p-3 text-zinc-500">
                      请先在侧边栏添加至少一个媒体服务器
                    </div>
                  ) : (
                    <select
                      value={subSource || activeServerId || servers[0]?.id}
                      onChange={(e) => setSubSource(e.target.value)}
                      className="w-full rounded-lg border border-white/10 bg-zinc-900 px-3 py-2 text-white outline-none"
                    >
                      {servers.map((s) => (
                        <option key={s.id} value={s.id}>
                          {s.name} ({s.username})
                        </option>
                      ))}
                    </select>
                  )}
                </div>
              )}

              {subKind !== "emby_livetv" && (
                <div>
                  <label className="mb-1.5 block text-zinc-400">
                    XMLTV 节目单地址（可选，若 M3U 内已含将自动识别）
                  </label>
                  <input
                    type="text"
                    placeholder="https://example.com/epg.xml"
                    value={subEpgUrl}
                    onChange={(e) => setSubEpgUrl(e.target.value)}
                    className="w-full rounded-lg border border-white/10 bg-black/35 px-3 py-2 text-white placeholder-zinc-600 outline-none focus:border-white/30"
                  />
                </div>
              )}

              <div className="pt-2">
                <button
                  type="submit"
                  disabled={submitting}
                  className="flex w-full items-center justify-center gap-2 rounded-lg bg-white py-2.5 font-semibold text-zinc-950 transition-colors hover:bg-zinc-200 disabled:opacity-50"
                >
                  {submitting && <Loader2 className="h-3.5 w-3.5 animate-spin" />}
                  <span>{submitting ? "正在解析频道..." : "确认导入"}</span>
                </button>
              </div>
            </form>
          </div>
        </div>
      )}

      {channelMenu && (
        <ContextMenu
          x={channelMenu.x}
          y={channelMenu.y}
          entries={(() => {
            const ch = channelMenu.channel;
            const entries: ContextMenuEntry[] = [
              {
                id: "play_ch",
                label: `播放 ${ch.name}`,
                icon: <Play className="h-3.5 w-3.5" />,
                onSelect: () => void playLiveChannel(ch, 0, filteredChannels),
              },
            ];
            if (ch.sources.length > 1) {
              entries.push({ kind: "header", id: "hdr_src", label: "切换备用线路" });
              ch.sources.forEach((src, idx) => {
                entries.push({
                  id: `src_${idx}`,
                  label: src.label,
                  icon: <Radio className="h-3.5 w-3.5" />,
                  onSelect: () =>
                    void playLiveChannel(ch, idx, filteredChannels),
                });
              });
            }
            entries.push({ kind: "divider", id: "d1" });
            entries.push({
              id: "fav_ch",
              label: ch.isFavorite ? "取消收藏频道" : "加入收藏频道",
              icon: (
                <Heart
                  className={`h-3.5 w-3.5 ${ch.isFavorite ? "fill-white" : ""}`}
                />
              ),
              onSelect: () => void toggleIptvFavorite(ch.id),
            });
            if (ch.sources[0]?.url) {
              entries.push({
                id: "copy_live_url",
                label: "复制直播流地址",
                icon: <Copy className="h-3.5 w-3.5" />,
                onSelect: () => {
                  void navigator.clipboard?.writeText(ch.sources[0].url);
                  showToast("已复制直播源 URL");
                },
              });
            }
            return entries;
          })()}
          onClose={() => setChannelMenu(null)}
        />
      )}
    </div>
  );
};

const GroupTab: React.FC<{
  active: boolean;
  label: string;
  onClick: () => void;
}> = ({ active, label, onClick }) => (
  <button
    type="button"
    onClick={onClick}
    className={`flex-shrink-0 rounded-full px-3.5 py-1.5 text-xs font-medium transition-colors ${
      active
        ? "bg-white text-zinc-950"
        : "border border-white/[0.07] bg-[#121217] text-zinc-400 hover:bg-white/[0.06] hover:text-zinc-200"
    }`}
  >
    {label}
  </button>
);

const ChannelCard: React.FC<{
  channel: LiveChannel;
  onPlay: () => void;
  onToggleFav: () => void;
  onContextMenu: (e: React.MouseEvent) => void;
}> = ({ channel, onPlay, onToggleFav, onContextMenu }) => {
  const hasIpv6 = channel.sources.some((s) => s.isIpv6);

  return (
    <div
      onClick={onPlay}
      onContextMenu={onContextMenu}
      className="group relative flex cursor-pointer flex-col justify-between rounded-xl border border-white/[0.06] bg-[#121217] p-3.5 transition-all hover:border-white/18 hover:bg-[#17171e]"
    >
      <div className="flex items-start justify-between gap-3">
        <div className="flex min-w-0 items-center gap-3">
          <div className="flex h-10 w-12 flex-shrink-0 items-center justify-center overflow-hidden rounded-lg bg-black/45 px-1.5 ring-1 ring-white/[0.07]">
            {channel.logoUrl ? (
              <img
                src={channel.logoUrl}
                alt={channel.name}
                loading="lazy"
                className="max-h-7 max-w-full object-contain"
                onError={(e) => {
                  (e.currentTarget as HTMLImageElement).style.display = "none";
                }}
              />
            ) : (
              <span className="truncate text-[11px] font-bold tracking-tight text-zinc-400">
                {channel.name.slice(0, 4)}
              </span>
            )}
          </div>

          <div className="min-w-0">
            <div className="truncate text-[13px] font-semibold text-zinc-100 group-hover:text-white">
              {channel.name}
            </div>
            <div className="mt-0.5 flex items-center gap-1.5 text-[10.5px] text-zinc-500">
              <span className="truncate">{channel.group}</span>
              {channel.sources.length > 1 && (
                <span className="rounded border border-white/10 px-1 text-[10px] text-zinc-400">
                  {channel.sources.length} 源
                </span>
              )}
              {hasIpv6 && (
                <span className="rounded border border-white/10 px-1 text-[10px] text-zinc-400">
                  IPv6
                </span>
              )}
            </div>
          </div>
        </div>

        <button
          type="button"
          onClick={(e) => {
            e.stopPropagation();
            onToggleFav();
          }}
          className={`rounded-lg p-1.5 transition-colors ${
            channel.isFavorite
              ? "text-white"
              : "text-zinc-600 opacity-0 group-hover:opacity-100 hover:bg-white/[0.06] hover:text-zinc-300"
          }`}
          title={channel.isFavorite ? "取消收藏" : "收藏频道"}
        >
          <Heart
            className={`h-3.5 w-3.5 ${channel.isFavorite ? "fill-white" : ""}`}
          />
        </button>
      </div>

      {channel.epg ? (
        <div className="mt-3 border-t border-white/[0.05] pt-2.5 text-[11px]">
          <div className="flex items-center justify-between gap-2 text-zinc-300">
            <span className="truncate font-medium">{channel.epg.nowTitle}</span>
            <span className="flex-shrink-0 tabular-nums text-[10px] text-zinc-500">
              {channel.epg.nowStartLabel}-{channel.epg.nowEndLabel}
            </span>
          </div>
          <div className="mt-1.5 h-0.5 w-full overflow-hidden rounded-full bg-white/10">
            <div
              style={{ width: `${channel.epg.progressPct}%` }}
              className="h-full bg-white/75"
            />
          </div>
          {channel.epg.nextTitle && (
            <div className="mt-1 truncate text-[10.5px] text-zinc-500">
              即将播出：{channel.epg.nextStartLabel} {channel.epg.nextTitle}
            </div>
          )}
        </div>
      ) : (
        <div className="mt-3 flex items-center justify-between border-t border-white/[0.04] pt-2 text-[10.5px] text-zinc-500">
          <span>点击即时直连</span>
          <Play className="h-3 w-3 text-zinc-500 transition-transform group-hover:translate-x-0.5 group-hover:text-white" />
        </div>
      )}
    </div>
  );
};
