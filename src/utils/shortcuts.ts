export type ShortcutActionId =
  | "togglePlay"
  | "toggleFullscreen"
  | "seekBackward"
  | "seekForwardHold"
  | "volumeUp"
  | "volumeDown"
  | "toggleMute"
  | "speedDown"
  | "speedUp"
  | "speedReset"
  | "framePrev"
  | "frameNext"
  | "subDelayMinus"
  | "subDelayPlus"
  | "toggleEpisodes"
  | "toggleDanmaku"
  | "toggleStats"
  | "globalSearch";

export interface ShortcutDefinition {
  id: ShortcutActionId;
  label: string;
  desc: string;
  category: "播放与进度" | "音量与画面" | "字幕、弹幕与全局";
  defaultKey: string;
}

export const SHORTCUT_DEFINITIONS: ShortcutDefinition[] = [
  {
    id: "togglePlay",
    label: "播放 / 暂停",
    desc: "切换视频播放与暂停状态",
    category: "播放与进度",
    defaultKey: "Space",
  },
  {
    id: "seekBackward",
    label: "快退 5 秒",
    desc: "向后精准跳转 5 秒",
    category: "播放与进度",
    defaultKey: "ArrowLeft",
  },
  {
    id: "seekForwardHold",
    label: "快进 5 秒 / 长按倍速",
    desc: "点按快进 5 秒，按住触发临时倍速快进",
    category: "播放与进度",
    defaultKey: "ArrowRight",
  },
  {
    id: "speedDown",
    label: "降低常驻倍速",
    desc: "每次步进 -0.25×",
    category: "播放与进度",
    defaultKey: "[",
  },
  {
    id: "speedUp",
    label: "提高常驻倍速",
    desc: "每次步进 +0.25×",
    category: "播放与进度",
    defaultKey: "]",
  },
  {
    id: "speedReset",
    label: "恢复 1.0× 原速",
    desc: "一键重置播放倍速至 1.0×",
    category: "播放与进度",
    defaultKey: "\\",
  },
  {
    id: "framePrev",
    label: "逐帧后退",
    desc: "暂停查看细节时退回上一帧",
    category: "播放与进度",
    defaultKey: ",",
  },
  {
    id: "frameNext",
    label: "逐帧前进",
    desc: "暂停查看细节时步进下一帧",
    category: "播放与进度",
    defaultKey: ".",
  },
  {
    id: "toggleFullscreen",
    label: "全屏 / 退出全屏",
    desc: "无边框独占全屏切换（F11 与双击画面亦始终可用）",
    category: "音量与画面",
    defaultKey: "F",
  },
  {
    id: "volumeUp",
    label: "音量增加",
    desc: "音量提升 5%（最高 150% 增益）",
    category: "音量与画面",
    defaultKey: "ArrowUp",
  },
  {
    id: "volumeDown",
    label: "音量减小",
    desc: "音量降低 5%",
    category: "音量与画面",
    defaultKey: "ArrowDown",
  },
  {
    id: "toggleMute",
    label: "静音开关",
    desc: "静音或恢复当前音量",
    category: "音量与画面",
    defaultKey: "M",
  },
  {
    id: "toggleStats",
    label: "播放技术信息面板",
    desc: "查看 HDR 色彩管线、硬解器、缓冲码率与丢帧",
    category: "音量与画面",
    defaultKey: "I",
  },
  {
    id: "subDelayMinus",
    label: "字幕提前 (-0.1s)",
    desc: "微调字幕时间轴提前 0.1 秒",
    category: "字幕、弹幕与全局",
    defaultKey: "Z",
  },
  {
    id: "subDelayPlus",
    label: "字幕延后 (+0.1s)",
    desc: "微调字幕时间轴延后 0.1 秒",
    category: "字幕、弹幕与全局",
    defaultKey: "X",
  },
  {
    id: "toggleDanmaku",
    label: "弹幕开关",
    desc: "快速开启或隐藏弹幕图层",
    category: "字幕、弹幕与全局",
    defaultKey: "D",
  },
  {
    id: "toggleEpisodes",
    label: "选集 / 频道抽屉",
    desc: "展开或收起右侧剧集或直播频道列表",
    category: "字幕、弹幕与全局",
    defaultKey: "E",
  },
  {
    id: "globalSearch",
    label: "全局搜索面板",
    desc: "在主界面快速唤起跨库影视搜索",
    category: "字幕、弹幕与全局",
    defaultKey: "Ctrl+K",
  },
];

export const DEFAULT_KEYBINDINGS: Record<ShortcutActionId, string> =
  SHORTCUT_DEFINITIONS.reduce(
    (acc, def) => {
      acc[def.id] = def.defaultKey;
      return acc;
    },
    {} as Record<ShortcutActionId, string>
  );

export function resolveKeybindings(
  overrides?: Record<string, string> | null
): Record<ShortcutActionId, string> {
  if (!overrides) return { ...DEFAULT_KEYBINDINGS };
  const merged = { ...DEFAULT_KEYBINDINGS };
  for (const def of SHORTCUT_DEFINITIONS) {
    if (Object.prototype.hasOwnProperty.call(overrides, def.id)) {
      merged[def.id] = overrides[def.id] ?? "";
    }
  }
  return merged;
}

function normalizeBaseKey(e: KeyboardEvent): string | null {
  const k = e.key;
  if (
    k === "Control" ||
    k === "Shift" ||
    k === "Alt" ||
    k === "Meta" ||
    k === "Process" ||
    k === "Dead"
  ) {
    return null;
  }
  if (k === " " || e.code === "Space") return "Space";
  if (k.length === 1) {
    if (/[a-zA-Z]/.test(k)) return k.toUpperCase();
    return k;
  }
  return k;
}

export function eventToShortcutString(e: KeyboardEvent): string | null {
  const base = normalizeBaseKey(e);
  if (!base) return null;

  const mods: string[] = [];
  if (e.ctrlKey || e.metaKey) mods.push("Ctrl");
  if (e.altKey) mods.push("Alt");
  // Include Shift for letters, F-keys, Space, Arrows, Tab, or when combined with Ctrl/Alt
  const isSinglePunctuation =
    base.length === 1 && !/[A-Z0-9]/.test(base);
  if (e.shiftKey && (!isSinglePunctuation || mods.length > 0)) {
    mods.push("Shift");
  }

  return mods.length > 0 ? `${mods.join("+")}+${base}` : base;
}

export function matchesShortcut(
  e: KeyboardEvent,
  binding: string | undefined
): boolean {
  if (!binding) return false;
  const pressed = eventToShortcutString(e);
  if (!pressed) return false;
  return pressed.toLowerCase() === binding.trim().toLowerCase();
}

export function isBaseKeyReleaseForBinding(
  e: KeyboardEvent,
  binding: string | undefined
): boolean {
  if (!binding) return false;
  const base = normalizeBaseKey(e);
  if (!base) return false;
  const targetBase = binding.split("+").pop()?.trim() ?? "";
  return base.toLowerCase() === targetBase.toLowerCase();
}

export function formatShortcutDisplay(binding: string | undefined): string {
  if (!binding || !binding.trim()) return "未绑定";
  return binding
    .split("+")
    .map((part) => {
      switch (part) {
        case "ArrowLeft":
          return "←";
        case "ArrowRight":
          return "→";
        case "ArrowUp":
          return "↑";
        case "ArrowDown":
          return "↓";
        case "PageUp":
          return "PgUp";
        case "PageDown":
          return "PgDn";
        default:
          return part;
      }
    })
    .join(" + ");
}
