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
import uniffi.lumina_ffi.FfiProgressReport
import uniffi.lumina_ffi.FfiProxyStatus
import uniffi.lumina_ffi.FfiRoutePing
import uniffi.lumina_ffi.FfiServerSummary
import uniffi.lumina_ffi.FfiSyncConfigInput
import uniffi.lumina_ffi.FfiWebDavSourceInput
import uniffi.lumina_ffi.LuminaCoreRuntime
import java.io.File

sealed class PlaybackOrigin {
    data class EmbyServer(val stream: FfiPlaybackStream) : PlaybackOrigin()
    data class ExternalWebDav(val stream: FfiExternalPlaybackStream) : PlaybackOrigin()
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
    val danmakuQuery: FfiDanmakuMatchQuery?,
    val httpHeaders: Map<String, String> = emptyMap(),
    val origin: PlaybackOrigin
)

data class SelectedDetailRoute(
    val serverId: String,
    val itemId: String,
    val initialCard: FfiMediaCard?
)

data class LuminaUiState(
    val servers: List<FfiServerSummary> = emptyList(),
    val activeServerId: String? = null,
    val routePings: Map<String, FfiRoutePing> = emptyMap(),
    val dashboard: FfiHomeDashboard? = null,
    val isLoadingDashboard: Boolean = false,
    val selectedLibraryId: String? = null,
    val libraryItems: List<FfiMediaCard> = emptyList(),
    val libraryTotalCount: UInt = 0u,
    val libraryNextStartIndex: UInt = 0u,
    val libraryHasMore: Boolean = false,
    val isLoadingLibrary: Boolean = false,
    val isLoadingMoreLibrary: Boolean = false,
    val favoritesOnly: Boolean = false,
    val searchKeyword: String = "",
    val searchResults: FfiGlobalSearchResults? = null,
    val isSearching: Boolean = false,
    val externalState: FfiExternalSourcesState = FfiExternalSourcesState(emptyList(), emptyList(), null),
    val liveTvState: FfiLiveTvState = FfiLiveTvState(emptyList(), emptyList(), emptyList()),
    val downloads: List<FfiDownloadItem> = emptyList(),
    val proxyStatus: FfiProxyStatus = FfiProxyStatus("system", null, "系统代理"),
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
    val activePlayback: AndroidPlaybackTicket? = null,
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
    }

    fun dismissToast() {
        _uiState.update { it.copy(toastMessage = null, isErrorToast = false) }
    }

    fun showToast(msg: String, isError: Boolean = false) {
        _uiState.update { it.copy(toastMessage = msg, isErrorToast = isError) }
    }

    fun openMediaDetail(serverId: String, itemId: String, card: FfiMediaCard? = null) {
        _uiState.update { it.copy(detailRoute = SelectedDetailRoute(serverId, itemId, card)) }
    }

    fun closeMediaDetail() {
        _uiState.update { it.copy(detailRoute = null) }
    }

    fun closePlayer() {
        _uiState.update { it.copy(activePlayback = null) }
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
                contentFilter = rt.getContentFilterState()
            )
        }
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
                    loadLibraryItems(defaultLibId, _uiState.value.favoritesOnly)
                } else {
                    _uiState.update {
                        it.copy(
                            libraryItems = emptyList(),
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

    fun loadLibraryItems(libraryId: String?, favoritesOnly: Boolean = false) {
        val rt = runtime ?: return
        val sid = _uiState.value.activeServerId ?: return
        viewModelScope.launch {
            _uiState.update {
                it.copy(
                    selectedLibraryId = libraryId,
                    favoritesOnly = favoritesOnly,
                    isLoadingLibrary = true
                )
            }
            try {
                val paged = withContext(Dispatchers.IO) {
                    rt.queryLibraryItems(
                        FfiLibraryQuery(
                            serverId = sid,
                            parentId = libraryId,
                            includeItemTypes = "Movie,Series",
                            searchTerm = null,
                            genre = null,
                            isFavorite = if (favoritesOnly) true else null,
                            isPlayed = null,
                            sortBy = "DateCreated,SortName",
                            sortOrder = "Descending",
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
                            genre = null,
                            isFavorite = if (snapshot.favoritesOnly) true else null,
                            isPlayed = null,
                            sortBy = "DateCreated,SortName",
                            sortOrder = "Descending",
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
        episodeNumber: UInt? = null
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

                val dmQuery = FfiDanmakuMatchQuery(
                    title = stream.title,
                    seasonNumber = seasonNumber,
                    episodeNumber = episodeNumber,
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

    fun launchExternalPlayback(group: FfiExternalMediaGroup, episode: FfiExternalEpisode?) {
        val rt = runtime ?: return
        try {
            val resolved = rt.resolveExternalPlaybackStream(group.id, episode?.id, true)
            val uri = if (resolved.localRelayOrFileUrl.startsWith("http://") ||
                resolved.localRelayOrFileUrl.startsWith("https://")
            ) {
                resolved.localRelayOrFileUrl
            } else {
                File(resolved.localRelayOrFileUrl).toURI().toString()
            }
            val dmQuery = FfiDanmakuMatchQuery(
                title = group.title,
                seasonNumber = episode?.seasonNumber,
                episodeNumber = episode?.episodeNumber,
                fileName = episode?.fileName,
                fileSize = episode?.fileSize
            )
            _uiState.update {
                it.copy(
                    activePlayback = AndroidPlaybackTicket(
                        title = resolved.title,
                        subtitle = resolved.subtitle,
                        posterUrl = resolved.posterUrl,
                        playbackUri = uri,
                        startPositionSec = resolved.startPositionSec,
                        durationSec = resolved.durationSec,
                        introStartSec = null,
                        introEndSec = null,
                        creditsStartSec = null,
                        danmakuQuery = dmQuery,
                        origin = PlaybackOrigin.ExternalWebDav(resolved)
                    )
                )
            }
        } catch (e: Exception) {
            showToast("启动外部片源失败：${e.message}", isError = true)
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

    fun addWebDavSource(name: String, endpoint: String, username: String, password: String) {
        val rt = runtime ?: return
        viewModelScope.launch {
            try {
                val next = withContext(Dispatchers.IO) {
                    rt.addWebdavSource(
                        FfiWebDavSourceInput(
                            name = name,
                            endpoint = endpoint,
                            username = username.ifBlank { null },
                            password = password.ifBlank { null }
                        )
                    )
                }
                _uiState.update { it.copy(externalState = next) }
                showToast("WebDAV 扫描完成")
            } catch (e: Exception) {
                showToast("挂载 WebDAV 失败：${e.message}", isError = true)
            }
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
                is PlaybackOrigin.ExternalWebDav -> {
                    val ext = origin.stream
                    val dur = if (ticket.durationSec > 0.0) ticket.durationSec else positionSec
                    rt.reportExternalWatchProgress(ext.groupId, ext.episodeId, positionSec, dur)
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
