package com.lumina.player.player

import android.app.Activity
import android.content.Context
import android.graphics.Paint
import android.graphics.Typeface
import android.media.AudioManager
import android.net.Uri
import android.os.Build
import android.view.KeyEvent
import android.view.Surface
import android.view.SurfaceView
import android.view.WindowManager
import androidx.annotation.OptIn
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.focusable
import androidx.compose.foundation.gestures.detectDragGestures
import androidx.compose.foundation.gestures.detectTapGestures
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.requiredSize
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Button
import androidx.compose.material3.ButtonDefaults
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.FilledTonalButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableDoubleStateOf
import androidx.compose.runtime.mutableFloatStateOf
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableLongStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.runtime.withFrameNanos
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.clipToBounds
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.drawscope.drawIntoCanvas
import androidx.compose.ui.graphics.nativeCanvas
import androidx.compose.ui.input.key.onKeyEvent
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import androidx.compose.ui.viewinterop.AndroidView
import androidx.media3.common.C
import androidx.media3.common.Format
import androidx.media3.common.MediaItem
import androidx.media3.common.MediaMetadata
import androidx.media3.common.MimeTypes
import androidx.media3.common.PlaybackException
import androidx.media3.common.Player
import androidx.media3.common.TrackSelectionOverride
import androidx.media3.common.util.UnstableApi
import androidx.media3.datasource.DefaultDataSource
import androidx.media3.datasource.DefaultHttpDataSource
import androidx.media3.exoplayer.ExoPlayer
import androidx.media3.exoplayer.source.DefaultMediaSourceFactory
import androidx.media3.ui.PlayerView
import coil.compose.AsyncImage
import com.lumina.player.MainActivity
import com.lumina.player.core.AndroidPlaybackTicket
import com.lumina.player.core.AndroidQueueEpisode
import com.lumina.player.core.LuminaViewModel
import com.lumina.player.core.PlaybackOrigin
import com.lumina.player.ui.LuminaAccent
import com.lumina.player.ui.LuminaSurface
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.delay
import kotlinx.coroutines.isActive
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import uniffi.lumina_ffi.FfiDanmakuItem
import uniffi.lumina_ffi.FfiDownloadedSubtitle
import uniffi.lumina_ffi.FfiMediaCard
import uniffi.lumina_ffi.FfiSubtitleCandidate
import uniffi.lumina_ffi.FfiTrickplayManifest
import kotlin.math.abs
import kotlin.math.roundToInt

