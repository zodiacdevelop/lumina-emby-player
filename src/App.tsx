import React, { useEffect } from "react";
import { listen } from "@tauri-apps/api/event";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { useAppStore } from "./stores/useAppStore";
import type {
  DownloadTask,
  MonitorHdrInfo,
  MpvTelemetryState,
} from "./types/emby";
import { TitlebarAndSidebar } from "./components/layout/TitlebarAndSidebar";
import {
  AddServerModal,
  RouteSwitcherModal,
} from "./components/modals/ServerAndRouteModal";
import { SearchCommandModal } from "./components/modals/SearchCommandModal";
import { HomePage } from "./pages/HomePage";
import { LibraryPage } from "./pages/LibraryPage";
import { DetailPage } from "./pages/DetailPage";
import { DownloadsPage } from "./pages/DownloadsPage";
import { LiveTvPage } from "./pages/LiveTvPage";
import {
  ExternalSourceDetailPage,
  ExternalSourcesPage,
} from "./pages/ExternalSourcesPage";
import { SettingsPage } from "./pages/SettingsPage";
import { PlayerOverlay } from "./components/player/PlayerOverlay";

const VIDEO_EXT_RE =
  /\.(mkv|mp4|m4v|mov|avi|ts|m2ts|mts|webm|flv|wmv|mpg|mpeg|rmvb|iso)$/i;
const PLAYLIST_EXT_RE = /\.(m3u|m3u8)$/i;

