export interface ServerRoute {
  id: string;
  label: string;
  url: string;
  lastPingMs?: number | null;
}

export interface ClientIdentityConfig {
  preset: "infuse" | "lumina" | "emby_theater" | "hills" | "custom";
  customClient?: string | null;
  customDevice?: string | null;
  customVersion?: string | null;
  customUserAgent?: string | null;
}

export interface PublicServerProfile {
  id: string;
  name: string;
  serverSystemName?: string | null;
  serverType?: "emby" | "jellyfin" | string;
  routes: ServerRoute[];
  activeRouteId: string;
  username: string;
  userId: string;
  identity: ClientIdentityConfig;
}

export interface RoutePingResult {
  routeId: string;
  reachable: boolean;
  latencyMs?: number | null;
  statusText: string;
}

export interface SeriesSkipRule {
  introSkipSec: number;
  outroSkipSec: number;
}

export interface ProxyStatusInfo {
  mode: "system" | "custom" | "direct" | string;
  effectiveProxyUrl?: string | null;
  systemProxyDetected?: string | null;
  summaryLabel: string;
}

export interface CloudSyncConfig {
  enabled: boolean;
  provider: "webdav" | "gist" | "s3_url";
  endpoint: string;
  username?: string | null;
  gistId?: string | null;
  autoSyncOnStartup: boolean;
  autoPushOnChange?: boolean;
  lastSyncMs?: number | null;
  lastSyncStatus?: string | null;
  secretToken?: string | null;
  passphrase?: string | null;
}

export interface ScrobbleConfig {
  traktEnabled: boolean;
  traktClientId?: string | null;
  traktAccessToken?: string | null;
  bangumiEnabled: boolean;
  bangumiAccessToken?: string | null;
}

export interface ContentFilterConfig {
  enabled: boolean;
  defaultEnabledOnSync: boolean;
  hideAdultContent: boolean;
  hiddenLibraryIds: string[];
  hiddenIptvGroups: string[];
  hiddenSourceIds: string[];
  blockedCategories: string[];
}

export interface ContentFilterCatalogPayload {
  libraries: EmbyMediaItem[];
  iptvGroups: string[];
  externalSources: ExternalStorageSource[];
  hasPin: boolean;
}

export interface ContentFilterUpdatePayload extends ContentFilterConfig {
  currentPin?: string | null;
  newPin?: string | null;
  clearPin?: boolean;
}

export interface ContentFilterSaveResult {
  settings: PlayerSettings;
  hasPin: boolean;
  localHistory: LocalPlaybackRecord[];
  downloads: DownloadTask[];
}

export interface CloudSyncOutcome {
  action: "push" | "pull" | string;
  updatedAtMs: number;
  serversMerged: number;
  historyMerged: number;
  iptvMerged?: number;
  sourcesMerged?: number;
  gistId?: string | null;
  message: string;
}

export interface FederatedServerHit {
  serverId: string;
  serverName: string;
  serverType: string;
  item: EmbyMediaItem;
}

export interface FederatedSearchResult {
  serverHits: FederatedServerHit[];
  externalHits: ScrapedMediaGroup[];
}

export interface TmdbMatchCandidate {
  tmdbId: number;
  mediaType: "movie" | "tv" | string;
  title: string;
  originalTitle?: string | null;
  year?: number | null;
  overview?: string | null;
  rating?: number | null;
  posterUrl?: string | null;
  backdropUrl?: string | null;
}

export interface PlayerSettings {
  proxyMode: "system" | "custom" | "direct";
  customProxyUrl: string;
  hdrMode: "auto" | "passthrough" | "tonemap_sdr";
  audioExclusivePassthrough: boolean;
  audioNightMode: boolean;
  hwdecMode: "d3d11va" | "nvdec" | "videotoolbox" | "auto-safe" | "no";
  macosRenderBackend: "auto" | "metal_gpu_next" | "opengl_edr";
  bufferSizeMb: number;
  skipIntroMode: "auto" | "button" | "off";
  holdSpeedMultiplier: number;
  hdrSubtitlePeakNits: number;
  pgsHdrGrayDimming: boolean;
  subtitleScale: number;
  secondarySubPos: number;
  secondarySubAssOverride: boolean;
  shaderPreset:
    | "off"
    | "anime4k_fast"
    | "anime4k_hq"
    | "fsrcnnx_like"
    | "deband_cinema"
    | "custom";
  customShaderPaths: string[];
  customMpvConf: string;
  danmakuEnabled: boolean;
  danmakuOpacity: number;
  danmakuArea: number;
  danmakuFontSize: number;
  danmakuSpeed: number;
  danmakuOffsetSec: number;
  closeBehavior: "ask" | "minimize_to_tray" | "exit";
  autoCheckUpdates: boolean;
  keybindings: Record<string, string>;
  danmakuApiBaseUrl?: string;
  danmakuAppId?: string | null;
  danmakuAppSecret?: string | null;
  opensubtitlesApiKey?: string | null;
  assrtApiToken?: string | null;
  tmdbApiKey?: string | null;
  cloudSync?: CloudSyncConfig;
  contentFilter?: ContentFilterConfig;
  uiLanguage?: "zh-CN" | "zh-TW" | "en-US";
  applePlayerEngine?: "auto" | "avplayer" | "mpv";
  autoFrameRateMatch?: boolean;
  scrobble?: ScrobbleConfig;
}