@OptIn(UnstableApi::class)
@Composable
fun ExoPlayerScreen(
    ticket: AndroidPlaybackTicket,
    vm: LuminaViewModel,
    isTelevision: Boolean,
    onClose: () -> Unit
) {
    val context = LocalContext.current
    val uiState by vm.uiState.collectAsState()
    val inPipMode = uiState.inPipMode
    val playerPrefs = uiState.playerPrefs
    val scope = rememberCoroutineScope()

    var danmakuEnabled by remember { mutableStateOf(true) }
    var danmakuOffsetSec by remember { mutableDoubleStateOf(0.0) }
    var danmakuComments by remember(ticket.playbackUri) { mutableStateOf<List<FfiDanmakuItem>>(emptyList()) }
    var trickplayManifest by remember(ticket.playbackUri) { mutableStateOf<FfiTrickplayManifest?>(null) }

    var currentSec by remember(ticket.playbackUri) { mutableDoubleStateOf(ticket.startPositionSec) }
    var durationSec by remember(ticket.playbackUri) { mutableDoubleStateOf(ticket.durationSec) }
    var frameClockMs by remember { mutableLongStateOf(0L) }

    var autoNextCancelled by remember(ticket.playbackUri) { mutableStateOf(false) }
    var prefetchedNextId by remember(ticket.playbackUri) { mutableStateOf<String?>(null) }

    var showEpisodeDialog by remember { mutableStateOf(false) }
    var showOnlineSubDialog by remember { mutableStateOf(false) }
    var showTracksDialog by remember { mutableStateOf(false) }
    var showSkipRuleDialog by remember { mutableStateOf(false) }

    var mountedSubtitles by remember(ticket.playbackUri) { mutableStateOf<List<FfiDownloadedSubtitle>>(emptyList()) }
    var playerViewRef by remember { mutableStateOf<PlayerView?>(null) }

    // Touch gesture states
    var scrubPreviewSec by remember { mutableStateOf<Double?>(null) }
    var gestureHudText by remember { mutableStateOf<String?>(null) }
    var isHoldingSpeed by remember { mutableStateOf(false) }

    val nextEpisode = remember(ticket.currentEpisodeId, ticket.episodeQueue) {
        val curId = ticket.currentEpisodeId ?: return@remember null
        val idx = ticket.episodeQueue.indexOfFirst { it.id == curId }
        if (idx >= 0 && idx + 1 < ticket.episodeQueue.size) {
            ticket.episodeQueue[idx + 1]
        } else {
            null
        }
    }

    val playQueueEpisode: (AndroidQueueEpisode) -> Unit = { ep ->
        when (val orig = ticket.origin) {
            is PlaybackOrigin.EmbyServer -> {
                val cards = ticket.episodeQueue.map { q ->
                    FfiMediaCard(
                        id = q.id,
                        serverId = orig.stream.serverId,
                        name = q.title,
                        itemType = "Episode",
                        year = null,
                        rating = null,
                        overview = null,
                        seriesId = orig.stream.seriesId,
                        seriesName = null,
                        seasonNumber = q.seasonNumber,
                        episodeNumber = q.episodeNumber,
                        posterUrl = null,
                        backdropUrl = null,
                        durationSec = q.durationSec,
                        positionSec = 0.0,
                        progressPct = 0.0,
                        isFavorite = false,
                        isPlayed = false,
                        badges = emptyList()
                    )
                }
                vm.launchEmbyPlayback(
                    serverId = orig.stream.serverId,
                    itemId = ep.id,
                    resumePosition = false,
                    seasonNumber = ep.seasonNumber,
                    episodeNumber = ep.episodeNumber,
                    preloadedEpisodes = cards
                )
            }
            is PlaybackOrigin.ExternalSource -> {
                vm.launchExternalPlayback(
                    group = orig.group,
                    episode = ep.externalEpisode,
                    resumePosition = false
                )
            }
            is PlaybackOrigin.LiveTv -> Unit
        }
    }

    val liveUrls = remember(ticket) {
        when (val orig = ticket.origin) {
            is PlaybackOrigin.LiveTv -> listOf(ticket.playbackUri) + orig.backupUrls
            else -> listOf(ticket.playbackUri)
        }
    }
    var activeLiveSourceIdx by remember(ticket) { mutableIntStateOf(0) }

    val buildMediaItem: (String, List<FfiDownloadedSubtitle>) -> MediaItem = { uri, subs ->
        val metaBuilder = MediaMetadata.Builder().setTitle(ticket.title)
        ticket.subtitle?.let { metaBuilder.setSubtitle(it) }
        val subConfigs = subs.mapIndexed { idx, s ->
            val mime = when (s.format.lowercase()) {
                "ass", "ssa" -> MimeTypes.TEXT_SSA
                "vtt" -> MimeTypes.TEXT_VTT
                else -> MimeTypes.APPLICATION_SUBRIP
            }
            MediaItem.SubtitleConfiguration.Builder(Uri.parse(s.localHttpUrl))
                .setMimeType(mime)
                .setLanguage("zh")
                .setLabel("在线外挂字幕 #${idx + 1}")
                .setSelectionFlags(if (idx == subs.lastIndex) C.SELECTION_FLAG_DEFAULT else 0)
                .build()
        }
        MediaItem.Builder()
            .setUri(uri)
            .setMediaMetadata(metaBuilder.build())
            .setSubtitleConfigurations(subConfigs)
            .build()
    }

    val exoPlayer = remember(ticket.playbackUri, ticket.httpHeaders) {
        val builder = ExoPlayer.Builder(context)
        if (!ticket.playbackUri.startsWith("file:") && ticket.httpHeaders.isNotEmpty()) {
            val httpFactory = DefaultHttpDataSource.Factory()
                .setAllowCrossProtocolRedirects(true)
            ticket.httpHeaders["User-Agent"]?.takeIf { it.isNotBlank() }?.let { ua ->
                httpFactory.setUserAgent(ua)
            }
            val extraHeaders = ticket.httpHeaders.filterKeys {
                !it.equals("User-Agent", ignoreCase = true)
            }
            if (extraHeaders.isNotEmpty()) {
                httpFactory.setDefaultRequestProperties(extraHeaders)
            }
            builder.setMediaSourceFactory(
                DefaultMediaSourceFactory(DefaultDataSource.Factory(context, httpFactory))
            )
        }
        builder.build().apply {
            setMediaItem(buildMediaItem(ticket.playbackUri, emptyList()))
            val initialPos = if (playerPrefs.skipIntroMode == "auto" &&
                ticket.introEndSec != null &&
                ticket.startPositionSec < ticket.introEndSec - 2.0
            ) {
                ticket.introEndSec
            } else {
                ticket.startPositionSec
            }
            if (initialPos > 1.5) {
                seekTo((initialPos * 1000.0).toLong())
            }
            prepare()
            playWhenReady = true
        }
    }

    val switchLiveSource: (Int) -> Unit = { targetIdx ->
        if (targetIdx in liveUrls.indices) {
            activeLiveSourceIdx = targetIdx
            exoPlayer.setMediaItem(buildMediaItem(liveUrls[targetIdx], mountedSubtitles))
            exoPlayer.prepare()
            exoPlayer.playWhenReady = true
        }
    }

    // Android TV Auto Frame Rate Matching (23.976Hz / 24Hz / 50Hz / 59.94Hz / 60Hz)
    val applyTvFrameRateIfSupported: (Float) -> Unit = { fps ->
        if (isTelevision && playerPrefs.autoFrameRateMatch && fps in 15f..125f) {
            val activity = context as? Activity
            val window = activity?.window
            if (window != null) {
                @Suppress("DEPRECATION")
                val display = window.windowManager.defaultDisplay
                val curMode = display.mode
                val bestMode = display.supportedModes
                    .filter {
                        it.physicalWidth == curMode.physicalWidth &&
                            it.physicalHeight == curMode.physicalHeight
                    }
                    .minByOrNull { mode ->
                        val directDiff = abs(mode.refreshRate - fps)
                        val doubleDiff = abs(mode.refreshRate - fps * 2f)
                        minOf(directDiff, doubleDiff)
                    }
                if (bestMode != null &&
                    (abs(bestMode.refreshRate - fps) < 0.12f ||
                        abs(bestMode.refreshRate - fps * 2f) < 0.16f) &&
                    window.attributes.preferredDisplayModeId != bestMode.modeId
                ) {
                    val attrs = window.attributes
                    attrs.preferredDisplayModeId = bestMode.modeId
                    window.attributes = attrs
                }
            }
            if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.R) {
                val sv = playerViewRef?.videoSurfaceView as? SurfaceView
                val surface = sv?.holder?.surface
                if (surface != null && surface.isValid) {
                    try {
                        surface.setFrameRate(fps, Surface.FRAME_RATE_COMPATIBILITY_FIXED_SOURCE)
                    } catch (_: Exception) {
                    }
                }
            }
        }
    }

    LaunchedEffect(ticket.videoFps, playerViewRef) {
        ticket.videoFps?.toFloat()?.let { applyTvFrameRateIfSupported(it) }
    }

    // Live stream failover, format FPS detection & EOF auto-play next episode
    DisposableEffect(exoPlayer, liveUrls, nextEpisode, autoNextCancelled) {
        val listener = object : Player.Listener {
            override fun onPlayerError(error: PlaybackException) {
                val nextIdx = activeLiveSourceIdx + 1
                if (liveUrls.size > 1 && nextIdx < liveUrls.size) {
                    switchLiveSource(nextIdx)
                    vm.showToast("当前直播源不可用，已自动切换至备用源 #${nextIdx + 1}")
                }
            }

            override fun onPlaybackStateChanged(playbackState: Int) {
                if (playbackState == Player.STATE_READY) {
                    val durMs = exoPlayer.duration
                    if (durMs > 1000L && durMs != C.TIME_UNSET) {
                        durationSec = durMs / 1000.0
                    }
                    val fmtFps = exoPlayer.videoFormat?.frameRate ?: Format.NO_VALUE.toFloat()
                    if (fmtFps > 10f) {
                        applyTvFrameRateIfSupported(fmtFps)
                    }
                } else if (playbackState == Player.STATE_ENDED) {
                    if (!autoNextCancelled && nextEpisode != null) {
                        playQueueEpisode(nextEpisode)
                    }
                }
            }
        }
        exoPlayer.addListener(listener)
        onDispose {
            exoPlayer.removeListener(listener)
        }
    }

    // Keep screen awake & restore TV display refresh rate on exit
    DisposableEffect(context) {
        val window = (context as? Activity)?.window
        window?.addFlags(WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON)
        onDispose {
            window?.clearFlags(WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON)
            if (isTelevision && window != null && window.attributes.preferredDisplayModeId != 0) {
                val attrs = window.attributes
                attrs.preferredDisplayModeId = 0
                window.attributes = attrs
            }
        }
    }

    // Auto-match DandanPlay Danmaku & Trickplay manifest via Rust core
    LaunchedEffect(ticket.playbackUri) {
        val rt = vm.runtime ?: return@LaunchedEffect
        ticket.danmakuQuery?.let { query ->
            try {
                val res = withContext(Dispatchers.IO) { rt.autoMatchDanmaku(query) }
                if (res.matched) {
                    danmakuComments = res.comments
                }
            } catch (_: Exception) {
            }
        }
        if (ticket.origin is PlaybackOrigin.EmbyServer) {
            try {
                val mf = withContext(Dispatchers.IO) {
                    rt.resolveTrickplayManifest(
                        ticket.origin.stream.serverId,
                        ticket.origin.stream.itemId,
                        ticket.origin.stream.mediaSourceId
                    )
                }
                if (mf.kind != "none") {
                    trickplayManifest = mf
                }
            } catch (_: Exception) {
            }
        }
    }

    // High-FPS animation ticker driving smooth 60/120Hz Danmaku scrolling
    LaunchedEffect(exoPlayer, danmakuEnabled, danmakuComments.size) {
        if (!danmakuEnabled || danmakuComments.isEmpty()) return@LaunchedEffect
        while (isActive) {
            withFrameNanos {
                frameClockMs = exoPlayer.currentPosition.coerceAtLeast(0L)
            }
        }
    }

    // 1-second playback clock & next-episode background stream pre-warming
    LaunchedEffect(exoPlayer, nextEpisode) {
        while (isActive) {
            delay(1000L)
            val posSec = exoPlayer.currentPosition.coerceAtLeast(0L) / 1000.0
            currentSec = posSec
            val durMs = exoPlayer.duration
            if (durMs > 1000L && durMs != C.TIME_UNSET) {
                durationSec = durMs / 1000.0
            }
            val effDur = maxOf(durationSec, ticket.durationSec)
            if (effDur > 60.0 &&
                posSec >= effDur - 45.0 &&
                nextEpisode != null &&
                prefetchedNextId != nextEpisode.id &&
                ticket.origin is PlaybackOrigin.EmbyServer
            ) {
                prefetchedNextId = nextEpisode.id
                val rt = vm.runtime
                val srvId = ticket.origin.stream.serverId
                val nextId = nextEpisode.id
                if (rt != null) {
                    scope.launch(Dispatchers.IO) {
                        try {
                            rt.resolvePlaybackStream(srvId, nextId, null, false)
                        } catch (_: Exception) {
                        }
                    }
                }
            }
        }
    }

    // Periodic 10-second Emby / Jellyfin / External progress heartbeat
    LaunchedEffect(exoPlayer) {
        while (isActive) {
            delay(10_000L)
            val posSec = exoPlayer.currentPosition.coerceAtLeast(0L) / 1000.0
            val effDur = maxOf(durationSec, ticket.durationSec)
            val paused = !exoPlayer.isPlaying
            vm.reportPlaybackProgress(ticket, posSec, effDur, paused = paused, stopped = false)
        }
    }

    // Release ExoPlayer hardware decoder & dispatch NonCancellable final Stopped report via ViewModel
    DisposableEffect(exoPlayer) {
        onDispose {
            val finalPosSec = (exoPlayer.currentPosition.coerceAtLeast(0L) / 1000.0)
                .coerceAtLeast(currentSec)
            val effDur = maxOf(durationSec, ticket.durationSec)
            exoPlayer.stop()
            exoPlayer.release()
            if (finalPosSec > 0.5) {
                vm.reportPlaybackProgress(ticket, finalPosSec, effDur, paused = true, stopped = true)
            }
        }
    }

    val showSkipIntro = remember(currentSec, ticket.introStartSec, ticket.introEndSec) {
        val s = ticket.introStartSec
        val e = ticket.introEndSec
        s != null && e != null && e > s && currentSec >= s && currentSec < e - 1.0
    }

    val showNextEpisodePrompt = remember(
        currentSec,
        durationSec,
        ticket.durationSec,
        ticket.creditsStartSec,
        nextEpisode,
        autoNextCancelled
    ) {
        if (autoNextCancelled || nextEpisode == null) {
            false
        } else {
            val effDur = maxOf(durationSec, ticket.durationSec)
            val credits = ticket.creditsStartSec
            if (credits != null && credits > 30.0 && currentSec >= credits) {
                true
            } else {
                effDur > 90.0 && currentSec >= effDur - 15.0
            }
        }
    }

    Box(
        modifier = Modifier
            .fillMaxSize()
            .background(Color.Black)
            .onKeyEvent { event ->
                if (event.nativeKeyEvent.action == KeyEvent.ACTION_DOWN) {
                    when (event.nativeKeyEvent.keyCode) {
                        KeyEvent.KEYCODE_MEDIA_PLAY_PAUSE -> {
                            if (exoPlayer.isPlaying) exoPlayer.pause() else exoPlayer.play()
                            true
                        }
                        KeyEvent.KEYCODE_DPAD_LEFT -> {
                            if (isTelevision) {
                                exoPlayer.seekTo((exoPlayer.currentPosition - 10_000L).coerceAtLeast(0L))
                                true
                            } else {
                                false
                            }
                        }
                        KeyEvent.KEYCODE_DPAD_RIGHT -> {
                            if (isTelevision) {
                                exoPlayer.seekTo(exoPlayer.currentPosition + 10_000L)
                                true
                            } else {
                                false
                            }
                        }
                        KeyEvent.KEYCODE_MENU -> {
                            showTracksDialog = true
                            true
                        }
                        else -> false
                    }
                } else {
                    false
                }
            }
            .focusable()
    ) {
        AndroidView(
            factory = { ctx ->
                PlayerView(ctx).apply {
                    player = exoPlayer
                    useController = !inPipMode
                    setShowSubtitleButton(true)
                    playerViewRef = this
                }
            },
            update = { view ->
                playerViewRef = view
                view.useController = !inPipMode
                if (view.player !== exoPlayer) {
                    view.player = exoPlayer
                }
            },
            modifier = Modifier.fillMaxSize()
        )

        if (danmakuEnabled && danmakuComments.isNotEmpty() && !inPipMode) {
            DanmakuCanvasLayer(
                currentTimeSec = (frameClockMs / 1000.0) + danmakuOffsetSec,
                comments = danmakuComments
            )
        }

        // Touch Gesture Zone on Phone / Tablet (Brightness, Volume, Horizontal Trickplay Seek, Hold 2.5x)
        if (!isTelevision && !inPipMode) {
            val audioManager = remember {
                context.getSystemService(Context.AUDIO_SERVICE) as? AudioManager
            }
            var dragAxis by remember { mutableIntStateOf(0) } // 0 = undecided, 1 = seek, 2 = bright/vol
            var baseSeekSec by remember { mutableDoubleStateOf(0.0) }
            var baseBrightness by remember { mutableFloatStateOf(0.5f) }
            var baseVolumeFrac by remember { mutableFloatStateOf(0.5f) }
            var accumDx by remember { mutableFloatStateOf(0f) }
            var accumDy by remember { mutableFloatStateOf(0f) }
            var startX by remember { mutableFloatStateOf(0f) }

            Box(
                modifier = Modifier
                    .fillMaxSize()
                    .padding(top = 76.dp, bottom = 94.dp)
                    .pointerInput(exoPlayer, playerPrefs.holdSpeedMultiplier) {
                        detectTapGestures(
                            onDoubleTap = {
                                if (exoPlayer.isPlaying) exoPlayer.pause() else exoPlayer.play()
                            },
                            onPress = {
                                var speedBoosted = false
                                val holdJob: Job = scope.launch {
                                    delay(420L)
                                    speedBoosted = true
                                    isHoldingSpeed = true
                                    exoPlayer.setPlaybackSpeed(playerPrefs.holdSpeedMultiplier.toFloat())
                                }
                                tryAwaitRelease()
                                holdJob.cancel()
                                if (speedBoosted) {
                                    isHoldingSpeed = false
                                    exoPlayer.setPlaybackSpeed(1.0f)
                                }
                            }
                        )
                    }
                    .pointerInput(exoPlayer) {
                        detectDragGestures(
                            onDragStart = { offset ->
                                dragAxis = 0
                                accumDx = 0f
                                accumDy = 0f
                                startX = offset.x
                                baseSeekSec = exoPlayer.currentPosition.coerceAtLeast(0L) / 1000.0
                                val win = (context as? Activity)?.window
                                val curB = win?.attributes?.screenBrightness ?: -1f
                                baseBrightness = if (curB in 0.01f..1.0f) curB else 0.5f
                                val maxVol = audioManager?.getStreamMaxVolume(AudioManager.STREAM_MUSIC) ?: 15
                                val curVol = audioManager?.getStreamVolume(AudioManager.STREAM_MUSIC) ?: 8
                                baseVolumeFrac = if (maxVol > 0) curVol.toFloat() / maxVol.toFloat() else 0.5f
                            },
                            onDragCancel = {
                                scrubPreviewSec = null
                                gestureHudText = null
                                dragAxis = 0
                            },
                            onDragEnd = {
                                scrubPreviewSec?.let { target ->
                                    exoPlayer.seekTo((target * 1000.0).toLong())
                                }
                                scrubPreviewSec = null
                                gestureHudText = null
                                dragAxis = 0
                            },
                            onDrag = { change, dragAmount ->
                                change.consume()
                                accumDx += dragAmount.x
                                accumDy += dragAmount.y
                                val w = size.width.coerceAtLeast(320).toFloat()
                                val h = size.height.coerceAtLeast(220).toFloat()

                                if (dragAxis == 0) {
                                    dragAxis = if (abs(accumDx) > abs(accumDy) * 1.25f) 1 else 2
                                }

                                if (dragAxis == 1) {
                                    val effDur = maxOf(durationSec, ticket.durationSec)
                                    val spanSec = (effDur * 0.25).coerceIn(90.0, 360.0)
                                    val deltaSec = (accumDx / w) * spanSec
                                    val target = if (effDur > 0.0) {
                                        (baseSeekSec + deltaSec).coerceIn(0.0, effDur)
                                    } else {
                                        (baseSeekSec + deltaSec).coerceAtLeast(0.0)
                                    }
                                    scrubPreviewSec = target
                                } else if (dragAxis == 2) {
                                    val normDelta = -accumDy / (h * 0.72f)
                                    if (startX < w * 0.5f) {
                                        val nextB = (baseBrightness + normDelta).coerceIn(0.02f, 1.0f)
                                        (context as? Activity)?.window?.let { win ->
                                            val lp = win.attributes
                                            lp.screenBrightness = nextB
                                            win.attributes = lp
                                        }
                                        gestureHudText = "☀️ 亮度 ${(nextB * 100f).roundToInt()}%"
                                    } else {
                                        val nextFrac = (baseVolumeFrac + normDelta).coerceIn(0f, 1f)
                                        audioManager?.let { am ->
                                            val maxVol = am.getStreamMaxVolume(AudioManager.STREAM_MUSIC)
                                            val nextVol = (nextFrac * maxVol).roundToInt().coerceIn(0, maxVol)
                                            am.setStreamVolume(AudioManager.STREAM_MUSIC, nextVol, 0)
                                        }
                                        gestureHudText = "🔊 音量 ${(nextFrac * 100f).roundToInt()}%"
                                    }
                                }
                            }
                        )
                    }
            )
        }

        // Center Trickplay Preview or Gesture HUD
        if (!inPipMode) {
            Box(modifier = Modifier.align(Alignment.Center)) {
                val preview = scrubPreviewSec
                if (preview != null) {
                    AndroidTrickplayPreviewCard(
                        vm = vm,
                        manifest = trickplayManifest,
                        previewSec = preview,
                        durationSec = maxOf(durationSec, ticket.durationSec)
                    )
                } else if (isHoldingSpeed) {
                    Surface(
                        color = Color.Black.copy(alpha = 0.72f),
                        shape = RoundedCornerShape(999.dp)
                    ) {
                        Text(
                            text = "⚡️ %.1fx 倍速快进中".format(playerPrefs.holdSpeedMultiplier),
                            color = Color.White,
                            fontWeight = FontWeight.Bold,
                            modifier = Modifier.padding(horizontal = 18.dp, vertical = 10.dp)
                        )
                    }
                } else if (gestureHudText != null) {
                    Surface(
                        color = Color.Black.copy(alpha = 0.72f),
                        shape = RoundedCornerShape(999.dp)
                    ) {
                        Text(
                            text = gestureHudText!!,
                            color = Color.White,
                            fontWeight = FontWeight.Bold,
                            modifier = Modifier.padding(horizontal = 18.dp, vertical = 10.dp)
                        )
                    }
                }
            }
        }

        // Top Action Strip (Hidden inside floating PiP window)
        if (!inPipMode) {
            Row(
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.spacedBy(8.dp),
                modifier = Modifier
                    .fillMaxWidth()
                    .align(Alignment.TopCenter)
                    .horizontalScroll(rememberScrollState())
                    .padding(horizontal = 18.dp, vertical = 16.dp)
            ) {
                FilledTonalButton(onClick = onClose) {
                    Text("← 返回")
                }

                if (ticket.episodeQueue.size > 1) {
                    FilledTonalButton(onClick = { showEpisodeDialog = true }) {
                        Text("选集 (${ticket.episodeQueue.size})")
                    }
                }

                FilledTonalButton(onClick = { showTracksDialog = true }) {
                    Text("音轨/字幕")
                }

                FilledTonalButton(onClick = { showOnlineSubDialog = true }) {
                    Text("在线字幕")
                }

                if (ticket.seriesKey != null) {
                    FilledTonalButton(onClick = { showSkipRuleDialog = true }) {
                        Text("片头片尾")
                    }
                }

                if (!isTelevision && Build.VERSION.SDK_INT >= Build.VERSION_CODES.O) {
                    FilledTonalButton(
                        onClick = { (context as? MainActivity)?.enterLuminaPip() }
                    ) {
                        Text("画中画")
                    }
                }

                if (liveUrls.size > 1) {
                    FilledTonalButton(
                        onClick = {
                            val next = (activeLiveSourceIdx + 1) % liveUrls.size
                            switchLiveSource(next)
                            vm.showToast("已切换至直播线路 #${next + 1}")
                        }
                    ) {
                        Text("线路 ${activeLiveSourceIdx + 1}/${liveUrls.size}")
                    }
                }

                if (danmakuComments.isNotEmpty()) {
                    FilledTonalButton(onClick = { danmakuEnabled = !danmakuEnabled }) {
                        Text(if (danmakuEnabled) "弹幕 (${danmakuComments.size})" else "弹幕关")
                    }
                }
            }

            // Skip Intro & Auto-Play Next Episode Floating Action Pills
            Column(
                horizontalAlignment = Alignment.End,
                verticalArrangement = Arrangement.spacedBy(10.dp),
                modifier = Modifier
                    .align(Alignment.BottomEnd)
                    .padding(end = 24.dp, bottom = 92.dp)
            ) {
                if (showSkipIntro && ticket.introEndSec != null) {
                    Button(
                        onClick = { exoPlayer.seekTo((ticket.introEndSec * 1000.0).toLong()) },
                        colors = ButtonDefaults.buttonColors(containerColor = LuminaAccent),
                        shape = RoundedCornerShape(999.dp)
                    ) {
                        Text("跳过片头 ⏭", fontWeight = FontWeight.Bold)
                    }
                }

                if (showNextEpisodePrompt && nextEpisode != null) {
                    Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                        Button(
                            onClick = { playQueueEpisode(nextEpisode) },
                            colors = ButtonDefaults.buttonColors(containerColor = LuminaAccent),
                            shape = RoundedCornerShape(999.dp)
                        ) {
                            Text(
                                text = "下一集 S%02dE%02d ⏭".format(
                                    nextEpisode.seasonNumber.toInt(),
                                    nextEpisode.episodeNumber.toInt()
                                ),
                                fontWeight = FontWeight.Bold
                            )
                        }
                        FilledTonalButton(
                            onClick = { autoNextCancelled = true },
                            shape = RoundedCornerShape(999.dp)
                        ) {
                            Text("取消")
                        }
                    }
                }
            }
        }
    }

    if (showEpisodeDialog) {
        AlertDialog(
            onDismissRequest = { showEpisodeDialog = false },
            containerColor = LuminaSurface,
            title = { Text("选集播放 (${ticket.episodeQueue.size})", color = Color.White) },
            text = {
                LazyColumn(
                    verticalArrangement = Arrangement.spacedBy(6.dp),
                    modifier = Modifier.heightIn(max = 360.dp)
                ) {
                    items(ticket.episodeQueue, key = { it.id }) { ep ->
                        val active = ep.id == ticket.currentEpisodeId
                        Surface(
                            color = if (active) LuminaAccent.copy(alpha = 0.25f) else Color.White.copy(alpha = 0.05f),
                            shape = RoundedCornerShape(10.dp),
                            modifier = Modifier
                                .fillMaxWidth()
                                .clickable {
                                    showEpisodeDialog = false
                                    playQueueEpisode(ep)
                                }
                        ) {
                            Row(
                                verticalAlignment = Alignment.CenterVertically,
                                modifier = Modifier.padding(horizontal = 12.dp, vertical = 10.dp)
                            ) {
                                Text(
                                    text = "S%02dE%02d".format(ep.seasonNumber.toInt(), ep.episodeNumber.toInt()),
                                    color = if (active) LuminaAccent else Color.White.copy(alpha = 0.7f),
                                    fontWeight = FontWeight.Bold
                                )
                                Spacer(modifier = Modifier.size(10.dp))
                                Text(
                                    text = ep.title,
                                    color = Color.White,
                                    fontWeight = if (active) FontWeight.Bold else FontWeight.Normal,
                                    maxLines = 1
                                )
                            }
                        }
                    }
                }
            },
            confirmButton = {
                TextButton(onClick = { showEpisodeDialog = false }) {
                    Text("关闭")
                }
            }
        )
    }

    if (showTracksDialog) {
        ExoTrackSelectorDialog(
            exoPlayer = exoPlayer,
            danmakuOffsetSec = danmakuOffsetSec,
            onAdjustDanmakuOffset = { danmakuOffsetSec += it },
            onDismiss = { showTracksDialog = false }
        )
    }

    if (showOnlineSubDialog) {
        AndroidOnlineSubtitleDialog(
            ticket = ticket,
            vm = vm,
            onMounted = { sub ->
                showOnlineSubDialog = false
                val updatedSubs = mountedSubtitles + sub
                mountedSubtitles = updatedSubs
                val resumeMs = exoPlayer.currentPosition.coerceAtLeast(0L)
                val wasPlaying = exoPlayer.playWhenReady
                exoPlayer.setMediaItem(
                    buildMediaItem(liveUrls[activeLiveSourceIdx], updatedSubs),
                    resumeMs
                )
                exoPlayer.trackSelectionParameters = exoPlayer.trackSelectionParameters
                    .buildUpon()
                    .setTrackTypeDisabled(C.TRACK_TYPE_TEXT, false)
                    .build()
                exoPlayer.prepare()
                exoPlayer.playWhenReady = wasPlaying
                vm.showToast("已成功挂载在线字幕")
            },
            onDismiss = { showOnlineSubDialog = false }
        )
    }

    if (showSkipRuleDialog && ticket.seriesKey != null) {
        AndroidSeriesSkipRuleDialog(
            seriesKey = ticket.seriesKey,
            vm = vm,
            onDismiss = { showSkipRuleDialog = false }
        )
    }
}

