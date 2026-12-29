import type React from "react";
import { getCurrentWindow } from "@tauri-apps/api/window";

export type PlatformKind = "windows" | "macos" | "linux";

function detectInitialPlatform(): PlatformKind {
  if (typeof navigator === "undefined") return "windows";
  const ua = `${navigator.userAgent || ""} ${navigator.platform || ""}`.toLowerCase();
  if (ua.includes("mac")) return "macos";
  if (ua.includes("win")) return "windows";
  return "linux";
}

export const PLATFORM: PlatformKind = detectInitialPlatform();
export const IS_MACOS = PLATFORM === "macos";
export const IS_WINDOWS = PLATFORM === "windows";

const INTERACTIVE_DRAG_EXCLUDE =
  "button, input, select, textarea, a, [role='button'], [data-no-drag]";

/**
 * Cross-platform custom titlebar drag & double-click maximize handler:
 * - macOS AppKit (`performWindowDragWithEvent:`): must invoke `startDragging()` synchronously
 *   during `mousedown` (`detail === 1`), while `detail === 2` toggles window zoom.
 * - Windows Win32: uses a 3px movement threshold with `buttons & 1` verification so double-click
 *   maximize is never swallowed by `WM_NCLBUTTONDOWN` and released cursors never phantom-drag.
 */
export function handlePlatformWindowDragMouseDown(
  e: React.MouseEvent,
  options: {
    isFullscreen: boolean;
    onCleanupRegister?: (cleanup: (() => void) | null) => void;
  }
): void {
  if (
    options.isFullscreen ||
    e.button !== 0 ||
    (e.target as HTMLElement | null)?.closest(INTERACTIVE_DRAG_EXCLUDE)
  ) {
    return;
  }

  const appWin = getCurrentWindow();
  e.preventDefault();

  if (IS_MACOS) {
    if (e.detail === 2) {
      void appWin.toggleMaximize();
    } else if (e.detail === 1) {
      void appWin.startDragging();
    }
    return;
  }

  if (e.detail !== 1) {
    return;
  }

  const startX = e.screenX;
  const startY = e.screenY;

  const cleanup = () => {
    window.removeEventListener("mousemove", onMove);
    window.removeEventListener("mouseup", cleanup);
    window.removeEventListener("blur", cleanup);
    options.onCleanupRegister?.(null);
  };

  const onMove = (me: MouseEvent) => {
    if ((me.buttons & 1) === 0) {
      cleanup();
      return;
    }
    if (
      Math.abs(me.screenX - startX) >= 3 ||
      Math.abs(me.screenY - startY) >= 3
    ) {
      cleanup();
      void appWin.startDragging();
    }
  };

  options.onCleanupRegister?.(cleanup);
  window.addEventListener("mousemove", onMove);
  window.addEventListener("mouseup", cleanup);
  window.addEventListener("blur", cleanup);
}

/**
 * Tauri v2 custom URI scheme origin:
 * - Windows WebView2: `http://embyimg.localhost`
 * - macOS WKWebView / Linux WebKitGTK: `embyimg://localhost`
 */
export const EMBYIMG_ORIGIN = IS_WINDOWS
  ? "http://embyimg.localhost"
  : "embyimg://localhost";

export function embyimgUrl(path: string): string {
  const clean = path.replace(/^\/+/, "");
  return `${EMBYIMG_ORIGIN}/${clean}`;
}

/**
 * Transparently normalizes persisted `embyimg` URLs if a config/library cache
 * was synced or migrated between Windows and macOS.
 */
export function normalizeEmbyimgUrl(url: string | null | undefined): string | null {
  if (!url) return null;
  if (url.startsWith("http://embyimg.localhost/")) {
    return embyimgUrl(url.slice("http://embyimg.localhost/".length));
  }
  if (url.startsWith("embyimg://localhost/")) {
    return embyimgUrl(url.slice("embyimg://localhost/".length));
  }
  return url;
}

export const REVEAL_IN_FILE_MANAGER_LABEL = IS_MACOS
  ? "在访达中显示"
  : "在资源管理器中定位";

export const FILE_MANAGER_NAME = IS_MACOS ? "访达 (Finder)" : "资源管理器";
