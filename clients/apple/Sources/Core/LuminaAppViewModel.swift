import Foundation
import SwiftUI

struct PlaybackQueueEpisode: Identifiable, Equatable {
    let id: String
    let title: String
    let seasonNumber: UInt32
    let episodeNumber: UInt32
    let durationSec: Double
    let externalEpisode: FfiExternalEpisode?

    static func == (lhs: PlaybackQueueEpisode, rhs: PlaybackQueueEpisode) -> Bool {
        lhs.id == rhs.id
    }
}

struct ActivePlaybackTicket: Identifiable {
    enum SourceKind {
        case embyServer(FfiPlaybackStream)
        case externalSource(group: FfiExternalMediaGroup, stream: FfiExternalPlaybackStream)
        case liveTv(channelName: String, groupName: String, streamUrl: String, backupUrls: [String])
    }

    let id = UUID()
    let title: String
    let subtitle: String?
    let posterUrl: String?
    let playbackUrl: URL
    let startPositionSec: Double
    let durationSec: Double
    let introStartSec: Double?
    let introEndSec: Double?
    let creditsStartSec: Double?
    let prefersMpvEngine: Bool
    let videoFps: Double?
    let videoDynamicRange: String
    let seriesKey: String?
    let currentEpisodeId: String?
    let episodeQueue: [PlaybackQueueEpisode]
    let danmakuQuery: FfiDanmakuMatchQuery?
    let httpHeaders: [String: String]
    let sourceKind: SourceKind
}

@MainActor
final class LuminaAppViewModel: ObservableObject {
    let runtime: LuminaCoreRuntime?
    private let eventBridge = CoreEventBridge()

    @Published var servers: [FfiServerSummary] = []
    @Published var activeServerId: String?
    @Published var routePings: [String: FfiRoutePing] = [:]

    @Published var dashboard: FfiHomeDashboard?
    @Published var isLoadingDashboard = false

    @Published var selectedLibraryId: String?
    @Published var libraryItems: [FfiMediaCard] = []
    @Published var libraryGenres: [String] = []
    @Published var libraryTotalCount: UInt32 = 0
    @Published var libraryHasMore = false
    @Published var isLoadingLibrary = false
    @Published var isLoadingMoreLibrary = false

    // Multi-dimensional library filters & A-Z index
    @Published var filterGenre: String?
    @Published var filterYears: String?
    @Published var filterResolution: String?
    @Published var filterVideoRange: String?
    @Published var filterNameStartsWith: String?
    @Published var filterFavoritesOnly = false
    @Published var filterUnplayedOnly = false
    @Published var librarySortBy = "DateCreated,SortName"
    @Published var librarySortOrder = "Descending"
    private var libraryNextStartIndex: UInt32 = 0

    @Published var playerPrefs = FfiPlayerPreferences(
        uiLanguage: "zh-CN",
        applePlayerEngine: "auto",
        autoFrameRateMatch: true,
        skipIntroMode: "button",
        holdSpeedMultiplier: 2.5,
        traktEnabled: false,
        traktClientId: nil,
        hasTraktToken: false,
        bangumiEnabled: false,
        hasBangumiToken: false,
        hasOpensubtitlesKey: false,
        hasAssrtToken: false,
        autoSyncOnStartup: false,
        autoPushOnChange: false
    )

    @Published var contentFilter = FfiContentFilterState(
        enabled: false,
        defaultEnabledOnSync: false,
        hideAdultContent: true,
        hiddenLibraryIds: [],
        hiddenIptvGroups: [],
        hiddenSourceIds: [],
        blockedCategories: [],
        hasPin: false
    )
    @Published var filterCatalog = FfiFilterCatalog(
        libraries: [],
        iptvGroups: [],
        externalSources: []
    )

    @Published var searchKeyword = ""
    @Published var searchResults: FfiGlobalSearchResults?
    @Published var isSearching = false