@Composable
private fun AndroidTrickplayPreviewCard(
    vm: LuminaViewModel,
    manifest: FfiTrickplayManifest?,
    previewSec: Double,
    durationSec: Double
) {
    val loc = remember(manifest, previewSec.roundToInt()) {
        val rt = vm.runtime
        if (rt != null && manifest != null) {
            rt.trickplayFrameLocation(manifest, previewSec)
        } else {
            null
        }
    }

    Column(
        horizontalAlignment = Alignment.CenterHorizontally,
        verticalArrangement = Arrangement.spacedBy(8.dp)
    ) {
        if (loc != null) {
            if (loc.isSpriteSheet && loc.cropWidth > 0u && loc.cropHeight > 0u) {
                val displayW = 192.dp
                val aspect = loc.cropHeight.toFloat() / loc.cropWidth.toFloat().coerceAtLeast(1f)
                val displayH = (192f * aspect).dp
                val sheetW = displayW * loc.sheetColumns.toInt().coerceAtLeast(1)
                val sheetH = displayH * loc.sheetRows.toInt().coerceAtLeast(1)
                val colIdx = (loc.cropX / loc.cropWidth).toInt()
                val rowIdx = (loc.cropY / loc.cropHeight).toInt()

                Box(
                    contentAlignment = Alignment.TopStart,
                    modifier = Modifier
                        .size(displayW, displayH)
                        .clip(RoundedCornerShape(12.dp))
                        .clipToBounds()
                        .background(Color.Black.copy(alpha = 0.7f))
                ) {
                    AsyncImage(
                        model = loc.imageUrl,
                        contentDescription = null,
                        contentScale = ContentScale.FillBounds,
                        modifier = Modifier
                            .requiredSize(sheetW, sheetH)
                            .offset(
                                x = -(displayW * colIdx),
                                y = -(displayH * rowIdx)
                            )
                    )
                }
            } else {
                AsyncImage(
                    model = loc.imageUrl,
                    contentDescription = null,
                    contentScale = ContentScale.Crop,
                    modifier = Modifier
                        .size(192.dp, 108.dp)
                        .clip(RoundedCornerShape(12.dp))
                        .background(Color.Black.copy(alpha = 0.7f))
                )
            }
        }

        Surface(
            color = Color.Black.copy(alpha = 0.78f),
            shape = RoundedCornerShape(999.dp)
        ) {
            val label = if (durationSec > 0.0) {
                "${formatClockSec(previewSec)} / ${formatClockSec(durationSec)}"
            } else {
                formatClockSec(previewSec)
            }
            Text(
                text = label,
                color = Color.White,
                fontWeight = FontWeight.Bold,
                modifier = Modifier.padding(horizontal = 16.dp, vertical = 6.dp)
            )
        }
    }
}