export interface UpdateCheckResult {
  currentVersion: string;
  latestVersion: string;
  hasUpdate: boolean;
  releaseTitle: string;
  releaseNotes: string;
  publishedAt?: string | null;
  htmlUrl: string;
  installMode: "nsis" | "portable" | "macos_app" | "macos_dmg" | string;
  assetName?: string | null;
  assetDownloadUrl?: string | null;
  assetSizeBytes: number;
  expectedSha256?: string | null;
}

export interface UpdateApplyRequest {
  assetName: string;
  downloadUrl: string;
  expectedSha256?: string | null;
  installMode: string;
}

export interface UpdateProgressEvent {
  stage: "downloading" | "verifying" | "extracting" | "applying" | string;
  downloadedBytes: number;
  totalBytes: number;
  speedBps: number;
  message: string;
}

export interface MonitorHdrInfo {
  hdrActive: boolean;
  maxLuminanceNits: number;
  minLuminanceNits: number;
  maxFullFrameNits: number;
  monitorName: string;
  colorSpaceLabel: string;
}

export interface LocalPlaybackRecord {
  filePath: string;
  fileName: string;
  fileSize: number;
  positionSec: number;
  durationSec: number;
  lastPlayedMs: number;
}

export interface LocalPlaybackLaunchResult {
  filePath: string;
  fileName: string;
  fileSize: number;
  startPositionSec: number;
  localHistory: LocalPlaybackRecord[];
}

export type TrickplayMeta =
  | {
      kind: "bif";
      cacheKey: string;
      frameCount: number;
      timestampsSec: number[];
    }
  | {
      kind: "tileGrid";
      serverId: string;
      itemId: string;
      mediaSourceId: string;
      width: number;
      height: number;
      tileWidth: number;
      tileHeight: number;
      thumbnailCount: number;
      intervalMs: number;
    }
  | {
      kind: "none";
    };

export interface DownloadTask {
  id: string;
  serverId: string;
  itemId: string;
  mediaSourceId: string;
  title: string;
  subtitleLabel?: string | null;
  itemSnapshot: EmbyMediaItem;
  container: string;
  localFilePath: string;
  externalSubtitlePaths: string[];
  downloadedBytes: number;
  totalBytes: number;
  speedBps: number;
  status: "queued" | "downloading" | "paused" | "completed" | "failed" | string;
  errorMsg?: string | null;
  createdAtMs: number;
}

export interface LiveSubscription {
  id: string;
  name: string;
  kind: "url" | "file" | "emby_livetv" | string;
  sourceUrlOrPath: string;
  epgUrl?: string | null;
  channelCount: number;
  updatedAtMs: number;
}

export interface LiveChannelSource {
  label: string;
  url: string;
  userAgent?: string | null;
  referrer?: string | null;
  isIpv6: boolean;
  isLan: boolean;
}

export interface LiveEpgNowNext {
  nowTitle: string;
  nowStartLabel: string;
  nowEndLabel: string;
  progressPct: number;
  nextTitle?: string | null;
  nextStartLabel?: string | null;
}

export interface LiveChannel {
  id: string;
  subscriptionId: string;
  name: string;
  group: string;
  logoUrl?: string | null;
  tvgId?: string | null;
  tvgName?: string | null;
  sources: LiveChannelSource[];
  isFavorite: boolean;
  epg?: LiveEpgNowNext | null;
}

export interface LiveTvStatePayload {
  subscriptions: LiveSubscription[];
  channels: LiveChannel[];
  groups: string[];
}

export interface ExternalStorageSource {
  id: string;
  name: string;
  kind: "webdav" | "openlist" | "smb" | "local_or_smb" | string;
  endpoint: string;
  username?: string | null;
  itemCount: number;
  lastScannedMs: number;
}

