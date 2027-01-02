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
import androidx.compose.runtime.mutableLongStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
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
import androidx.media3.common.util.UnstableApi
import androidx.media3.exoplayer.ExoPlayer
import androidx.media3.ui.PlayerView
import com.lumina.player.core.AndroidPlaybackTicket
import com.lumina.player.core.LuminaViewModel
import com.lumina.player.core.PlaybackOrigin
import com.lumina.player.ui.LuminaAccent
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.delay
import kotlinx.coroutines.isActive
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import uniffi.lumina_ffi.FfiDanmakuItem
import uniffi.lumina_ffi.FfiProgressReport

@OptIn(UnstableApi::class)
@Composable
fun ExoPlayerScreen(
    ticket: AndroidPlaybackTicket,
    vm: LuminaViewModel,
    isTelevision: Boolean,
    onClose: () -> Unit
) {
    val context = LocalContext.current
    val scope = rememberCoroutineScope()

    var danmakuEnabled by remember { mutableStateOf(true) }
    var danmakuComments by remember { mutableStateOf<List<FfiDanmakuItem>>(emptyList()) }
    var currentSec by remember { mutableDoubleStateOf(ticket.startPositionSec) }
    var frameClockMs by remember { mutableLongStateOf(0L) }

    val exoPlayer = remember(ticket.playbackUri) {
        ExoPlayer.Builder(context).build().apply {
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

    // Periodic 10-second Emby / Jellyfin / WebDAV progress heartbeat
    LaunchedEffect(exoPlayer) {
        while (isActive) {
            delay(2000L)
            val posSec = exoPlayer.currentPosition.coerceAtLeast(0L) / 1000.0
            currentSec = posSec
        }
    }

    LaunchedEffect(exoPlayer) {
        while (isActive) {
            delay(10_000L)
            val posSec = exoPlayer.currentPosition.coerceAtLeast(0L) / 1000.0
            val paused = !exoPlayer.isPlaying
            reportProgressAsync(vm, ticket, posSec, paused = paused, stopped = false)
        }
    }

    // Release ExoPlayer hardware decoder & report final Stopped position
    DisposableEffect(exoPlayer) {
        onDispose {
            val finalPosSec = (exoPlayer.currentPosition.coerceAtLeast(0L) / 1000.0)
                .coerceAtLeast(currentSec)
            exoPlayer.stop()
            exoPlayer.release()
            if (finalPosSec > 0.5) {
                scope.launch {
                    reportProgressSyncOrIo(vm, ticket, finalPosSec, paused = true, stopped = true)
                }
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
        if (w < 60f || currentTimeSec < 0.0) return@Canvas
        val topOffset = 128f
        val laneStep = 56f

        drawIntoCanvas { canvas ->
            val native = canvas.nativeCanvas
            comments.forEachIndexed { idx, dm ->
                val elapsed = currentTimeSec - dm.timeSec
                if (elapsed < 0.0 || elapsed > windowSec) return@forEachIndexed

                val rgb = dm.colorRgb.toInt() and 0x00FFFFFF
                fillPaint.color = (0xE8 shl 24) or rgb

                val textWidth = fillPaint.measureText(dm.text)
                val y = topOffset + (idx % lanes) * laneStep

                val x = if (dm.mode == 4u || dm.mode == 5u) {
                    if (elapsed > 4.2) return@forEachIndexed
                    (w - textWidth) / 2f
                } else {
                    val progress = (elapsed / windowSec).toFloat()
                    w - progress * (w + textWidth + 60f)
                }

                native.drawText(dm.text, x, y, strokePaint)
                native.drawText(dm.text, x, y, fillPaint)
            }
        }
    }
}

private suspend fun reportProgressAsync(
    vm: LuminaViewModel,
    ticket: AndroidPlaybackTicket,
    positionSec: Double,
    paused: Boolean,
    stopped: Boolean
) {
    reportProgressSyncOrIo(vm, ticket, positionSec, paused, stopped)
}

private suspend fun reportProgressSyncOrIo(
    vm: LuminaViewModel,
    ticket: AndroidPlaybackTicket,
    positionSec: Double,
    paused: Boolean,
    stopped: Boolean
) {
    val rt = vm.runtime ?: return
    when (val origin = ticket.origin) {
        is PlaybackOrigin.EmbyServer -> {
            val s = origin.stream
            try {
                withContext(Dispatchers.IO) {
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
                }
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