@OptIn(UnstableApi::class)
@Composable
private fun ExoTrackSelectorDialog(
    exoPlayer: ExoPlayer,
    danmakuOffsetSec: Double,
    onAdjustDanmakuOffset: (Double) -> Unit,
    onDismiss: () -> Unit
) {
    val tracks = exoPlayer.currentTracks
    val audioEntries = remember(tracks) {
        buildList {
            for (group in tracks.groups) {
                if (group.type == C.TRACK_TYPE_AUDIO) {
                    for (i in 0 until group.length) {
                        val fmt = group.getTrackFormat(i)
                        val label = listOfNotNull(
                            fmt.label,
                            fmt.language,
                            fmt.sampleMimeType?.substringAfter('/'),
                            if (fmt.channelCount > 0) "${fmt.channelCount}ch" else null
                        ).joinToString(" · ").ifBlank { "音轨 #${size + 1}" }
                        add(Triple(group, i, label to group.isTrackSelected(i)))
                    }
                }
            }
        }
    }
    val subEntries = remember(tracks) {
        buildList {
            for (group in tracks.groups) {
                if (group.type == C.TRACK_TYPE_TEXT) {
                    for (i in 0 until group.length) {
                        val fmt = group.getTrackFormat(i)
                        val label = listOfNotNull(
                            fmt.label,
                            fmt.language,
                            fmt.sampleMimeType?.substringAfter('/')
                        ).joinToString(" · ").ifBlank { "字幕 #${size + 1}" }
                        add(Triple(group, i, label to group.isTrackSelected(i)))
                    }
                }
            }
        }
    }

    AlertDialog(
        onDismissRequest = onDismiss,
        containerColor = LuminaSurface,
        title = { Text("音轨、内封字幕与时间偏移", color = Color.White) },
        text = {
            LazyColumn(
                verticalArrangement = Arrangement.spacedBy(8.dp),
                modifier = Modifier.heightIn(max = 380.dp)
            ) {
                item {
                    Text("音轨切换 (${audioEntries.size})", color = LuminaAccent, fontWeight = FontWeight.Bold)
                }
                items(audioEntries) { (grp, idx, info) ->
                    Surface(
                        color = if (info.second) LuminaAccent.copy(alpha = 0.25f) else Color.White.copy(alpha = 0.05f),
                        shape = RoundedCornerShape(8.dp),
                        modifier = Modifier
                            .fillMaxWidth()
                            .clickable {
                                exoPlayer.trackSelectionParameters = exoPlayer.trackSelectionParameters
                                    .buildUpon()
                                    .setOverrideForType(TrackSelectionOverride(grp.mediaTrackGroup, idx))
                                    .setTrackTypeDisabled(C.TRACK_TYPE_AUDIO, false)
                                    .build()
                                onDismiss()
                            }
                    ) {
                        Text(
                            text = if (info.second) "● ${info.first}" else "○ ${info.first}",
                            color = Color.White,
                            modifier = Modifier.padding(10.dp)
                        )
                    }
                }

                item {
                    Spacer(modifier = Modifier.height(6.dp))
                    Text("字幕轨道 (${subEntries.size})", color = LuminaAccent, fontWeight = FontWeight.Bold)
                }
                item {
                    Surface(
                        color = Color.White.copy(alpha = 0.05f),
                        shape = RoundedCornerShape(8.dp),
                        modifier = Modifier
                            .fillMaxWidth()
                            .clickable {
                                exoPlayer.trackSelectionParameters = exoPlayer.trackSelectionParameters
                                    .buildUpon()
                                    .clearOverridesOfType(C.TRACK_TYPE_TEXT)
                                    .setTrackTypeDisabled(C.TRACK_TYPE_TEXT, true)
                                    .build()
                                onDismiss()
                            }
                    ) {
                        Text("关闭字幕显示", color = Color.White.copy(alpha = 0.8f), modifier = Modifier.padding(10.dp))
                    }
                }
                items(subEntries) { (grp, idx, info) ->
                    Surface(
                        color = if (info.second) LuminaAccent.copy(alpha = 0.25f) else Color.White.copy(alpha = 0.05f),
                        shape = RoundedCornerShape(8.dp),
                        modifier = Modifier
                            .fillMaxWidth()
                            .clickable {
                                exoPlayer.trackSelectionParameters = exoPlayer.trackSelectionParameters
                                    .buildUpon()
                                    .setOverrideForType(TrackSelectionOverride(grp.mediaTrackGroup, idx))
                                    .setTrackTypeDisabled(C.TRACK_TYPE_TEXT, false)
                                    .build()
                                onDismiss()
                            }
                    ) {
                        Text(
                            text = if (info.second) "● ${info.first}" else "○ ${info.first}",
                            color = Color.White,
                            modifier = Modifier.padding(10.dp)
                        )
                    }
                }

                item {
                    Spacer(modifier = Modifier.height(6.dp))
                    Row(
                        verticalAlignment = Alignment.CenterVertically,
                        horizontalArrangement = Arrangement.spacedBy(8.dp)
                    ) {
                        Text(
                            text = "弹幕时间偏移：%+.1fs".format(danmakuOffsetSec),
                            color = Color.White,
                            modifier = Modifier.weight(1f)
                        )
                        OutlinedButton(onClick = { onAdjustDanmakuOffset(-0.5) }) {
                            Text("-0.5s", color = Color.White)
                        }
                        OutlinedButton(onClick = { onAdjustDanmakuOffset(0.5) }) {
                            Text("+0.5s", color = Color.White)
                        }
                    }
                }
            }
        },
        confirmButton = {
            TextButton(onClick = onDismiss) {
                Text("关闭")
            }
        }
    )
}