    @Published var externalState = FfiExternalSourcesState(sources: [], groups: [], scanNotice: nil)
    @Published var liveTvState = FfiLiveTvState(subscriptions: [], groups: [], channels: [])
    @Published var downloads: [FfiDownloadItem] = []
    @Published var proxyStatus = FfiProxyStatus(mode: "system", effectiveProxyUrl: nil, summaryLabel: "系统代理")

    @Published var activePlayback: ActivePlaybackTicket?
    @Published var bannerMessage: String?
    @Published var errorMessage: String?

    init() {
        let fm = FileManager.default
        #if os(tvOS)
        let baseDir = fm.urls(for: .cachesDirectory, in: .userDomainMask).first!
            .appendingPathComponent("LuminaTVStore", isDirectory: true)
        #else
        let baseDir = fm.urls(for: .applicationSupportDirectory, in: .userDomainMask).first!
            .appendingPathComponent("Lumina", isDirectory: true)
        #endif
        let cacheDir = fm.urls(for: .cachesDirectory, in: .userDomainMask).first!
            .appendingPathComponent("LuminaMediaCache", isDirectory: true)

        try? fm.createDirectory(at: baseDir, withIntermediateDirectories: true)
        try? fm.createDirectory(at: cacheDir, withIntermediateDirectories: true)

        let vault = KeychainSecretVault(
            fallbackKeyFileURL: baseDir.appendingPathComponent(".sim_vault_key.bin")
        )
        do {
            let rt = try LuminaCoreRuntime(
                appDataDir: baseDir.path,
                appCacheDir: cacheDir.path,
                secretVault: vault,
                eventListener: eventBridge
            )
            self.runtime = rt
            eventBridge.onDownloadsUpdated = { [weak self] in
                Task { @MainActor [weak self] in
                    self?.refreshLocalSnapshots()
                }
            }
            refreshLocalSnapshots()
            Task {
                await self.bootstrapStartupTasks()
            }
        } catch {
            self.runtime = nil
            self.errorMessage = "初始化 Lumina Rust 核心失败：\(error.localizedDescription)"
        }
    }

    private func bootstrapStartupTasks() async {
        if let sid = activeServerId {
            await loadHomeDashboard(serverId: sid)
        }
        if let rt = runtime, let syncOut = await rt.maybeAutoSyncOnStartup() {
            refreshLocalSnapshots()
            if let sid = activeServerId {
                await loadHomeDashboard(serverId: sid)
            }
            bannerMessage = syncOut.message
        }
    }

    func refreshLocalSnapshots() {
        guard let rt = runtime else { return }
        servers = rt.listServers()
        activeServerId = rt.activeServerId() ?? servers.first?.id
        proxyStatus = rt.getProxyStatus()
        externalState = rt.getExternalSources()
        liveTvState = rt.getIptvState()
        downloads = rt.listDownloads()
        contentFilter = rt.getContentFilterState()
        playerPrefs = rt.getPlayerPreferences()
    }

    func savePlayerPreferences(_ update: FfiPlayerPreferencesUpdate) {
        guard let rt = runtime else { return }
        playerPrefs = rt.updatePlayerPreferences(update: update)
        bannerMessage = "播放与追剧偏好设置已保存"
    }

    func loginServer(
        name: String,
        url: String,
        serverType: String,
        username: String,
        password: String,
        preset: String
    ) async {
        guard let rt = runtime else { return }
        errorMessage = nil
        do {
            let summary = try await rt.loginServer(
                req: FfiLoginRequest(
                    name: name,
                    primaryUrl: url,
                    serverType: serverType == "auto" ? nil : serverType,
                    username: username,
                    password: password,
                    clientPreset: preset
                )
            )
            refreshLocalSnapshots()
            bannerMessage = "已连接媒体服务器：\(summary.name)"
            await loadHomeDashboard(serverId: summary.id)
        } catch {
            errorMessage = "登录失败：\(describeError(error))"
        }
    }

