import React, { useEffect, useRef, useState } from "react";
import {
  AlertCircle,
  ChevronLeft,
  ChevronRight,
  FolderOpen,
  HardDrive,
  Loader2,
  Play,
  Plus,
  Radio,
  RefreshCw,
} from "lucide-react";
import { useShallow } from "zustand/react/shallow";
import { useAppStore } from "../stores/useAppStore";
import {
  type EmbyMediaItem,
  type HomeSectionRow,
  extractMediaBadges,
  resolveBackdropUrl,
  resolveLogoUrl,
} from "../types/emby";
import { MediaCard } from "../components/media/MediaCard";

const homeScrollByServer = new Map<string, number>();

export const HomePage: React.FC = () => {
  const {
    servers,
    activeServerId,
    dashboardByServer,
    dashboardLoading,
    dashboardError,
    loadDashboard,
    navigate,
    playMedia,
    openAndPlayLocalVideo,
    setShowAddServerModal,
    setShowRouteSwitcherModal,
  } = useAppStore(
    useShallow((s) => ({
      servers: s.servers,
      activeServerId: s.activeServerId,
      dashboardByServer: s.dashboardByServer,
      dashboardLoading: s.dashboardLoading,
      dashboardError: s.dashboardError,
      loadDashboard: s.loadDashboard,
      navigate: s.navigate,
      playMedia: s.playMedia,
      openAndPlayLocalVideo: s.openAndPlayLocalVideo,
      setShowAddServerModal: s.setShowAddServerModal,
      setShowRouteSwitcherModal: s.setShowRouteSwitcherModal,
    }))
  );

  const [heroIdx, setHeroIdx] = useState(0);
  const rootRef = useRef<HTMLDivElement | null>(null);

  const dashboard = activeServerId
    ? dashboardByServer[activeServerId]
    : undefined;
  const heroItems = dashboard?.heroItems ?? [];

  useEffect(() => {
    setHeroIdx(0);
  }, [activeServerId]);

  useEffect(() => {
    if (heroIdx >= heroItems.length && heroItems.length > 0) {
      setHeroIdx(0);
    }
  }, [heroItems.length, heroIdx]);

  useEffect(() => {
    if (!activeServerId) return;
    const mainEl = rootRef.current?.closest("main");
    if (!mainEl) return;
    const saved = homeScrollByServer.get(activeServerId) ?? 0;
    requestAnimationFrame(() => {
      mainEl.scrollTop = saved;
    });
    const onScroll = () => {
      homeScrollByServer.set(activeServerId, mainEl.scrollTop);
    };
    mainEl.addEventListener("scroll", onScroll, { passive: true });
    return () => mainEl.removeEventListener("scroll", onScroll);
  }, [activeServerId, !!dashboard]);

  useEffect(() => {
    if (heroItems.length <= 1) return;
    const timer = setInterval(() => {
      setHeroIdx((prev) => (prev + 1) % heroItems.length);
    }, 8500);
    return () => clearInterval(timer);
  }, [heroItems.length]);

  if (servers.length === 0 || !activeServerId) {
    return (
      <div className="flex h-full flex-col items-center justify-center px-6 text-center">
        <img
          src="/app-icon.png"
          alt="Lumina"
          className="mb-5 h-16 w-16 rounded-2xl object-cover shadow-2xl ring-1 ring-white/10"
          onError={(e) => {
            (e.currentTarget as HTMLImageElement).style.display = "none";
          }}
        />
        <h1 className="text-xl font-semibold tracking-tight text-white">
          开始使用 Lumina
        </h1>
        <p className="mt-2 max-w-md text-[13px] leading-relaxed text-zinc-500">
          支持 Emby / Jellyfin 免转码直连、WebDAV 与 SMB
          目录刮削、电视直播以及本地视频直接拖入播放
        </p>

        <div className="mt-6 flex flex-wrap items-center justify-center gap-2.5">
          <button
            type="button"
            onClick={() => setShowAddServerModal(true)}
            className="inline-flex items-center gap-2 rounded-full bg-white px-5 py-2.5 text-xs font-semibold text-zinc-950 transition-colors hover:bg-zinc-200"
          >
            <Plus className="h-3.5 w-3.5" />
            连接 Emby / Jellyfin
          </button>

          <button
            type="button"
            onClick={() => void openAndPlayLocalVideo()}
            className="inline-flex items-center gap-2 rounded-full border border-white/12 bg-white/[0.05] px-4 py-2.5 text-xs font-medium text-zinc-200 transition-colors hover:bg-white/[0.1] hover:text-white"
          >
            <FolderOpen className="h-3.5 w-3.5" />
            打开本地视频
          </button>

          <button
            type="button"
            onClick={() => navigate({ kind: "sources" })}
            className="inline-flex items-center gap-2 rounded-full border border-white/12 bg-white/[0.05] px-4 py-2.5 text-xs font-medium text-zinc-200 transition-colors hover:bg-white/[0.1] hover:text-white"
          >
            <HardDrive className="h-3.5 w-3.5" />
            挂载 WebDAV / SMB
          </button>

          <button
            type="button"
            onClick={() => navigate({ kind: "livetv" })}
            className="inline-flex items-center gap-2 rounded-full border border-white/12 bg-white/[0.05] px-4 py-2.5 text-xs font-medium text-zinc-200 transition-colors hover:bg-white/[0.1] hover:text-white"
          >
            <Radio className="h-3.5 w-3.5" />
            电视直播
          </button>
        </div>
      </div>
    );
  }

  if (dashboardLoading && !dashboard) {
    return (
      <div className="flex h-full items-center justify-center">
        <Loader2 className="h-6 w-6 animate-spin text-zinc-500" />
      </div>
    );
  }

  if (dashboardError && !dashboard) {
    return (
      <div className="flex h-full flex-col items-center justify-center px-6 text-center">
        <AlertCircle className="mb-3 h-7 w-7 text-zinc-500" />
        <h3 className="text-sm font-semibold text-zinc-200">无法连接服务器</h3>
        <p className="mt-1.5 max-w-md text-xs text-zinc-500">{dashboardError}</p>
        <div className="mt-5 flex items-center gap-2.5">
          <button
            type="button"
            onClick={() => void loadDashboard(true)}
            className="inline-flex items-center gap-1.5 rounded-full bg-white px-4 py-2 text-xs font-semibold text-zinc-950 hover:bg-zinc-200"
          >
            <RefreshCw className="h-3.5 w-3.5" /> 重试
          </button>
          <button
            type="button"
            onClick={() => setShowRouteSwitcherModal(true)}
            className="rounded-full border border-white/10 bg-white/[0.04] px-4 py-2 text-xs text-zinc-300 hover:bg-white/[0.08]"
          >
            切换线路
          </button>
        </div>
      </div>
    );
  }

  const safeHeroIdx = heroIdx < heroItems.length ? heroIdx : 0;
  const activeHero = heroItems[safeHeroIdx] ?? heroItems[0];
  const heroBackdrop = activeHero
    ? resolveBackdropUrl(activeServerId, activeHero, 1920)
    : null;
  const heroLogo = activeHero
    ? resolveLogoUrl(activeServerId, activeHero, 720)
    : null;
  const heroBadges = extractMediaBadges(activeHero?.MediaSources?.[0]);

  const heroMetaParts: string[] = [];
  if (activeHero?.ProductionYear) {
    heroMetaParts.push(String(activeHero.ProductionYear));
  }
  if (activeHero?.Genres && activeHero.Genres.length > 0) {
    heroMetaParts.push(activeHero.Genres.slice(0, 2).join(" / "));
  }
  if (activeHero?.CommunityRating) {
    heroMetaParts.push(`★ ${activeHero.CommunityRating.toFixed(1)}`);
  }
  if (heroBadges.length > 0) {
    heroMetaParts.push(heroBadges.slice(0, 2).join(" · "));
  }

  const handleCardOpen = (item: EmbyMediaItem) => {
    if (item.Type === "Episode" && item.SeriesId) {
      navigate({ kind: "detail", itemId: item.SeriesId });
    } else {
      navigate({ kind: "detail", itemId: item.Id });
    }
  };

  const handleQuickPlay = (item: EmbyMediaItem) => {
    if (item.Type === "Series") {
      navigate({ kind: "detail", itemId: item.Id });
    } else {
      void playMedia(item);
    }
  };

  return (
    <div ref={rootRef} className="pb-14">
      {/* Edge-to-Edge Full-Bleed Cinema Hero */}
      {activeHero && (
        <section className="group/hero relative h-[460px] lg:h-[510px] w-full overflow-hidden">
          {heroBackdrop && (
            <img
              key={activeHero.Id}
              src={heroBackdrop}
              alt={activeHero.Name}
              className="h-full w-full object-cover object-center transition-opacity duration-700"
            />
          )}

          {/* Subtle Cinema Vignette */}
          <div className="absolute inset-0 bg-gradient-to-t from-[#0b0b0e] via-[#0b0b0e]/35 to-black/20" />
          <div className="absolute inset-0 bg-gradient-to-r from-[#0b0b0e]/90 via-[#0b0b0e]/35 to-transparent" />

          <div className="absolute bottom-9 left-8 right-8 flex items-end justify-between gap-8">
            <div className="max-w-xl">
              {heroLogo ? (
                <img
                  src={heroLogo}
                  alt={activeHero.Name}
                  className="mb-3.5 max-h-20 max-w-sm object-contain object-left drop-shadow-[0_6px_24px_rgba(0,0,0,0.85)]"
                />
              ) : (
                <h1 className="mb-2.5 text-3xl sm:text-4xl font-bold tracking-tight text-white drop-shadow">
                  {activeHero.Name}
                </h1>
              )}

              {heroMetaParts.length > 0 && (
                <div className="mb-2.5 text-xs font-medium tracking-wide text-zinc-300/90">
                  {heroMetaParts.join("  ·  ")}
                </div>
              )}

              {activeHero.Overview && (
                <p className="line-clamp-2 max-w-lg text-[13px] leading-relaxed text-zinc-300/85">
                  {activeHero.Overview}
                </p>
              )}

              <div className="mt-5 flex items-center gap-2.5">
                <button
                  type="button"
                  onClick={() => handleQuickPlay(activeHero)}
                  className="inline-flex items-center gap-2 rounded-full bg-white px-6 py-2.5 text-[13px] font-semibold text-zinc-950 shadow-lg transition-colors hover:bg-zinc-200"
                >
                  <Play className="h-3.5 w-3.5 fill-zinc-950" />
                  <span>
                    {activeHero.Type === "Series" ? "查看剧集" : "播放"}
                  </span>
                </button>

                {activeHero.Type !== "Series" && (
                  <button
                    type="button"
                    onClick={() =>
                      navigate({ kind: "detail", itemId: activeHero.Id })
                    }
                    className="rounded-full border border-white/12 bg-white/[0.08] px-5 py-2.5 text-[13px] font-medium text-white backdrop-blur-md transition-colors hover:bg-white/[0.15]"
                  >
                    详情
                  </button>
                )}
              </div>
            </div>

            {/* Minimalist Slide Dots & Quiet Refresh */}
            <div className="hidden sm:flex items-center gap-3 pb-1.5">
              {heroItems.length > 1 && (
                <div className="flex items-center gap-1.5">
                  {heroItems.map((h, i) => (
                    <button
                      key={h.Id}
                      type="button"
                      onClick={() => setHeroIdx(i)}
                      className={`h-1.5 rounded-full transition-all ${
                        i === safeHeroIdx
                          ? "w-5 bg-white"
                          : "w-1.5 bg-white/30 hover:bg-white/55"
                      }`}
                    />
                  ))}
                </div>
              )}

              <button
                type="button"
                onClick={() => void loadDashboard(true)}
                className="flex h-7 w-7 items-center justify-center rounded-full text-zinc-400 opacity-0 transition-all group-hover/hero:opacity-100 hover:bg-white/10 hover:text-white"
                title="刷新首页"
              >
                <RefreshCw className="h-3.5 w-3.5" />
              </button>
            </div>
          </div>
        </section>
      )}

      {/* Content Swimlanes */}
      <div className="mt-3 space-y-8 px-8">
        {(dashboard?.sections ?? []).map((row) => (
          <SwimlaneSection
            key={row.id}
            serverId={activeServerId}
            row={row}
            onOpenItem={handleCardOpen}
            onQuickPlay={handleQuickPlay}
            onOpenLibrary={(libraryId, cleanTitle) =>
              navigate({
                kind: "library",
                libraryId,
                libraryName: cleanTitle,
              })
            }
          />
        ))}
      </div>
    </div>
  );
};

