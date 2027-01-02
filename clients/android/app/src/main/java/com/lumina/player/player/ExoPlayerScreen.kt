package com.lumina.player.player

import android.app.Activity
import android.graphics.Paint
import android.graphics.Typeface
import android.view.KeyEvent
import android.view.WindowManager
import androidx.annotation.OptIn
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.background
import androidx.compose.foundation.focusable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.Button
import androidx.compose.material3.ButtonDefaults
import androidx.compose.material3.FilledTonalButton
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableDoubleStateOf
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableLongStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.runtime.withFrameNanos
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.drawscope.drawIntoCanvas
import androidx.compose.ui.graphics.nativeCanvas
import androidx.compose.ui.input.key.onKeyEvent
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import androidx.compose.ui.viewinterop.AndroidView
import androidx.media3.common.MediaItem
import androidx.media3.common.MediaMetadata
import androidx.media3.common.PlaybackException
import androidx.media3.common.Player
import androidx.media3.common.util.UnstableApi
import androidx.media3.datasource.DefaultDataSource
import androidx.media3.datasource.DefaultHttpDataSource
import androidx.media3.exoplayer.ExoPlayer
import androidx.media3.exoplayer.source.DefaultMediaSourceFactory
import androidx.media3.ui.PlayerView
import com.lumina.player.core.AndroidPlaybackTicket
import com.lumina.player.core.LuminaViewModel
import com.lumina.player.core.PlaybackOrigin
import com.lumina.player.ui.LuminaAccent
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.delay
import kotlinx.coroutines.isActive
import kotlinx.coroutines.withContext
import uniffi.lumina_ffi.FfiDanmakuItem