@Composable
private fun AndroidOnlineSubtitleDialog(
    ticket: AndroidPlaybackTicket,
    vm: LuminaViewModel,
    onMounted: (FfiDownloadedSubtitle) -> Unit,
    onDismiss: () -> Unit
) {
    val scope = rememberCoroutineScope()
    var query by remember { mutableStateOf(ticket.title) }
    var candidates by remember { mutableStateOf<List<FfiSubtitleCandidate>>(emptyList()) }
    var isSearching by remember { mutableStateOf(false) }
    var downloadingId by remember { mutableStateOf<String?>(null) }

    val runSearch = {
        val rt = vm.runtime
        val kw = query.trim()
        if (rt != null && kw.isNotEmpty()) {
            isSearching = true
            scope.launch {
                try {
                    val srvId = (ticket.origin as? PlaybackOrigin.EmbyServer)?.stream?.serverId
                    val itemId = (ticket.origin as? PlaybackOrigin.EmbyServer)?.stream?.itemId ?: "external"
                    val fileSize = when (val o = ticket.origin) {
                        is PlaybackOrigin.EmbyServer -> o.stream.fileSize
                        is PlaybackOrigin.ExternalSource -> o.stream.fileSize
                        is PlaybackOrigin.LiveTv -> null
                    }
                    candidates = withContext(Dispatchers.IO) {
                        rt.searchOnlineSubtitles(srvId, itemId, kw, null, fileSize)
                    }
                } catch (_: Exception) {
                } finally {
                    isSearching = false
                }
            }
        }
    }

    LaunchedEffect(Unit) {
        runSearch()
    }

    AlertDialog(
        onDismissRequest = onDismiss,
        containerColor = LuminaSurface,
        title = { Text("在线字幕搜索 (OpenSubtitles / Assrt / 服务端)", color = Color.White) },
        text = {
            Column(verticalArrangement = Arrangement.spacedBy(10.dp)) {
                Row(
                    horizontalArrangement = Arrangement.spacedBy(8.dp),
                    verticalAlignment = Alignment.CenterVertically
                ) {
                    OutlinedTextField(
                        value = query,
                        onValueChange = { query = it },
                        label = { Text("搜索片名") },
                        singleLine = true,
                        modifier = Modifier.weight(1f)
                    )
                    Button(
                        onClick = { runSearch() },
                        enabled = !isSearching,
                        colors = ButtonDefaults.buttonColors(containerColor = LuminaAccent)
                    ) {
                        Text("搜索")
                    }
                }

                if (isSearching) {
                    Box(contentAlignment = Alignment.Center, modifier = Modifier.fillMaxWidth().padding(20.dp)) {
                        CircularProgressIndicator(color = LuminaAccent)
                    }
                } else if (candidates.isEmpty()) {
                    Text(
                        text = "未找到候选字幕（可在设置页填入 OpenSubtitles API Key 或射手网 Assrt Token）",
                        color = Color.White.copy(alpha = 0.65f),
                        style = MaterialTheme.typography.bodySmall
                    )
                } else {
                    LazyColumn(
                        verticalArrangement = Arrangement.spacedBy(6.dp),
                        modifier = Modifier.heightIn(max = 280.dp)
                    ) {
                        items(candidates, key = { it.id }) { cand ->
                            Surface(
                                color = Color.White.copy(alpha = 0.06f),
                                shape = RoundedCornerShape(10.dp),
                                modifier = Modifier
                                    .fillMaxWidth()
                                    .clickable(enabled = downloadingId == null) {
                                        val rt = vm.runtime ?: return@clickable
                                        val srvId = (ticket.origin as? PlaybackOrigin.EmbyServer)?.stream?.serverId
                                        downloadingId = cand.id
                                        scope.launch {
                                            try {
                                                val sub = withContext(Dispatchers.IO) {
                                                    rt.downloadOnlineSubtitle(srvId, cand)
                                                }
                                                onMounted(sub)
                                            } catch (e: Exception) {
                                                vm.showToast("下载字幕失败：${e.message}", isError = true)
                                            } finally {
                                                downloadingId = null
                                            }
                                        }
                                    }
                            ) {
                                Column(modifier = Modifier.padding(10.dp)) {
                                    Text(cand.name, color = Color.White, fontWeight = FontWeight.SemiBold, maxLines = 1)
                                    Text(
                                        text = "${cand.source.uppercase()} · ${cand.language} · ${cand.format.uppercase()}",
                                        color = Color.White.copy(alpha = 0.6f),
                                        style = MaterialTheme.typography.labelSmall
                                    )
                                }
                            }
                        }
                    }
                }
            }
        },
        confirmButton = {
            TextButton(onClick = onDismiss) {
                Text("关闭")
            }
        }
    )
}