export interface ScrapedEpisodeItem {
  id: string;
  title: string;
  fileName: string;
  seasonNumber: number;
  episodeNumber: number;
  streamTarget: string;
  fileSize: number;
  siblingSubtitles: string[];
  badges: string[];
  positionSec: number;
  durationSec: number;
}

export interface ScrapedMediaGroup {
  id: string;
  sourceId: string;
  sourceName: string;
  mediaType: "movie" | "tv" | string;
  cleanQueryTitle: string;
  title: string;
  originalTitle?: string | null;
  year?: number | null;
  overview?: string | null;
  rating?: number | null;
  posterUrl?: string | null;
  backdropUrl?: string | null;
  tmdbId?: number | null;
  badges: string[];
  episodes: ScrapedEpisodeItem[];
  updatedAtMs: number;
}

export interface ExternalSourcesPayload {
  sources: ExternalStorageSource[];
  groups: ScrapedMediaGroup[];
  scanNotice?: string | null;
}

export interface ExternalPlaybackLaunchResult {
  group: ScrapedMediaGroup;
  episode: ScrapedEpisodeItem;
  streamUrlOrPath: string;
  startPositionSec: number;
}

export interface BootstrapPayload {
  servers: PublicServerProfile[];
  activeServerId?: string | null;
  settings: PlayerSettings;
  contentFilterHasPin?: boolean;
  proxyStatus: ProxyStatusInfo;
  seriesSkipRules: Record<string, SeriesSkipRule>;
  localHistory: LocalPlaybackRecord[];
  downloads: DownloadTask[];
  pendingSyncCount: number;
  startupVideoPath?: string | null;
  mpvAvailable: boolean;
  mpvDllPath?: string | null;
  monitorHdr: MonitorHdrInfo;
  cacheSizeBytes: number;
  platform?: "windows" | "macos" | "linux";
  arch?: string;
}

export interface EmbyUserData {
  PlaybackPositionTicks: number;
  PlayCount: number;
  IsFavorite: boolean;
  Played: boolean;
  PlayedPercentage?: number;
  UnplayedItemCount?: number;
}

export interface EmbyMediaStream {
  Index: number;
  Type: "Video" | "Audio" | "Subtitle" | string;
  Codec?: string;
  Language?: string;
  DisplayTitle?: string;
  Title?: string;
  IsDefault: boolean;
  IsForced: boolean;
  IsExternal: boolean;
  Width?: number;
  Height?: number;
  BitRate?: number;
  Channels?: number;
  ChannelLayout?: string;
  VideoRange?: string;
  VideoDoViTitle?: string;
  ColorTransfer?: string;
  ColorPrimaries?: string;
}

export interface EmbyMediaSource {
  Id: string;
  Name?: string;
  Path?: string;
  Container?: string;
  Size?: number;
  Bitrate?: number;
  RunTimeTicks?: number;
  DirectStreamUrl?: string;
  SupportsDirectPlay: boolean;
  SupportsDirectStream: boolean;
  MediaStreams: EmbyMediaStream[];
}

export interface EmbyChapterInfo {
  StartPositionTicks: number;
  Name?: string;
  MarkerType?: string;
}

export interface EmbyPerson {
  Id?: string;
  Name: string;
  Role?: string;
  Type?: string;
  PrimaryImageTag?: string;
}

export interface EmbyMediaItem {
  Id: string;
  Name: string;
  OriginalTitle?: string;
  Type: "Movie" | "Series" | "Season" | "Episode" | "CollectionFolder" | string;
  CollectionType?: string;
  Overview?: string;
  Taglines?: string[];
  Genres?: string[];
  ProductionYear?: number;
  OfficialRating?: string;
  CommunityRating?: number;
  CriticRating?: number;
  RunTimeTicks?: number;
  SeriesId?: string;
  SeriesName?: string;
  SeasonId?: string;
  SeasonName?: string;
  IndexNumber?: number;
  ParentIndexNumber?: number;
  ParentBackdropItemId?: string;
  ParentBackdropImageTags?: string[];
  ParentLogoItemId?: string;
  ParentLogoImageTag?: string;
  SeriesPrimaryImageTag?: string;
  ImageTags: Record<string, string>;
  BackdropImageTags: string[];
  UserData: EmbyUserData;
  MediaSources: EmbyMediaSource[];
  Chapters: EmbyChapterInfo[];
  People: EmbyPerson[];
}

