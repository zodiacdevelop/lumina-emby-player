package com.lumina.player.ui

import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.LazyRow
import androidx.compose.foundation.lazy.grid.GridCells
import androidx.compose.foundation.lazy.grid.LazyVerticalGrid
import androidx.compose.foundation.lazy.grid.items
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.material3.Button
import androidx.compose.material3.ButtonDefaults
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.FilterChip
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import coil.compose.AsyncImage
import com.lumina.player.core.LuminaViewModel
import com.lumina.player.core.SelectedDetailRoute
import com.lumina.player.core.SelectedPersonRoute
import com.lumina.player.player.AndroidSeriesSkipRuleDialog
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import uniffi.lumina_ffi.FfiMediaCard
import uniffi.lumina_ffi.FfiMediaDetail
import uniffi.lumina_ffi.FfiSeasonsAndEpisodes

@Composable
fun MediaDetailScreen(
    route: SelectedDetailRoute,
    vm: LuminaViewModel,
    isTelevision: Boolean,
    onBack: () -> Unit
) {
    val scope = rememberCoroutineScope()
    var detail by remember { mutableStateOf<FfiMediaDetail?>(null) }
    var seasonsBundle by remember { mutableStateOf<FfiSeasonsAndEpisodes?>(null) }
    var collectionItems by remember { mutableStateOf<List<FfiMediaCard>>(emptyList()) }
    var selectedVersionId by remember { mutableStateOf<String?>(null) }
    var isFavorite by remember { mutableStateOf(false) }
    var isPlayed by remember { mutableStateOf(false) }
    var isLoading by remember { mutableStateOf(true) }
    var showSkipRuleDialog by remember { mutableStateOf(false) }

    LaunchedEffect(route.itemId) {
        val rt = vm.runtime ?: return@LaunchedEffect
        isLoading = true
        try {
            val det = withContext(Dispatchers.IO) {
                rt.fetchMediaDetail(route.serverId, route.itemId)
            }
            detail = det
            isFavorite = det.card.isFavorite
            isPlayed = det.card.isPlayed
            selectedVersionId = det.versions.firstOrNull()?.id
            if (det.card.itemType == "Series") {
                seasonsBundle = withContext(Dispatchers.IO) {
                    rt.fetchSeasonsAndEpisodes(route.serverId, route.itemId, null)
                }
            } else if (det.card.itemType == "BoxSet") {
                collectionItems = try {
                    withContext(Dispatchers.IO) {
                        rt.fetchCollectionItems(route.serverId, route.itemId)
                    }
                } catch (_: Exception) {
                    emptyList()
                }
            }
        } catch (e: Exception) {
            vm.showToast(e.message ?: "加载详情失败", isError = true)
        } finally {
            isLoading = false
        }
    }

    val card = detail?.card ?: route.initialCard

    LazyColumn(
        contentPadding = PaddingValues(bottom = 40.dp),
        verticalArrangement = Arrangement.spacedBy(20.dp),
        modifier = Modifier
            .fillMaxSize()
            .background(LuminaCanvasBg)
    ) {
        if (card == null && isLoading) {
            item {
                Box(
                    contentAlignment = Alignment.Center,
                    modifier = Modifier
                        .fillMaxWidth()
                        .height(320.dp)
                ) {
                    CircularProgressIndicator(color = LuminaAccent)
                }
            }
            return@LazyColumn
        }

        if (card != null) {
            item {
                Box(
                    modifier = Modifier
                        .fillMaxWidth()
                        .height(if (isTelevision) 380.dp else 300.dp)
                ) {
                    AsyncImage(
                        model = card.backdropUrl ?: card.posterUrl,
                        contentDescription = card.name,
                        contentScale = ContentScale.Crop,
                        modifier = Modifier.fillMaxSize()
                    )
                    Box(
                        modifier = Modifier
                            .fillMaxSize()
                            .background(
                                Brush.verticalGradient(
                                    listOf(Color.Black.copy(alpha = 0.25f), LuminaCanvasBg)
                                )
                            )
                    )

                    OutlinedButton(
                        onClick = onBack,
                        modifier = Modifier
                            .align(Alignment.TopStart)
                            .padding(16.dp)
                    ) {
                        Text("← 返回", color = Color.White)
                    }

                    Column(
                        verticalArrangement = Arrangement.spacedBy(8.dp),
                        modifier = Modifier
                            .align(Alignment.BottomStart)
                            .padding(horizontal = 20.dp, vertical = 12.dp)
                    ) {
                        Row(horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                            card.badges.forEach { b -> BadgeChip(b) }
                            detail?.officialRating?.let { BadgeChip(it) }
                        }
                        Text(
                            text = card.name,
                            style = MaterialTheme.typography.headlineMedium,
                            fontWeight = FontWeight.Bold,
                            color = Color.White
                        )
                        Row(horizontalArrangement = Arrangement.spacedBy(12.dp)) {
                            card.year?.let { Text(it.toString(), color = Color.White.copy(alpha = 0.75f)) }
                            card.rating?.takeIf { it > 0.0 }?.let {
                                Text("★ %.1f".format(it), color = Color(0xFFFBBF24))
                            }
                            if (card.durationSec > 60.0) {
                                Text("${(card.durationSec / 60.0).toInt()} 分钟", color = Color.White.copy(alpha = 0.75f))
                            }
                        }
                    }
                }
            }

            item {
                LazyRow(
                    contentPadding = PaddingValues(horizontal = 20.dp),
                    horizontalArrangement = Arrangement.spacedBy(10.dp)
                ) {
                    if (card.itemType != "Series" && card.itemType != "BoxSet") {
                        item {
                            Button(
                                onClick = {
                                    vm.launchEmbyPlayback(
                                        serverId = route.serverId,
                                        itemId = route.itemId,
                                        mediaSourceId = selectedVersionId,
                                        resumePosition = true,
                                        seasonNumber = card.seasonNumber,
                                        episodeNumber = card.episodeNumber
                                    )
                                },
                                colors = ButtonDefaults.buttonColors(containerColor = LuminaAccent)
                            ) {
                                Text(
                                    text = if (card.positionSec > 15.0) "续播" else "免转码直连播放",
                                    fontWeight = FontWeight.Bold
                                )
                            }
                        }
                        if (card.positionSec > 15.0) {
                            item {
                                OutlinedButton(
                                    onClick = {
                                        vm.launchEmbyPlayback(
                                            serverId = route.serverId,
                                            itemId = route.itemId,
                                            mediaSourceId = selectedVersionId,
                                            resumePosition = false,
                                            seasonNumber = card.seasonNumber,
                                            episodeNumber = card.episodeNumber
                                        )
                                    }
                                ) {
                                    Text("从头播放", color = Color.White)
                                }
                            }
                        }
                        item {
                            OutlinedButton(
                                onClick = {
                                    vm.enqueueOfflineDownload(route.serverId, route.itemId, selectedVersionId)
                                }
                            ) {
                                Text("离线缓存", color = Color.White)
                            }
                        }
                    } else if (card.itemType == "Series") {
                        val targetEp = seasonsBundle?.episodes?.let { eps ->
                            eps.firstOrNull { it.positionSec > 15.0 }
                                ?: eps.firstOrNull { !it.isPlayed }
                                ?: eps.firstOrNull()
                        }
                        targetEp?.let { ep ->
                            item {
                                val epNum = ep.episodeNumber ?: 1u
                                val ctaLabel = if (ep.positionSec > 15.0) {
                                    "续播第 $epNum 集"
                                } else {
                                    "播放第 $epNum 集"
                                }
                                Button(
                                    onClick = {
                                        vm.launchEmbyPlayback(
                                            serverId = route.serverId,
                                            itemId = ep.id,
                                            resumePosition = true,
                                            seasonNumber = ep.seasonNumber,
                                            episodeNumber = ep.episodeNumber,
                                            preloadedEpisodes = seasonsBundle?.episodes.orEmpty()
                                        )
                                    },
                                    colors = ButtonDefaults.buttonColors(containerColor = LuminaAccent)
                                ) {
                                    Text(ctaLabel, fontWeight = FontWeight.Bold)
                                }
                            }
                        }
                        item {
                            OutlinedButton(onClick = { showSkipRuleDialog = true }) {
                                Text("片头片尾规则", color = Color.White)
                            }
                        }
                    }

                    item {
                        OutlinedButton(
                            onClick = {
                                val rt = vm.runtime ?: return@OutlinedButton
                                val next = !isFavorite
                                scope.launch {
                                    try {
                                        withContext(Dispatchers.IO) {
                                            rt.setItemFavorite(route.serverId, route.itemId, next)
                                        }
                                        isFavorite = next
                                    } catch (e: Exception) {
                                        vm.showToast(e.message ?: "收藏操作失败", isError = true)
                                    }
                                }
                            }
                        ) {
                            Text(if (isFavorite) "♥ 已收藏" else "♡ 收藏", color = Color.White)
                        }
                    }

                    if (card.itemType != "BoxSet") {
                        item {
                            OutlinedButton(
                                onClick = {
                                    val rt = vm.runtime ?: return@OutlinedButton
                                    val next = !isPlayed
                                    scope.launch {
                                        try {
                                            withContext(Dispatchers.IO) {
                                                rt.setItemPlayed(route.serverId, route.itemId, next)
                                            }
                                            isPlayed = next
                                        } catch (e: Exception) {
                                            vm.showToast(e.message ?: "状态更新失败", isError = true)
                                        }
                                    }
                                }
                            ) {
                                Text(if (isPlayed) "✓ 已看" else "标为已看", color = Color.White)
                            }
                        }
                    }
                }
            }

            val versions = detail?.versions.orEmpty()
            if (versions.size > 1) {
                item {
                    Column(
                        verticalArrangement = Arrangement.spacedBy(8.dp),
                        modifier = Modifier.padding(horizontal = 20.dp)
                    ) {
                        Text("多版本片源切换", style = MaterialTheme.typography.titleSmall, color = Color.White)
                        LazyRow(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                            items(versions, key = { it.id }) { ver ->
                                FilterChip(
                                    selected = selectedVersionId == ver.id,
                                    onClick = { selectedVersionId = ver.id },
                                    label = { Text(ver.label) }
                                )
                            }
                        }
                    }
                }
            }

            card.overview?.takeIf { it.isNotBlank() }?.let { ov ->
                item {
                    Text(
                        text = ov,
                        style = MaterialTheme.typography.bodyMedium,
                        color = Color.White.copy(alpha = 0.85f),
                        modifier = Modifier.padding(horizontal = 20.dp)
                    )
                }
            }

            if (collectionItems.isNotEmpty()) {
                item {
                    Column(verticalArrangement = Arrangement.spacedBy(12.dp)) {
                        Text(
                            text = "合集包含影片 (${collectionItems.size})",
                            style = MaterialTheme.typography.titleMedium,
                            fontWeight = FontWeight.Bold,
                            color = Color.White,
                            modifier = Modifier.padding(horizontal = 20.dp)
                        )
                        LazyRow(
                            contentPadding = PaddingValues(horizontal = 20.dp),
                            horizontalArrangement = Arrangement.spacedBy(14.dp)
                        ) {
                            items(collectionItems, key = { it.id }) { colCard ->
                                MediaPosterCardView(
                                    card = colCard,
                                    isTelevision = isTelevision,
                                    onClick = { vm.openMediaDetail(colCard.serverId, colCard.id, colCard) }
                                )
                            }
                        }
                    }
                }
            }

            seasonsBundle?.let { bundle ->
                if (bundle.episodes.isNotEmpty()) {
                    item {
                        Column(verticalArrangement = Arrangement.spacedBy(12.dp)) {
                            if (bundle.seasons.size > 1) {
                                LazyRow(
                                    contentPadding = PaddingValues(horizontal = 20.dp),
                                    horizontalArrangement = Arrangement.spacedBy(8.dp)
                                ) {
                                    items(bundle.seasons, key = { it.id }) { season ->
                                        FilterChip(
                                            selected = bundle.selectedSeasonId == season.id,
                                            onClick = {
                                                val rt = vm.runtime ?: return@FilterChip
                                                scope.launch {
                                                    try {
                                                        seasonsBundle = withContext(Dispatchers.IO) {
                                                            rt.fetchSeasonsAndEpisodes(
                                                                route.serverId,
                                                                route.itemId,
                                                                season.id
                                                            )
                                                        }
                                                    } catch (_: Exception) {
                                                    }
                                                }
                                            },
                                            label = { Text(season.name) }
                                        )
                                    }
                                }
                            }

                            Text(
                                text = "分集列表 (${bundle.episodes.size})",
                                style = MaterialTheme.typography.titleMedium,
                                fontWeight = FontWeight.Bold,
                                color = Color.White,
                                modifier = Modifier.padding(horizontal = 20.dp)
                            )

                            LazyRow(
                                contentPadding = PaddingValues(horizontal = 20.dp),
                                horizontalArrangement = Arrangement.spacedBy(14.dp)
                            ) {
                                items(bundle.episodes, key = { it.id }) { ep ->
                                    MediaBackdropCardView(
                                        card = ep,
                                        isTelevision = isTelevision,
                                        onClick = {
                                            vm.launchEmbyPlayback(
                                                serverId = route.serverId,
                                                itemId = ep.id,
                                                resumePosition = true,
                                                seasonNumber = ep.seasonNumber,
                                                episodeNumber = ep.episodeNumber,
                                                preloadedEpisodes = bundle.episodes
                                            )
                                        }
                                    )
                                }
                            }
                        }
                    }
                }
            }

            val cast = detail?.cast.orEmpty()
            if (cast.isNotEmpty()) {
                item {
                    Column(verticalArrangement = Arrangement.spacedBy(10.dp)) {
                        Text(
                            text = "演职员（点击查看作品集）",
                            style = MaterialTheme.typography.titleMedium,
                            fontWeight = FontWeight.Bold,
                            color = Color.White,
                            modifier = Modifier.padding(horizontal = 20.dp)
                        )
                        LazyRow(
                            contentPadding = PaddingValues(horizontal = 20.dp),
                            horizontalArrangement = Arrangement.spacedBy(14.dp)
                        ) {
                            items(cast) { p ->
                                val pid = p.id
                                Column(
                                    horizontalAlignment = Alignment.CenterHorizontally,
                                    modifier = Modifier
                                        .width(84.dp)
                                        .let { mod ->
                                            if (!pid.isNullOrBlank()) {
                                                mod.clickable {
                                                    vm.openPersonCredits(
                                                        serverId = route.serverId,
                                                        personId = pid,
                                                        personName = p.name,
                                                        photoUrl = p.photoUrl
                                                    )
                                                }
                                            } else {
                                                mod
                                            }
                                        }
                                ) {
                                    AsyncImage(
                                        model = p.photoUrl,
                                        contentDescription = p.name,
                                        contentScale = ContentScale.Crop,
                                        modifier = Modifier
                                            .size(68.dp)
                                            .clip(CircleShape)
                                            .background(LuminaSurface)
                                    )
                                    Text(
                                        text = p.name,
                                        color = Color.White,
                                        style = MaterialTheme.typography.labelMedium,
                                        maxLines = 1,
                                        overflow = TextOverflow.Ellipsis
                                    )
                                    p.role?.takeIf { it.isNotBlank() }?.let { r ->
                                        Text(
                                            text = r,
                                            color = Color.White.copy(alpha = 0.6f),
                                            style = MaterialTheme.typography.labelSmall,
                                            maxLines = 1,
                                            overflow = TextOverflow.Ellipsis
                                        )
                                    }
                                }
                            }
                        }
                    }
                }
            }

            val similar = detail?.similar.orEmpty()
            if (similar.isNotEmpty()) {
                item {
                    Column(verticalArrangement = Arrangement.spacedBy(10.dp)) {
                        Text(
                            text = "相似推荐",
                            style = MaterialTheme.typography.titleMedium,
                            fontWeight = FontWeight.Bold,
                            color = Color.White,
                            modifier = Modifier.padding(horizontal = 20.dp)
                        )
                        LazyRow(
                            contentPadding = PaddingValues(horizontal = 20.dp),
                            horizontalArrangement = Arrangement.spacedBy(14.dp)
                        ) {
                            items(similar, key = { it.id }) { sim ->
                                MediaPosterCardView(
                                    card = sim,
                                    isTelevision = isTelevision,
                                    onClick = { vm.openMediaDetail(sim.serverId, sim.id, sim) }
                                )
                            }
                        }
                    }
                }
            }
        }
    }

    if (showSkipRuleDialog) {
        AndroidSeriesSkipRuleDialog(
            seriesKey = route.itemId,
            vm = vm,
            onDismiss = { showSkipRuleDialog = false }
        )
    }
}

