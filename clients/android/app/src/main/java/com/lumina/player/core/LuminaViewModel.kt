package com.lumina.player.core

import android.content.Context
import androidx.lifecycle.ViewModel
import androidx.lifecycle.viewModelScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.NonCancellable
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import org.json.JSONObject
import uniffi.lumina_ffi.FfiContentFilterState
import uniffi.lumina_ffi.FfiContentFilterUpdate
import uniffi.lumina_ffi.FfiDanmakuMatchQuery
import uniffi.lumina_ffi.FfiDownloadItem
import uniffi.lumina_ffi.FfiExternalEpisode
import uniffi.lumina_ffi.FfiExternalMediaGroup
import uniffi.lumina_ffi.FfiExternalPlaybackStream
import uniffi.lumina_ffi.FfiExternalSourceInput
import uniffi.lumina_ffi.FfiExternalSourcesState
import uniffi.lumina_ffi.FfiFilterCatalog
import uniffi.lumina_ffi.FfiGlobalSearchResults
import uniffi.lumina_ffi.FfiHomeDashboard
import uniffi.lumina_ffi.FfiLibraryQuery
import uniffi.lumina_ffi.FfiLiveChannelItem
import uniffi.lumina_ffi.FfiLiveTvState
import uniffi.lumina_ffi.FfiLoginRequest
import uniffi.lumina_ffi.FfiMediaCard
import uniffi.lumina_ffi.FfiPlaybackStream
import uniffi.lumina_ffi.FfiPlayerPreferences
import uniffi.lumina_ffi.FfiPlayerPreferencesUpdate
import uniffi.lumina_ffi.FfiProgressReport
import uniffi.lumina_ffi.FfiProxyStatus
import uniffi.lumina_ffi.FfiRoutePing
import uniffi.lumina_ffi.FfiServerSummary
import uniffi.lumina_ffi.FfiSyncConfigInput
import uniffi.lumina_ffi.FfiTmdbCandidate
import uniffi.lumina_ffi.LuminaCoreRuntime
import java.io.File

data class AndroidQueueEpisode(
    val id: String,
    val title: String,
    val seasonNumber: UInt,
    val episodeNumber: UInt,
    val durationSec: Double,
    val externalEpisode: FfiExternalEpisode? = null
)

sealed class PlaybackOrigin {
    data class EmbyServer(val stream: FfiPlaybackStream) : PlaybackOrigin()
    data class ExternalSource(
        val group: FfiExternalMediaGroup,
        val stream: FfiExternalPlaybackStream
    ) : PlaybackOrigin()
    data class LiveTv(val channelName: String, val backupUrls: List<String>) : PlaybackOrigin()
}

data class AndroidPlaybackTicket(
    val title: String,
    val subtitle: String?,
    val posterUrl: String?,
    val playbackUri: String,
    val startPositionSec: Double,
    val durationSec: Double,
    val introStartSec: Double?,
    val introEndSec: Double?,
    val creditsStartSec: Double?,
    val videoFps: Double? = null,
    val videoDynamicRange: String = "sdr",
    val seriesKey: String? = null,
    val currentEpisodeId: String? = null,
    val episodeQueue: List<AndroidQueueEpisode> = emptyList(),
    val danmakuQuery: FfiDanmakuMatchQuery?,
    val httpHeaders: Map<String, String> = emptyMap(),
    val origin: PlaybackOrigin
)

data class SelectedDetailRoute(
    val serverId: String,
    val itemId: String,
    val initialCard: FfiMediaCard?
)

data class SelectedPersonRoute(
    val serverId: String,
    val personId: String,
    val personName: String,
    val photoUrl: String?
)

