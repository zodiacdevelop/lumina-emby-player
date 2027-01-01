import React, { useEffect } from "react";
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { useShallow } from "zustand/react/shallow";
import { useAppStore } from "./stores/useAppStore";
import { useMpvStore } from "./stores/useMpvStore";
import type {
  DownloadTask,
  MonitorHdrInfo,
  MpvTelemetryState,
  UpdateProgressEvent,
} from "./types/emby";
import { TitlebarAndSidebar } from "./components/layout/TitlebarAndSidebar";
import {
  AddServerModal,
  RouteSwitcherModal,
} from "./components/modals/ServerAndRouteModal";
import { CloseConfirmModal } from "./components/modals/CloseConfirmModal";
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
  const { currentRoute, hasActivePlayback, toast } = useAppStore(
    useShallow((s) => ({
      currentRoute: s.currentRoute,
      hasActivePlayback: Boolean(s.activePlayback),
      toast: s.toast,
    }))
  );

  useEffect(() => {
    void useAppStore.getState().bootstrap();

    const unlistenStateProm = listen<MpvTelemetryState>("mpv-state", (ev) => {
      useMpvStore.getState().setTelemetry(ev.payload);
    });

    const unlistenHdrProm = listen<MonitorHdrInfo>(
      "hdr-state-changed",
      (ev) => {
        useAppStore.getState().setMonitorHdr(ev.payload);
      }
    );

    const unlistenDlProm = listen<DownloadTask[]>("downloads-updated", (ev) => {
      useAppStore.getState().setDownloadsSnapshot(ev.payload);
    });

    const unlistenCloseReqProm = listen("request-close-confirm", () => {
      useAppStore.getState().setShowCloseConfirmModal(true);
    });

    const unlistenUpdaterProm = listen<UpdateProgressEvent>(
      "updater-progress",
      (ev) => {
        useAppStore.getState().setUpdateProgress(ev.payload);
      }
    );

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
          void st.playExternalMedia(pb.externalGroup.id, nextEp.id, false);
          return;
        }
        void st.closePlayback();
        return;
      }

      if (pb.mode === "server") {
        const idx = pb.episodeQueue.findIndex((e) => e.Id === pb.item.Id);
        if (idx >= 0 && idx + 1 < pb.episodeQueue.length) {
          const nextEp = pb.episodeQueue[idx + 1];
          st.showToast(`正在自动连播下一集：${nextEp.Name}`);
          void st.playMedia(nextEp, {
            serverIdOverride: pb.serverId,
            episodeQueue: pb.episodeQueue,
            seasons: pb.seasons,
          });
        } else {
          void st.closePlayback();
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
          void st.playLiveChannel(channel, nextIdx, channelList);
        } else {
          st.showToast("当前频道直播源暂时无法连接");
        }
      }
    });

    // macOS Finder "Open With -> Lumina" & native NSMenu events
    const unlistenOpenFileProm = listen<string>(
      "open-local-video-request",
      (ev) => {
        if (ev.payload) {
          void useAppStore.getState().openAndPlayLocalVideo(ev.payload, false);
        }
      }
    );
    const unlistenMenuOpenProm = listen("menu-open-local-video", () => {
      void useAppStore.getState().openAndPlayLocalVideo();
    });
    const unlistenMenuSettingsProm = listen("menu-open-settings", () => {
      useAppStore.getState().openSettingsTab("general");
    });
    const unlistenMenuPlayProm = listen("menu-toggle-play", () => {
      if (useAppStore.getState().activePlayback) {
        void invoke("mpv_toggle_pause").catch(() => {});
      }
    });
    const unlistenMenuShotProm = listen("menu-take-screenshot", () => {
      const pb = useAppStore.getState().activePlayback;
      if (!pb) return;
      void invoke<string>("mpv_take_screenshot", {
        includeSubtitles: true,
        mediaTitle: pb.item.SeriesName || pb.item.Name,
      })
        .then((saved) =>
          useAppStore.getState().showToast("已保存无损截图", "打开目录", () => {
            void invoke("reveal_in_explorer", { path: saved });
          })
        )
        .catch((err) =>
          useAppStore.getState().showToast(`截图失败: ${String(err)}`)
        );
    });

    // OS Media Controls (macOS Now Playing / Media Keys / AirPods & Windows SMTC)
    const unlistenOsNextProm = listen("os-media-next", () => {
      const st = useAppStore.getState();
      const pb = st.activePlayback;
      if (!pb) return;
      if (pb.mode === "live" && pb.liveContext) {
        const list = pb.liveContext.channelList;
        if (list.length > 1) {
          const curIdx = list.findIndex(
            (c) => c.id === pb.liveContext!.channel.id
          );
          const nextCh = list[(curIdx + 1) % list.length];
          void st.playLiveChannel(nextCh, 0, list);
        }
        return;
      }
      if (pb.mode === "external" && pb.externalGroup && pb.externalEpisodeId) {
        const eps = pb.externalGroup.episodes;
        const idx = eps.findIndex((e) => e.id === pb.externalEpisodeId);
        if (idx >= 0 && idx + 1 < eps.length) {
          void st.playExternalMedia(
            pb.externalGroup.id,
            eps[idx + 1].id,
            false
          );
        }
        return;
      }
      if (pb.mode === "server") {
        const idx = pb.episodeQueue.findIndex((e) => e.Id === pb.item.Id);
        if (idx >= 0 && idx + 1 < pb.episodeQueue.length) {
          void st.playMedia(pb.episodeQueue[idx + 1], {
            serverIdOverride: pb.serverId,
            episodeQueue: pb.episodeQueue,
            seasons: pb.seasons,
          });
        }
      }
    });

    const unlistenOsPrevProm = listen("os-media-previous", () => {
      const st = useAppStore.getState();
      const pb = st.activePlayback;
      if (!pb) return;
      if (pb.mode === "live" && pb.liveContext) {
        const list = pb.liveContext.channelList;
        if (list.length > 1) {
          const curIdx = list.findIndex(
            (c) => c.id === pb.liveContext!.channel.id
          );
          const prevCh = list[(curIdx - 1 + list.length) % list.length];
          void st.playLiveChannel(prevCh, 0, list);
        }
        return;
      }
      const nowSec = useMpvStore.getState().telemetry?.timePos ?? 0;
      if (nowSec > 8) {
        void invoke("mpv_seek", { positionSec: 0, relative: false }).catch(
          () => {}
        );
        return;
      }
      if (pb.mode === "external" && pb.externalGroup && pb.externalEpisodeId) {
        const eps = pb.externalGroup.episodes;
        const idx = eps.findIndex((e) => e.id === pb.externalEpisodeId);
        if (idx > 0) {
          void st.playExternalMedia(
            pb.externalGroup.id,
            eps[idx - 1].id,
            false
          );
        }
        return;
      }
      if (pb.mode === "server") {
        const idx = pb.episodeQueue.findIndex((e) => e.Id === pb.item.Id);
        if (idx > 0) {
          void st.playMedia(pb.episodeQueue[idx - 1], {
            serverIdOverride: pb.serverId,
            episodeQueue: pb.episodeQueue,
            seasons: pb.seasons,
          });
        }
      }
    });

    const unlistenOsStopProm = listen("os-media-stop", () => {
      if (useAppStore.getState().activePlayback) {
        void useAppStore.getState().closePlayback();
      }
    });

    return () => {
      void unlistenStateProm.then((fn) => fn());
      void unlistenHdrProm.then((fn) => fn());
      void unlistenDlProm.then((fn) => fn());
      void unlistenCloseReqProm.then((fn) => fn());
      void unlistenUpdaterProm.then((fn) => fn());
      void unlistenEofProm.then((fn) => fn());
      void unlistenLoadErrProm.then((fn) => fn());
      void unlistenOpenFileProm.then((fn) => fn());
      void unlistenMenuOpenProm.then((fn) => fn());
      void unlistenMenuSettingsProm.then((fn) => fn());
      void unlistenMenuPlayProm.then((fn) => fn());
      void unlistenMenuShotProm.then((fn) => fn());
      void unlistenOsNextProm.then((fn) => fn());
      void unlistenOsPrevProm.then((fn) => fn());
      void unlistenOsStopProm.then((fn) => fn());
    };
  }, []);

  // Suppress native Edge/WebView2 browser right-click menu outside text input fields
  useEffect(() => {
    const onGlobalContextMenu = (e: MouseEvent) => {
      const target = e.target as HTMLElement | null;
      if (
        target &&
        (target.tagName === "INPUT" ||
          target.tagName === "TEXTAREA" ||
          target.isContentEditable)
      ) {
        return;
      }
      e.preventDefault();
    };
    window.addEventListener("contextmenu", onGlobalContextMenu);
    return () => window.removeEventListener("contextmenu", onGlobalContextMenu);
  }, []);

  // Global drag-and-drop video or M3U playlist onto main shell when player is closed
  useEffect(() => {
    if (hasActivePlayback) return;
    let disposed = false;
    let unlisten: (() => void) | undefined;
    void getCurrentWindow()
      .onDragDropEvent((event) => {
        if (disposed) return;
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
        if (disposed) {
          fn();
        } else {
          unlisten = fn;
        }
      });
    return () => {
      disposed = true;
      if (unlisten) unlisten();
    };
  }, [hasActivePlayback]);

  // Global Windows Mouse Side Back Button (XButton1 / button === 3) Navigation
  useEffect(() => {
    const onMouseUp = (e: MouseEvent) => {
      if (e.button !== 3) return;
      e.preventDefault();
      const st = useAppStore.getState();
      if (st.showCloseConfirmModal) {
        st.setShowCloseConfirmModal(false);
      } else if (st.activePlayback) {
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
      {!hasActivePlayback && (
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
      <CloseConfirmModal />

      {toast && (
        <div className="glass-capsule fixed bottom-24 left-1/2 z-[90] flex -translate-x-1/2 items-center gap-3 rounded-full px-4 py-2 text-xs font-medium text-zinc-100">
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