@Composable
fun PersonCreditsScreen(
    route: SelectedPersonRoute,
    vm: LuminaViewModel,
    isTelevision: Boolean,
    onBack: () -> Unit
) {
    var items by remember { mutableStateOf<List<FfiMediaCard>>(emptyList()) }
    var isLoading by remember { mutableStateOf(true) }

    LaunchedEffect(route.personId) {
        val rt = vm.runtime ?: return@LaunchedEffect
        isLoading = true
        items = try {
            withContext(Dispatchers.IO) {
                rt.fetchPersonCredits(route.serverId, route.personId)
            }
        } catch (_: Exception) {
            emptyList()
        } finally {
            isLoading = false
        }
    }

    Column(
        verticalArrangement = Arrangement.spacedBy(14.dp),
        modifier = Modifier
            .fillMaxSize()
            .background(LuminaCanvasBg)
            .padding(20.dp)
    ) {
        Row(
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(14.dp)
        ) {
            OutlinedButton(onClick = onBack) {
                Text("← 返回", color = Color.White)
            }
            AsyncImage(
                model = route.photoUrl,
                contentDescription = route.personName,
                contentScale = ContentScale.Crop,
                modifier = Modifier
                    .size(56.dp)
                    .clip(CircleShape)
                    .background(LuminaSurface)
            )
            Column {
                Text(
                    text = route.personName,
                    style = MaterialTheme.typography.titleLarge,
                    fontWeight = FontWeight.Bold,
                    color = Color.White
                )
                Text(
                    text = "参演 / 执导作品 (${items.size})",
                    style = MaterialTheme.typography.bodySmall,
                    color = Color.White.copy(alpha = 0.68f)
                )
            }
        }

        if (isLoading) {
            Box(contentAlignment = Alignment.Center, modifier = Modifier.fillMaxSize()) {
                CircularProgressIndicator(color = LuminaAccent)
            }
        } else {
            LazyVerticalGrid(
                columns = GridCells.Adaptive(if (isTelevision) 176.dp else 138.dp),
                horizontalArrangement = Arrangement.spacedBy(14.dp),
                verticalArrangement = Arrangement.spacedBy(18.dp),
                modifier = Modifier.fillMaxSize()
            ) {
                items(items, key = { it.id }) { card ->
                    MediaPosterCardView(
                        card = card,
                        isTelevision = isTelevision,
                        onClick = { vm.openMediaDetail(card.serverId, card.id, card) }
                    )
                }
            }
        }
    }
}