data class LuminaUiState(
    val servers: List<FfiServerSummary> = emptyList(),
    val activeServerId: String? = null,
    val routePings: Map<String, FfiRoutePing> = emptyMap(),
    val dashboard: FfiHomeDashboard? = null,
    val isLoadingDashboard: Boolean = false,
    val selectedLibraryId: String? = null,
    val libraryItems: List<FfiMediaCard> = emptyList(),
    val libraryGenres: List<String> = emptyList(),
    val libraryTotalCount: UInt = 0u,
    val libraryNextStartIndex: UInt = 0u,
    val libraryHasMore: Boolean = false,
    val isLoadingLibrary: Boolean = false,
    val isLoadingMoreLibrary: Boolean = false,
    val favoritesOnly: Boolean = false,
    val unplayedOnly: Boolean = false,
    val filterGenre: String? = null,
    val filterYears: String? = null,
    val filterResolution: String? = null,
    val filterVideoRange: String? = null,
    val filterNameStartsWith: String? = null,
    val searchKeyword: String = "",
    val searchResults: FfiGlobalSearchResults? = null,
    val isSearching: Boolean = false,
    val externalState: FfiExternalSourcesState = FfiExternalSourcesState(emptyList(), emptyList(), null),
    val liveTvState: FfiLiveTvState = FfiLiveTvState(emptyList(), emptyList(), emptyList()),
    val downloads: List<FfiDownloadItem> = emptyList(),
    val proxyStatus: FfiProxyStatus = FfiProxyStatus("system", null, "系统代理"),
    val playerPrefs: FfiPlayerPreferences = FfiPlayerPreferences(
        uiLanguage = "zh-CN",
        applePlayerEngine = "auto",
        autoFrameRateMatch = true,
        skipIntroMode = "button",
        holdSpeedMultiplier = 2.5,
        traktEnabled = false,
        traktClientId = null,
        hasTraktToken = false,
        bangumiEnabled = false,
        hasBangumiToken = false,
        hasOpensubtitlesKey = false,
        hasAssrtToken = false,
        autoSyncOnStartup = false,
        autoPushOnChange = false
    ),
    val contentFilter: FfiContentFilterState = FfiContentFilterState(
        enabled = false,
        defaultEnabledOnSync = false,
        hideAdultContent = true,
        hiddenLibraryIds = emptyList(),
        hiddenIptvGroups = emptyList(),
        hiddenSourceIds = emptyList(),
        blockedCategories = emptyList(),
        hasPin = false
    ),
    val filterCatalog: FfiFilterCatalog = FfiFilterCatalog(
        libraries = emptyList(),
        iptvGroups = emptyList(),
        externalSources = emptyList()
    ),
    val detailRoute: SelectedDetailRoute? = null,
    val personRoute: SelectedPersonRoute? = null,
    val activePlayback: AndroidPlaybackTicket? = null,
    val inPipMode: Boolean = false,
    val toastMessage: String? = null,
    val isErrorToast: Boolean = false
)

class LuminaViewModel(appContext: Context) : ViewModel() {
    val runtime: LuminaCoreRuntime?
    private val _uiState = MutableStateFlow(LuminaUiState())
    val uiState: StateFlow<LuminaUiState> = _uiState.asStateFlow()

    private val eventBridge = AndroidEventBridge {
        refreshLocalSnapshots()
    }

    init {
        val dataDir = File(appContext.filesDir, "lumina_data").apply { mkdirs() }
        val cacheDir = File(appContext.cacheDir, "lumina_cache").apply { mkdirs() }

        var initialized: LuminaCoreRuntime? = null
        try {
            initialized = LuminaCoreRuntime(
                appDataDir = dataDir.absolutePath,
                appCacheDir = cacheDir.absolutePath,
                secretVault = KeystoreSecretVault(),
                eventListener = eventBridge
            )
        } catch (e: Exception) {
            showToast("初始化 Lumina Rust 核心失败：${e.message}", isError = true)
        }
        runtime = initialized
        refreshLocalSnapshots()
        _uiState.value.activeServerId?.let { sid ->
            loadHomeDashboard(sid)
        }
        initialized?.let { rt ->
            viewModelScope.launch {
                val out = withContext(Dispatchers.IO) { rt.maybeAutoSyncOnStartup() }
                if (out != null) {
                    refreshLocalSnapshots()
                    _uiState.value.activeServerId?.let { sid -> loadHomeDashboard(sid) }
                    showToast(out.message)
                }
            }
        }
    }

    fun setInPipMode(inPip: Boolean) {
        _uiState.update { it.copy(inPipMode = inPip) }
    }

    fun dismissToast() {
        _uiState.update { it.copy(toastMessage = null, isErrorToast = false) }
    }

    fun showToast(msg: String, isError: Boolean = false) {
        _uiState.update { it.copy(toastMessage = msg, isErrorToast = isError) }
    }

