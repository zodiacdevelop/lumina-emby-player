import React, { useCallback, useEffect, useRef, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { ArrowUpDown, Loader2 } from "lucide-react";
import { useShallow } from "zustand/react/shallow";
import { useAppStore } from "../stores/useAppStore";
import type { EmbyItemsEnvelope, EmbyMediaItem } from "../types/emby";
import { MediaCard } from "../components/media/MediaCard";

interface LibraryPageProps {
  libraryId?: string;
  libraryName: string;
  favoritesOnly?: boolean;
}

const PAGE_SIZE = 60;

interface CachedLibrarySnapshot {
  items: EmbyMediaItem[];
  totalCount: number;
  nextStartIndex: number | null;
  scrollTop: number;
}

const librarySnapshotCache = new Map<string, CachedLibrarySnapshot>();

export const LibraryPage: React.FC<LibraryPageProps> = ({
  libraryId,
  libraryName,
  favoritesOnly = false,
}) => {
  const {
    activeServerId,
    playbackClosedVersion,
    filterRevision,
    navigate,
    playMedia,
  } = useAppStore(
    useShallow((s) => ({
      activeServerId: s.activeServerId,
      playbackClosedVersion: s.playbackClosedVersion,
      filterRevision: s.filterRevision,
      navigate: s.navigate,
      playMedia: s.playMedia,
    }))
  );

  const [sortBy, setSortBy] = useState("DateCreated,SortName");
  const [sortOrder, setSortOrder] = useState<"Descending" | "Ascending">(
    "Descending"
  );
  const [itemTypes, setItemTypes] = useState("Movie,Series");
  const [watchedFilter, setWatchedFilter] = useState<
    "all" | "unplayed" | "played"
  >("all");

  const cacheKey = `${activeServerId ?? ""}:${
    favoritesOnly ? "fav" : libraryId ?? "all"
  }:${itemTypes}:${watchedFilter}:${sortBy}:${sortOrder}:${filterRevision}`;

  useEffect(() => {
    if (filterRevision > 0) {
      librarySnapshotCache.clear();
    }
  }, [filterRevision]);

  const initialCached = librarySnapshotCache.get(cacheKey);
  const [items, setItems] = useState<EmbyMediaItem[]>(
    () => initialCached?.items ?? []
  );
  const [totalCount, setTotalCount] = useState(
    () => initialCached?.totalCount ?? 0
  );
  const [nextStartIndex, setNextStartIndex] = useState<number | null>(
    () => initialCached?.nextStartIndex ?? null
  );
  const [loading, setLoading] = useState(false);
  const [loadingMore, setLoadingMore] = useState(false);

  const rootRef = useRef<HTMLDivElement | null>(null);
  const sentinelRef = useRef<HTMLDivElement | null>(null);
  const reqSeqRef = useRef(0);
  const itemsLenRef = useRef(0);
  itemsLenRef.current = items.length;
  const nextStartIndexRef = useRef<number | null>(nextStartIndex);
  nextStartIndexRef.current = nextStartIndex;

  const fetchPage = useCallback(
    async (startIndex: number, reset: boolean, silent = false) => {
      if (!activeServerId) return;
      const reqSeq = ++reqSeqRef.current;
      if (!silent) {
        if (reset) setLoading(true);
        else setLoadingMore(true);
      }

      try {
        const env = await invoke<EmbyItemsEnvelope>("fetch_library_items", {
          serverId: activeServerId,
          params: {
            parentId: libraryId ?? null,
            includeItemTypes: itemTypes,
            sortBy,
            sortOrder,
            isFavorite: favoritesOnly ? true : null,
            isPlayed:
              watchedFilter === "played"
                ? true
                : watchedFilter === "unplayed"
                ? false
                : null,
            startIndex,
            limit: PAGE_SIZE,
          },
        });
        if (reqSeq !== reqSeqRef.current) return;

        const nextCursor = env.NextStartIndex ?? null;
        setTotalCount(env.TotalRecordCount);
        setNextStartIndex(nextCursor);
        setItems((prev) => {
          const merged = reset ? env.Items : [...prev, ...env.Items];
          const seen = new Set<string>();
          const next = merged.filter((it) => {
            if (seen.has(it.Id)) return false;
            seen.add(it.Id);
            return true;
          });
          const prevScroll =
            librarySnapshotCache.get(cacheKey)?.scrollTop ?? 0;
          librarySnapshotCache.set(cacheKey, {
            items: next,
            totalCount: env.TotalRecordCount,
            nextStartIndex: nextCursor,
            scrollTop: reset && !silent ? 0 : prevScroll,
          });
          return next;
        });
      } catch {
        if (reqSeq === reqSeqRef.current && reset && !silent) {
          setItems([]);
        }
      } finally {
        if (reqSeq === reqSeqRef.current && !silent) {
          setLoading(false);
          setLoadingMore(false);
        }
      }
    },
    [
      activeServerId,
      libraryId,
      itemTypes,
      sortBy,
      sortOrder,
      favoritesOnly,
      watchedFilter,
      cacheKey,
    ]
  );

  useEffect(() => {
    const cached = librarySnapshotCache.get(cacheKey);
    if (cached && cached.items.length > 0) {
      setItems(cached.items);
      setTotalCount(cached.totalCount);
      setNextStartIndex(cached.nextStartIndex);
      setLoading(false);
      const mainEl = rootRef.current?.closest("main");
      if (mainEl) {
        requestAnimationFrame(() => {
          mainEl.scrollTop = cached.scrollTop;
        });
      }
      if (favoritesOnly) {
        void fetchPage(0, true, true);
      }
      return;
    }
    void fetchPage(0, true);
  }, [cacheKey, favoritesOnly, playbackClosedVersion, fetchPage]);

  useEffect(() => {
    const mainEl = rootRef.current?.closest("main");
    if (!mainEl) return;
    const onScroll = () => {
      const snap = librarySnapshotCache.get(cacheKey);
      if (snap) {
        snap.scrollTop = mainEl.scrollTop;
      }
    };
    mainEl.addEventListener("scroll", onScroll, { passive: true });
    return () => mainEl.removeEventListener("scroll", onScroll);
  }, [cacheKey]);

  useEffect(() => {
    const el = sentinelRef.current;
    if (!el) return;
    const observer = new IntersectionObserver(
      (entries) => {
        const cursor = nextStartIndexRef.current;
        if (
          entries[0]?.isIntersecting &&
          !loading &&
          !loadingMore &&
          itemsLenRef.current > 0 &&
          cursor !== null
        ) {
          void fetchPage(cursor, false);
        }
      },
      { rootMargin: "420px" }
    );
    observer.observe(el);
    return () => observer.disconnect();
  }, [fetchPage, loading, loadingMore, nextStartIndex]);

  if (!activeServerId) return null;

  return (
    <div ref={rootRef} className="px-8 pt-14 pb-12">
      {/* Clean Header & Compact Controls */}
      <div className="mb-6 flex flex-wrap items-center justify-between gap-4">
        <div className="flex items-baseline gap-2.5">
          <h1 className="text-xl font-bold tracking-tight text-white">
            {libraryName.replace("我的收藏", "收藏")}
          </h1>
          {totalCount > 0 && (
            <span className="text-xs tabular-nums text-zinc-500">
              {totalCount.toLocaleString()}
            </span>
          )}
        </div>

        <div className="flex flex-wrap items-center gap-2">
          {/* Media Type Segmented Control */}
          <div className="flex items-center rounded-lg bg-white/[0.04] p-0.5 text-xs ring-1 ring-white/[0.06]">
            {[
              { id: "Movie,Series", label: "全部" },
              { id: "Movie", label: "电影" },
              { id: "Series", label: "剧集" },
            ].map((t) => (
              <button
                key={t.id}
                type="button"
                onClick={() => setItemTypes(t.id)}
                className={`rounded-md px-2.5 py-1 font-medium transition-colors ${
                  itemTypes === t.id
                    ? "bg-white/[0.12] text-white"
                    : "text-zinc-500 hover:text-zinc-300"
                }`}
              >
                {t.label}
              </button>
            ))}
          </div>

          {/* Watched Segmented Control */}
          <div className="flex items-center rounded-lg bg-white/[0.04] p-0.5 text-xs ring-1 ring-white/[0.06]">
            {(
              [
                { id: "all", label: "全部" },
                { id: "unplayed", label: "未看" },
                { id: "played", label: "已看" },
              ] as const
            ).map((w) => (
              <button
                key={w.id}
                type="button"
                onClick={() => setWatchedFilter(w.id)}
                className={`rounded-md px-2.5 py-1 font-medium transition-colors ${
                  watchedFilter === w.id
                    ? "bg-white/[0.12] text-white"
                    : "text-zinc-500 hover:text-zinc-300"
                }`}
              >
                {w.label}
              </button>
            ))}
          </div>

          {/* Sort Dropdown */}
          <div className="flex items-center gap-1 rounded-lg bg-white/[0.04] px-2.5 py-1 text-xs ring-1 ring-white/[0.06]">
            <select
              value={sortBy}
              onChange={(e) => setSortBy(e.target.value)}
              className="bg-transparent text-zinc-300 outline-none"
            >
              <option value="DateCreated,SortName" className="bg-zinc-900">
                最新添加
              </option>
              <option value="CommunityRating,SortName" className="bg-zinc-900">
                评分
              </option>
              <option value="ProductionYear,SortName" className="bg-zinc-900">
                年份
              </option>
              <option value="SortName" className="bg-zinc-900">
                名称
              </option>
            </select>
            <button
              type="button"
              onClick={() =>
                setSortOrder((o) =>
                  o === "Descending" ? "Ascending" : "Descending"
                )
              }
              className="ml-0.5 rounded p-0.5 text-zinc-500 hover:text-zinc-200"
              title={sortOrder === "Descending" ? "降序" : "升序"}
            >
              <ArrowUpDown className="h-3.5 w-3.5" />
            </button>
          </div>
        </div>
      </div>

      {/* Poster Wall Grid */}
      {loading ? (
        <div className="flex h-72 items-center justify-center">
          <Loader2 className="h-6 w-6 animate-spin text-zinc-500" />
        </div>
      ) : items.length === 0 ? (
        <div className="flex h-72 items-center justify-center text-xs text-zinc-500">
          暂无内容
        </div>
      ) : (
        <>
          <div className="grid grid-cols-3 gap-x-5 gap-y-7 sm:grid-cols-4 md:grid-cols-5 lg:grid-cols-6 xl:grid-cols-7 2xl:grid-cols-8">
            {items.map((item) => (
              <div key={item.Id} className="flex justify-center">
                <MediaCard
                  serverId={activeServerId}
                  item={item}
                  shape="poster"
                  onClick={(it) => navigate({ kind: "detail", itemId: it.Id })}
                  onQuickPlay={(it) => {
                    if (it.Type === "Series") {
                      navigate({ kind: "detail", itemId: it.Id });
                    } else {
                      void playMedia(it);
                    }
                  }}
                />
              </div>
            ))}
          </div>

          <div
            ref={sentinelRef}
            className="mt-8 flex h-10 items-center justify-center"
          >
            {loadingMore && (
              <Loader2 className="h-4 w-4 animate-spin text-zinc-500" />
            )}
          </div>
        </>
      )}
    </div>
  );
};