export const App: React.FC = () => {
  const {
    currentRoute,
    activePlayback,
    toast,
    bootstrap,
    setMpvTelemetry,
    setMonitorHdr,
    setDownloadsSnapshot,
    playMedia,
    playExternalMedia,
    playLiveChannel,
    closePlayback,
  } = useAppStore();

  useEffect(() => {
    void bootstrap();

    const unlistenStateProm = listen<MpvTelemetryState>("mpv-state", (ev) => {
      setMpvTelemetry(ev.payload);
    });

    const unlistenHdrProm = listen<MonitorHdrInfo>(
      "hdr-state-changed",
      (ev) => {
        setMonitorHdr(ev.payload);
      }
    );

    const unlistenDlProm = listen<DownloadTask[]>("downloads-updated", (ev) => {
      setDownloadsSnapshot(ev.payload);
    });

    const unlistenEofProm = listen("mpv-eof", () => {
      const st = useAppStore.getState();
      const pb = st.activePlayback;
      if (!pb) return;

      if (pb.mode === "external" && pb.externalGroup && pb.externalEpisodeId) {
        const eps = pb.externalGroup.episodes;
        const idx = eps.findIndex((e) => e.id === pb.externalEpisodeId);
        if (idx >= 0 && idx + 1 < eps.length) {
          const nextEp = eps[idx + 1];
          st.showToast(`正在自动连播下一集：${nextEp.fileName}`);
          void playExternalMedia(pb.externalGroup.id, nextEp.id, false);
          return;
        }
        void closePlayback();
        return;
      }

      if (pb.mode === "server") {
        const idx = pb.episodeQueue.findIndex((e) => e.Id === pb.item.Id);
        if (idx >= 0 && idx + 1 < pb.episodeQueue.length) {
          const nextEp = pb.episodeQueue[idx + 1];
          st.showToast(`正在自动连播下一集：${nextEp.Name}`);
          void playMedia(nextEp, {
            serverIdOverride: pb.serverId,
            episodeQueue: pb.episodeQueue,
            seasons: pb.seasons,
          });
        } else {
          void closePlayback();
        }
      }
    });

    const unlistenLoadErrProm = listen<string>("mpv-load-error", () => {
      const st = useAppStore.getState();
      const pb = st.activePlayback;
      if (pb?.mode === "live" && pb.liveContext) {
        const { channel, sourceIndex, channelList } = pb.liveContext;
        if (sourceIndex + 1 < channel.sources.length) {
          const nextIdx = sourceIndex + 1;
          st.showToast(
            `当前直播源连接中断，正在自动切换至 ${channel.sources[nextIdx].label}`
          );
          void playLiveChannel(channel, nextIdx, channelList);
        } else {
          st.showToast("当前频道直播源暂时无法连接");
        }
      }
    });

    return () => {
      void unlistenStateProm.then((fn) => fn());
      void unlistenHdrProm.then((fn) => fn());
      void unlistenDlProm.then((fn) => fn());
      void unlistenEofProm.then((fn) => fn());
      void unlistenLoadErrProm.then((fn) => fn());
    };
  }, []);

  // Global drag-and-drop video or M3U playlist onto main shell when player is closed
  useEffect(() => {
    if (activePlayback) return;
    let unlisten: (() => void) | undefined;
    void getCurrentWindow()
      .onDragDropEvent((event) => {
        if (event.payload.type === "drop") {
          const paths = event.payload.paths;
          const videoFile = paths.find((p) => VIDEO_EXT_RE.test(p));
          if (videoFile) {
            void useAppStore.getState().openAndPlayLocalVideo(videoFile, false);
            return;
          }
          const playlistFile = paths.find((p) => PLAYLIST_EXT_RE.test(p));
          if (playlistFile) {
            const name =
              playlistFile.split(/[\\/]/).pop()?.replace(/\.[^.]+$/, "") ||
              "本地直播列表";
            const st = useAppStore.getState();
            st.navigate({ kind: "livetv" });
            void st
              .addOrRefreshIptvSubscription({
                name,
                kind: "file",
                sourceUrlOrPath: playlistFile,
              })
              .catch((err) => st.showToast(`导入失败: ${String(err)}`));
          }
        }
      })
      .then((fn) => {
        unlisten = fn;
      });
    return () => {
      if (unlisten) unlisten();
    };
  }, [!!activePlayback]);

  // Global Windows Mouse Side Back Button (XButton1 / button === 3) Navigation
  useEffect(() => {
    const onMouseUp = (e: MouseEvent) => {
      if (e.button !== 3) return;
      e.preventDefault();
      const st = useAppStore.getState();
      if (st.activePlayback) {
        void st.closePlayback();
      } else if (st.showSearchModal) {
        st.setShowSearchModal(false);
      } else if (st.showRouteSwitcherModal) {
        st.setShowRouteSwitcherModal(false);
      } else if (st.showAddServerModal) {
        st.setShowAddServerModal(false);
      } else if (st.historyStack.length > 0) {
        st.goBack();
      }
    };
    window.addEventListener("mouseup", onMouseUp);
    return () => window.removeEventListener("mouseup", onMouseUp);
  }, []);

  return (
    <>
      {!activePlayback && (
        <TitlebarAndSidebar>
          {currentRoute.kind === "home" && <HomePage />}
          {currentRoute.kind === "library" && (
            <LibraryPage
              libraryId={currentRoute.libraryId}
              libraryName={currentRoute.libraryName}
            />
          )}
          {currentRoute.kind === "favorites" && (
            <LibraryPage libraryName="我的收藏" favoritesOnly />
          )}
          {currentRoute.kind === "detail" && (
            <DetailPage itemId={currentRoute.itemId} />
          )}
          {currentRoute.kind === "downloads" && <DownloadsPage />}
          {currentRoute.kind === "livetv" && <LiveTvPage />}
          {currentRoute.kind === "sources" && <ExternalSourcesPage />}
          {currentRoute.kind === "sourceDetail" && (
            <ExternalSourceDetailPage groupId={currentRoute.groupId} />
          )}
          {currentRoute.kind === "settings" && <SettingsPage />}
        </TitlebarAndSidebar>
      )}

      <PlayerOverlay />

      <AddServerModal />
      <RouteSwitcherModal />
      <SearchCommandModal />

      {toast && (
        <div className="glass-capsule fixed bottom-24 left-1/2 z-50 flex -translate-x-1/2 items-center gap-3 rounded-full px-4 py-2 text-xs font-medium text-zinc-100">
          <span>{toast.message}</span>
          {toast.actionLabel && toast.onAction && (
            <button
              type="button"
              onClick={toast.onAction}
              className="rounded-full bg-white px-2.5 py-0.5 font-semibold text-zinc-950 hover:bg-zinc-200"
            >
              {toast.actionLabel}
            </button>
          )}
        </div>
      )}
    </>
  );
};

export default App;