    fun openMediaDetail(serverId: String, itemId: String, card: FfiMediaCard? = null) {
        _uiState.update {
            it.copy(
                personRoute = null,
                detailRoute = SelectedDetailRoute(serverId, itemId, card)
            )
        }
    }

    fun closeMediaDetail() {
        _uiState.update { it.copy(detailRoute = null) }
    }

    fun openPersonCredits(serverId: String, personId: String, personName: String, photoUrl: String?) {
        _uiState.update {
            it.copy(personRoute = SelectedPersonRoute(serverId, personId, personName, photoUrl))
        }
    }

    fun closePersonCredits() {
        _uiState.update { it.copy(personRoute = null) }
    }

    fun closePlayer() {
        _uiState.update { it.copy(activePlayback = null, inPipMode = false) }
    }

    fun updateSearchKeyword(kw: String) {
        _uiState.update { it.copy(searchKeyword = kw) }
    }

    fun refreshLocalSnapshots() {
        val rt = runtime ?: return
        val srvs = rt.listServers()
        val activeId = rt.activeServerId() ?: srvs.firstOrNull()?.id
        _uiState.update {
            it.copy(
                servers = srvs,
                activeServerId = activeId,
                proxyStatus = rt.getProxyStatus(),
                externalState = rt.getExternalSources(),
                liveTvState = rt.getIptvState(),
                downloads = rt.listDownloads(),
                contentFilter = rt.getContentFilterState(),
                playerPrefs = rt.getPlayerPreferences()
            )
        }
    }

    fun savePlayerPreferences(update: FfiPlayerPreferencesUpdate) {
        val rt = runtime ?: return
        val next = rt.updatePlayerPreferences(update)
        _uiState.update { it.copy(playerPrefs = next) }
        showToast("播放与追剧打卡偏好已保存")
    }

    fun loginServer(
        name: String,
        url: String,
        username: String,
        password: String,
        preset: String
    ) {
        val rt = runtime ?: return
        viewModelScope.launch {
            try {
                val summary = withContext(Dispatchers.IO) {
                    rt.loginServer(
                        req = FfiLoginRequest(
                            name = name,
                            primaryUrl = url,
                            serverType = null,
                            username = username,
                            password = password,
                            clientPreset = preset
                        )
                    )
                }
                refreshLocalSnapshots()
                showToast("已连接媒体服务器：${summary.name}")
                loadHomeDashboard(summary.id)
            } catch (e: Exception) {
                showToast("登录失败：${e.message}", isError = true)
            }
        }
    }

    fun switchServer(serverId: String) {
        val rt = runtime ?: return
        viewModelScope.launch {
            try {
                withContext(Dispatchers.IO) { rt.switchActiveServer(serverId) }
                refreshLocalSnapshots()
                loadHomeDashboard(serverId)
            } catch (e: Exception) {
                showToast(e.message ?: "切服失败", isError = true)
            }
        }
    }

    fun removeServer(serverId: String) {
        val rt = runtime ?: return
        val next = rt.removeServer(serverId)
        refreshLocalSnapshots()
        if (next != null) {
            loadHomeDashboard(next)
        } else {
            _uiState.update {
                it.copy(
                    dashboard = null,
                    libraryItems = emptyList(),
                    libraryGenres = emptyList(),
                    libraryTotalCount = 0u,
                    libraryNextStartIndex = 0u,
                    libraryHasMore = false
                )
            }
        }
    }

    fun pingRoutes(serverId: String) {
        val rt = runtime ?: return
        viewModelScope.launch {
            try {
                val pings = withContext(Dispatchers.IO) { rt.pingServerRoutes(serverId) }
                val merged = _uiState.value.routePings.toMutableMap()
                pings.forEach { p -> merged[p.routeId] = p }
                _uiState.update { it.copy(routePings = merged) }
                refreshLocalSnapshots()
            } catch (e: Exception) {
                showToast(e.message ?: "测速失败", isError = true)
            }
        }
    }

    fun addRoute(serverId: String, label: String, url: String) {
        val rt = runtime ?: return
        try {
            rt.addServerRoute(serverId, label, url)
            refreshLocalSnapshots()
        } catch (e: Exception) {
            showToast(e.message ?: "添加线路失败", isError = true)
        }
    }