export interface EmbyItemsEnvelope {
  Items: EmbyMediaItem[];
  TotalRecordCount: number;
  NextStartIndex?: number | null;
}

export interface HomeSectionRow {
  id: string;
  title: string;
  libraryId?: string | null;
  cardShape: "backdrop" | "poster";
  items: EmbyMediaItem[];
}

export interface HomeDashboardData {
  heroItems: EmbyMediaItem[];
  sections: HomeSectionRow[];
  libraries: EmbyMediaItem[];
}

export interface IntroCreditsSegment {
  introStartSec?: number | null;
  introEndSec?: number | null;
  creditsStartSec?: number | null;
}

export interface ResolvedPlaybackSession {
  playSessionId: string;
  mediaSourceId: string;
  directStreamUrl: string;
  userAgent: string;
  startPositionSec: number;
  durationSec: number;
  fileName?: string | null;
  fileSize?: number | null;
  mediaSources: EmbyMediaSource[];
  externalSubtitles: EmbyMediaStream[];
  chapters: EmbyChapterInfo[];
  segments: IntroCreditsSegment;
}

export interface MpvTrackItem {
  id: number;
  trackType: "video" | "audio" | "sub" | string;
  title?: string | null;
  lang?: string | null;
  codec?: string | null;
  selected: boolean;
  external: boolean;
  default: boolean;
  channels?: number | null;
  width?: number | null;
  height?: number | null;
}

export interface MpvTelemetryState {
  available: boolean;
  dllPath?: string | null;
  playing: boolean;
  paused: boolean;
  buffering: boolean;
  timePos: number;
  duration: number;
  volume: number;
  muted: boolean;
  speed: number;
  subDelay: number;
  secondarySid?: number | null;
  secondarySubDelay?: number;
  audioDelay?: number;
  brightness?: number;
  contrast?: number;
  saturation?: number;
  gamma?: number;
  sharpen?: number;
  activeShaderPreset?: string;
  activeRenderBackend?: string;
  cacheDurationSec: number;
  cacheSpeedBps: number;
  videoCodec: string;
  audioCodec: string;
  hwdecCurrent: string;
  videoWidth: number;
  videoHeight: number;
  fps: number;
  droppedFrames: number;
  colorPrimaries: string;
  colorGamma: string;
  hdrPipelineLabel: string;
  monitorHdr: MonitorHdrInfo;
  tracks: MpvTrackItem[];
}

export interface DanmakuComment {
  timeSec: number;
  mode: 1 | 4 | 5 | number;
  colorHex: string;
  text: string;
}

export interface DanmakuEpisodeCandidate {
  episodeId: number;
  animeTitle: string;
  episodeTitle: string;
}

export interface DanmakuLoadResult {
  matched: boolean;
  episodeId?: number | null;
  matchedTitle: string;
  count: number;
  comments: DanmakuComment[];
  candidates: DanmakuEpisodeCandidate[];
}

export interface OnlineSubtitleCandidate {
  id: string;
  source: "emby_remote" | "shooter_hash" | "assrt" | string;
  name: string;
  language: string;
  format: string;
  downloadUrl?: string | null;
  score?: number | null;
}

import { embyimgUrl, normalizeEmbyimgUrl } from "../utils/platform";

export function embyImageUrl(
  serverId: string,
  itemId: string,
  type: "Primary" | "Backdrop" | "Logo" | "Thumb",
  tag?: string | null,
  maxWidth = 480
): string {
  const params = new URLSearchParams();
  if (maxWidth > 0) params.set("maxWidth", String(maxWidth));
  if (tag) params.set("tag", tag);
  return embyimgUrl(
    `${encodeURIComponent(serverId)}/${encodeURIComponent(
      itemId
    )}/${type}?${params.toString()}`
  );
}

export { normalizeEmbyimgUrl };

export function resolveBackdropUrl(
  serverId: string,
  item: EmbyMediaItem,
  maxWidth = 1600
): string | null {
  if (item.BackdropImageTags && item.BackdropImageTags.length > 0) {
    return embyImageUrl(serverId, item.Id, "Backdrop", item.BackdropImageTags[0], maxWidth);
  }
  if (
    item.ParentBackdropItemId &&
    item.ParentBackdropImageTags &&
    item.ParentBackdropImageTags.length > 0
  ) {
    return embyImageUrl(
      serverId,
      item.ParentBackdropItemId,
      "Backdrop",
      item.ParentBackdropImageTags[0],
      maxWidth
    );
  }
  if (item.ImageTags?.Thumb) {
    return embyImageUrl(serverId, item.Id, "Thumb", item.ImageTags.Thumb, maxWidth);
  }
  if (item.ImageTags?.Primary) {
    return embyImageUrl(serverId, item.Id, "Primary", item.ImageTags.Primary, maxWidth);
  }
  return null;
}