@Composable
fun AndroidSeriesSkipRuleDialog(
    seriesKey: String,
    vm: LuminaViewModel,
    onDismiss: () -> Unit
) {
    val existing = remember(seriesKey) { vm.runtime?.getSeriesSkipRule(seriesKey) }
    var introSec by remember { mutableIntStateOf(existing?.introSkipSec?.toInt() ?: 0) }
    var outroSec by remember { mutableIntStateOf(existing?.outroSkipSec?.toInt() ?: 0) }

    AlertDialog(
        onDismissRequest = onDismiss,
        containerColor = LuminaSurface,
        title = { Text("本剧自定义跳片头 / 片尾秒数", color = Color.White) },
        text = {
            Column(verticalArrangement = Arrangement.spacedBy(14.dp)) {
                Row(verticalAlignment = Alignment.CenterVertically) {
                    Text("片头跳过：$introSec 秒", color = Color.White, modifier = Modifier.weight(1f))
                    OutlinedButton(onClick = { introSec = (introSec - 5).coerceAtLeast(0) }) {
                        Text("-5s", color = Color.White)
                    }
                    Spacer(modifier = Modifier.size(6.dp))
                    OutlinedButton(onClick = { introSec = (introSec + 5).coerceAtMost(300) }) {
                        Text("+5s", color = Color.White)
                    }
                }
                Row(verticalAlignment = Alignment.CenterVertically) {
                    Text("片尾连播提前：$outroSec 秒", color = Color.White, modifier = Modifier.weight(1f))
                    OutlinedButton(onClick = { outroSec = (outroSec - 5).coerceAtLeast(0) }) {
                        Text("-5s", color = Color.White)
                    }
                    Spacer(modifier = Modifier.size(6.dp))
                    OutlinedButton(onClick = { outroSec = (outroSec + 5).coerceAtMost(300) }) {
                        Text("+5s", color = Color.White)
                    }
                }
            }
        },
        confirmButton = {
            Button(
                onClick = {
                    vm.runtime?.setSeriesSkipRule(seriesKey, introSec.toUInt(), outroSec.toUInt())
                    vm.showToast("已保存本剧自定义跳过规则")
                    onDismiss()
                },
                colors = ButtonDefaults.buttonColors(containerColor = LuminaAccent)
            ) {
                Text("保存")
            }
        },
        dismissButton = {
            TextButton(onClick = onDismiss) {
                Text("取消")
            }
        }
    )
}