    fun switchRoute(serverId: String, routeId: String) {
        val rt = runtime ?: return
        try {
            rt.switchServerRoute(serverId, routeId)
            refreshLocalSnapshots()
            loadHomeDashboard(serverId)
        } catch (e: Exception) {
            showToast(e.message ?: "切换线路失败", isError = true)
        }
    }

    fun loadHomeDashboard(serverId: String? = null) {
        val rt = runtime ?: return
        val sid = serverId ?: _uiState.value.activeServerId ?: return
        viewModelScope.launch {
            _uiState.update { it.copy(isLoadingDashboard = true) }
            try {
                val dash = withContext(Dispatchers.IO) { rt.fetchHomeDashboard(sid) }
                val validIds = dash.libraries.map { it.id }.toSet()
                val currLib = _uiState.value.selectedLibraryId
                val defaultLibId = if (currLib != null && validIds.contains(currLib)) {
                    currLib
                } else {
                    dash.libraries.firstOrNull()?.id
                }
                _uiState.update {
                    it.copy(
                        dashboard = dash,
                        selectedLibraryId = defaultLibId,
                        isLoadingDashboard = false
                    )
                }
                if (defaultLibId != null) {
                    loadLibraryGenres(defaultLibId)
                    loadLibraryItems(defaultLibId)
                } else {
                    _uiState.update {
                        it.copy(
                            libraryItems = emptyList(),
                            libraryGenres = emptyList(),
                            libraryTotalCount = 0u,
                            libraryNextStartIndex = 0u,
                            libraryHasMore = false
                        )
                    }
                }
            } catch (e: Exception) {
                _uiState.update { it.copy(isLoadingDashboard = false) }
                showToast("加载首页失败：${e.message}", isError = true)
            }
        }
    }

    fun loadLibraryGenres(libraryId: String?) {
        val rt = runtime ?: return
        val sid = _uiState.value.activeServerId ?: return
        viewModelScope.launch {
            val genres = try {
                withContext(Dispatchers.IO) { rt.fetchLibraryGenres(sid, libraryId) }
            } catch (_: Exception) {
                emptyList()
            }
            _uiState.update { it.copy(libraryGenres = genres) }
        }
    }

    fun updateLibraryFilter(
        favoritesOnly: Boolean = _uiState.value.favoritesOnly,
        unplayedOnly: Boolean = _uiState.value.unplayedOnly,
        genre: String? = _uiState.value.filterGenre,
        years: String? = _uiState.value.filterYears,
        resolution: String? = _uiState.value.filterResolution,
        videoRange: String? = _uiState.value.filterVideoRange,
        nameStartsWith: String? = _uiState.value.filterNameStartsWith
    ) {
        _uiState.update {
            it.copy(
                favoritesOnly = favoritesOnly,
                unplayedOnly = unplayedOnly,
                filterGenre = genre,
                filterYears = years,
                filterResolution = resolution,
                filterVideoRange = videoRange,
                filterNameStartsWith = nameStartsWith
            )
        }
        loadLibraryItems(_uiState.value.selectedLibraryId)
    }

    fun resetLibraryFilters() {
        _uiState.update {
            it.copy(
                unplayedOnly = false,
                filterGenre = null,
                filterYears = null,
                filterResolution = null,
                filterVideoRange = null,
                filterNameStartsWith = null
            )
        }
        loadLibraryItems(_uiState.value.selectedLibraryId)
    }

    fun loadLibraryItems(libraryId: String?) {
        val rt = runtime ?: return
        val sid = _uiState.value.activeServerId ?: return
        val switchedLib = _uiState.value.selectedLibraryId != libraryId
        if (switchedLib) {
            loadLibraryGenres(libraryId)
        }
        viewModelScope.launch {
            _uiState.update {
                it.copy(
                    selectedLibraryId = libraryId,
                    isLoadingLibrary = true
                )
            }
            val snap = _uiState.value
            val sortBy = if (snap.filterNameStartsWith != null) "SortName" else "DateCreated,SortName"
            val sortOrder = if (snap.filterNameStartsWith != null) "Ascending" else "Descending"
            try {
                val paged = withContext(Dispatchers.IO) {
                    rt.queryLibraryItems(
                        FfiLibraryQuery(
                            serverId = sid,
                            parentId = libraryId,
                            includeItemTypes = "Movie,Series",
                            searchTerm = null,
                            genre = snap.filterGenre,
                            years = snap.filterYears,
                            nameStartsWith = snap.filterNameStartsWith,
                            resolution = snap.filterResolution,
                            videoRange = snap.filterVideoRange,
                            isFavorite = if (snap.favoritesOnly) true else null,
                            isPlayed = if (snap.unplayedOnly) false else null,
                            sortBy = sortBy,
                            sortOrder = sortOrder,
                            startIndex = 0u,
                            limit = 120u
                        )
                    )
                }
                _uiState.update {
                    it.copy(
                        libraryItems = paged.items,
                        libraryTotalCount = paged.totalCount,
                        libraryNextStartIndex = paged.nextStartIndex,
                        libraryHasMore = paged.hasMore,
                        isLoadingLibrary = false
                    )
                }
            } catch (e: Exception) {
                _uiState.update { it.copy(isLoadingLibrary = false) }
                showToast("加载媒体库失败：${e.message}", isError = true)
            }
        }
    }