    func switchServer(_ serverId: String) async {
        guard let rt = runtime else { return }
        do {
            _ = try rt.switchActiveServer(serverId: serverId)
            refreshLocalSnapshots()
            await loadHomeDashboard(serverId: serverId)
        } catch {
            errorMessage = describeError(error)
        }
    }

    func removeServer(_ serverId: String) async {
        guard let rt = runtime else { return }
        let next = rt.removeServer(serverId: serverId)
        refreshLocalSnapshots()
        if let sid = next {
            await loadHomeDashboard(serverId: sid)
        } else {
            dashboard = nil
            libraryItems = []
            libraryGenres = []
            libraryTotalCount = 0
            libraryHasMore = false
            libraryNextStartIndex = 0
        }
    }

    func pingRoutes(serverId: String) async {
        guard let rt = runtime else { return }
        do {
            let pings = try await rt.pingServerRoutes(serverId: serverId)
            var nextMap = routePings
            for p in pings {
                nextMap[p.routeId] = p
            }
            routePings = nextMap
            refreshLocalSnapshots()
        } catch {
            errorMessage = describeError(error)
        }
    }

    func addRoute(serverId: String, label: String, url: String) {
        guard let rt = runtime else { return }
        do {
            _ = try rt.addServerRoute(serverId: serverId, label: label, url: url)
            refreshLocalSnapshots()
        } catch {
            errorMessage = describeError(error)
        }
    }

    func switchRoute(serverId: String, routeId: String) async {
        guard let rt = runtime else { return }
        do {
            _ = try rt.switchServerRoute(serverId: serverId, routeId: routeId)
            refreshLocalSnapshots()
            await loadHomeDashboard(serverId: serverId)
        } catch {
            errorMessage = describeError(error)
        }
    }

    func loadHomeDashboard(serverId: String? = nil) async {
        guard let rt = runtime, let sid = serverId ?? activeServerId else { return }
        isLoadingDashboard = true
        defer { isLoadingDashboard = false }
        do {
            let data = try await rt.fetchHomeDashboard(serverId: sid)
            dashboard = data
            let validLibIds = Set(data.libraries.map(\.id))
            if selectedLibraryId == nil || (selectedLibraryId != nil && !validLibIds.contains(selectedLibraryId!)) {
                selectedLibraryId = data.libraries.first?.id
            }
            if let libId = selectedLibraryId {
                await loadLibraryGenres(libraryId: libId)
                await loadLibraryItems(libraryId: libId)
            } else {
                libraryItems = []
                libraryGenres = []
                libraryTotalCount = 0
                libraryHasMore = false
                libraryNextStartIndex = 0
            }
        } catch {
            errorMessage = "加载首页失败：\(describeError(error))"
        }
    }

    func loadLibraryGenres(libraryId: String?) async {
        guard let rt = runtime, let sid = activeServerId else { return }
        libraryGenres = (try? await rt.fetchLibraryGenres(serverId: sid, parentId: libraryId)) ?? []
    }

    func resetLibraryFilters() async {
        filterGenre = nil
        filterYears = nil
        filterResolution = nil
        filterVideoRange = nil
        filterNameStartsWith = nil
        filterUnplayedOnly = false
        await loadLibraryItems(libraryId: selectedLibraryId)
    }

