import { useAppStore } from "../stores/useAppStore";

export type UiLanguage = "zh-CN" | "zh-TW" | "en-US";

const DICT = {
  "zh-CN": {
    "nav.home": "首页",
    "nav.favorites": "收藏",
    "nav.sources": "挂载影库",
    "nav.livetv": "电视直播",
    "nav.downloads": "本地与缓存",
    "nav.libraries": "媒体库",
    "nav.openLocal": "打开本地视频",
    "nav.addServer": "添加服务器",
    "nav.settings": "设置",
    "nav.search": "搜索",
    "nav.back": "返回",
    "lib.all": "全部",
    "lib.movies": "电影",
    "lib.series": "剧集",
    "lib.unplayed": "未看",
    "lib.played": "已看",
    "lib.sortLatest": "最新添加",
    "lib.sortRating": "评分",
    "lib.sortYear": "年份",
    "lib.sortName": "名称",
    "lib.filterGenre": "全部流派",
    "lib.filterYear": "全部年份",
    "lib.filterRes": "画质",
    "lib.filterHdr": "动态范围",
    "lib.resetFilters": "重置筛选",
    "lib.empty": "暂无符合筛选条件的内容",
  },
  "zh-TW": {
    "nav.home": "首頁",
    "nav.favorites": "收藏",
    "nav.sources": "掛載影庫",
    "nav.livetv": "電視直播",
    "nav.downloads": "本機與快取",
    "nav.libraries": "媒體庫",
    "nav.openLocal": "開啟本機影片",
    "nav.addServer": "新增伺服器",
    "nav.settings": "設定",
    "nav.search": "搜尋",
    "nav.back": "返回",
    "lib.all": "全部",
    "lib.movies": "電影",
    "lib.series": "影集",
    "lib.unplayed": "未看",
    "lib.played": "已看",
    "lib.sortLatest": "最新新增",
    "lib.sortRating": "評分",
    "lib.sortYear": "年份",
    "lib.sortName": "名稱",
    "lib.filterGenre": "全部類型",
    "lib.filterYear": "全部年份",
    "lib.filterRes": "畫質",
    "lib.filterHdr": "動態範圍",
    "lib.resetFilters": "重設篩選",
    "lib.empty": "暫無符合篩選條件的內容",
  },
  "en-US": {
    "nav.home": "Home",
    "nav.favorites": "Favorites",
    "nav.sources": "Mounted Sources",
    "nav.livetv": "Live TV",
    "nav.downloads": "Local & Offline",
    "nav.libraries": "Libraries",
    "nav.openLocal": "Open Local Video",
    "nav.addServer": "Add Server",
    "nav.settings": "Settings",
    "nav.search": "Search",
    "nav.back": "Back",
    "lib.all": "All",
    "lib.movies": "Movies",
    "lib.series": "Series",
    "lib.unplayed": "Unwatched",
    "lib.played": "Watched",
    "lib.sortLatest": "Recently Added",
    "lib.sortRating": "Rating",
    "lib.sortYear": "Year",
    "lib.sortName": "Title",
    "lib.filterGenre": "All Genres",
    "lib.filterYear": "All Years",
    "lib.filterRes": "Resolution",
    "lib.filterHdr": "HDR / DoVi",
    "lib.resetFilters": "Reset",
    "lib.empty": "No titles match the active filters",
  },
} as const;

export type I18nKey = keyof (typeof DICT)["zh-CN"];

export function normalizeUiLanguage(raw?: string | null): UiLanguage {
  if (raw === "en-US" || raw === "zh-TW" || raw === "zh-CN") {
    return raw;
  }
  return "zh-CN";
}

export function translateKey(lang: UiLanguage, key: I18nKey): string {
  return DICT[lang][key] ?? DICT["zh-CN"][key] ?? key;
}

export function useI18n() {
  const rawLang = useAppStore((s) => s.settings.uiLanguage);
  const lang = normalizeUiLanguage(rawLang);
  return {
    lang,
    t: (key: I18nKey) => translateKey(lang, key),
  };
}
