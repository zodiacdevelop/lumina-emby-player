import React, { useEffect, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { Film, HardDrive, Loader2, Play, Search, Server, Tv, X } from "lucide-react";
import { useShallow } from "zustand/react/shallow";
import { useAppStore } from "../../stores/useAppStore";
import {
  type FederatedSearchResult,
  type FederatedServerHit,
  type ScrapedMediaGroup,
  resolvePosterUrl,
} from "../../types/emby";
import { matchesShortcut, resolveKeybindings } from "../../utils/shortcuts";

export const SearchCommandModal: React.FC = () => {
  const {
    showSearchModal,
    servers,
    activeServerId,
    keybindings,
    hasActivePlayback,
    setShowSearchModal,
    switchServer,
    navigate,
    playMedia,
    playExternalMedia,
  } = useAppStore(
    useShallow((s) => ({
      showSearchModal: s.showSearchModal,
      servers: s.servers,
      activeServerId: s.activeServerId,
      keybindings: s.settings.keybindings,
      hasActivePlayback: Boolean(s.activePlayback),
      setShowSearchModal: s.setShowSearchModal,
      switchServer: s.switchServer,
      navigate: s.navigate,
      playMedia: s.playMedia,
      playExternalMedia: s.playExternalMedia,
    }))
  );

  const [query, setQuery] = useState("");
  const [serverHits, setServerHits] = useState<FederatedServerHit[]>([]);
  const [externalHits, setExternalHits] = useState<ScrapedMediaGroup[]>([]);
  const [loading, setLoading] = useState(false);

  useEffect(() => {
    const searchBinding = resolveKeybindings(keybindings).globalSearch;
    const onKeyDown = (e: KeyboardEvent) => {
      if (e.isComposing || e.keyCode === 229) return;
      const st = useAppStore.getState();
      if (
        hasActivePlayback ||
        st.showCloseConfirmModal ||
        st.showAddServerModal ||
        st.showRouteSwitcherModal
      ) {
        return;
      }
      if (e.key === "Escape" && showSearchModal) {
        e.preventDefault();
        setShowSearchModal(false);
        return;
      }
      const target = e.target as HTMLElement | null;
      const tag = target?.tagName;
      const inEditable =
        tag === "INPUT" ||
        tag === "TEXTAREA" ||
        tag === "SELECT" ||
        Boolean(target?.isContentEditable);

      const hasCommandModifier = e.ctrlKey || e.metaKey || e.altKey;
      if (inEditable && !hasCommandModifier) {
        return;
      }
      if (matchesShortcut(e, searchBinding)) {
        e.preventDefault();
        setShowSearchModal(!showSearchModal);
      }
    };
    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, [showSearchModal, keybindings, hasActivePlayback, setShowSearchModal]);

  useEffect(() => {
    if (!showSearchModal || !query.trim()) {
      setServerHits([]);
      setExternalHits([]);
      setLoading(false);
      return;
    }

    let cancelled = false;
    const timer = setTimeout(() => {
      setLoading(true);
      void invoke<FederatedSearchResult>("federated_search", {
        query: query.trim(),
      })
        .then((res) => {
          if (!cancelled) {
            setServerHits(res.serverHits ?? []);
            setExternalHits(res.externalHits ?? []);
          }
        })
        .catch(() => {
          if (!cancelled) {
            setServerHits([]);
            setExternalHits([]);
          }
        })
        .finally(() => {
          if (!cancelled) setLoading(false);
        });
    }, 240);

    return () => {
      cancelled = true;
      clearTimeout(timer);
    };
  }, [query, showSearchModal]);

  if (!showSearchModal) return null;

  const totalHits = serverHits.length + externalHits.length;
  const multiServer = servers.length > 1;

  const openServerHit = async (hit: FederatedServerHit) => {
    setShowSearchModal(false);
    if (hit.serverId !== activeServerId) {
      await switchServer(hit.serverId);
      if (useAppStore.getState().activeServerId !== hit.serverId) {
        return;
      }
    }
    navigate({
      kind: "detail",
      itemId:
        hit.item.Type === "Episode" && hit.item.SeriesId
          ? hit.item.SeriesId
          : hit.item.Id,
    });
  };

  return (
    <div
      onClick={() => setShowSearchModal(false)}
      className="fixed inset-0 z-50 flex items-start justify-center bg-black/65 pt-20 p-4 backdrop-blur-sm"
    >
      <div
        onClick={(e) => e.stopPropagation()}
        className="surface-modal w-full max-w-xl overflow-hidden rounded-2xl"
      >
        <div className="flex items-center gap-3 border-b border-white/[0.07] px-4 py-3.5">
          <Search className="h-4 w-4 text-zinc-400" />
          <input
            autoFocus
            type="text"
            placeholder={
              multiServer
                ? `跨 ${servers.length} 个媒体服与外部挂载源聚合搜索...`
                : "搜索电影、剧集、合集与外部挂载源..."
            }
            value={query}
            onChange={(e) => setQuery(e.target.value)}
            className="flex-1 bg-transparent text-sm text-white placeholder-zinc-500 outline-none"
          />
          {loading && <Loader2 className="h-4 w-4 animate-spin text-zinc-500" />}
          <button
            type="button"
            onClick={() => setShowSearchModal(false)}
            className="rounded-md p-1 text-zinc-500 hover:bg-white/[0.06] hover:text-zinc-200"
          >
            <X className="h-4 w-4" />
          </button>
        </div>

        <div className="max-h-[60vh] overflow-y-auto p-2">
          {!query.trim() ? (
            <div className="py-10 text-center text-xs text-zinc-500">
              输入片名、原名或合集关键词，并发检索所有已连接服务器与外部存储
            </div>
          ) : totalHits === 0 && !loading ? (
            <div className="py-10 text-center text-xs text-zinc-500">
              没有找到相关结果
            </div>
          ) : (
            <div className="space-y-3">
              {serverHits.length > 0 && (
                <div className="space-y-0.5">
                  {serverHits.map((hit) => {
                    const { item } = hit;
                    const poster = resolvePosterUrl(hit.serverId, item, 160);
                    return (
                      <div
                        key={`${hit.serverId}_${item.Id}`}
                        onClick={() => void openServerHit(hit)}
                        className="group flex cursor-pointer items-center justify-between rounded-xl px-2.5 py-2 transition-colors hover:bg-white/[0.07]"
                      >
                        <div className="flex min-w-0 items-center gap-3">
                          <div className="h-13 w-9 flex-shrink-0 overflow-hidden rounded-md bg-white/5 ring-1 ring-white/[0.06]">
                            {poster ? (
                              <img
                                src={poster}
                                alt={item.Name}
                                className="h-full w-full object-cover"
                              />
                            ) : (
                              <div className="flex h-full w-full items-center justify-center text-zinc-600">
                                {item.Type === "Series" ? (
                                  <Tv className="h-3.5 w-3.5" />
                                ) : (
                                  <Film className="h-3.5 w-3.5" />
                                )}
                              </div>
                            )}
                          </div>
                          <div className="min-w-0">
                            <div className="truncate text-[13.5px] font-medium text-zinc-100">
                              {item.Type === "Episode" && item.SeriesName
                                ? `${item.SeriesName} · ${item.Name}`
                                : item.Name}
                            </div>
                            <div className="mt-0.5 flex flex-wrap items-center gap-1.5 text-xs text-zinc-500">
                              <span className="inline-flex items-center gap-1 rounded bg-white/[0.07] px-1.5 py-0.5 text-[10px] text-zinc-300">
                                <Server className="h-2.5 w-2.5" />
                                {hit.serverName}
                              </span>
                              <span>
                                {item.Type === "Series"
                                  ? "剧集"
                                  : item.Type === "Episode"
                                  ? "单集"
                                  : item.Type === "BoxSet"
                                  ? "合集"
                                  : "电影"}
                              </span>
                              {item.ProductionYear && (
                                <span>· {item.ProductionYear}</span>
                              )}
                              {item.CommunityRating && (
                                <span>· ★ {item.CommunityRating.toFixed(1)}</span>
                              )}
                            </div>
                          </div>
                        </div>

                        {item.Type !== "Series" && item.Type !== "BoxSet" && (
                          <button
                            type="button"
                            onClick={(e) => {
                              e.stopPropagation();
                              setShowSearchModal(false);
                              void playMedia(item, {
                                serverIdOverride: hit.serverId,
                              });
                            }}
                            className="mr-1 flex h-8 w-8 items-center justify-center rounded-full bg-white text-zinc-950 opacity-0 transition-opacity group-hover:opacity-100"
                            title="播放"
                          >
                            <Play className="ml-0.5 h-3.5 w-3.5 fill-zinc-950" />
                          </button>
                        )}
                      </div>
                    );
                  })}
                </div>
              )}

              {externalHits.length > 0 && (
                <div>
                  <div className="px-2.5 pb-1 text-[11px] font-medium text-zinc-500">
                    外部挂载存储（WebDAV / 本地 / SMB）
                  </div>
                  <div className="space-y-0.5">
                    {externalHits.map((g) => (
                      <div
                        key={g.id}
                        onClick={() => {
                          setShowSearchModal(false);
                          navigate({ kind: "sourceDetail", groupId: g.id });
                        }}
                        className="group flex cursor-pointer items-center justify-between rounded-xl px-2.5 py-2 transition-colors hover:bg-white/[0.07]"
                      >
                        <div className="flex min-w-0 items-center gap-3">
                          <div className="h-13 w-9 flex-shrink-0 overflow-hidden rounded-md bg-white/5 ring-1 ring-white/[0.06]">
                            {g.posterUrl ? (
                              <img
                                src={g.posterUrl}
                                alt={g.title}
                                className="h-full w-full object-cover"
                              />
                            ) : (
                              <div className="flex h-full w-full items-center justify-center text-zinc-600">
                                <HardDrive className="h-3.5 w-3.5" />
                              </div>
                            )}
                          </div>
                          <div className="min-w-0">
                            <div className="truncate text-[13.5px] font-medium text-zinc-100">
                              {g.title}
                            </div>
                            <div className="mt-0.5 flex items-center gap-1.5 text-xs text-zinc-500">
                              <span className="inline-flex items-center gap-1 rounded bg-white/[0.07] px-1.5 py-0.5 text-[10px] text-zinc-300">
                                <HardDrive className="h-2.5 w-2.5" />
                                {g.sourceName}
                              </span>
                              <span>{g.mediaType === "tv" ? "剧集" : "电影"}</span>
                              {g.year && <span>· {g.year}</span>}
                            </div>
                          </div>
                        </div>

                        <button
                          type="button"
                          onClick={(e) => {
                            e.stopPropagation();
                            setShowSearchModal(false);
                            void playExternalMedia(g.id);
                          }}
                          className="mr-1 flex h-8 w-8 items-center justify-center rounded-full bg-white text-zinc-950 opacity-0 transition-opacity group-hover:opacity-100"
                          title="播放"
                        >
                          <Play className="ml-0.5 h-3.5 w-3.5 fill-zinc-950" />
                        </button>
                      </div>
                    ))}
                  </div>
                </div>
              )}
            </div>
          )}
        </div>
      </div>
    </div>
  );
};