    func loadLibraryItems(libraryId: String?) async {
        guard let rt = runtime, let sid = activeServerId else { return }
        let switchedLib = selectedLibraryId != libraryId
        selectedLibraryId = libraryId
        if switchedLib {
            Task { await loadLibraryGenres(libraryId: libraryId) }
        }
        isLoadingLibrary = true
        defer { isLoadingLibrary = false }

        let effectiveSortBy = filterNameStartsWith != nil ? "SortName" : librarySortBy
        let effectiveSortOrder = filterNameStartsWith != nil ? "Ascending" : librarySortOrder

        do {
            let paged = try await rt.queryLibraryItems(
                query: FfiLibraryQuery(
                    serverId: sid,
                    parentId: libraryId,
                    includeItemTypes: "Movie,Series",
                    searchTerm: nil,
                    genre: filterGenre,
                    years: filterYears,
                    nameStartsWith: filterNameStartsWith,
                    resolution: filterResolution,
                    videoRange: filterVideoRange,
                    isFavorite: filterFavoritesOnly ? true : nil,
                    isPlayed: filterUnplayedOnly ? false : nil,
                    sortBy: effectiveSortBy,
                    sortOrder: effectiveSortOrder,
                    startIndex: 0,
                    limit: 120
                )
            )
            libraryItems = paged.items
            libraryTotalCount = paged.totalCount
            libraryNextStartIndex = paged.nextStartIndex
            libraryHasMore = paged.hasMore
        } catch {
            errorMessage = "加载媒体库失败：\(describeError(error))"
        }
    }

    func loadMoreLibraryItems() async {
        guard let rt = runtime,
              let sid = activeServerId,
              !isLoadingLibrary,
              !isLoadingMoreLibrary,
              libraryHasMore
        else { return }

        isLoadingMoreLibrary = true
        defer { isLoadingMoreLibrary = false }
        let effectiveSortBy = filterNameStartsWith != nil ? "SortName" : librarySortBy
        let effectiveSortOrder = filterNameStartsWith != nil ? "Ascending" : librarySortOrder

        do {
            let paged = try await rt.queryLibraryItems(
                query: FfiLibraryQuery(
                    serverId: sid,
                    parentId: selectedLibraryId,
                    includeItemTypes: "Movie,Series",
                    searchTerm: nil,
                    genre: filterGenre,
                    years: filterYears,
                    nameStartsWith: filterNameStartsWith,
                    resolution: filterResolution,
                    videoRange: filterVideoRange,
                    isFavorite: filterFavoritesOnly ? true : nil,
                    isPlayed: filterUnplayedOnly ? false : nil,
                    sortBy: effectiveSortBy,
                    sortOrder: effectiveSortOrder,
                    startIndex: libraryNextStartIndex,
                    limit: 120
                )
            )
            libraryNextStartIndex = paged.nextStartIndex
            libraryHasMore = paged.hasMore && !paged.items.isEmpty
            if !paged.items.isEmpty {
                let existingIds = Set(libraryItems.map(\.id))
                let appended = paged.items.filter { !existingIds.contains($0.id) }
                libraryItems.append(contentsOf: appended)
                libraryTotalCount = paged.totalCount
            }
        } catch {
            errorMessage = "加载更多影片失败：\(describeError(error))"
        }
    }

    func performGlobalSearch() async {
        guard let rt = runtime else { return }
        let kw = searchKeyword.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !kw.isEmpty else {
            searchResults = nil
            return
        }
        isSearching = true
        defer { isSearching = false }
        do {
            searchResults = try await rt.globalSearch(keyword: kw, limitPerSource: 30)
        } catch {
            errorMessage = "搜索失败：\(describeError(error))"
        }
    }