@OptIn(UnstableApi::class)
@Composable
fun ExoPlayerScreen(
    ticket: AndroidPlaybackTicket,
    vm: LuminaViewModel,
    isTelevision: Boolean,
    onClose: () -> Unit
) {
    val context = LocalContext.current

    var danmakuEnabled by remember { mutableStateOf(true) }
    var danmakuComments by remember { mutableStateOf<List<FfiDanmakuItem>>(emptyList()) }
    var currentSec by remember { mutableDoubleStateOf(ticket.startPositionSec) }
    var frameClockMs by remember { mutableLongStateOf(0L) }

    val liveUrls = remember(ticket) {
        when (val orig = ticket.origin) {
            is PlaybackOrigin.LiveTv -> listOf(ticket.playbackUri) + orig.backupUrls
            else -> listOf(ticket.playbackUri)
        }
    }
    var activeLiveSourceIdx by remember(ticket) { mutableIntStateOf(0) }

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
            val metaBuilder = MediaMetadata.Builder()
                .setTitle(ticket.title)
            ticket.subtitle?.let { metaBuilder.setSubtitle(it) }

            val item = MediaItem.Builder()
                .setUri(ticket.playbackUri)
                .setMediaMetadata(metaBuilder.build())
                .build()

            setMediaItem(item)
            if (ticket.startPositionSec > 1.5) {
                seekTo((ticket.startPositionSec * 1000.0).toLong())
            }
            prepare()
            playWhenReady = true
        }
    }

    val switchLiveSource: (Int) -> Unit = { targetIdx ->
        if (targetIdx in liveUrls.indices) {
            activeLiveSourceIdx = targetIdx
            val metaBuilder = MediaMetadata.Builder().setTitle(ticket.title)
            ticket.subtitle?.let { metaBuilder.setSubtitle(it) }
            val nextItem = MediaItem.Builder()
                .setUri(liveUrls[targetIdx])
                .setMediaMetadata(metaBuilder.build())
                .build()
            exoPlayer.setMediaItem(nextItem)
            exoPlayer.prepare()
            exoPlayer.playWhenReady = true
        }
    }

    // Automatic multi-source IPTV live stream failover on network / stream errors
    DisposableEffect(exoPlayer, liveUrls) {
        val listener = object : Player.Listener {
            override fun onPlayerError(error: PlaybackException) {
                val nextIdx = activeLiveSourceIdx + 1
                if (liveUrls.size > 1 && nextIdx < liveUrls.size) {
                    switchLiveSource(nextIdx)
                    vm.showToast("当前直播源不可用，已自动切换至备用源 #${nextIdx + 1}")
                }
            }
        }
        exoPlayer.addListener(listener)
        onDispose {
            exoPlayer.removeListener(listener)
        }
    }

    // Keep screen awake during cinema / live playback on Phone, Tablet & Android TV
    DisposableEffect(context) {
        val window = (context as? Activity)?.window
        window?.addFlags(WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON)
        onDispose {
            window?.clearFlags(WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON)
        }
    }

    // Auto-match DandanPlay Danmaku via Rust core
    LaunchedEffect(ticket.danmakuQuery) {
        val query = ticket.danmakuQuery ?: return@LaunchedEffect
        val rt = vm.runtime ?: return@LaunchedEffect
        try {
            val res = withContext(Dispatchers.IO) { rt.autoMatchDanmaku(query) }
            if (res.matched) {
                danmakuComments = res.comments
            }
        } catch (_: Exception) {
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

    LaunchedEffect(exoPlayer) {
        while (isActive) {
            delay(2000L)
            val posSec = exoPlayer.currentPosition.coerceAtLeast(0L) / 1000.0
            currentSec = posSec
        }
    }

    // Periodic 10-second Emby / Jellyfin / WebDAV progress heartbeat
    LaunchedEffect(exoPlayer) {
        while (isActive) {
            delay(10_000L)
            val posSec = exoPlayer.currentPosition.coerceAtLeast(0L) / 1000.0
            val paused = !exoPlayer.isPlaying
            vm.reportPlaybackProgress(ticket, posSec, paused = paused, stopped = false)
        }
    }

    // Release ExoPlayer hardware decoder & dispatch NonCancellable final Stopped report via ViewModel
    DisposableEffect(exoPlayer) {
        onDispose {
            val finalPosSec = (exoPlayer.currentPosition.coerceAtLeast(0L) / 1000.0)
                .coerceAtLeast(currentSec)
            exoPlayer.stop()
            exoPlayer.release()
            if (finalPosSec > 0.5) {
                vm.reportPlaybackProgress(ticket, finalPosSec, paused = true, stopped = true)
            }
        }
    }

    val showSkipIntro = remember(currentSec, ticket.introStartSec, ticket.introEndSec) {
        val s = ticket.introStartSec
        val e = ticket.introEndSec
        s != null && e != null && e > s && currentSec >= s && currentSec < e - 1.0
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
                    useController = true
                    setShowSubtitleButton(true)
                }
            },
            update = { view ->
                if (view.player !== exoPlayer) {
                    view.player = exoPlayer
                }
            },
            modifier = Modifier.fillMaxSize()
        )

        if (danmakuEnabled && danmakuComments.isNotEmpty()) {
            DanmakuCanvasLayer(
                currentTimeSec = frameClockMs / 1000.0,
                comments = danmakuComments
            )
        }

        Row(
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(10.dp),
            modifier = Modifier
                .fillMaxWidth()
                .align(Alignment.TopCenter)
                .padding(horizontal = 20.dp, vertical = 18.dp)
        ) {
            FilledTonalButton(onClick = onClose) {
                Text("← 返回")
            }
            Spacer(modifier = Modifier.weight(1f))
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
                    Text(if (danmakuEnabled) "弹幕开 (${danmakuComments.size})" else "弹幕关")
                }
            }
        }

        if (showSkipIntro && ticket.introEndSec != null) {
            Button(
                onClick = { exoPlayer.seekTo((ticket.introEndSec * 1000.0).toLong()) },
                colors = ButtonDefaults.buttonColors(containerColor = LuminaAccent),
                shape = RoundedCornerShape(999.dp),
                modifier = Modifier
                    .align(Alignment.BottomEnd)
                    .padding(end = 28.dp, bottom = 92.dp)
            ) {
                Text("跳过片头 ⏭", fontWeight = FontWeight.Bold)
            }
        }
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
    val lanes = 11

    Canvas(modifier = Modifier.fillMaxSize()) {
        val w = size.width
        val h = size.height
        if (w < 60f || currentTimeSec < 0.0 || comments.isEmpty()) return@Canvas
        val topOffset = 128f
        val laneStep = 56f
        val minTime = currentTimeSec - windowSec

        // Binary search (`O(log N)`) over time-sorted comments for `[currentTimeSec - windowSec, currentTimeSec]`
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
            for (idx in lo until comments.size) {
                val dm = comments[idx]
                if (dm.timeSec > currentTimeSec) break
                val elapsed = currentTimeSec - dm.timeSec
                if (elapsed < 0.0 || elapsed > windowSec) continue

                val rgb = dm.colorRgb.toInt() and 0x00FFFFFF
                fillPaint.color = (0xE8 shl 24) or rgb

                val textWidth = fillPaint.measureText(dm.text)
                val x: Float
                val y: Float
                when (dm.mode) {
                    4u -> {
                        if (elapsed > 4.2) continue
                        x = (w - textWidth) / 2f
                        y = (h - 96f - (idx % 5) * laneStep).coerceAtLeast(topOffset)
                    }
                    5u -> {
                        if (elapsed > 4.2) continue
                        x = (w - textWidth) / 2f
                        y = topOffset + (idx % 5) * laneStep
                    }
                    else -> {
                        val progress = (elapsed / windowSec).toFloat()
                        x = w - progress * (w + textWidth + 60f)
                        y = topOffset + (idx % lanes) * laneStep
                    }
                }

                native.drawText(dm.text, x, y, strokePaint)
                native.drawText(dm.text, x, y, fillPaint)
            }
        }
    }
}
