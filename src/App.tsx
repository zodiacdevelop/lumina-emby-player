import React, { useEffect } from "react";
import { listen } from "@tauri-apps/api/event";
import { useAppStore } from "./stores/useAppStore";
import type { MonitorHdrInfo, MpvTelemetryState } from "./types/emby";
import { TitlebarAndSidebar } from "./components/layout/TitlebarAndSidebar";
import {
  AddServerModal,
  RouteSwitcherModal,
} from "./components/modals/ServerAndRouteModal";
import { SearchCommandModal } from "./components/modals/SearchCommandModal";
import { HomePage } from "./pages/HomePage";
import { LibraryPage } from "./pages/LibraryPage";
import { DetailPage } from "./pages/DetailPage";
import { SettingsPage } from "./pages/SettingsPage";
import { PlayerOverlay } from "./components/player/PlayerOverlay";

export const App: React.FC = () => {
  const {
    currentRoute,
    activePlayback,
    toast,
    bootstrap,
    setMpvTelemetry,
    setMonitorHdr,
    playMedia,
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

    const unlistenEofProm = listen("mpv-eof", () => {
      const st = useAppStore.getState();
      const pb = st.activePlayback;
      if (!pb) return;
      const idx = pb.episodeQueue.findIndex((e) => e.Id === pb.item.Id);
      if (idx >= 0 && idx + 1 < pb.episodeQueue.length) {
        const nextEp = pb.episodeQueue[idx + 1];
        st.showToast(`正在自动连播下一集：${nextEp.Name}`);
        void playMedia(nextEp, {
          episodeQueue: pb.episodeQueue,
          seasons: pb.seasons,
        });
      } else {
        void closePlayback();
      }
    });

    return () => {
      void unlistenStateProm.then((fn) => fn());
      void unlistenHdrProm.then((fn) => fn());
      void unlistenEofProm.then((fn) => fn());
    };
  }, []);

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
      } else if (st.showAddServerModal && st.servers.length > 0) {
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
      {/* Hide Poster Wall UI Shell during active native D3D11 HDR Playback */}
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
          {currentRoute.kind === "settings" && <SettingsPage />}
        </TitlebarAndSidebar>
      )}

      {/* Transparent Native D3D11 HDR Video Overlay & Danmaku Engine */}
      <PlayerOverlay />

      {/* Global Modals */}
      <AddServerModal />
      <RouteSwitcherModal />
      <SearchCommandModal />

      {/* Global Minimal Toast Notification */}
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