    func launchEmbyPlayback(
        serverId: String,
        itemId: String,
        mediaSourceId: String? = nil,
        resumePosition: Bool = true,
        seasonNumber: UInt32? = nil,
        episodeNumber: UInt32? = nil,
        preloadedEpisodes: [FfiMediaCard] = []
    ) async {
        guard let rt = runtime else { return }
        do {
            let enginePref = playerPrefs.applePlayerEngine
            let mpvAvailable = ApplePlaybackEngineKind.isMpvCompiledIn
            let forceAvPlayerOnly = (enginePref == "avplayer") || !mpvAvailable

            let stream: FfiPlaybackStream
            if forceAvPlayerOnly {
                stream = try await rt.resolveAvplayerPlaybackStream(
                    serverId: serverId,
                    itemId: itemId,
                    mediaSourceId: mediaSourceId,
                    resumePosition: resumePosition
                )
            } else {
                stream = try await rt.resolvePlaybackStream(
                    serverId: serverId,
                    itemId: itemId,
                    mediaSourceId: mediaSourceId,
                    resumePosition: resumePosition
                )
            }

            let playURL: URL
            if let localPath = stream.offlineLocalPath, FileManager.default.fileExists(atPath: localPath) {
                playURL = URL(fileURLWithPath: localPath)
            } else if let relay = URL(string: stream.localRelayUrl) {
                playURL = relay
            } else {
                throw NSError(
                    domain: "com.lumina.player",
                    code: -2,
                    userInfo: [NSLocalizedDescriptionKey: "无效的流媒体中继地址"]
                )
            }

            let ext = stream.containerExt.lowercased()
            let isNativeAvContainer = ["mp4", "m4v", "mov", "m3u8"].contains(ext)
            let prefersMpv: Bool
            if !mpvAvailable || enginePref == "avplayer" {
                prefersMpv = false
            } else if enginePref == "mpv" {
                prefersMpv = true
            } else {
                prefersMpv = !isNativeAvContainer || stream.hasStyledOrGraphicalSubs
            }

            var queueCards = preloadedEpisodes
            if queueCards.isEmpty, let seriesId = stream.seriesId {
                if let bundle = try? await rt.fetchSeasonsAndEpisodes(
                    serverId: serverId,
                    seriesId: seriesId,
                    seasonId: stream.seasonId
                ) {
                    queueCards = bundle.episodes
                }
            }
            let queue: [PlaybackQueueEpisode] = queueCards.map { ep in
                PlaybackQueueEpisode(
                    id: ep.id,
                    title: ep.name,
                    seasonNumber: ep.seasonNumber ?? stream.seasonNumber ?? 1,
                    episodeNumber: ep.episodeNumber ?? 1,
                    durationSec: ep.durationSec,
                    externalEpisode: nil
                )
            }

            let effSeason = seasonNumber ?? stream.seasonNumber
            let effEpisode = episodeNumber ?? stream.episodeNumber
            let dmQuery = FfiDanmakuMatchQuery(
                title: stream.title,
                seasonNumber: effSeason,
                episodeNumber: effEpisode,
                fileName: stream.fileName,
                fileSize: stream.fileSize
            )

            var headers: [String: String] = [:]
            let cleanUA = stream.userAgent.trimmingCharacters(in: .whitespacesAndNewlines)
            if !playURL.isFileURL && !cleanUA.isEmpty {
                headers["User-Agent"] = cleanUA
            }

            activePlayback = ActivePlaybackTicket(
                title: stream.title,
                subtitle: stream.subtitle,
                posterUrl: stream.posterUrl,
                playbackUrl: playURL,
                startPositionSec: stream.startPositionSec,
                durationSec: stream.durationSec,
                introStartSec: stream.introStartSec,
                introEndSec: stream.introEndSec,
                creditsStartSec: stream.creditsStartSec,
                prefersMpvEngine: prefersMpv,
                videoFps: stream.videoFps,
                videoDynamicRange: stream.videoDynamicRange,
                seriesKey: stream.seriesId,
                currentEpisodeId: stream.itemId,
                episodeQueue: queue,
                danmakuQuery: dmQuery,
                httpHeaders: headers,
                sourceKind: .embyServer(stream)
            )
        } catch {
            errorMessage = "启动播放失败：\(describeError(error))"
        }
    }

