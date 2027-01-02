import React, { useEffect, useMemo, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import {
  Film,
  FolderOpen,
  HardDrive,
  Info,
  Loader2,
  Play,
  Plus,
  RefreshCw,
  RotateCcw,
  Search,
  Server,
  Trash2,
  Tv,
  X,
} from "lucide-react";
import { useShallow } from "zustand/react/shallow";
import { useAppStore } from "../stores/useAppStore";
import {
  IS_MACOS,
  REVEAL_IN_FILE_MANAGER_LABEL,
} from "../utils/platform";
import {
  type ScrapedMediaGroup,
  type TmdbMatchCandidate,
  formatBytes,
  formatClock,
} from "../types/emby";
import {
  ContextMenu,
  type ContextMenuEntry,
} from "../components/common/ContextMenu";

export const ExternalSourcesPage: React.FC = () => {
  const {
    settings,
    externalSources,
    scrapedGroups,
    externalScanning,
    navigate,
    addExternalSource,
    removeExternalSource,
    rescanExternalSource,
    rescrapeExternalTmdb,
    playExternalMedia,
    showToast,
  } = useAppStore(
    useShallow((s) => ({
      settings: s.settings,
      externalSources: s.externalSources,
      scrapedGroups: s.scrapedGroups,
      externalScanning: s.externalScanning,
      navigate: s.navigate,
      addExternalSource: s.addExternalSource,
      removeExternalSource: s.removeExternalSource,
      rescanExternalSource: s.rescanExternalSource,
      rescrapeExternalTmdb: s.rescrapeExternalTmdb,
      playExternalMedia: s.playExternalMedia,
      showToast: s.showToast,
    }))
  );

  const [selectedSourceId, setSelectedSourceId] = useState<string>("__all");
  const [filterType, setFilterType] = useState<"all" | "movie" | "tv">("all");
  const [searchTerm, setSearchTerm] = useState("");
  const [showAddModal, setShowAddModal] = useState(false);
  const [groupMenu, setGroupMenu] = useState<{
    x: number;
    y: number;
    group: ScrapedMediaGroup;
  } | null>(null);

  // Add source form
  const [kind, setKind] = useState<
    "openlist" | "webdav" | "smb" | "local_or_smb"
  >("openlist");
  const [name, setName] = useState("");
  const [endpoint, setEndpoint] = useState("");
  const [username, setUsername] = useState("");
  const [password, setPassword] = useState("");

  useEffect(() => {
    if (!showAddModal) return;
    const onKeyDown = (e: KeyboardEvent) => {
      if (e.key === "Escape" && !externalScanning) {
        e.preventDefault();
        setShowAddModal(false);
      }
    };
    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, [showAddModal, externalScanning]);

  const filteredGroups = useMemo(() => {
    const kw = searchTerm.trim().toLowerCase();
    return scrapedGroups.filter((g) => {
      if (selectedSourceId !== "__all" && g.sourceId !== selectedSourceId) {
        return false;
      }
      if (filterType !== "all" && g.mediaType !== filterType) return false;
      if (!kw) return true;
      return (
        g.title.toLowerCase().includes(kw) ||
        g.cleanQueryTitle.toLowerCase().includes(kw) ||
        (g.originalTitle?.toLowerCase().includes(kw) ?? false)
      );
    });
  }, [scrapedGroups, selectedSourceId, filterType, searchTerm]);

  const handleBrowseFolder = async () => {
    const picked = await invoke<string | null>("pick_local_media_folder");
    if (picked) {
      setEndpoint(picked);
      if (!name.trim()) {
        const tail = picked.split(/[\\/]/).filter(Boolean).pop() ?? "";
        setName(tail);
      }
    }
  };

  const handleAddSubmit = async (e: React.FormEvent) => {
    e.preventDefault();
    if (!endpoint.trim()) {
      showToast("请输入存储服务地址或文件夹路径");
      return;
    }
    const needsAuth = kind !== "local_or_smb";
    try {
      await addExternalSource({
        name: name.trim(),
        kind,
        endpoint: endpoint.trim(),
        username: needsAuth ? username.trim() || null : null,
        password: needsAuth ? password || null : null,
      });
      setShowAddModal(false);
      setName("");
      setEndpoint("");
      setUsername("");
      setPassword("");
    } catch (err) {
      showToast(`挂载扫描失败: ${String(err)}`);
    }
  };

  return (
    <div className="px-8 pt-14 pb-16">
      {/* Header */}
      <div className="flex flex-wrap items-end justify-between gap-4">
        <div>
          <h1 className="text-xl font-bold tracking-tight text-white">
            挂载存储与刮削媒体库
          </h1>
          <p className="mt-1 text-xs text-zinc-400">
            原生支持 OpenList / Alist v3 极速直链、WebDAV、跨平台纯 Rust SMBv2/v3
            局域网共享与本地硬盘目录，内置文件名解析与 TMDB 海报刮削
          </p>
        </div>

        <div className="flex flex-wrap items-center gap-2">
          {scrapedGroups.length > 0 && (
            <button
              type="button"
              disabled={externalScanning}
              onClick={() => void rescrapeExternalTmdb()}
              className="inline-flex items-center gap-1.5 rounded-full border border-white/10 bg-white/[0.04] px-3.5 py-1.5 text-xs font-medium text-zinc-200 transition-colors hover:bg-white/[0.09] hover:text-white disabled:opacity-50"
              title={
                settings.tmdbApiKey
                  ? "使用已配置的 TMDB Key 匹配海报与中文简介"
                  : "需先在设置页填入 TMDB API Key"
              }
            >
              <RefreshCw
                className={`h-3 w-3 ${externalScanning ? "animate-spin" : ""}`}
              />
              <span>TMDB 海报刮削</span>
            </button>
          )}

          <button
            type="button"
            onClick={() => setShowAddModal(true)}
            className="inline-flex items-center gap-1.5 rounded-full bg-white px-4 py-1.5 text-xs font-semibold text-zinc-950 transition-colors hover:bg-zinc-200"
          >
            <Plus className="h-3.5 w-3.5" />
            <span>添加存储源</span>
          </button>
        </div>
      </div>

      {/* Mounted Storage Sources Strip */}
      {externalSources.length > 0 && (
        <div className="mt-5 flex flex-wrap items-center gap-2">
          {externalSources.map((src) => (
            <div
              key={src.id}
              className="inline-flex items-center gap-2 rounded-lg border border-white/[0.07] bg-[#121217] px-3 py-1.5 text-xs text-zinc-300"
            >
              {src.kind === "webdav" ? (
                <Server className="h-3.5 w-3.5 text-zinc-400" />
              ) : (
                <HardDrive className="h-3.5 w-3.5 text-zinc-400" />
              )}
              <span className="font-medium text-zinc-100">{src.name}</span>
              <span className="text-zinc-500">
                {src.kind === "openlist"
                  ? "OpenList v3"
                  : src.kind === "webdav"
                  ? "WebDAV"
                  : src.kind === "smb"
                  ? "SMB 2/3"
                  : "本地目录"}{" "}
                · {src.itemCount} 部
              </span>
              <button
                type="button"
                disabled={externalScanning}
                onClick={() => void rescanExternalSource(src.id)}
                className="rounded p-1 text-zinc-400 hover:bg-white/[0.08] hover:text-white"
                title="重新扫描文件"
              >
                <RefreshCw
                  className={`h-3 w-3 ${
                    externalScanning ? "animate-spin" : ""
                  }`}
                />
              </button>
              <button
                type="button"
                onClick={() => void removeExternalSource(src.id)}
                className="rounded p-1 text-zinc-500 hover:bg-rose-500/15 hover:text-rose-300"
                title="卸载此存储源"
              >
                <Trash2 className="h-3 w-3" />
              </button>
            </div>
          ))}
        </div>
      )}

      {externalSources.length === 0 ? (
        <div className="mt-12 flex flex-col items-center justify-center rounded-2xl border border-white/[0.06] bg-[#121217] py-20 text-center">
          <HardDrive className="mb-3 h-7 w-7 text-zinc-500" />
          <div className="text-sm font-semibold text-zinc-200">
            尚未挂载外部存储源
          </div>
          <p className="mt-1.5 max-w-md text-xs leading-relaxed text-zinc-500">
            无需经过 Emby 服务端，可直接挂载小雅 Alist / 群晖 WebDAV、家庭 NAS
            的 SMB 共享路径（如{" "}
            <code className="text-zinc-300">
              {IS_MACOS ? "/Volumes/Media" : "\\\\192.168.1.10\\Movies"}
            </code>
            ）或本地硬盘影库目录，自动聚合剧集分季并生成海报墙。
          </p>
          <button
            type="button"
            onClick={() => setShowAddModal(true)}
            className="mt-5 inline-flex items-center gap-1.5 rounded-full bg-white px-5 py-2 text-xs font-semibold text-zinc-950 transition-colors hover:bg-zinc-200"
          >
            <Plus className="h-3.5 w-3.5" />
            <span>挂载第一个目录或 WebDAV</span>
          </button>
        </div>
      ) : (
        <>
          {/* Filter Bar */}
          <div className="mt-6 flex flex-wrap items-center justify-between gap-3">
            <div className="flex flex-wrap items-center gap-1.5">
              <FilterChip
                active={selectedSourceId === "__all"}
                label="全部存储源"
                onClick={() => setSelectedSourceId("__all")}
              />
              {externalSources.map((s) => (
                <FilterChip
                  key={s.id}
                  active={selectedSourceId === s.id}
                  label={s.name}
                  onClick={() => setSelectedSourceId(s.id)}
                />
              ))}
              <span className="mx-1 h-3.5 w-px bg-white/10" />
              <FilterChip
                active={filterType === "all"}
                label="全部类型"
                onClick={() => setFilterType("all")}
              />
              <FilterChip
                active={filterType === "movie"}
                label="电影"
                onClick={() => setFilterType("movie")}
              />
              <FilterChip
                active={filterType === "tv"}
                label="剧集"
                onClick={() => setFilterType("tv")}
              />
            </div>

            <div className="relative w-56">
              <Search className="pointer-events-none absolute left-3 top-1/2 h-3.5 w-3.5 -translate-y-1/2 text-zinc-500" />
              <input
                type="text"
                placeholder="搜索影片..."
                value={searchTerm}
                onChange={(e) => setSearchTerm(e.target.value)}
                className="w-full rounded-full border border-white/10 bg-[#121217] py-1.5 pl-8 pr-3 text-xs text-white placeholder-zinc-500 outline-none focus:border-white/25"
              />
            </div>
          </div>

          {!settings.tmdbApiKey && scrapedGroups.length > 0 && (
            <div className="mt-4 flex items-center justify-between rounded-xl border border-white/[0.06] bg-white/[0.025] px-4 py-2.5 text-xs text-zinc-400">
              <span>
                当前使用本地文件名智能解析；在「设置」中填入 TMDB API Key
                后可自动拉取高清海报与中文剧情简介。
              </span>
              <button
                type="button"
                onClick={() => navigate({ kind: "settings" })}
                className="flex-shrink-0 font-medium text-white hover:underline"
              >
                前往配置
              </button>
            </div>
          )}

          {/* Poster Grid */}
          <div className="mt-6 grid grid-cols-2 gap-x-4 gap-y-6 sm:grid-cols-4 md:grid-cols-5 lg:grid-cols-6 xl:grid-cols-7">
            {filteredGroups.map((group) => (
              <ScrapedPosterCard
                key={group.id}
                group={group}
                onOpen={() =>
                  navigate({ kind: "sourceDetail", groupId: group.id })
                }
                onQuickPlay={() => void playExternalMedia(group.id)}
                onContextMenu={(e) => {
                  e.preventDefault();
                  e.stopPropagation();
                  setGroupMenu({ x: e.clientX, y: e.clientY, group });
                }}
              />
            ))}
          </div>
        </>
      )}

      {/* Add Storage Source Modal */}
      {showAddModal && (
        <div
          onClick={() => {
            if (!externalScanning) setShowAddModal(false);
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

            <h2 className="text-base font-semibold text-white">添加外部存储源</h2>
            <p className="mt-1 text-xs text-zinc-400">
              OpenList / Alist 原生 API 可毫秒级拉取目录树并直连网盘 302 CDN；SMB 2/3 支持跨端免挂载直连
            </p>

            <div className="mt-4 grid grid-cols-4 gap-1 rounded-lg bg-black/40 p-1 text-xs">
              {(
                [
                  { id: "openlist", label: "OpenList / Alist" },
                  { id: "webdav", label: "WebDAV" },
                  { id: "smb", label: "SMB 2/3" },
                  { id: "local_or_smb", label: "本地目录" },
                ] as const
              ).map((opt) => (
                <button
                  key={opt.id}
                  type="button"
                  onClick={() => {
                    setKind(opt.id);
                    setEndpoint("");
                  }}
                  className={`rounded-md py-1.5 font-medium transition-colors ${
                    kind === opt.id
                      ? "bg-white/[0.12] text-white"
                      : "text-zinc-400 hover:text-zinc-200"
                  }`}
                >
                  {opt.label}
                </button>
              ))}
            </div>

            <form onSubmit={handleAddSubmit} className="mt-4 space-y-3.5 text-xs">
              <div>
                <label className="mb-1.5 block text-zinc-400">
                  显示名称（可选）
                </label>
                <input
                  type="text"
                  placeholder={
                    kind === "openlist"
                      ? "例如：小雅 OpenList 4K 影库"
                      : kind === "webdav"
                      ? "例如：群晖 WebDAV"
                      : kind === "smb"
                      ? "例如：家庭 NAS SMB"
                      : "例如：本地 4K 原盘"
                  }
                  value={name}
                  onChange={(e) => setName(e.target.value)}
                  className="w-full rounded-lg border border-white/10 bg-black/35 px-3 py-2 text-white placeholder-zinc-600 outline-none focus:border-white/30"
                />
              </div>

              {kind !== "local_or_smb" ? (
                <>
                  <div>
                    <label className="mb-1.5 block text-zinc-400">
                      {kind === "openlist"
                        ? "OpenList / Alist 服务地址（可附带子路径）"
                        : kind === "smb"
                        ? "SMB 共享地址（smb://IP/共享名/子目录）"
                        : "WebDAV 目录 URL"}
                    </label>
                    <input
                      type="text"
                      placeholder={
                        kind === "openlist"
                          ? "http://192.168.1.10:5244/Movies"
                          : kind === "smb"
                          ? "smb://192.168.1.10/Media/Movies"
                          : "http://192.168.1.10:5244/dav/Movies"
                      }
                      value={endpoint}
                      onChange={(e) => setEndpoint(e.target.value)}
                      className="w-full rounded-lg border border-white/10 bg-black/35 px-3 py-2 text-white placeholder-zinc-600 outline-none focus:border-white/30"
                    />
                  </div>
                  <div className="grid grid-cols-2 gap-3">
                    <div>
                      <label className="mb-1.5 block text-zinc-400">
                        {kind === "openlist"
                          ? "用户名（直接填 Token 可留空）"
                          : "用户名（可选 / guest）"}
                      </label>
                      <input
                        type="text"
                        placeholder={kind === "smb" ? "guest" : "admin"}
                        value={username}
                        onChange={(e) => setUsername(e.target.value)}
                        className="w-full rounded-lg border border-white/10 bg-black/35 px-3 py-2 text-white placeholder-zinc-600 outline-none focus:border-white/30"
                      />
                    </div>
                    <div>
                      <label className="mb-1.5 block text-zinc-400">
                        {kind === "openlist"
                          ? "密码或 API Token（本机加密）"
                          : IS_MACOS
                          ? "密码（钥匙串加密）"
                          : "密码（DPAPI 加密）"}
                      </label>
                      <input
                        type="password"
                        placeholder="选填"
                        value={password}
                        onChange={(e) => setPassword(e.target.value)}
                        className="w-full rounded-lg border border-white/10 bg-black/35 px-3 py-2 text-white placeholder-zinc-600 outline-none focus:border-white/30"
                      />
                    </div>
                  </div>
                </>
              ) : (
                <div>
                  <label className="mb-1.5 block text-zinc-400">
                    {IS_MACOS
                      ? "本地文件夹或访达已挂载的 SMB / NFS 网络卷"
                      : "本地文件夹或 Windows SMB 路径"}
                  </label>
                  <div className="flex gap-2">
                    <input
                      type="text"
                      placeholder={
                        IS_MACOS
                          ? "/Volumes/Media 或 ~/Movies"
                          : "D:\\Movies 或 \\\\192.168.1.10\\Media"
                      }
                      value={endpoint}
                      onChange={(e) => setEndpoint(e.target.value)}
                      className="flex-1 rounded-lg border border-white/10 bg-black/35 px-3 py-2 text-white placeholder-zinc-600 outline-none focus:border-white/30"
                    />
                    <button
                      type="button"
                      onClick={() => void handleBrowseFolder()}
                      className="inline-flex items-center gap-1.5 rounded-lg border border-white/10 bg-white/[0.06] px-3 py-2 text-zinc-200 hover:bg-white/[0.12]"
                    >
                      <FolderOpen className="h-3.5 w-3.5" />
                      <span>选择</span>
                    </button>
                  </div>
                </div>
              )}

              <div className="pt-2">
                <button
                  type="submit"
                  disabled={externalScanning}
                  className="flex w-full items-center justify-center gap-2 rounded-lg bg-white py-2.5 font-semibold text-zinc-950 transition-colors hover:bg-zinc-200 disabled:opacity-50"
                >
                  {externalScanning && (
                    <Loader2 className="h-3.5 w-3.5 animate-spin" />
                  )}
                  <span>
                    {externalScanning ? "正在扫描并匹配元数据..." : "添加并扫描"}
                  </span>
                </button>
              </div>
            </form>
          </div>
        </div>
      )}

      {groupMenu && (
        <ContextMenu
          x={groupMenu.x}
          y={groupMenu.y}
          entries={(() => {
            const g = groupMenu.group;
            const ep0 = g.episodes[0];
            const isLocal =
              ep0 &&
              !ep0.streamTarget.startsWith("http://") &&
              !ep0.streamTarget.startsWith("https://");
            const hasResume = g.episodes.some((e) => e.positionSec > 5);

            const entries: ContextMenuEntry[] = [
              {
                id: "play_ext",
                label: hasResume ? "继续播放" : "立即播放",
                icon: <Play className="h-3.5 w-3.5" />,
                onSelect: () => void playExternalMedia(g.id),
              },
            ];
            if (hasResume) {
              entries.push({
                id: "restart_ext",
                label: "从头开始播放",
                icon: <RotateCcw className="h-3.5 w-3.5" />,
                onSelect: () => void playExternalMedia(g.id, ep0?.id, true),
              });
            }
            entries.push({
              id: "detail_ext",
              label: g.mediaType === "tv" ? "查看剧集列表" : "查看媒体详情",
              icon: <Info className="h-3.5 w-3.5" />,
              onSelect: () => navigate({ kind: "sourceDetail", groupId: g.id }),
            });
            if (isLocal && ep0) {
              entries.push({ kind: "divider", id: "d1" });
              entries.push({
                id: "reveal_ext",
                label: REVEAL_IN_FILE_MANAGER_LABEL,
                icon: <FolderOpen className="h-3.5 w-3.5" />,
                onSelect: () => {
                  void invoke("reveal_in_explorer", {
                    path: ep0.streamTarget,
                  }).catch((err) => showToast(String(err)));
                },
              });
            }
            return entries;
          })()}
          onClose={() => setGroupMenu(null)}
        />
      )}
    </div>
  );
};

const FilterChip: React.FC<{
  active: boolean;
  label: string;
  onClick: () => void;
}> = ({ active, label, onClick }) => (
  <button
    type="button"
    onClick={onClick}
    className={`rounded-full px-3.5 py-1.5 text-xs font-medium transition-colors ${
      active
        ? "bg-white text-zinc-950"
        : "border border-white/[0.07] bg-[#121217] text-zinc-400 hover:bg-white/[0.06] hover:text-zinc-200"
    }`}
  >
    {label}
  </button>
);

const ScrapedPosterCard: React.FC<{
  group: ScrapedMediaGroup;
  onOpen: () => void;
  onQuickPlay: () => void;
  onContextMenu: (e: React.MouseEvent) => void;
}> = ({ group, onOpen, onQuickPlay, onContextMenu }) => {
  const firstEp = group.episodes[0];
  const progressPct =
    group.mediaType === "movie" &&
    firstEp &&
    firstEp.durationSec > 0 &&
    firstEp.positionSec > 5
      ? Math.min(100, Math.round((firstEp.positionSec / firstEp.durationSec) * 100))
      : 0;

  return (
    <div
      onClick={onOpen}
      onContextMenu={onContextMenu}
      className="group cursor-pointer select-none"
    >
      <div className="relative aspect-[2/3] w-full overflow-hidden rounded-xl bg-[#16161d] ring-1 ring-white/[0.08] transition-transform duration-200 group-hover:scale-[1.02] group-hover:ring-white/25">
        {group.posterUrl ? (
          <img
            src={group.posterUrl}
            alt={group.title}
            loading="lazy"
            className="h-full w-full object-cover"
          />
        ) : (
          <div className="flex h-full w-full flex-col items-center justify-center gap-2 p-4 text-center text-zinc-500">
            {group.mediaType === "tv" ? (
              <Tv className="h-6 w-6 stroke-[1.5]" />
            ) : (
              <Film className="h-6 w-6 stroke-[1.5]" />
            )}
            <span className="line-clamp-3 text-xs font-medium text-zinc-300">
              {group.title}
            </span>
          </div>
        )}

        {group.mediaType === "tv" && (
          <div className="absolute right-2 top-2 rounded-md bg-black/75 px-1.5 py-0.5 text-[10px] font-semibold text-zinc-200 backdrop-blur-md">
            {group.episodes.length} 集
          </div>
        )}

        <button
          type="button"
          onClick={(e) => {
            e.stopPropagation();
            onQuickPlay();
          }}
          className="absolute bottom-2.5 right-2.5 flex h-8 w-8 items-center justify-center rounded-full bg-white text-zinc-950 opacity-0 shadow-lg transition-all group-hover:opacity-100 hover:scale-105"
          title="立即播放"
        >
          <Play className="h-3.5 w-3.5 translate-x-[0.5px] fill-zinc-950" />
        </button>

        {progressPct > 0 && (
          <div className="absolute inset-x-0 bottom-0 h-1 bg-black/60">
            <div
              style={{ width: `${progressPct}%` }}
              className="h-full bg-white"
            />
          </div>
        )}
      </div>

      <div className="mt-2">
        <div className="truncate text-[12.5px] font-medium text-zinc-100 group-hover:text-white">
          {group.title}
        </div>
        <div className="mt-0.5 flex items-center gap-1.5 text-[11px] text-zinc-500">
          {group.year && <span>{group.year}</span>}
          {group.rating && <span>· ★ {group.rating.toFixed(1)}</span>}
          {!group.year && !group.rating && (
            <span className="truncate">{group.sourceName}</span>
          )}
        </div>
      </div>
    </div>
  );
};

export const ExternalSourceDetailPage: React.FC<{ groupId: string }> = ({
  groupId,
}) => {
  const {
    scrapedGroups,
    playExternalMedia,
    applyExternalTmdbMatch,
    showToast,
  } = useAppStore(
    useShallow((s) => ({
      scrapedGroups: s.scrapedGroups,
      playExternalMedia: s.playExternalMedia,
      applyExternalTmdbMatch: s.applyExternalTmdbMatch,
      showToast: s.showToast,
    }))
  );
  const group = scrapedGroups.find((g) => g.id === groupId);

  const seasons = useMemo(() => {
    if (!group) return [];
    return Array.from(new Set(group.episodes.map((e) => e.seasonNumber))).sort(
      (a, b) => a - b
    );
  }, [group]);

  const [selectedSeason, setSelectedSeason] = useState<number>(
    seasons[0] ?? 1
  );
  const [selectedVersionId, setSelectedVersionId] = useState<string>("");
  const [showFixMatch, setShowFixMatch] = useState(false);
  const [fixQuery, setFixQuery] = useState("");
  const [fixYear, setFixYear] = useState("");
  const [fixLoading, setFixLoading] = useState(false);
  const [fixCandidates, setFixCandidates] = useState<TmdbMatchCandidate[]>([]);

  if (!group) {
    return (
      <div className="flex h-full items-center justify-center text-xs text-zinc-500">
        未找到该媒体条目
      </div>
    );
  }

  const activeSeason = seasons.includes(selectedSeason)
    ? selectedSeason
    : seasons[0] ?? 1;

  const visibleEpisodes = group.episodes.filter(
    (e) => e.seasonNumber === activeSeason
  );

  const targetEp =
    (group.mediaType === "movie" && selectedVersionId
      ? group.episodes.find((e) => e.id === selectedVersionId)
      : null) ??
    group.episodes.find(
      (e) =>
        e.positionSec > 5 &&
        (e.durationSec <= 0 || e.positionSec < e.durationSec * 0.94)
    ) ??
    group.episodes[0];

  const openFixMatchModal = () => {
    setFixQuery(group.cleanQueryTitle || group.title);
    setFixYear(group.year ? String(group.year) : "");
    setFixCandidates([]);
    setShowFixMatch(true);
  };

  const handleSearchFixMatch = async (e: React.FormEvent) => {
    e.preventDefault();
    if (!fixQuery.trim()) return;
    setFixLoading(true);
    try {
      const parsedY = /^\d{4}$/.test(fixYear.trim())
        ? Number(fixYear.trim())
        : null;
      const list = await invoke<TmdbMatchCandidate[]>(
        "search_external_tmdb_candidates",
        {
          mediaType: group.mediaType,
          query: fixQuery.trim(),
          year: parsedY,
        }
      );
      setFixCandidates(list);
      if (list.length === 0) {
        showToast("未检索到匹配的 TMDB 条目，请尝试修改关键词或留空年份");
      }
    } catch (err) {
      showToast(String(err));
    } finally {
      setFixLoading(false);
    }
  };

  const metaParts: string[] = [group.sourceName];
  if (group.year) metaParts.push(String(group.year));
  if (group.rating) metaParts.push(`★ ${group.rating.toFixed(1)}`);
  if (group.mediaType === "tv") {
    metaParts.push(`共 ${group.episodes.length} 集`);
  } else if (targetEp?.fileSize) {
    metaParts.push(formatBytes(targetEp.fileSize));
  }

  return (
    <div className="pb-16">
      <div className="relative min-h-[440px] w-full overflow-hidden">
        {group.backdropUrl && (
          <img
            src={group.backdropUrl}
            alt={group.title}
            className="absolute inset-0 h-full w-full object-cover object-center opacity-65"
          />
        )}
        <div className="absolute inset-0 bg-gradient-to-t from-[#0b0b0e] via-[#0b0b0e]/70 to-black/30" />
        <div className="absolute inset-0 bg-gradient-to-r from-[#0b0b0e]/95 via-[#0b0b0e]/60 to-transparent" />

        <div className="relative z-10 flex flex-col items-end gap-8 px-8 pt-28 pb-6 md:flex-row">
          {group.posterUrl && (
            <div className="hidden w-44 flex-shrink-0 overflow-hidden rounded-xl shadow-2xl ring-1 ring-white/12 md:block">
              <img
                src={group.posterUrl}
                alt={group.title}
                className="aspect-[2/3] w-full object-cover"
              />
            </div>
          )}

          <div className="flex-1">
            <h1 className="mb-2 text-3xl font-bold tracking-tight text-white">
              {group.title}
            </h1>
            {group.originalTitle && group.originalTitle !== group.title && (
              <div className="mb-2 text-xs text-zinc-400">
                {group.originalTitle}
              </div>
            )}

            <div className="mb-3 text-xs font-medium text-zinc-300">
              {metaParts.join("  ·  ")}
            </div>

            {group.badges.length > 0 && (
              <div className="mb-4 flex flex-wrap items-center gap-1.5">
                {group.badges.map((b) => (
                  <span
                    key={b}
                    className="rounded border border-white/15 bg-white/[0.04] px-1.5 py-0.5 text-[10.5px] font-medium text-zinc-300"
                  >
                    {b}
                  </span>
                ))}
              </div>
            )}

            {group.overview && (
              <p className="max-w-2xl text-[13px] leading-relaxed text-zinc-300/90">
                {group.overview}
              </p>
            )}

            {targetEp && (
              <div className="mt-6 flex flex-wrap items-center gap-2.5">
                <button
                  type="button"
                  onClick={() =>
                    void playExternalMedia(group.id, targetEp.id, false)
                  }
                  className="inline-flex items-center gap-2 rounded-full bg-white px-6 py-2.5 text-[13px] font-semibold text-zinc-950 shadow-lg transition-colors hover:bg-zinc-200"
                >
                  <Play className="h-3.5 w-3.5 fill-zinc-950" />
                  <span>
                    {group.mediaType === "tv"
                      ? targetEp.positionSec > 5
                        ? `继续 S${String(targetEp.seasonNumber).padStart(
                            2,
                            "0"
                          )}E${String(targetEp.episodeNumber).padStart(
                            2,
                            "0"
                          )} · ${formatClock(targetEp.positionSec)}`
                        : `播放 第 ${targetEp.episodeNumber} 集`
                      : targetEp.positionSec > 5
                      ? `继续播放 · ${formatClock(targetEp.positionSec)}`
                      : "播放"}
                  </span>
                </button>

                {targetEp.positionSec > 5 && (
                  <button
                    type="button"
                    onClick={() =>
                      void playExternalMedia(group.id, targetEp.id, true)
                    }
                    className="inline-flex items-center gap-1.5 rounded-full border border-white/12 bg-white/[0.06] px-4 py-2.5 text-xs font-medium text-zinc-200 transition-colors hover:bg-white/[0.12] hover:text-white"
                  >
                    <RotateCcw className="h-3.5 w-3.5" />
                    <span>从头播放</span>
                  </button>
                )}

                {group.mediaType === "movie" && group.episodes.length > 1 && (
                  <select
                    value={targetEp.id}
                    onChange={(e) => setSelectedVersionId(e.target.value)}
                    className="h-9.5 max-w-60 rounded-full border border-white/12 bg-black/50 px-3.5 text-xs font-medium text-zinc-200 outline-none backdrop-blur-md hover:border-white/25"
                  >
                    {group.episodes.map((ver, i) => (
                      <option
                        key={ver.id}
                        value={ver.id}
                        className="bg-zinc-900 text-white"
                      >
                        {ver.badges.length > 0
                          ? `${ver.badges.slice(0, 3).join(" · ")} (${formatBytes(
                              ver.fileSize
                            )})`
                          : `版本 ${i + 1} · ${ver.fileName}`}
                      </option>
                    ))}
                  </select>
                )}

                <button
                  type="button"
                  onClick={openFixMatchModal}
                  className="inline-flex items-center gap-1.5 rounded-full border border-white/12 bg-white/[0.06] px-4 py-2.5 text-xs font-medium text-zinc-200 transition-colors hover:bg-white/[0.12] hover:text-white"
                  title="手动搜索 TMDB 修正海报与剧情简介"
                >
                  <Search className="h-3.5 w-3.5" />
                  <span>修正匹配</span>
                </button>
              </div>
            )}
          </div>
        </div>
      </div>

      {/* Series Season & Episodes List */}
      {group.mediaType === "tv" && (
        <div className="mt-6 px-8">
          {seasons.length > 1 && (
            <div className="mb-4 flex items-center gap-2">
              {seasons.map((sn) => (
                <button
                  key={sn}
                  type="button"
                  onClick={() => setSelectedSeason(sn)}
                  className={`rounded-full px-3.5 py-1.5 text-xs font-medium transition-colors ${
                    activeSeason === sn
                      ? "bg-white text-zinc-950"
                      : "border border-white/10 bg-white/[0.04] text-zinc-400 hover:text-white"
                  }`}
                >
                  第 {sn} 季
                </button>
              ))}
            </div>
          )}

          <div className="divide-y divide-white/[0.05] overflow-hidden rounded-xl border border-white/[0.06] bg-[#121217]">
            {visibleEpisodes.map((ep) => (
              <button
                key={ep.id}
                type="button"
                onClick={() => void playExternalMedia(group.id, ep.id, false)}
                className="flex w-full items-center justify-between gap-4 px-4 py-3 text-left transition-colors hover:bg-white/[0.04]"
              >
                <div className="min-w-0 flex-1">
                  <div className="flex items-center gap-2.5">
                    <span className="w-7 flex-shrink-0 tabular-nums text-xs font-semibold text-zinc-500">
                      {String(ep.episodeNumber).padStart(2, "0")}
                    </span>
                    <span className="truncate text-[13px] font-medium text-zinc-100">
                      {ep.fileName}
                    </span>
                  </div>
                </div>

                <div className="flex flex-shrink-0 items-center gap-3 text-[11px] text-zinc-500">
                  {ep.positionSec > 5 && (
                    <span className="text-zinc-300">
                      已看至 {formatClock(ep.positionSec)}
                    </span>
                  )}
                  {ep.fileSize > 0 && <span>{formatBytes(ep.fileSize)}</span>}
                  {ep.siblingSubtitles.length > 0 && (
                    <span className="rounded border border-white/12 px-1.5 py-0.5 text-[10px] text-zinc-300">
                      外挂字幕
                    </span>
                  )}
                  <Play className="h-3.5 w-3.5 text-zinc-400" />
                </div>
              </button>
            ))}
          </div>
        </div>
      )}

      {/* Fix Match Modal */}
      {showFixMatch && (
        <div
          onClick={() => setShowFixMatch(false)}
          className="fixed inset-0 z-50 flex items-center justify-center bg-black/70 p-4 backdrop-blur-sm"
        >
          <div
            onClick={(e) => e.stopPropagation()}
            className="surface-modal flex max-h-[80vh] w-full max-w-xl flex-col overflow-hidden rounded-2xl p-5"
          >
            <div className="mb-3 flex items-center justify-between">
              <div>
                <h3 className="text-sm font-semibold text-white">
                  手动修正匹配 (Fix Match · TMDB)
                </h3>
                <p className="mt-0.5 text-[11px] text-zinc-400">
                  输入正确片名搜索 TMDB，点击候选项立即覆盖海报与简介并持久化绑定
                </p>
              </div>
              <button
                type="button"
                onClick={() => setShowFixMatch(false)}
                className="rounded-lg p-1.5 text-zinc-500 hover:bg-white/[0.08] hover:text-white"
              >
                <X className="h-4 w-4" />
              </button>
            </div>

            <form onSubmit={handleSearchFixMatch} className="flex gap-2 text-xs">
              <input
                type="text"
                value={fixQuery}
                onChange={(e) => setFixQuery(e.target.value)}
                placeholder="片名（中文或英文原名）"
                className="flex-1 rounded-lg border border-white/10 bg-black/45 px-3 py-2 text-white outline-none focus:border-white/30"
              />
              <input
                type="text"
                value={fixYear}
                onChange={(e) => setFixYear(e.target.value)}
                placeholder="年份(选填)"
                className="w-24 rounded-lg border border-white/10 bg-black/45 px-2.5 py-2 text-white outline-none focus:border-white/30"
              />
              <button
                type="submit"
                disabled={fixLoading}
                className="rounded-lg bg-white px-4 py-2 font-semibold text-zinc-950 hover:bg-zinc-200 disabled:opacity-50"
              >
                {fixLoading ? "搜索中..." : "搜索"}
              </button>
            </form>

            <div className="mt-3 flex-1 space-y-1.5 overflow-y-auto pr-1">
              {fixCandidates.map((cand) => (
                <button
                  key={cand.tmdbId}
                  type="button"
                  onClick={async () => {
                    await applyExternalTmdbMatch(group.id, cand);
                    setShowFixMatch(false);
                  }}
                  className="flex w-full items-center gap-3 rounded-xl bg-white/[0.04] p-2.5 text-left transition-colors hover:bg-white/[0.1]"
                >
                  <div className="h-16 w-11 flex-shrink-0 overflow-hidden rounded-md bg-zinc-900">
                    {cand.posterUrl && (
                      <img
                        src={cand.posterUrl}
                        alt={cand.title}
                        className="h-full w-full object-cover"
                      />
                    )}
                  </div>
                  <div className="min-w-0 flex-1">
                    <div className="truncate text-xs font-semibold text-white">
                      {cand.title}
                      {cand.year ? ` (${cand.year})` : ""}
                    </div>
                    {cand.originalTitle && cand.originalTitle !== cand.title && (
                      <div className="truncate text-[11px] text-zinc-400">
                        {cand.originalTitle}
                      </div>
                    )}
                    {cand.overview && (
                      <p className="mt-1 line-clamp-2 text-[11px] text-zinc-500">
                        {cand.overview}
                      </p>
                    )}
                  </div>
                </button>
              ))}
            </div>
          </div>
        </div>
      )}
    </div>
  );
};