    fun loadMoreLibraryItems() {
        val rt = runtime ?: return
        val snapshot = _uiState.value
        val sid = snapshot.activeServerId ?: return
        if (snapshot.isLoadingLibrary ||
            snapshot.isLoadingMoreLibrary ||
            !snapshot.libraryHasMore
        ) {
            return
        }
        val sortBy = if (snapshot.filterNameStartsWith != null) "SortName" else "DateCreated,SortName"
        val sortOrder = if (snapshot.filterNameStartsWith != null) "Ascending" else "Descending"
        viewModelScope.launch {
            _uiState.update { it.copy(isLoadingMoreLibrary = true) }
            try {
                val paged = withContext(Dispatchers.IO) {
                    rt.queryLibraryItems(
                        FfiLibraryQuery(
                            serverId = sid,
                            parentId = snapshot.selectedLibraryId,
                            includeItemTypes = "Movie,Series",
                            searchTerm = null,
                            genre = snapshot.filterGenre,
                            years = snapshot.filterYears,
                            nameStartsWith = snapshot.filterNameStartsWith,
                            resolution = snapshot.filterResolution,
                            videoRange = snapshot.filterVideoRange,
                            isFavorite = if (snapshot.favoritesOnly) true else null,
                            isPlayed = if (snapshot.unplayedOnly) false else null,
                            sortBy = sortBy,
                            sortOrder = sortOrder,
                            startIndex = snapshot.libraryNextStartIndex,
                            limit = 120u
                        )
                    )
                }
                _uiState.update { curr ->
                    val hasMore = paged.hasMore && paged.items.isNotEmpty()
                    if (paged.items.isEmpty()) {
                        curr.copy(
                            libraryNextStartIndex = paged.nextStartIndex,
                            libraryHasMore = false,
                            isLoadingMoreLibrary = false
                        )
                    } else {
                        val existing = curr.libraryItems.map { it.id }.toHashSet()
                        val appended = paged.items.filter { !existing.contains(it.id) }
                        val merged = curr.libraryItems + appended
                        curr.copy(
                            libraryItems = merged,
                            libraryTotalCount = paged.totalCount,
                            libraryNextStartIndex = paged.nextStartIndex,
                            libraryHasMore = hasMore,
                            isLoadingMoreLibrary = false
                        )
                    }
                }
            } catch (e: Exception) {
                _uiState.update { it.copy(isLoadingMoreLibrary = false) }
                showToast("加载更多影片失败：${e.message}", isError = true)
            }
        }
    }

    fun performGlobalSearch() {
        val rt = runtime ?: return
        val kw = _uiState.value.searchKeyword.trim()
        if (kw.isEmpty()) return
        viewModelScope.launch {
            _uiState.update { it.copy(isSearching = true) }
            try {
                val res = withContext(Dispatchers.IO) { rt.globalSearch(kw, 30u) }
                _uiState.update { it.copy(searchResults = res, isSearching = false) }
            } catch (e: Exception) {
                _uiState.update { it.copy(isSearching = false) }
                showToast("聚合搜索失败：${e.message}", isError = true)
            }
        }
    }