    func launchExternalPlayback(
        group: FfiExternalMediaGroup,
        episode: FfiExternalEpisode?,
        resume: Bool = true
    ) async {
        guard let rt = runtime else { return }
        do {
            let resolved = try await rt.resolveExternalPlaybackAsync(
                groupId: group.id,
                episodeId: episode?.id,
                resumePosition: resume
            )
            let url: URL
            if resolved.localRelayOrFileUrl.hasPrefix("http://") || resolved.localRelayOrFileUrl.hasPrefix("https://") {
                guard let parsed = URL(string: resolved.localRelayOrFileUrl) else { return }
                url = parsed
            } else {
                url = URL(fileURLWithPath: resolved.localRelayOrFileUrl)
            }

            let ext = resolved.containerExt.lowercased()
            let isNativeAvContainer = ["mp4", "m4v", "mov", "m3u8"].contains(ext)
            let enginePref = playerPrefs.applePlayerEngine
            let mpvAvailable = ApplePlaybackEngineKind.isMpvCompiledIn
            let prefersMpv = mpvAvailable && (enginePref == "mpv" || (enginePref == "auto" && !isNativeAvContainer))

            let queue: [PlaybackQueueEpisode] = group.mediaType == "tv"
                ? group.episodes.map { ep in
                    PlaybackQueueEpisode(
                        id: ep.id,
                        title: ep.title,
                        seasonNumber: ep.seasonNumber,
                        episodeNumber: ep.episodeNumber,
                        durationSec: ep.durationSec,
                        externalEpisode: ep
                    )
                }
                : []

            let targetEp = episode ?? group.episodes.first { $0.id == resolved.episodeId }
            let dmQuery = FfiDanmakuMatchQuery(
                title: group.title,
                seasonNumber: targetEp?.seasonNumber,
                episodeNumber: targetEp?.episodeNumber,
                fileName: resolved.fileName,
                fileSize: resolved.fileSize
            )

            var introStart: Double?
            var introEnd: Double?
            var creditsStart: Double?
            if group.mediaType == "tv", let rule = rt.getSeriesSkipRule(seriesKey: group.id) {
                if rule.introSkipSec > 0 {
                    introStart = 0
                    introEnd = Double(rule.introSkipSec)
                }
                if rule.outroSkipSec > 0 && resolved.durationSec > Double(rule.outroSkipSec) + 30 {
                    creditsStart = resolved.durationSec - Double(rule.outroSkipSec)
                }
            }

            activePlayback = ActivePlaybackTicket(
                title: resolved.title,
                subtitle: resolved.subtitle,
                posterUrl: resolved.posterUrl,
                playbackUrl: url,
                startPositionSec: resolved.startPositionSec,
                durationSec: resolved.durationSec,
                introStartSec: introStart,
                introEndSec: introEnd,
                creditsStartSec: creditsStart,
                prefersMpvEngine: prefersMpv,
                videoFps: nil,
                videoDynamicRange: group.badges.contains("Dolby Vision")
                    ? "dovi"
                    : (group.badges.contains("HDR10") ? "hdr10" : "sdr"),
                seriesKey: group.mediaType == "tv" ? group.id : nil,
                currentEpisodeId: resolved.episodeId,
                episodeQueue: queue,
                danmakuQuery: dmQuery,
                httpHeaders: [:],
                sourceKind: .externalSource(group: group, stream: resolved)
            )
        } catch {
            errorMessage = "启动外部片源失败：\(describeError(error))"
        }
    }

    func launchLiveChannel(_ ch: FfiLiveChannelItem) {
        guard let url = URL(string: ch.primaryStreamUrl) else {
            errorMessage = "无效的直播流地址"
            return
        }
        var headers: [String: String] = [:]
        if let ua = ch.userAgent?.trimmingCharacters(in: .whitespacesAndNewlines), !ua.isEmpty {
            headers["User-Agent"] = ua
        }
        if let ref = ch.referrer?.trimmingCharacters(in: .whitespacesAndNewlines), !ref.isEmpty {
            headers["Referer"] = ref
        }
        activePlayback = ActivePlaybackTicket(
            title: ch.name,
            subtitle: ch.nowTitle ?? ch.group,
            posterUrl: ch.logoUrl,
            playbackUrl: url,
            startPositionSec: 0,
            durationSec: 0,
            introStartSec: nil,
            introEndSec: nil,
            creditsStartSec: nil,
            prefersMpvEngine: false,
            videoFps: nil,
            videoDynamicRange: "sdr",
            seriesKey: nil,
            currentEpisodeId: nil,
            episodeQueue: [],
            danmakuQuery: nil,
            httpHeaders: headers,
            sourceKind: .liveTv(
                channelName: ch.name,
                groupName: ch.group,
                streamUrl: ch.primaryStreamUrl,
                backupUrls: ch.backupStreamUrls
            )
        )
    }