private fun formatClockSec(sec: Double): String {
    val total = sec.coerceAtLeast(0.0).toInt()
    val h = total / 3600
    val m = (total % 3600) / 60
    val s = total % 60
    return if (h > 0) {
        "%d:%02d:%02d".format(h, m, s)
    } else {
        "%02d:%02d".format(m, s)
    }
}

@Composable
private fun DanmakuCanvasLayer(
    currentTimeSec: Double,
    comments: List<FfiDanmakuItem>
) {
    val fillPaint = remember {
        Paint(Paint.ANTI_ALIAS_FLAG).apply {
            textSize = 46f
            typeface = Typeface.create(Typeface.DEFAULT, Typeface.BOLD)
            style = Paint.Style.FILL
        }
    }
    val strokePaint = remember {
        Paint(Paint.ANTI_ALIAS_FLAG).apply {
            textSize = 46f
            typeface = Typeface.create(Typeface.DEFAULT, Typeface.BOLD)
            style = Paint.Style.STROKE
            strokeWidth = 4.5f
            color = android.graphics.Color.argb(220, 0, 0, 0)
        }
    }

    val windowSec = 8.5
    val laneCount = 11

    Canvas(modifier = Modifier.fillMaxSize()) {
        if (currentTimeSec < 0.0 || size.width < 80f || comments.isEmpty()) return@Canvas
        val minTime = currentTimeSec - windowSec

        var lo = 0
        var hi = comments.size
        while (lo < hi) {
            val mid = (lo + hi) ushr 1
            if (comments[mid].timeSec < minTime) {
                lo = mid + 1
            } else {
                hi = mid
            }
        }

        drawIntoCanvas { canvas ->
            val native = canvas.nativeCanvas
            val laneHeight = 58f
            val topInset = 110f

            for (idx in lo until comments.size) {
                val dm = comments[idx]
                if (dm.timeSec > currentTimeSec) break
                val elapsed = currentTimeSec - dm.timeSec
                if (elapsed < 0.0 || elapsed > windowSec) continue

                val textWidth = fillPaint.measureText(dm.text)
                val x: Float
                val y: Float
                when (dm.mode.toInt()) {
                    4 -> {
                        if (elapsed > 4.2) continue
                        x = (size.width - textWidth) / 2f
                        y = (size.height - 150f - (idx % 5) * laneHeight).coerceAtLeast(topInset)
                    }
                    5 -> {
                        if (elapsed > 4.2) continue
                        x = (size.width - textWidth) / 2f
                        y = topInset + (idx % 5) * laneHeight
                    }
                    else -> {
                        val progress = (elapsed / windowSec).toFloat()
                        val totalTravel = size.width + textWidth + 60f
                        x = size.width - progress * totalTravel
                        y = topInset + (idx % laneCount) * laneHeight
                    }
                }

                val rgb = dm.colorRgb.toInt() and 0xFFFFFF
                fillPaint.color = (0xFF shl 24) or rgb
                native.drawText(dm.text, x, y, strokePaint)
                native.drawText(dm.text, x, y, fillPaint)
            }
        }
    }
}