    fun launchEmbyPlayback(
        serverId: String,
        itemId: String,
        mediaSourceId: String? = null,
        resumePosition: Boolean = true,
        seasonNumber: UInt? = null,
        episodeNumber: UInt? = null,
        preloadedEpisodes: List<FfiMediaCard> = emptyList()
    ) {
        val rt = runtime ?: return
        viewModelScope.launch {
            try {
                val stream = withContext(Dispatchers.IO) {
                    rt.resolvePlaybackStream(serverId, itemId, mediaSourceId, resumePosition)
                }
                val uri = stream.offlineLocalPath
                    ?.takeIf { File(it).exists() }
                    ?.let { File(it).toURI().toString() }
                    ?: stream.localRelayUrl

                var queueCards = preloadedEpisodes
                val seriesId = stream.seriesId
                if (queueCards.isEmpty() && seriesId != null) {
                    queueCards = try {
                        withContext(Dispatchers.IO) {
                            rt.fetchSeasonsAndEpisodes(serverId, seriesId, stream.seasonId).episodes
                        }
                    } catch (_: Exception) {
                        emptyList()
                    }
                }
                val queue = queueCards.map { ep ->
                    AndroidQueueEpisode(
                        id = ep.id,
                        title = ep.name,
                        seasonNumber = ep.seasonNumber ?: stream.seasonNumber ?: 1u,
                        episodeNumber = ep.episodeNumber ?: 1u,
                        durationSec = ep.durationSec
                    )
                }

                val effSeason = seasonNumber ?: stream.seasonNumber
                val effEpisode = episodeNumber ?: stream.episodeNumber
                val dmQuery = FfiDanmakuMatchQuery(
                    title = stream.title,
                    seasonNumber = effSeason,
                    episodeNumber = effEpisode,
                    fileName = stream.fileName,
                    fileSize = stream.fileSize
                )
                val headers = buildMap {
                    val ua = stream.userAgent.trim()
                    if (!uri.startsWith("file:") && ua.isNotEmpty()) {
                        put("User-Agent", ua)
                    }
                }
                _uiState.update {
                    it.copy(
                        activePlayback = AndroidPlaybackTicket(
                            title = stream.title,
                            subtitle = stream.subtitle,
                            posterUrl = stream.posterUrl,
                            playbackUri = uri,
                            startPositionSec = stream.startPositionSec,
                            durationSec = stream.durationSec,
                            introStartSec = stream.introStartSec,
                            introEndSec = stream.introEndSec,
                            creditsStartSec = stream.creditsStartSec,
                            videoFps = stream.videoFps,
                            videoDynamicRange = stream.videoDynamicRange,
                            seriesKey = stream.seriesId,
                            currentEpisodeId = stream.itemId,
                            episodeQueue = queue,
                            danmakuQuery = dmQuery,
                            httpHeaders = headers,
                            origin = PlaybackOrigin.EmbyServer(stream)
                        )
                    )
                }
            } catch (e: Exception) {
                showToast("启动播放失败：${e.message}", isError = true)
            }
        }
    }

    fun launchExternalPlayback(
        group: FfiExternalMediaGroup,
        episode: FfiExternalEpisode?,
        resumePosition: Boolean = true
    ) {
        val rt = runtime ?: return
        viewModelScope.launch {
            try {
                val resolved = withContext(Dispatchers.IO) {
                    rt.resolveExternalPlaybackAsync(group.id, episode?.id, resumePosition)
                }
                val uri = if (resolved.localRelayOrFileUrl.startsWith("http://") ||
                    resolved.localRelayOrFileUrl.startsWith("https://")
                ) {
                    resolved.localRelayOrFileUrl
                } else {
                    File(resolved.localRelayOrFileUrl).toURI().toString()
                }
                val targetEp = episode ?: group.episodes.firstOrNull { it.id == resolved.episodeId }
                val dmQuery = FfiDanmakuMatchQuery(
                    title = group.title,
                    seasonNumber = targetEp?.seasonNumber,
                    episodeNumber = targetEp?.episodeNumber,
                    fileName = resolved.fileName,
                    fileSize = resolved.fileSize
                )
                val queue = if (group.mediaType == "tv") {
                    group.episodes.map { ep ->
                        AndroidQueueEpisode(
                            id = ep.id,
                            title = ep.title,
                            seasonNumber = ep.seasonNumber,
                            episodeNumber = ep.episodeNumber,
                            durationSec = ep.durationSec,
                            externalEpisode = ep
                        )
                    }
                } else {
                    emptyList()
                }

                var introStart: Double? = null
                var introEnd: Double? = null
                var creditsStart: Double? = null
                if (group.mediaType == "tv") {
                    rt.getSeriesSkipRule(group.id)?.let { rule ->
                        if (rule.introSkipSec > 0u) {
                            introStart = 0.0
                            introEnd = rule.introSkipSec.toDouble()
                        }
                        if (rule.outroSkipSec > 0u && resolved.durationSec > rule.outroSkipSec.toDouble() + 30.0) {
                            creditsStart = resolved.durationSec - rule.outroSkipSec.toDouble()
                        }
                    }
                }

                _uiState.update {
                    it.copy(
                        activePlayback = AndroidPlaybackTicket(
                            title = resolved.title,
                            subtitle = resolved.subtitle,
                            posterUrl = resolved.posterUrl,
                            playbackUri = uri,
                            startPositionSec = resolved.startPositionSec,
                            durationSec = resolved.durationSec,
                            introStartSec = introStart,
                            introEndSec = introEnd,
                            creditsStartSec = creditsStart,
                            seriesKey = if (group.mediaType == "tv") group.id else null,
                            currentEpisodeId = resolved.episodeId,
                            episodeQueue = queue,
                            danmakuQuery = dmQuery,
                            origin = PlaybackOrigin.ExternalSource(group, resolved)
                        )
                    )
                }
            } catch (e: Exception) {
                showToast("启动外部片源失败：${e.message}", isError = true)
            }
        }
    }