    func enqueueOfflineDownload(serverId: String, itemId: String, mediaSourceId: String?) async {
        guard let rt = runtime else { return }
        do {
            let item = try await rt.enqueueDownload(
                serverId: serverId,
                itemId: itemId,
                mediaSourceId: mediaSourceId
            )
            downloads = rt.listDownloads()
            bannerMessage = "已加入离线缓存队列：\(item.title)"
        } catch {
            errorMessage = "离线缓存失败：\(describeError(error))"
        }
    }

    func addExternalStorageSource(
        name: String,
        kind: String,
        endpoint: String,
        username: String,
        password: String
    ) async {
        guard let rt = runtime else { return }
        do {
            externalState = try await rt.addExternalSource(
                input: FfiExternalSourceInput(
                    name: name,
                    kind: kind,
                    endpoint: endpoint,
                    username: username.isEmpty ? nil : username,
                    password: password.isEmpty ? nil : password
                )
            )
            bannerMessage = "存储源挂载扫描完成（共 \(externalState.groups.count) 部影视）"
        } catch {
            errorMessage = "挂载存储源失败：\(describeError(error))"
        }
    }

    func rescrapeTmdb() async {
        guard let rt = runtime else { return }
        do {
            externalState = try await rt.rescrapeExternalTmdb()
            bannerMessage = "TMDB 海报墙刮削完成"
        } catch {
            errorMessage = "TMDB 刮削失败：\(describeError(error))"
        }
    }

    func addIptv(name: String, url: String, epgUrl: String) async {
        guard let rt = runtime else { return }
        do {
            liveTvState = try await rt.addIptvSubscription(
                name: name,
                url: url,
                epgUrl: epgUrl.isEmpty ? nil : epgUrl
            )
            bannerMessage = "直播源导入成功（共 \(liveTvState.channels.count) 个频道）"
        } catch {
            errorMessage = "导入直播源失败：\(describeError(error))"
        }
    }

    func syncPush() async {
        guard let rt = runtime else { return }
        do {
            let res = try await rt.cloudSyncPush()
            bannerMessage = res.message
        } catch {
            errorMessage = "云同步上传失败：\(describeError(error))"
        }
    }

    func syncPull() async {
        guard let rt = runtime else { return }
        do {
            let res = try await rt.cloudSyncPull()
            refreshLocalSnapshots()
            if let sid = activeServerId {
                await loadHomeDashboard(serverId: sid)
            }
            bannerMessage = res.message
        } catch {
            errorMessage = "云同步拉取失败：\(describeError(error))"
        }
    }

    func loadFilterCatalog() async {
        guard let rt = runtime else { return }
        if let cat = try? await rt.fetchContentFilterCatalog(serverId: activeServerId) {
            filterCatalog = cat
        }
    }

    func verifyFilterPin(_ pin: String) -> Bool {
        runtime?.verifyContentFilterPin(pin: pin) ?? false
    }

    func saveContentFilter(_ update: FfiContentFilterUpdate) async -> Bool {
        guard let rt = runtime else { return false }
        do {
            let updated = try rt.updateContentFilter(input: update)
            contentFilter = updated
            refreshLocalSnapshots()
            if let sid = activeServerId {
                await loadHomeDashboard(serverId: sid)
            }
            bannerMessage = updated.enabled ? "已启用并更新家庭与长辈分类过滤" : "分类过滤配置已保存"
            return true
        } catch {
            errorMessage = describeError(error)
            return false
        }
    }

    func describeError(_ error: Error) -> String {
        let desc = error.localizedDescription
        if !desc.isEmpty {
            return desc
        }
        return String(describing: error)
    }
}
