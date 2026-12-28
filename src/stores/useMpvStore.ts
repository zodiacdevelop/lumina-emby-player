import { create } from "zustand";
import type { MpvTelemetryState } from "../types/emby";

interface MpvStoreState {
  telemetry: MpvTelemetryState | null;
  setTelemetry: (next: MpvTelemetryState) => void;
  primePlaybackSession: (startPositionSec: number, durationSec: number) => void;
}

/**
 * Dedicated high-frequency (~15.4 Hz / 65ms) MPV playback telemetry store.
 * Kept isolated from `useAppStore` so playback ticks never trigger re-renders
 * in `App`, modals, sidebars, or non-timeline player controls.
 */
export const useMpvStore = create<MpvStoreState>((set) => ({
  telemetry: null,
  setTelemetry: (next) => set({ telemetry: next }),
  primePlaybackSession: (startPositionSec, durationSec) =>
    set((s) => ({
      telemetry: s.telemetry
        ? {
            ...s.telemetry,
            playing: true,
            paused: false,
            buffering: true,
            timePos: startPositionSec,
            duration: durationSec,
            subDelay: 0,
            cacheDurationSec: 0,
            cacheSpeedBps: 0,
          }
        : null,
    })),
}));