    fun launchLiveChannel(ch: FfiLiveChannelItem) {
        val headers = buildMap {
            ch.userAgent?.trim()?.takeIf { it.isNotEmpty() }?.let { put("User-Agent", it) }
            ch.referrer?.trim()?.takeIf { it.isNotEmpty() }?.let { put("Referer", it) }
        }
        _uiState.update {
            it.copy(
                activePlayback = AndroidPlaybackTicket(
                    title = ch.name,
                    subtitle = ch.nowTitle ?: ch.group,
                    posterUrl = ch.logoUrl,
                    playbackUri = ch.primaryStreamUrl,
                    startPositionSec = 0.0,
                    durationSec = 0.0,
                    introStartSec = null,
                    introEndSec = null,
                    creditsStartSec = null,
                    danmakuQuery = null,
                    httpHeaders = headers,
                    origin = PlaybackOrigin.LiveTv(ch.name, ch.backupStreamUrls)
                )
            )
        }
    }

    fun enqueueOfflineDownload(serverId: String, itemId: String, mediaSourceId: String?) {
        val rt = runtime ?: return
        viewModelScope.launch {
            try {
                val task = withContext(Dispatchers.IO) {
                    rt.enqueueDownload(serverId, itemId, mediaSourceId)
                }
                refreshLocalSnapshots()
                showToast("已加入离线缓存：${task.title}")
            } catch (e: Exception) {
                showToast("离线缓存失败：${e.message}", isError = true)
            }
        }
    }

    fun addExternalSource(
        name: String,
        kind: String,
        endpoint: String,
        username: String,
        password: String
    ) {
        val rt = runtime ?: return
        viewModelScope.launch {
            try {
                val next = withContext(Dispatchers.IO) {
                    rt.addExternalSource(
                        FfiExternalSourceInput(
                            name = name,
                            kind = kind,
                            endpoint = endpoint,
                            username = username.ifBlank { null },
                            password = password.ifBlank { null }
                        )
                    )
                }
                _uiState.update { it.copy(externalState = next) }
                showToast("存储源扫描完成（共 ${next.groups.size} 部影视）")
            } catch (e: Exception) {
                showToast("挂载存储源失败：${e.message}", isError = true)
            }
        }
    }

    fun applyManualTmdbMatch(groupId: String, candidate: FfiTmdbCandidate) {
        val rt = runtime ?: return
        try {
            val next = rt.applyManualTmdbMatch(groupId, candidate)
            _uiState.update { it.copy(externalState = next) }
            showToast("已更新 TMDB 元数据：${candidate.title}")
        } catch (e: Exception) {
            showToast("绑定元数据失败：${e.message}", isError = true)
        }
    }

    fun rescrapeTmdb() {
        val rt = runtime ?: return
        viewModelScope.launch {
            try {
                val next = withContext(Dispatchers.IO) { rt.rescrapeExternalTmdb() }
                _uiState.update { it.copy(externalState = next) }
                showToast("TMDB 海报刮削完成")
            } catch (e: Exception) {
                showToast("TMDB 刮削失败：${e.message}", isError = true)
            }
        }
    }

