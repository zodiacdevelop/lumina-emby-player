import React, { useEffect, useRef, useState } from "react";
import { listen } from "@tauri-apps/api/event";
import { getCurrentWindow } from "@tauri-apps/api/window";
import {
  ChevronLeft,
  Download,
  Film,
  Folder,
  FolderOpen,
  HardDrive,
  Heart,
  Home,
  Layers,
  Maximize2,
  Minus,
  MoreHorizontal,
  PanelLeftClose,
  PanelLeftOpen,
  Plus,
  Radio,
  Search,
  Settings,
  Tv,
  X,
} from "lucide-react";
import { useShallow } from "zustand/react/shallow";
import { useAppStore } from "../../stores/useAppStore";
import {
  IS_MACOS,
  handlePlatformWindowDragMouseDown,
} from "../../utils/platform";
import {
  formatShortcutDisplay,
  resolveKeybindings,
} from "../../utils/shortcuts";
import { useI18n } from "../../utils/i18n";

export const TitlebarAndSidebar: React.FC<{ children: React.ReactNode }> = ({
  children,
}) => {
  const {
    servers,
    activeServerId,
    downloads,
    currentRoute,
    historyStack,
    sidebarCollapsed,
    dashboardByServer,
    keybindings,
    hasUpdate,
    navigate,
    goBack,
    setSidebarCollapsed,
    setShowAddServerModal,
    setShowRouteSwitcherModal,
    setShowSearchModal,
    requestWindowClose,
    switchServer,
    openAndPlayLocalVideo,
  } = useAppStore(
    useShallow((s) => ({
      servers: s.servers,
      activeServerId: s.activeServerId,
      downloads: s.downloads,
      currentRoute: s.currentRoute,
      historyStack: s.historyStack,
      sidebarCollapsed: s.sidebarCollapsed,
      dashboardByServer: s.dashboardByServer,
      keybindings: s.settings.keybindings,
      hasUpdate: Boolean(s.updateCheckResult?.hasUpdate),
      navigate: s.navigate,
      goBack: s.goBack,
      setSidebarCollapsed: s.setSidebarCollapsed,
      setShowAddServerModal: s.setShowAddServerModal,
      setShowRouteSwitcherModal: s.setShowRouteSwitcherModal,
      setShowSearchModal: s.setShowSearchModal,
      requestWindowClose: s.requestWindowClose,
      switchServer: s.switchServer,
      openAndPlayLocalVideo: s.openAndPlayLocalVideo,
    }))
  );

  const [isMaximized, setIsMaximized] = useState(false);
  const [isFullscreen, setIsFullscreen] = useState(false);
  const { t } = useI18n();
  const mainRef = useRef<HTMLElement | null>(null);
  const dragCleanupRef = useRef<(() => void) | null>(null);

  const activeDownloadingCount = downloads.filter(
    (d) => d.status === "downloading" || d.status === "queued"
  ).length;

  const activeServer = servers.find((s) => s.id === activeServerId) ?? null;
  const activeRoute = activeServer?.routes.find(
    (r) => r.id === activeServer.activeRouteId
  );
  const libraries = activeServerId
    ? dashboardByServer[activeServerId]?.libraries ?? []
    : [];

  const appWin = getCurrentWindow();
  const searchShortcutLabel = formatShortcutDisplay(
    resolveKeybindings(keybindings).globalSearch
  );

  useEffect(() => {
    let disposed = false;
    let unlistenResize: (() => void) | undefined;
    let settleTimerA: number | undefined;
    let settleTimerB: number | undefined;

    const syncWindowFlags = () => {
      if (disposed) return;
      void appWin
        .isMaximized()
        .then((m) => {
          if (!disposed) setIsMaximized(m);
        })
        .catch(() => {});
      void appWin
        .isFullscreen()
        .then((f) => {
          if (!disposed) setIsFullscreen(f);
        })
        .catch(() => {});
    };

    syncWindowFlags();

    const unlistenFsProm = listen<boolean>("fullscreen-changed", (ev) => {
      if (!disposed) setIsFullscreen(ev.payload);
    });

    void appWin
      .onResized(() => {
        if (disposed) return;
        syncWindowFlags();
        if (IS_MACOS) {
          if (settleTimerA != null) window.clearTimeout(settleTimerA);
          if (settleTimerB != null) window.clearTimeout(settleTimerB);
          settleTimerA = window.setTimeout(syncWindowFlags, 260);
          settleTimerB = window.setTimeout(syncWindowFlags, 720);
        }
      })
      .then((fn) => {
        if (disposed) {
          fn();
        } else {
          unlistenResize = fn;
        }
      });

    return () => {
      disposed = true;
      if (dragCleanupRef.current) {
        dragCleanupRef.current();
        dragCleanupRef.current = null;
      }
      if (unlistenResize) unlistenResize();
      void unlistenFsProm.then((fn) => fn());
      if (settleTimerA != null) window.clearTimeout(settleTimerA);
      if (settleTimerB != null) window.clearTimeout(settleTimerB);
    };
  }, []);

  // Reset scroll viewport to top when switching to pages without custom scroll-position restoration
  useEffect(() => {
    if (
      currentRoute.kind !== "home" &&
      currentRoute.kind !== "library" &&
      currentRoute.kind !== "favorites"
    ) {
      if (mainRef.current) {
        mainRef.current.scrollTop = 0;
      }
    }
  }, [currentRoute]);

  const handleHeaderDoubleClick = (e: React.MouseEvent) => {
    if (IS_MACOS) return;
    if (
      !isFullscreen &&
      !(e.target as HTMLElement).closest("button, input, select, textarea, a")
    ) {
      void appWin.toggleMaximize();
    }
  };

  const handleHeaderDrag = (e: React.MouseEvent) => {
    if (dragCleanupRef.current) {
      dragCleanupRef.current();
      dragCleanupRef.current = null;
    }
    handlePlatformWindowDragMouseDown(e, {
      isFullscreen,
      onCleanupRegister: (fn) => {
        dragCleanupRef.current = fn;
      },
    });
  };

  const macWindowed = IS_MACOS && !isFullscreen;

  return (
    <div
      className={`flex h-screen w-screen overflow-hidden bg-[#0b0b0e] text-zinc-100 ${
        IS_MACOS || isMaximized || isFullscreen
          ? "rounded-none border-0"
          : "rounded-xl border border-white/[0.07]"
      }`}
    >
      {/* Full-Height Matte Sidebar */}
      <aside
        className={`flex h-full flex-shrink-0 flex-col justify-between border-r border-white/[0.05] bg-[#101014] transition-[width] duration-250 ease-out ${
          sidebarCollapsed ? (macWindowed ? "w-19" : "w-15") : "w-56"
        }`}
      >
        {/* Top Brand & Drag Header (reserves native Traffic Lights space on macOS when windowed) */}
        <div
          onMouseDown={handleHeaderDrag}
          onDoubleClick={handleHeaderDoubleClick}
          className={`flex flex-shrink-0 items-center ${
            macWindowed
              ? sidebarCollapsed
                ? "h-20 flex-col justify-end px-2 pb-1.5"
                : "h-12 justify-between pl-[78px] pr-3"
              : sidebarCollapsed
              ? "h-12 justify-center px-3.5"
              : "h-12 justify-between px-3.5"
          }`}
        >
          {!sidebarCollapsed && (
            <div className="flex items-center gap-2.5">
              <img
                src="/app-icon.png"
                alt="Lumina"
                draggable={false}
                className="h-5 w-5 rounded-[5px] object-cover shadow-sm"
                onError={(e) => {
                  (e.currentTarget as HTMLImageElement).style.display = "none";
                }}
              />
              <span className="text-[13.5px] font-semibold tracking-tight text-zinc-100">
                Lumina
              </span>
            </div>
          )}

          <button
            type="button"
            onClick={() => setSidebarCollapsed(!sidebarCollapsed)}
            className="flex h-7 w-7 items-center justify-center rounded-lg text-zinc-500 transition-colors hover:bg-white/[0.06] hover:text-zinc-200"
            title={sidebarCollapsed ? "展开侧边栏" : "收起侧边栏"}
          >
            {sidebarCollapsed ? (
              <PanelLeftOpen className="h-4 w-4 stroke-[1.75]" />
            ) : (
              <PanelLeftClose className="h-4 w-4 stroke-[1.75]" />
            )}
          </button>
        </div>

        {/* Scrollable Navigation Body */}
        <div className="flex flex-1 flex-col gap-5 overflow-y-auto px-2.5 py-2 no-scrollbar">
          {/* Server Switcher */}
          <div className="space-y-1">
            {servers.map((srv) => {
              const isActive = srv.id === activeServerId;
              return (
                <div key={srv.id} className="group flex items-center gap-1">
                  <button
                    type="button"
                    onClick={() => void switchServer(srv.id)}
                    className={`flex min-w-0 flex-1 items-center gap-2.5 rounded-lg px-2.5 py-1.5 text-left transition-colors ${
                      isActive
                        ? "bg-white/[0.08] text-white"
                        : "text-zinc-400 hover:bg-white/[0.04] hover:text-zinc-200"
                    } ${sidebarCollapsed ? "justify-center px-0" : ""}`}
                    title={`${srv.name} (${srv.username})`}
                  >
                    <span
                      className={`h-2 w-2 flex-shrink-0 rounded-full ${
                        isActive ? "bg-emerald-400" : "bg-zinc-600"
                      }`}
                    />
                    {!sidebarCollapsed && (
                      <div className="min-w-0 flex-1">
                        <div className="flex items-center gap-1.5">
                          <span className="truncate text-[12.5px] font-medium">
                            {srv.name}
                          </span>
                          {srv.serverType === "jellyfin" && (
                            <span className="flex-shrink-0 rounded border border-white/12 px-1 text-[9.5px] text-zinc-400">
                              JF
                            </span>
                          )}
                        </div>
                        <div className="truncate text-[10.5px] text-zinc-500">
                          {activeRoute && isActive
                            ? `${activeRoute.label}${
                                activeRoute.lastPingMs != null
                                  ? ` · ${activeRoute.lastPingMs}ms`
                                  : ""
                              }`
                            : srv.username}
                        </div>
                      </div>
                    )}
                  </button>

                  {!sidebarCollapsed && isActive && (
                    <button
                      type="button"
                      onClick={() => setShowRouteSwitcherModal(true)}
                      className="flex h-7 w-7 flex-shrink-0 items-center justify-center rounded-md text-zinc-500 transition-colors hover:bg-white/[0.07] hover:text-zinc-200"
                      title="线路与连接设置"
                    >
                      <MoreHorizontal className="h-3.5 w-3.5" />
                    </button>
                  )}
                </div>
              );
            })}

            {servers.length === 0 && (
              <button
                type="button"
                onClick={() => setShowAddServerModal(true)}
                className="flex w-full items-center justify-center gap-2 rounded-lg border border-white/10 bg-white/[0.03] px-3 py-2 text-xs font-medium text-zinc-200 transition-colors hover:bg-white/[0.07]"
              >
                <Plus className="h-3.5 w-3.5" />
                {!sidebarCollapsed && <span>{t("nav.addServer")}</span>}
              </button>
            )}
          </div>

          {/* Primary Navigation */}
          <nav className="space-y-0.5">
            <SidebarNavItem
              icon={<Home className="h-4 w-4 stroke-[1.75]" />}
              label={t("nav.home")}
              collapsed={sidebarCollapsed}
              active={currentRoute.kind === "home"}
              onClick={() => navigate({ kind: "home" })}
            />
            {servers.length > 0 && (
              <SidebarNavItem
                icon={<Heart className="h-4 w-4 stroke-[1.75]" />}
                label={t("nav.favorites")}
                collapsed={sidebarCollapsed}
                active={currentRoute.kind === "favorites"}
                onClick={() => navigate({ kind: "favorites" })}
              />
            )}
            <SidebarNavItem
              icon={<HardDrive className="h-4 w-4 stroke-[1.75]" />}
              label={t("nav.sources")}
              collapsed={sidebarCollapsed}
              active={
                currentRoute.kind === "sources" ||
                currentRoute.kind === "sourceDetail"
              }
              onClick={() => navigate({ kind: "sources" })}
            />
            <SidebarNavItem
              icon={<Radio className="h-4 w-4 stroke-[1.75]" />}
              label={t("nav.livetv")}
              collapsed={sidebarCollapsed}
              active={currentRoute.kind === "livetv"}
              onClick={() => navigate({ kind: "livetv" })}
            />
            <SidebarNavItem
              icon={<Download className="h-4 w-4 stroke-[1.75]" />}
              label={
                activeDownloadingCount > 0
                  ? `${t("nav.downloads")} (${activeDownloadingCount})`
                  : t("nav.downloads")
              }
              collapsed={sidebarCollapsed}
              active={currentRoute.kind === "downloads"}
              onClick={() => navigate({ kind: "downloads" })}
            />
          </nav>

          {/* Media Libraries */}
          {libraries.length > 0 && (
            <div>
              {!sidebarCollapsed && (
                <div className="mb-1.5 px-2.5 text-[11px] font-medium text-zinc-500">
                  {t("nav.libraries")}
                </div>
              )}
              <nav className="space-y-0.5">
                {libraries.map((lib) => {
                  const isLibActive =
                    currentRoute.kind === "library" &&
                    currentRoute.libraryId === lib.Id;
                  const icon =
                    lib.CollectionType === "movies" ? (
                      <Film className="h-4 w-4 stroke-[1.75]" />
                    ) : lib.CollectionType === "tvshows" ? (
                      <Tv className="h-4 w-4 stroke-[1.75]" />
                    ) : lib.CollectionType === "boxsets" ? (
                      <Layers className="h-4 w-4 stroke-[1.75]" />
                    ) : (
                      <Folder className="h-4 w-4 stroke-[1.75]" />
                    );
                  return (
                    <SidebarNavItem
                      key={lib.Id}
                      icon={icon}
                      label={lib.Name}
                      collapsed={sidebarCollapsed}
                      active={isLibActive}
                      onClick={() =>
                        navigate({
                          kind: "library",
                          libraryId: lib.Id,
                          libraryName: lib.Name,
                        })
                      }
                    />
                  );
                })}
              </nav>
            </div>
          )}
        </div>

        {/* Bottom Footer Actions */}
        <div className="space-y-0.5 border-t border-white/[0.045] p-2.5">
          <SidebarNavItem
            icon={<FolderOpen className="h-4 w-4 stroke-[1.75]" />}
            label={t("nav.openLocal")}
            collapsed={sidebarCollapsed}
            active={false}
            onClick={() => void openAndPlayLocalVideo()}
          />
          {servers.length > 0 && (
            <SidebarNavItem
              icon={<Plus className="h-4 w-4 stroke-[1.75]" />}
              label={t("nav.addServer")}
              collapsed={sidebarCollapsed}
              active={false}
              onClick={() => setShowAddServerModal(true)}
            />
          )}
          <SidebarNavItem
            icon={<Settings className="h-4 w-4 stroke-[1.75]" />}
            label={t("nav.settings")}
            badgeDot={hasUpdate}
            collapsed={sidebarCollapsed}
            active={currentRoute.kind === "settings"}
            onClick={() => navigate({ kind: "settings" })}
          />
        </div>
      </aside>

      {/* Edge-to-Edge Main Content Stage with Floating Seamless Top Bar */}
      <div className="relative flex flex-1 flex-col overflow-hidden bg-[#0b0b0e]">
        {/* Seamless Floating Overlay Header (pointer-events-none below 28px drag strip so scrolled controls & scrollbar stay interactive) */}
        <header className="pointer-events-none absolute inset-x-0 top-0 z-30 flex h-12 items-center justify-between px-5">
          {/* Dedicated Top 28px Drag Strip (leaves 8px on right edge for custom scrollbar thumb) */}
          <div
            onMouseDown={handleHeaderDrag}
            onDoubleClick={handleHeaderDoubleClick}
            className="pointer-events-auto absolute left-0 right-2 top-0 h-7"
          />

          {/* Left: Subtle Floating Back Button */}
          <div className="pointer-events-auto relative z-10">
            {historyStack.length > 0 && (
              <button
                type="button"
                onClick={goBack}
                className="flex h-8 w-8 items-center justify-center rounded-full border border-white/10 bg-black/45 text-zinc-200 backdrop-blur-md transition-colors hover:bg-black/70 hover:text-white"
                title="返回"
              >
                <ChevronLeft className="h-4 w-4" />
              </button>
            )}
          </div>

          {/* Right: Quiet Search Pill + Clean Windows Controls */}
          <div className="pointer-events-auto relative z-10 flex items-center gap-2.5">
            {servers.length > 0 && (
              <button
                type="button"
                onClick={() => setShowSearchModal(true)}
                className="flex h-7.5 items-center gap-2 rounded-full border border-white/[0.09] bg-black/40 px-3 text-xs text-zinc-300 backdrop-blur-md transition-colors hover:border-white/20 hover:bg-black/65 hover:text-white"
                title={`搜索 (${searchShortcutLabel})`}
              >
                <Search className="h-3.5 w-3.5 text-zinc-400" />
                <span>{t("nav.search")}</span>
                <kbd className="ml-1 hidden sm:inline text-[10px] text-zinc-500">
                  {searchShortcutLabel}
                </kbd>
              </button>
            )}

            {!IS_MACOS && (
              <div className="flex items-center rounded-full border border-white/[0.07] bg-black/35 p-0.5 backdrop-blur-md">
                <button
                  type="button"
                  onClick={() => void appWin.minimize()}
                  className="flex h-6.5 w-7.5 items-center justify-center rounded-full text-zinc-400 transition-colors hover:bg-white/10 hover:text-white"
                >
                  <Minus className="h-3.5 w-3.5" />
                </button>
                <button
                  type="button"
                  onClick={() => void appWin.toggleMaximize()}
                  className="flex h-6.5 w-7.5 items-center justify-center rounded-full text-zinc-400 transition-colors hover:bg-white/10 hover:text-white"
                >
                  <Maximize2 className="h-3 w-3" />
                </button>
                <button
                  type="button"
                  onClick={() => void requestWindowClose()}
                  className="flex h-6.5 w-7.5 items-center justify-center rounded-full text-zinc-400 transition-colors hover:bg-rose-500/90 hover:text-white"
                >
                  <X className="h-3.5 w-3.5" />
                </button>
              </div>
            )}
          </div>
        </header>

        {/* Scrollable Content Viewport */}
        <main
          ref={mainRef}
          className="relative flex-1 overflow-y-auto overflow-x-hidden"
        >
          {children}
        </main>
      </div>
    </div>
  );
};

const SidebarNavItem: React.FC<{
  icon: React.ReactNode;
  label: string;
  badgeDot?: boolean;
  collapsed: boolean;
  active: boolean;
  onClick: () => void;
}> = ({ icon, label, badgeDot, collapsed, active, onClick }) => (
  <button
    type="button"
    onClick={onClick}
    title={collapsed ? label : undefined}
    className={`relative flex w-full items-center gap-2.5 rounded-lg px-2.5 py-1.5 text-[13px] transition-colors ${
      active
        ? "bg-white/[0.09] font-medium text-white"
        : "font-normal text-zinc-400 hover:bg-white/[0.04] hover:text-zinc-200"
    } ${collapsed ? "justify-center px-0" : ""}`}
  >
    <span className={`relative ${active ? "text-white" : "text-zinc-400"}`}>
      {icon}
      {badgeDot && (
        <span className="absolute -right-0.5 -top-0.5 h-1.75 w-1.75 rounded-full bg-emerald-400 ring-2 ring-[#101014]" />
      )}
    </span>
    {!collapsed && <span className="truncate">{label}</span>}
  </button>
);