export function resolvePosterUrl(
  serverId: string,
  item: EmbyMediaItem,
  maxWidth = 460
): string | null {
  if (item.Type === "Episode" && item.SeriesId && item.SeriesPrimaryImageTag) {
    return embyImageUrl(serverId, item.SeriesId, "Primary", item.SeriesPrimaryImageTag, maxWidth);
  }
  if (item.ImageTags?.Primary) {
    return embyImageUrl(serverId, item.Id, "Primary", item.ImageTags.Primary, maxWidth);
  }
  return null;
}

export function resolveLogoUrl(
  serverId: string,
  item: EmbyMediaItem,
  maxWidth = 720
): string | null {
  if (item.ImageTags?.Logo) {
    return embyImageUrl(serverId, item.Id, "Logo", item.ImageTags.Logo, maxWidth);
  }
  if (item.ParentLogoItemId && item.ParentLogoImageTag) {
    return embyImageUrl(
      serverId,
      item.ParentLogoItemId,
      "Logo",
      item.ParentLogoImageTag,
      maxWidth
    );
  }
  return null;
}

export function formatDurationTicks(ticks?: number): string {
  if (!ticks || ticks <= 0) return "";
  const totalMin = Math.round(ticks / 10_000_000 / 60);
  if (totalMin < 60) return `${totalMin} 分钟`;
  const h = Math.floor(totalMin / 60);
  const m = totalMin % 60;
  return m > 0 ? `${h} 小时 ${m} 分钟` : `${h} 小时`;
}

export function formatClock(sec: number): string {
  if (!Number.isFinite(sec) || sec < 0) return "00:00";
  const total = Math.floor(sec);
  const h = Math.floor(total / 3600);
  const m = Math.floor((total % 3600) / 60);
  const s = total % 60;
  const pad = (n: number) => String(n).padStart(2, "0");
  return h > 0 ? `${h}:${pad(m)}:${pad(s)}` : `${pad(m)}:${pad(s)}`;
}

export function formatBytes(bytes?: number | null): string {
  if (!bytes || bytes <= 0) return "0 MB";
  const gb = bytes / (1024 * 1024 * 1024);
  if (gb >= 1) return `${gb.toFixed(2)} GB`;
  return `${(bytes / (1024 * 1024)).toFixed(1)} MB`;
}

export function formatNetSpeed(bps: number): string {
  if (!bps || bps <= 0) return "0 KB/s";
  const mb = bps / (1024 * 1024);
  if (mb >= 1) return `${mb.toFixed(1)} MB/s`;
  return `${Math.round(bps / 1024)} KB/s`;
}

export function extractMediaBadges(source?: EmbyMediaSource): string[] {
  if (!source) return [];
  const badges: string[] = [];
  const v = source.MediaStreams?.find((s) => s.Type === "Video");
  const a = source.MediaStreams?.find((s) => s.Type === "Audio");
  const hasAss = source.MediaStreams?.some(
    (s) => s.Type === "Subtitle" && s.Codec?.toLowerCase().includes("ass")
  );

  if (v) {
    if ((v.Width && v.Width >= 3800) || (v.Height && v.Height >= 2000)) badges.push("4K");
    else if (v.Width && v.Width >= 1900) badges.push("1080P");

    const dovi = v.VideoDoViTitle || v.VideoRange?.toLowerCase().includes("dovi");
    if (dovi) badges.push("Dolby Vision");
    else if (
      v.VideoRange?.toUpperCase().includes("HDR") ||
      v.ColorTransfer?.toLowerCase().includes("smpte2084")
    ) {
      badges.push("HDR10");
    }

    if (v.Codec) badges.push(v.Codec.toUpperCase());
  }

  if (a) {
    const dt = (a.DisplayTitle || a.Codec || "").toUpperCase();
    if (dt.includes("ATMOS")) badges.push("Dolby Atmos");
    else if (dt.includes("TRUEHD")) badges.push("TrueHD");
    else if (dt.includes("DTS")) badges.push("DTS-HD");
    else if (a.Codec) badges.push(a.Codec.toUpperCase());
  }

  if (hasAss) badges.push("ASS 特效");
  if (source.Size) badges.push(formatBytes(source.Size));
  return badges;
}
