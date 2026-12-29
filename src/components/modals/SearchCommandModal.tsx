import React, { useEffect, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { Film, Loader2, Play, Search, Tv, X } from "lucide-react";
import { useShallow } from "zustand/react/shallow";
import { useAppStore } from "../../stores/useAppStore";
import {
  type EmbyItemsEnvelope,
  type EmbyMediaItem,
  resolvePosterUrl,
} from "../../types/emby";
import { matchesShortcut, resolveKeybindings } from "../../utils/shortcuts";

export const SearchCommandModal: React.FC = () => {
  const {
    showSearchModal,
    activeServerId,
    keybindings,
    hasActivePlayback,
    setShowSearchModal,
    navigate,
    playMedia,
  } = useAppStore(
    useShallow((s) => ({
      showSearchModal: s.showSearchModal,
      activeServerId: s.activeServerId,
      keybindings: s.settings.keybindings,
      hasActivePlayback: Boolean(s.activePlayback),
      setShowSearchModal: s.setShowSearchModal,
      navigate: s.navigate,
      playMedia: s.playMedia,
    }))
  );

  const [query, setQuery] = useState("");
  const [results, setResults] = useState<EmbyMediaItem[]>([]);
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

      // Never let single-key bindings trigger or close the search box while typing in an input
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
    if (!showSearchModal || !activeServerId || !query.trim()) {
      setResults([]);
      setLoading(false);
      return;
    }

    let cancelled = false;
    const timer = setTimeout(() => {
      setLoading(true);
      void invoke<EmbyItemsEnvelope>("fetch_library_items", {
        serverId: activeServerId,
        params: {
          searchTerm: query.trim(),
          includeItemTypes: "Movie,Series,Episode",
          startIndex: 0,
          limit: 30,
        },
      })
        .then((env) => {
          if (!cancelled) setResults(env.Items);
        })
        .catch(() => {
          if (!cancelled) setResults([]);
        })
        .finally(() => {
          if (!cancelled) setLoading(false);
        });
    }, 240);

    return () => {
      cancelled = true;
      clearTimeout(timer);
    };
  }, [query, showSearchModal, activeServerId]);

  if (!showSearchModal) return null;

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
            placeholder="搜索电影、剧集..."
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

        <div className="max-h-[58vh] overflow-y-auto p-2">
          {!query.trim() ? (
            <div className="py-10 text-center text-xs text-zinc-500">
              输入片名或原名关键词进行搜索
            </div>
          ) : results.length === 0 && !loading ? (
            <div className="py-10 text-center text-xs text-zinc-500">
              没有找到相关结果
            </div>
          ) : (
            <div className="space-y-0.5">
              {results.map((item) => {
                const poster = activeServerId
                  ? resolvePosterUrl(activeServerId, item, 160)
                  : null;
                return (
                  <div
                    key={item.Id}
                    onClick={() => {
                      setShowSearchModal(false);
                      navigate({
                        kind: "detail",
                        itemId:
                          item.Type === "Episode" && item.SeriesId
                            ? item.SeriesId
                            : item.Id,
                      });
                    }}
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
                        <div className="mt-0.5 flex items-center gap-2 text-xs text-zinc-500">
                          <span>
                            {item.Type === "Series"
                              ? "剧集"
                              : item.Type === "Episode"
                              ? "单集"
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

                    {item.Type !== "Series" && (
                      <button
                        type="button"
                        onClick={(e) => {
                          e.stopPropagation();
                          setShowSearchModal(false);
                          void playMedia(item);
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
        </div>
      </div>
    </div>
  );
};
