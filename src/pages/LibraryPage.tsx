import React, { useCallback, useEffect, useRef, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { ArrowUpDown, Loader2, RotateCcw } from "lucide-react";
import { useShallow } from "zustand/react/shallow";
import { useAppStore } from "../stores/useAppStore";
import type { EmbyItemsEnvelope, EmbyMediaItem } from "../types/emby";
import { MediaCard } from "../components/media/MediaCard";
import { useI18n } from "../utils/i18n";

interface LibraryPageProps {
  libraryId?: string;
  libraryName: string;
  favoritesOnly?: boolean;
}

const PAGE_SIZE = 60;
const AZ_LETTERS = [
  "#",
  "A",
  "B",
  "C",
  "D",
  "E",
  "F",
  "G",
  "H",
  "I",
  "J",
  "K",
  "L",
  "M",
  "N",
  "O",
  "P",
  "Q",
  "R",
  "S",
  "T",
  "U",
  "V",
  "W",
  "X",
  "Y",
  "Z",
];

const YEAR_OPTIONS: { label: string; value: string }[] = [
  { label: "2026", value: "2026" },
  { label: "2025", value: "2025" },
  { label: "2024", value: "2024" },
  { label: "2023", value: "2023" },
  { label: "2020-2022", value: "2020,2021,2022" },
  { label: "2010s", value: "2010,2011,2012,2013,2014,2015,2016,2017,2018,2019" },
  { label: "2000s", value: "2000,2001,2002,2003,2004,2005,2006,2007,2008,2009" },
  { label: "1990s", value: "1990,1991,1992,1993,1994,1995,1996,1997,1998,1999" },
];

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
  const { t } = useI18n();

  const [sortBy, setSortBy] = useState("DateCreated,SortName");
  const [sortOrder, setSortOrder] = useState<"Descending" | "Ascending">(
    "Descending"
  );
  const [itemTypes, setItemTypes] = useState("Movie,Series");
  const [watchedFilter, setWatchedFilter] = useState<
    "all" | "unplayed" | "played"
  >("all");
  const [genres, setGenres] = useState<string[]>([]);
  const [selectedGenre, setSelectedGenre] = useState<string>("");
  const [selectedYears, setSelectedYears] = useState<string>("");
  const [selectedRes, setSelectedRes] = useState<string>("");
  const [selectedRange, setSelectedRange] = useState<string>("");
  const [activeLetter, setActiveLetter] = useState<string>("");

  const hasExtraFilters =
    Boolean(selectedGenre) ||
    Boolean(selectedYears) ||
    Boolean(selectedRes) ||
    Boolean(selectedRange) ||
    Boolean(activeLetter);

  useEffect(() => {
    if (!activeServerId) {
      setGenres([]);
      return;
    }
    let cancelled = false;
    void invoke<string[]>("fetch_library_genres", {
      serverId: activeServerId,
      parentId: libraryId ?? null,
    })
      .then((list) => {
        if (!cancelled) setGenres(list);
      })
      .catch(() => {
        if (!cancelled) setGenres([]);
      });
    return () => {
      cancelled = true;
    };
  }, [activeServerId, libraryId, filterRevision]);

  const cacheKey = `${activeServerId ?? ""}:${
    favoritesOnly ? "fav" : libraryId ?? "all"
  }:${itemTypes}:${watchedFilter}:${selectedGenre}:${selectedYears}:${selectedRes}:${selectedRange}:${activeLetter}:${sortBy}:${sortOrder}:${filterRevision}`;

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
            sortBy: activeLetter ? "SortName" : sortBy,
            sortOrder: activeLetter ? "Ascending" : sortOrder,
            isFavorite: favoritesOnly ? true : null,
            isPlayed:
              watchedFilter === "played"
                ? true
                : watchedFilter === "unplayed"
                ? false
                : null,
            genre: selectedGenre || null,
            years: selectedYears || null,
            resolution: selectedRes || null,
            videoRange: selectedRange || null,
            nameStartsWith: activeLetter || null,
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
      selectedGenre,
      selectedYears,
      selectedRes,
      selectedRange,
      activeLetter,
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
    <div ref={rootRef} className="relative px-8 pr-11 pt-14 pb-12">
      {/* Header & Primary Controls */}
      <div className="mb-3.5 flex flex-wrap items-center justify-between gap-4">
        <div className="flex items-baseline gap-2.5">
          <h1 className="text-xl font-bold tracking-tight text-white">
            {favoritesOnly ? t("nav.favorites") : libraryName}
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
              { id: "Movie,Series", label: t("lib.all") },
              { id: "Movie", label: t("lib.movies") },
              { id: "Series", label: t("lib.series") },
            ].map((item) => (
              <button
                key={item.id}
                type="button"
                onClick={() => setItemTypes(item.id)}
                className={`rounded-md px-2.5 py-1 font-medium transition-colors ${
                  itemTypes === item.id
                    ? "bg-white/[0.12] text-white"
                    : "text-zinc-500 hover:text-zinc-300"
                }`}
              >
                {item.label}
              </button>
            ))}
          </div>

          {/* Watched Segmented Control */}
          <div className="flex items-center rounded-lg bg-white/[0.04] p-0.5 text-xs ring-1 ring-white/[0.06]">
            {(
              [
                { id: "all", label: t("lib.all") },
                { id: "unplayed", label: t("lib.unplayed") },
                { id: "played", label: t("lib.played") },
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
              onChange={(e) => {
                setActiveLetter("");
                setSortBy(e.target.value);
              }}
              className="bg-transparent text-zinc-300 outline-none"
            >
              <option value="DateCreated,SortName" className="bg-zinc-900">
                {t("lib.sortLatest")}
              </option>
              <option value="CommunityRating,SortName" className="bg-zinc-900">
                {t("lib.sortRating")}
              </option>
              <option value="ProductionYear,SortName" className="bg-zinc-900">
                {t("lib.sortYear")}
              </option>
              <option value="SortName" className="bg-zinc-900">
                {t("lib.sortName")}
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
            >
              <ArrowUpDown className="h-3.5 w-3.5" />
            </button>
          </div>
        </div>
      </div>

      {/* Multi-Dimensional Filter Strip (Genre / Year / Resolution / Dynamic Range) */}
      <div className="mb-6 flex flex-wrap items-center gap-2 text-xs">
        {genres.length > 0 && (
          <select
            value={selectedGenre}
            onChange={(e) => setSelectedGenre(e.target.value)}
            className="rounded-lg bg-white/[0.04] px-2.5 py-1.5 text-zinc-300 outline-none ring-1 ring-white/[0.06] hover:ring-white/[0.14]"
          >
            <option value="" className="bg-zinc-900">
              {t("lib.filterGenre")}
            </option>
            {genres.map((g) => (
              <option key={g} value={g} className="bg-zinc-900">
                {g}
              </option>
            ))}
          </select>
        )}

        <select
          value={selectedYears}
          onChange={(e) => setSelectedYears(e.target.value)}
          className="rounded-lg bg-white/[0.04] px-2.5 py-1.5 text-zinc-300 outline-none ring-1 ring-white/[0.06] hover:ring-white/[0.14]"
        >
          <option value="" className="bg-zinc-900">
            {t("lib.filterYear")}
          </option>
          {YEAR_OPTIONS.map((yo) => (
            <option key={yo.value} value={yo.value} className="bg-zinc-900">
              {yo.label}
            </option>
          ))}
        </select>

        <select
          value={selectedRes}
          onChange={(e) => setSelectedRes(e.target.value)}
          className="rounded-lg bg-white/[0.04] px-2.5 py-1.5 text-zinc-300 outline-none ring-1 ring-white/[0.06] hover:ring-white/[0.14]"
        >
          <option value="" className="bg-zinc-900">
            {t("lib.filterRes")}: {t("lib.all")}
          </option>
          <option value="4k" className="bg-zinc-900">
            4K UHD (2160p)
          </option>
          <option value="1080p" className="bg-zinc-900">
            1080p Full HD
          </option>
          <option value="720p" className="bg-zinc-900">
            720p / SD
          </option>
        </select>

        <select
          value={selectedRange}
          onChange={(e) => setSelectedRange(e.target.value)}
          className="rounded-lg bg-white/[0.04] px-2.5 py-1.5 text-zinc-300 outline-none ring-1 ring-white/[0.06] hover:ring-white/[0.14]"
        >
          <option value="" className="bg-zinc-900">
            {t("lib.filterHdr")}: {t("lib.all")}
          </option>
          <option value="dovi" className="bg-zinc-900">
            Dolby Vision (杜比视界)
          </option>
          <option value="hdr" className="bg-zinc-900">
            HDR10 / HLG / DoVi
          </option>
          <option value="sdr" className="bg-zinc-900">
            SDR
          </option>
        </select>

        {hasExtraFilters && (
          <button
            type="button"
            onClick={() => {
              setSelectedGenre("");
              setSelectedYears("");
              setSelectedRes("");
              setSelectedRange("");
              setActiveLetter("");
            }}
            className="inline-flex items-center gap-1 rounded-lg bg-white/[0.07] px-2.5 py-1.5 font-medium text-zinc-200 transition-colors hover:bg-white/[0.14] hover:text-white"
          >
            <RotateCcw className="h-3 w-3" />
            <span>{t("lib.resetFilters")}</span>
          </button>
        )}
      </div>

      {/* Floating Right-Edge A-Z Quick Index Rail */}
      <div className="fixed right-2.5 top-1/2 z-20 hidden -translate-y-1/2 flex-col items-center gap-0.5 rounded-full border border-white/[0.06] bg-black/45 px-1 py-2 backdrop-blur-md md:flex">
        {AZ_LETTERS.map((ch) => {
          const active = activeLetter === ch;
          return (
            <button
              key={ch}
              type="button"
              onClick={() => setActiveLetter((prev) => (prev === ch ? "" : ch))}
              className={`flex h-4 w-4 items-center justify-center rounded-full text-[9.5px] font-semibold transition-colors ${
                active
                  ? "bg-white text-zinc-950"
                  : "text-zinc-500 hover:bg-white/10 hover:text-zinc-200"
              }`}
              title={ch === "#" ? "0-9 / 符号" : `首字母 ${ch}`}
            >
              {ch}
            </button>
          );
        })}
      </div>

      {/* Poster Wall Grid */}
      {loading ? (
        <div className="flex h-72 items-center justify-center">
          <Loader2 className="h-6 w-6 animate-spin text-zinc-500" />
        </div>
      ) : items.length === 0 ? (
        <div className="flex h-72 items-center justify-center text-xs text-zinc-500">
          {t("lib.empty")}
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