const SwimlaneSection: React.FC<{
  serverId: string;
  row: HomeSectionRow;
  onOpenItem: (item: EmbyMediaItem) => void;
  onQuickPlay: (item: EmbyMediaItem) => void;
  onOpenLibrary: (libraryId: string, cleanTitle: string) => void;
}> = ({ serverId, row, onOpenItem, onQuickPlay, onOpenLibrary }) => {
  const scrollerRef = useRef<HTMLDivElement | null>(null);

  const cleanTitle = row.title
    .replace("最新添加 · ", "")
    .replace("接下来播放", "接下来");

  const scrollByOffset = (dir: -1 | 1) => {
    scrollerRef.current?.scrollBy({
      left: dir * 680,
      behavior: "smooth",
    });
  };

  return (
    <section className="group/lane">
      <div className="mb-3 flex items-center justify-between">
        {row.libraryId ? (
          <button
            type="button"
            onClick={() => onOpenLibrary(row.libraryId!, cleanTitle)}
            className="inline-flex items-center gap-1 text-[16px] font-semibold tracking-tight text-zinc-100 transition-colors hover:text-white"
          >
            <span>{cleanTitle}</span>
            <ChevronRight className="h-4 w-4 text-zinc-500" />
          </button>
        ) : (
          <h2 className="text-[16px] font-semibold tracking-tight text-zinc-100">
            {cleanTitle}
          </h2>
        )}

        <div className="flex items-center gap-1 opacity-0 transition-opacity duration-150 group-hover/lane:opacity-100">
          <button
            type="button"
            onClick={() => scrollByOffset(-1)}
            className="flex h-7 w-7 items-center justify-center rounded-full bg-white/[0.06] text-zinc-400 transition-colors hover:bg-white/[0.14] hover:text-white"
          >
            <ChevronLeft className="h-4 w-4" />
          </button>
          <button
            type="button"
            onClick={() => scrollByOffset(1)}
            className="flex h-7 w-7 items-center justify-center rounded-full bg-white/[0.06] text-zinc-400 transition-colors hover:bg-white/[0.14] hover:text-white"
          >
            <ChevronRight className="h-4 w-4" />
          </button>
        </div>
      </div>

      <div
        ref={scrollerRef}
        className="flex gap-4 overflow-x-auto pb-2 pt-0.5 no-scrollbar"
      >
        {row.items.map((item) => (
          <MediaCard
            key={item.Id}
            serverId={serverId}
            item={item}
            shape={row.cardShape}
            onClick={onOpenItem}
            onQuickPlay={(it) => onQuickPlay(it)}
          />
        ))}
      </div>
    </section>
  );
};