    fun addIptv(name: String, url: String, epgUrl: String) {
        val rt = runtime ?: return
        viewModelScope.launch {
            try {
                val next = withContext(Dispatchers.IO) {
                    rt.addIptvSubscription(name, url, epgUrl.ifBlank { null })
                }
                _uiState.update { it.copy(liveTvState = next) }
                showToast("直播订阅已更新（共 ${next.channels.size} 频道）")
            } catch (e: Exception) {
                showToast("导入直播源失败：${e.message}", isError = true)
            }
        }
    }

    fun syncPush(input: FfiSyncConfigInput) {
        val rt = runtime ?: return
        rt.configureCloudSync(input)
        refreshLocalSnapshots()
        viewModelScope.launch {
            try {
                val res = withContext(Dispatchers.IO) { rt.cloudSyncPush() }
                showToast(res.message)
            } catch (e: Exception) {
                showToast("云同步推送失败：${e.message}", isError = true)
            }
        }
    }

    fun syncPull(input: FfiSyncConfigInput) {
        val rt = runtime ?: return
        rt.configureCloudSync(input)
        viewModelScope.launch {
            try {
                val res = withContext(Dispatchers.IO) { rt.cloudSyncPull() }
                refreshLocalSnapshots()
                _uiState.value.activeServerId?.let { loadHomeDashboard(it) }
                showToast(res.message)
            } catch (e: Exception) {
                showToast("云同步拉取失败：${e.message}", isError = true)
            }
        }
    }

    fun reportPlaybackProgress(
        ticket: AndroidPlaybackTicket,
        positionSec: Double,
        durationSec: Double = ticket.durationSec,
        paused: Boolean,
        stopped: Boolean
    ) {
        val rt = runtime ?: return
        viewModelScope.launch(Dispatchers.IO + NonCancellable) {
            when (val origin = ticket.origin) {
                is PlaybackOrigin.EmbyServer -> {
                    val s = origin.stream
                    try {
                        rt.reportPlaybackProgress(
                            FfiProgressReport(
                                serverId = s.serverId,
                                itemId = s.itemId,
                                mediaSourceId = s.mediaSourceId,
                                playSessionId = s.playSessionId,
                                positionSec = positionSec,
                                isPaused = paused,
                                stopped = stopped
                            )
                        )
                    } catch (_: Exception) {
                    }
                }
                is PlaybackOrigin.ExternalSource -> {
                    val ext = origin.stream
                    val dur = if (durationSec > 1.0) durationSec else positionSec
                    if (stopped) {
                        rt.reportExternalPlaybackStopped(ext.groupId, ext.episodeId, positionSec, dur)
                    } else {
                        rt.reportExternalWatchProgress(ext.groupId, ext.episodeId, positionSec, dur)
                    }
                }
                is PlaybackOrigin.LiveTv -> Unit
            }
        }
    }

    fun loadFilterCatalog() {
        val rt = runtime ?: return
        val sid = _uiState.value.activeServerId
        viewModelScope.launch {
            try {
                val cat = withContext(Dispatchers.IO) { rt.fetchContentFilterCatalog(sid) }
                _uiState.update { it.copy(filterCatalog = cat) }
            } catch (_: Exception) {
            }
        }
    }

    fun verifyFilterPin(pin: String): Boolean =
        runtime?.verifyContentFilterPin(pin) ?: false

    fun saveContentFilter(update: FfiContentFilterUpdate, onSuccess: () -> Unit = {}) {
        val rt = runtime ?: return
        try {
            val next = rt.updateContentFilter(update)
            refreshLocalSnapshots()
            _uiState.value.activeServerId?.let { loadHomeDashboard(it) }
            showToast(
                if (next.enabled) "已启用并更新家庭与长辈分类过滤" else "分类过滤配置已保存"
            )
            onSuccess()
        } catch (e: Exception) {
            showToast(e.message ?: "保存分类过滤失败", isError = true)
        }
    }

    fun readSettingsJsonObject(): JSONObject? {
        val rt = runtime ?: return null
        return try {
            JSONObject(rt.getSettingsJson())
        } catch (_: Exception) {
            null
        }
    }
}
