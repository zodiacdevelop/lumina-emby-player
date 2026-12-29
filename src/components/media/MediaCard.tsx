import React, { useEffect, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import {
  Check,
  Download,
  Eye,
  Film,
  Heart,
  Info,
  Play,
  RotateCcw,
  Tv,
} from "lucide-react";
import { useAppStore } from "../../stores/useAppStore";
import {
  type EmbyMediaItem,
  resolveBackdropUrl,
  resolvePosterUrl,
} from "../../types/emby";
import {
  ContextMenu,
  type ContextMenuEntry,
} from "../common/ContextMenu";

interface MediaCardProps {
  serverId: string;
  item: EmbyMediaItem;
  shape?: "poster" | "backdrop";
  onClick: (item: EmbyMediaItem) => void;
  onQuickPlay?: (item: EmbyMediaItem, e: React.MouseEvent) => void;
}

export const MediaCard: React.FC<MediaCardProps> = ({
  serverId,
  item,
  shape = "poster",
  onClick,
  onQuickPlay,
}) => {
  const [imgLoaded, setImgLoaded] = useState(false);
  const [imgError, setImgError] = useState(false);
  const [playedOverride, setPlayedOverride] = useState<boolean | null>(null);
  const [favOverride, setFavOverride] = useState<boolean | null>(null);
  const [menuPos, setMenuPos] = useState<{ x: number; y: number } | null>(null);

  const isPlayed = playedOverride ?? Boolean(item.UserData?.Played);
  const isFavorite = favOverride ?? Boolean(item.UserData?.IsFavorite);

  const imgUrl =
    shape === "backdrop"
      ? resolveBackdropUrl(serverId, item, 640) ??
        resolvePosterUrl(serverId, item, 460)
      : resolvePosterUrl(serverId, item, 460) ??
        resolveBackdropUrl(serverId, item, 640);

  useEffect(() => {
    setPlayedOverride(null);
    setFavOverride(null);
  }, [item.Id, item.UserData?.Played, item.UserData?.IsFavorite]);

  useEffect(() => {
    setImgError(false);
    setImgLoaded(false);
  }, [imgUrl]);

  const progressPct = (() => {
    if (playedOverride === false) return 0;
    if (item.UserData?.PlayedPercentage && item.UserData.PlayedPercentage > 0) {
      return Math.min(100, Math.max(2, item.UserData.PlayedPercentage));
    }
    if (
      item.UserData?.PlaybackPositionTicks &&
      item.RunTimeTicks &&
      item.RunTimeTicks > 0
    ) {
      return Math.min(
        100,
        Math.max(
          2,
          (item.UserData.PlaybackPositionTicks / item.RunTimeTicks) * 100
        )
      );
    }
    return 0;
  })();

  const subtitle = (() => {
    if (item.Type === "Episode") {
      const s = item.ParentIndexNumber ?? 1;
      const e = item.IndexNumber ?? 1;
      return `S${String(s).padStart(2, "0")}E${String(e).padStart(2, "0")} · ${
        item.Name
      }`;
    }
    const parts: string[] = [];
    if (item.ProductionYear) parts.push(String(item.ProductionYear));
    if (item.CommunityRating) {
      parts.push(`★ ${item.CommunityRating.toFixed(1)}`);
    } else if (item.Genres?.[0]) {
      parts.push(item.Genres[0]);
    }
    return parts.join(" · ") || "\u00A0";
  })();

  const displayTitle =
    item.Type === "Episode" && item.SeriesName ? item.SeriesName : item.Name;

  const buildMenuEntries = (): ContextMenuEntry[] => {
    const st = useAppStore.getState();
    const hasResume = (item.UserData?.PlaybackPositionTicks ?? 0) > 0;
    const entries: ContextMenuEntry[] = [
      {
        id: "play_now",
        label: hasResume ? "继续播放" : "立即播放",
        icon: <Play className="h-3.5 w-3.5" />,
        onSelect: () => {
          void st.playMedia(item, { serverIdOverride: serverId });
        },
      },
    ];

    if (hasResume) {
      entries.push({
        id: "play_from_start",
        label: "从头开始播放",
        icon: <RotateCcw className="h-3.5 w-3.5" />,
        onSelect: () => {
          void st.playMedia(item, {
            serverIdOverride: serverId,
            startFromBeginning: true,
          });
        },
      });
    }

    entries.push({
      id: "open_detail",
      label: "查看详情与分季",
      icon: <Info className="h-3.5 w-3.5" />,
      onSelect: () => onClick(item),
    });

    entries.push({ kind: "divider", id: "d1" });

    entries.push({
      id: "toggle_fav",
      label: isFavorite ? "取消收藏" : "加入我的收藏",
      icon: (
        <Heart className={`h-3.5 w-3.5 ${isFavorite ? "fill-white" : ""}`} />
      ),
      onSelect: () => {
        const next = !isFavorite;
        setFavOverride(next);
        void invoke("toggle_item_favorite", {
          serverId,
          itemId: item.Id,
          favorite: next,
        })
          .then(() => {
            st.showToast(next ? "已加入收藏" : "已从收藏移除");
            void st.loadDashboard(false);
          })
          .catch((err) => {
            setFavOverride(!next);
            st.showToast(`操作失败: ${String(err)}`);
          });
      },
    });

    entries.push({
      id: "toggle_played",
      label: isPlayed ? "标记为未观看" : "标记为已观看",
      icon: <Eye className="h-3.5 w-3.5" />,
      onSelect: () => {
        const next = !isPlayed;
        setPlayedOverride(next);
        void invoke("toggle_item_played", {
          serverId,
          itemId: item.Id,
          played: next,
        })
          .then(() => {
            st.showToast(next ? "已标记为已观看" : "已标记为未观看");
            void st.loadDashboard(false);
          })
          .catch((err) => {
            setPlayedOverride(!next);
            st.showToast(`操作失败: ${String(err)}`);
          });
      },
    });

    if (item.Type === "Movie" || item.Type === "Episode") {
      entries.push({
        id: "offline_dl",
        label: "加入离线缓存队列",
        icon: <Download className="h-3.5 w-3.5" />,
        onSelect: () => {
          void st.enqueueDownload(item.Id, undefined, serverId);
        },
      });
    }

    return entries;
  };

  return (
    <>
      <div
        onClick={() => onClick(item)}
        onContextMenu={(e) => {
          e.preventDefault();
          e.stopPropagation();
          setMenuPos({ x: e.clientX, y: e.clientY });
        }}
        className={`group cursor-pointer flex-shrink-0 select-none ${
          shape === "backdrop" ? "w-68 sm:w-76" : "w-38 sm:w-42"
        }`}
      >
        <div
          className={`relative overflow-hidden rounded-xl bg-zinc-900 ring-1 ring-white/[0.07] transition-all duration-250 ease-out group-hover:-translate-y-1 group-hover:ring-white/25 group-hover:shadow-[0_16px_36px_rgba(0,0,0,0.65)] ${
            shape === "backdrop" ? "aspect-video" : "aspect-[2/3]"
          }`}
        >
          {imgUrl && !imgError ? (
            <img
              src={imgUrl}
              alt={displayTitle}
              loading="lazy"
              onLoad={() => setImgLoaded(true)}
              onError={() => setImgError(true)}
              className={`h-full w-full object-cover transition-all duration-500 group-hover:scale-[1.03] ${
                imgLoaded ? "opacity-100" : "opacity-0"
              }`}
            />
          ) : (
            <div className="flex h-full w-full flex-col items-center justify-center bg-zinc-900 p-4 text-center text-zinc-600">
              {item.Type === "Series" ? (
                <Tv className="mb-2 h-7 w-7 opacity-40" />
              ) : (
                <Film className="mb-2 h-7 w-7 opacity-40" />
              )}
              <span className="line-clamp-2 text-xs text-zinc-500">
                {displayTitle}
              </span>
            </div>
          )}

          {item.UserData?.UnplayedItemCount &&
          item.UserData.UnplayedItemCount > 0 ? (
            <span className="pointer-events-none absolute right-2 top-2 rounded-md bg-black/70 px-1.5 py-0.5 text-[10.5px] font-semibold tabular-nums text-zinc-100 ring-1 ring-white/10 backdrop-blur-md">
              {item.UserData.UnplayedItemCount}
            </span>
          ) : isPlayed && progressPct === 0 ? (
            <span className="pointer-events-none absolute right-2 top-2 flex h-5 w-5 items-center justify-center rounded-full bg-black/65 text-zinc-200 ring-1 ring-white/15 backdrop-blur-md">
              <Check className="h-3 w-3 stroke-[2.5]" />
            </span>
          ) : null}

          <div className="absolute inset-0 flex items-center justify-center bg-black/25 opacity-0 transition-opacity duration-200 group-hover:opacity-100">
            <button
              type="button"
              onClick={(e) => {
                if (onQuickPlay) {
                  e.stopPropagation();
                  onQuickPlay(item, e);
                }
              }}
              className="flex h-11 w-11 items-center justify-center rounded-full bg-white/95 text-zinc-950 shadow-2xl transition-transform duration-150 hover:scale-108 active:scale-95"
              title="播放"
            >
              <Play className="ml-0.5 h-4 w-4 fill-zinc-950" />
            </button>
          </div>

          {progressPct > 0 && (
            <div className="absolute inset-x-0 bottom-0 h-1 bg-black/65">
              <div
                className="h-full bg-white/90"
                style={{ width: `${progressPct}%` }}
              />
            </div>
          )}
        </div>

        <div className="mt-2 px-0.5">
          <div className="truncate text-[13px] font-medium text-zinc-200 transition-colors group-hover:text-white">
            {displayTitle}
          </div>
          <div className="mt-0.5 truncate text-[11.5px] tabular-nums text-zinc-500">
            {subtitle}
          </div>
        </div>
      </div>

      {menuPos && (
        <ContextMenu
          x={menuPos.x}
          y={menuPos.y}
          entries={buildMenuEntries()}
          onClose={() => setMenuPos(null)}
        />
      )}
    </>
  );
};
