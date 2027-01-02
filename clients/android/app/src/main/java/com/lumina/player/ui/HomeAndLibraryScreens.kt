package com.lumina.player.ui

import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.focusable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.LazyRow
import androidx.compose.foundation.lazy.grid.GridCells
import androidx.compose.foundation.lazy.grid.GridItemSpan
import androidx.compose.foundation.lazy.grid.LazyVerticalGrid
import androidx.compose.foundation.lazy.grid.items
import androidx.compose.foundation.lazy.grid.itemsIndexed
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.Button
import androidx.compose.material3.ButtonDefaults
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.FilterChip
import androidx.compose.material3.LinearProgressIndicator
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.focus.onFocusChanged
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.PasswordVisualTransformation
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import coil.compose.AsyncImage
import com.lumina.player.core.LuminaUiState
import com.lumina.player.core.LuminaViewModel
import uniffi.lumina_ffi.FfiMediaCard

@Composable
fun BadgeChip(text: String) {
    val badgeColor = when (text.uppercase()) {
        "DOVI", "HDR" -> Color(0xFFFBBF24)
        "4K" -> Color(0xFF60A5FA)
        "ATMOS", "TRUEHD" -> Color(0xFFA78BFA)
        else -> Color(0xFFE5E7EB)
    }
    Surface(
        color = badgeColor.copy(alpha = 0.22f),
        shape = RoundedCornerShape(6.dp),
        border = BorderStroke(1.dp, badgeColor.copy(alpha = 0.55f))
    ) {
        Text(
            text = text,
            color = badgeColor,
            style = MaterialTheme.typography.labelSmall,
            fontWeight = FontWeight.Bold,
            modifier = Modifier.padding(horizontal = 6.dp, vertical = 2.dp)
        )
    }
}

@Composable
fun MediaPosterCardView(
    card: FfiMediaCard,
    isTelevision: Boolean,
    onClick: () -> Unit
) {
    var isFocused by remember { mutableStateOf(false) }
    val cardWidth = if (isTelevision) 176.dp else 138.dp
    val cardHeight = if (isTelevision) 264.dp else 207.dp

    Column(
        modifier = Modifier
            .width(cardWidth)
            .onFocusChanged { isFocused = it.isFocused }
            .focusable()
            .clickable { onClick() }
    ) {
        Box(
            modifier = Modifier
                .size(cardWidth, cardHeight)
                .clip(RoundedCornerShape(14.dp))
                .background(LuminaSurface)
                .border(
                    width = if (isFocused) 3.dp else 1.dp,
                    color = if (isFocused) LuminaAccent else Color.White.copy(alpha = 0.12f),
                    shape = RoundedCornerShape(14.dp)
                )
        ) {
            AsyncImage(
                model = card.posterUrl,
                contentDescription = card.name,
                contentScale = ContentScale.Crop,
                modifier = Modifier.fillMaxSize()
            )

            if (card.badges.isNotEmpty()) {
                Row(
                    horizontalArrangement = Arrangement.spacedBy(4.dp),
                    modifier = Modifier
                        .align(Alignment.TopStart)
                        .padding(8.dp)
                ) {
                    card.badges.take(2).forEach { b -> BadgeChip(b) }
                }
            }

            if (card.progressPct > 1.0) {
                LinearProgressIndicator(
                    progress = { (card.progressPct / 100.0).toFloat().coerceIn(0f, 1f) },
                    color = LuminaAccent,
                    trackColor = Color.Black.copy(alpha = 0.6f),
                    modifier = Modifier
                        .fillMaxWidth()
                        .height(4.dp)
                        .align(Alignment.BottomCenter)
                )
            }
        }

        Spacer(modifier = Modifier.height(6.dp))
        Text(
            text = card.name,
            color = Color.White,
            style = MaterialTheme.typography.bodyMedium,
            fontWeight = FontWeight.SemiBold,
            maxLines = 1,
            overflow = TextOverflow.Ellipsis
        )
        Row(horizontalArrangement = Arrangement.spacedBy(6.dp)) {
            card.year?.let {
                Text(
                    text = it.toString(),
                    color = Color.White.copy(alpha = 0.6f),
                    style = MaterialTheme.typography.labelSmall
                )
            }
            card.rating?.takeIf { it > 0.0 }?.let {
                Text(
                    text = "★ %.1f".format(it),
                    color = Color(0xFFFBBF24),
                    style = MaterialTheme.typography.labelSmall
                )
            }
        }
    }
}

@Composable
fun MediaBackdropCardView(
    card: FfiMediaCard,
    isTelevision: Boolean,
    onClick: () -> Unit
) {
    var isFocused by remember { mutableStateOf(false) }
    val cardWidth = if (isTelevision) 300.dp else 244.dp
    val cardHeight = if (isTelevision) 169.dp else 137.dp

    Column(
        modifier = Modifier
            .width(cardWidth)
            .onFocusChanged { isFocused = it.isFocused }
            .focusable()
            .clickable { onClick() }
    ) {
        Box(
            modifier = Modifier
                .size(cardWidth, cardHeight)
                .clip(RoundedCornerShape(14.dp))
                .background(LuminaSurface)
                .border(
                    width = if (isFocused) 3.dp else 1.dp,
                    color = if (isFocused) LuminaAccent else Color.White.copy(alpha = 0.12f),
                    shape = RoundedCornerShape(14.dp)
                )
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
                            listOf(Color.Transparent, Color.Black.copy(alpha = 0.78f))
                        )
                    )
            )
            val s = card.seasonNumber
            val e = card.episodeNumber
            if (s != null && e != null) {
                Text(
                    text = "S%02dE%02d".format(s.toInt(), e.toInt()),
                    color = Color.White,
                    style = MaterialTheme.typography.labelSmall,
                    fontWeight = FontWeight.Bold,
                    modifier = Modifier
                        .align(Alignment.BottomStart)
                        .padding(10.dp)
                )
            }
            if (card.progressPct > 1.0) {
                LinearProgressIndicator(
                    progress = { (card.progressPct / 100.0).toFloat().coerceIn(0f, 1f) },
                    color = LuminaAccent,
                    trackColor = Color.White.copy(alpha = 0.25f),
                    modifier = Modifier
                        .fillMaxWidth()
                        .height(4.dp)
                        .align(Alignment.BottomCenter)
                )
            }
        }
        Spacer(modifier = Modifier.height(6.dp))
        Text(
            text = card.seriesName ?: card.name,
            color = Color.White,
            style = MaterialTheme.typography.bodyMedium,
            fontWeight = FontWeight.SemiBold,
            maxLines = 1,
            overflow = TextOverflow.Ellipsis
        )
        if (card.seriesName != null) {
            Text(
                text = card.name,
                color = Color.White.copy(alpha = 0.65f),
                style = MaterialTheme.typography.labelSmall,
                maxLines = 1,
                overflow = TextOverflow.Ellipsis
            )
        }
    }
}

@Composable
fun ServerLoginCard(vm: LuminaViewModel) {
    var name by remember { mutableStateOf("") }
    var url by remember { mutableStateOf("https://") }
    var username by remember { mutableStateOf("") }
    var password by remember { mutableStateOf("") }
    var preset by remember { mutableStateOf("infuse") }

    Surface(
        color = LuminaSurface,
        shape = RoundedCornerShape(20.dp),
        border = BorderStroke(1.dp, Color.White.copy(alpha = 0.1f)),
        modifier = Modifier.fillMaxWidth()
    ) {
        Column(
            verticalArrangement = Arrangement.spacedBy(12.dp),
            modifier = Modifier.padding(20.dp)
        ) {
            Text(
                text = "连接 Emby / Jellyfin 媒体服务器",
                style = MaterialTheme.typography.titleLarge,
                fontWeight = FontWeight.Bold,
                color = Color.White
            )
            Text(
                text = "支持 100% 免转码直连、302 网盘重定向流中继、MediaCodec 硬件 HDR10 / 杜比视界输出与 Android Keystore 凭证保护。",
                style = MaterialTheme.typography.bodySmall,
                color = Color.White.copy(alpha = 0.72f)
            )

            OutlinedTextField(
                value = name,
                onValueChange = { name = it },
                label = { Text("服务器备注（选填）") },
                singleLine = true,
                modifier = Modifier.fillMaxWidth()
            )
            OutlinedTextField(
                value = url,
                onValueChange = { url = it },
                label = { Text("服务器地址（如 https://emby.example.com:8920）") },
                singleLine = true,
                modifier = Modifier.fillMaxWidth()
            )
            OutlinedTextField(
                value = username,
                onValueChange = { username = it },
                label = { Text("用户名") },
                singleLine = true,
                modifier = Modifier.fillMaxWidth()
            )
            OutlinedTextField(
                value = password,
                onValueChange = { password = it },
                label = { Text("密码") },
                visualTransformation = PasswordVisualTransformation(),
                singleLine = true,
                modifier = Modifier.fillMaxWidth()
            )

            Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                listOf("infuse" to "Infuse 白名单兼容", "lumina" to "Lumina 原生", "hills" to "Hills").forEach { (key, label) ->
                    FilterChip(
                        selected = preset == key,
                        onClick = { preset = key },
                        label = { Text(label) }
                    )
                }
            }

            Button(
                onClick = { vm.loginServer(name, url, username, password, preset) },
                enabled = url.trim().length >= 8 && username.isNotBlank(),
                colors = ButtonDefaults.buttonColors(containerColor = LuminaAccent),
                modifier = Modifier.fillMaxWidth()
            ) {
                Text("连接并进入海报墙", fontWeight = FontWeight.Bold)
            }
        }
    }
}

@Composable
fun HomeScreen(
    state: LuminaUiState,
    vm: LuminaViewModel,
    isTelevision: Boolean
) {
    LazyColumn(
        contentPadding = PaddingValues(20.dp),
        verticalArrangement = Arrangement.spacedBy(24.dp),
        modifier = Modifier.fillMaxSize()
    ) {
        if (state.servers.isEmpty()) {
            item { ServerLoginCard(vm = vm) }
            return@LazyColumn
        }

        val dash = state.dashboard
        if (dash == null && state.isLoadingDashboard) {
            item {
                Box(
                    contentAlignment = Alignment.Center,
                    modifier = Modifier
                        .fillMaxWidth()
                        .height(280.dp)
                ) {
                    CircularProgressIndicator(color = LuminaAccent)
                }
            }
            return@LazyColumn
        }

        dash?.heroItems?.firstOrNull()?.let { hero ->
            item {
                Box(
                    modifier = Modifier
                        .fillMaxWidth()
                        .height(if (isTelevision) 340.dp else 240.dp)
                        .clip(RoundedCornerShape(22.dp))
                        .background(LuminaSurface)
                ) {
                    AsyncImage(
                        model = hero.backdropUrl ?: hero.posterUrl,
                        contentDescription = hero.name,
                        contentScale = ContentScale.Crop,
                        modifier = Modifier.fillMaxSize()
                    )
                    Box(
                        modifier = Modifier
                            .fillMaxSize()
                            .background(
                                Brush.verticalGradient(
                                    listOf(
                                        Color.Transparent,
                                        Color.Black.copy(alpha = 0.55f),
                                        Color.Black.copy(alpha = 0.9f)
                                    )
                                )
                            )
                    )
                    Column(
                        verticalArrangement = Arrangement.spacedBy(8.dp),
                        modifier = Modifier
                            .align(Alignment.BottomStart)
                            .padding(20.dp)
                    ) {
                        Row(horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                            hero.badges.forEach { b -> BadgeChip(b) }
                        }
                        Text(
                            text = hero.name,
                            style = MaterialTheme.typography.headlineMedium,
                            fontWeight = FontWeight.Bold,
                            color = Color.White,
                            maxLines = 1
                        )
                        hero.overview?.takeIf { it.isNotBlank() }?.let {
                            Text(
                                text = it,
                                style = MaterialTheme.typography.bodySmall,
                                color = Color.White.copy(alpha = 0.78f),
                                maxLines = 2,
                                overflow = TextOverflow.Ellipsis
                            )
                        }
                        Row(horizontalArrangement = Arrangement.spacedBy(12.dp)) {
                            if (hero.itemType != "Series") {
                                Button(
                                    onClick = { vm.launchEmbyPlayback(hero.serverId, hero.id) },
                                    colors = ButtonDefaults.buttonColors(containerColor = LuminaAccent)
                                ) {
                                    Text(if (hero.positionSec > 15.0) "继续播放" else "立即直连播放")
                                }
                            }
                            OutlinedButton(
                                onClick = { vm.openMediaDetail(hero.serverId, hero.id, hero) }
                            ) {
                                Text("详情与片源", color = Color.White)
                            }
                        }
                    }
                }
            }
        }

        dash?.sections?.forEach { section ->
            item(key = section.id) {
                Column(verticalArrangement = Arrangement.spacedBy(12.dp)) {
                    Text(
                        text = section.title,
                        style = MaterialTheme.typography.titleMedium,
                        fontWeight = FontWeight.Bold,
                        color = Color.White
                    )
                    LazyRow(horizontalArrangement = Arrangement.spacedBy(14.dp)) {
                        items(section.items, key = { it.id }) { card ->
                            if (section.cardShape == "backdrop") {
                                MediaBackdropCardView(
                                    card = card,
                                    isTelevision = isTelevision,
                                    onClick = { vm.openMediaDetail(card.serverId, card.id, card) }
                                )
                            } else {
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
        }
    }
}

private val AndroidAzLetters = listOf(
    "#", "A", "B", "C", "D", "E", "F", "G", "H", "I", "J", "K", "L", "M",
    "N", "O", "P", "Q", "R", "S", "T", "U", "V", "W", "X", "Y", "Z"
)

@Composable
fun LibraryScreen(
    state: LuminaUiState,
    vm: LuminaViewModel,
    isTelevision: Boolean
) {
    val hasExtraFilters = state.unplayedOnly ||
        state.filterGenre != null ||
        state.filterYears != null ||
        state.filterResolution != null ||
        state.filterVideoRange != null ||
        state.filterNameStartsWith != null

    Column(
        modifier = Modifier
            .fillMaxSize()
            .padding(horizontal = 20.dp, vertical = 14.dp)
    ) {
        val libs = state.dashboard?.libraries.orEmpty()
        if (libs.isNotEmpty()) {
            LazyRow(
                horizontalArrangement = Arrangement.spacedBy(8.dp),
                modifier = Modifier.padding(bottom = 8.dp)
            ) {
                items(libs, key = { it.id }) { lib ->
                    FilterChip(
                        selected = state.selectedLibraryId == lib.id,
                        onClick = { vm.loadLibraryItems(lib.id) },
                        label = { Text(lib.name) }
                    )
                }
                item {
                    FilterChip(
                        selected = state.favoritesOnly,
                        onClick = { vm.updateLibraryFilter(favoritesOnly = !state.favoritesOnly) },
                        label = { Text("★ 收藏") }
                    )
                }
                item {
                    FilterChip(
                        selected = state.unplayedOnly,
                        onClick = { vm.updateLibraryFilter(unplayedOnly = !state.unplayedOnly) },
                        label = { Text("仅未看") }
                    )
                }
            }
        }

        // Multi-Dimensional Resolution / Dynamic Range / Year / Genre Strip
        LazyRow(
            horizontalArrangement = Arrangement.spacedBy(8.dp),
            modifier = Modifier.padding(bottom = 8.dp)
        ) {
            items(listOf("4k" to "4K UHD", "1080p" to "1080P")) { (code, label) ->
                val active = state.filterResolution == code
                FilterChip(
                    selected = active,
                    onClick = { vm.updateLibraryFilter(resolution = if (active) null else code) },
                    label = { Text(label) }
                )
            }
            items(listOf("dovi" to "Dolby Vision", "hdr" to "HDR")) { (code, label) ->
                val active = state.filterVideoRange == code
                FilterChip(
                    selected = active,
                    onClick = { vm.updateLibraryFilter(videoRange = if (active) null else code) },
                    label = { Text(label) }
                )
            }
            items(listOf("2026" to "2026", "2025" to "2025", "2024" to "2024", "2020,2021,2022,2023" to "2020-23")) { (yrs, label) ->
                val active = state.filterYears == yrs
                FilterChip(
                    selected = active,
                    onClick = { vm.updateLibraryFilter(years = if (active) null else yrs) },
                    label = { Text(label) }
                )
            }
            items(state.libraryGenres.take(14)) { genre ->
                val active = state.filterGenre == genre
                FilterChip(
                    selected = active,
                    onClick = { vm.updateLibraryFilter(genre = if (active) null else genre) },
                    label = { Text(genre) }
                )
            }
            if (hasExtraFilters) {
                item {
                    OutlinedButton(onClick = { vm.resetLibraryFilters() }) {
                        Text("重置筛选", color = Color.White)
                    }
                }
            }
        }

        // # / A-Z Quick Jump Strip
        LazyRow(
            horizontalArrangement = Arrangement.spacedBy(6.dp),
            modifier = Modifier.padding(bottom = 12.dp)
        ) {
            items(AndroidAzLetters) { ch ->
                val active = state.filterNameStartsWith == ch
                FilterChip(
                    selected = active,
                    onClick = { vm.updateLibraryFilter(nameStartsWith = if (active) null else ch) },
                    label = { Text(ch) }
                )
            }
        }

        if (state.isLoadingLibrary) {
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
                itemsIndexed(state.libraryItems, key = { _, it -> it.id }) { index, item ->
                    if (index >= state.libraryItems.size - 8 &&
                        state.libraryHasMore &&
                        !state.isLoadingMoreLibrary
                    ) {
                        LaunchedEffect(state.libraryItems.size, state.libraryNextStartIndex) {
                            vm.loadMoreLibraryItems()
                        }
                    }
                    MediaPosterCardView(
                        card = item,
                        isTelevision = isTelevision,
                        onClick = { vm.openMediaDetail(item.serverId, item.id, item) }
                    )
                }

                if (state.isLoadingMoreLibrary) {
                    item(span = { GridItemSpan(maxLineSpan) }) {
                        Box(
                            contentAlignment = Alignment.Center,
                            modifier = Modifier
                                .fillMaxWidth()
                                .padding(vertical = 14.dp)
                        ) {
                            CircularProgressIndicator(color = LuminaAccent, modifier = Modifier.size(28.dp))
                        }
                    }
                }
            }
        }
    }
}

@Composable
fun SearchScreen(
    state: LuminaUiState,
    vm: LuminaViewModel,
    isTelevision: Boolean
) {
    Column(
        verticalArrangement = Arrangement.spacedBy(14.dp),
        modifier = Modifier
            .fillMaxSize()
            .padding(20.dp)
    ) {
        Row(
            horizontalArrangement = Arrangement.spacedBy(10.dp),
            verticalAlignment = Alignment.CenterVertically
        ) {
            OutlinedTextField(
                value = state.searchKeyword,
                onValueChange = { vm.updateSearchKeyword(it) },
                label = { Text("跨所有 Emby / Jellyfin 服务器与 WebDAV 聚合检索…") },
                singleLine = true,
                modifier = Modifier.weight(1f)
            )
            Button(
                onClick = { vm.performGlobalSearch() },
                colors = ButtonDefaults.buttonColors(containerColor = LuminaAccent)
            ) {
                Text("搜索")
            }
        }

        if (state.isSearching) {
            Box(contentAlignment = Alignment.Center, modifier = Modifier.fillMaxSize()) {
                CircularProgressIndicator(color = LuminaAccent)
            }
        } else {
            val res = state.searchResults
            if (res != null) {
                if (res.serverItems.isEmpty() && res.externalGroups.isEmpty()) {
                    Box(
                        contentAlignment = Alignment.Center,
                        modifier = Modifier
                            .fillMaxWidth()
                            .height(200.dp)
                    ) {
                        Text(
                            text = "未找到匹配的影视内容",
                            color = Color.White.copy(alpha = 0.6f)
                        )
                    }
                } else {
                    LazyVerticalGrid(
                        columns = GridCells.Adaptive(if (isTelevision) 176.dp else 138.dp),
                        horizontalArrangement = Arrangement.spacedBy(14.dp),
                        verticalArrangement = Arrangement.spacedBy(18.dp),
                        modifier = Modifier.fillMaxSize()
                    ) {
                        if (res.serverItems.isNotEmpty()) {
                            item(span = { GridItemSpan(maxLineSpan) }) {
                                Text(
                                    text = "媒体服务器结果 (${res.serverItems.size})",
                                    style = MaterialTheme.typography.titleMedium,
                                    fontWeight = FontWeight.Bold,
                                    color = Color.White
                                )
                            }
                            items(res.serverItems, key = { "srv_${it.serverId}_${it.id}" }) { card ->
                                MediaPosterCardView(
                                    card = card,
                                    isTelevision = isTelevision,
                                    onClick = { vm.openMediaDetail(card.serverId, card.id, card) }
                                )
                            }
                        }

                        if (res.externalGroups.isNotEmpty()) {
                            item(span = { GridItemSpan(maxLineSpan) }) {
                                Text(
                                    text = "WebDAV 外部挂载源结果 (${res.externalGroups.size})",
                                    style = MaterialTheme.typography.titleMedium,
                                    fontWeight = FontWeight.Bold,
                                    color = Color.White,
                                    modifier = Modifier.padding(top = 8.dp)
                                )
                            }
                            items(
                                res.externalGroups,
                                key = { "ext_${it.id}" },
                                span = { GridItemSpan(maxLineSpan) }
                            ) { group ->
                                Surface(
                                    color = LuminaSurface,
                                    shape = RoundedCornerShape(14.dp),
                                    border = BorderStroke(1.dp, Color.White.copy(alpha = 0.1f)),
                                    modifier = Modifier
                                        .fillMaxWidth()
                                        .focusable()
                                        .clickable {
                                            vm.launchExternalPlayback(group, group.episodes.firstOrNull())
                                        }
                                ) {
                                    Row(
                                        verticalAlignment = Alignment.CenterVertically,
                                        horizontalArrangement = Arrangement.spacedBy(14.dp),
                                        modifier = Modifier.padding(12.dp)
                                    ) {
                                        AsyncImage(
                                            model = group.posterUrl,
                                            contentDescription = group.title,
                                            contentScale = ContentScale.Crop,
                                            modifier = Modifier
                                                .size(64.dp, 96.dp)
                                                .clip(RoundedCornerShape(10.dp))
                                                .background(Color.Black.copy(alpha = 0.3f))
                                        )
                                        Column(
                                            verticalArrangement = Arrangement.spacedBy(4.dp),
                                            modifier = Modifier.weight(1f)
                                        ) {
                                            Text(
                                                text = group.title,
                                                style = MaterialTheme.typography.titleMedium,
                                                fontWeight = FontWeight.Bold,
                                                color = Color.White,
                                                maxLines = 1,
                                                overflow = TextOverflow.Ellipsis
                                            )
                                            Text(
                                                text = "${group.sourceName} · 共 ${group.episodes.size} 个视频条目",
                                                style = MaterialTheme.typography.bodySmall,
                                                color = Color.White.copy(alpha = 0.65f)
                                            )
                                        }
                                        Button(
                                            onClick = {
                                                vm.launchExternalPlayback(group, group.episodes.firstOrNull())
                                            },
                                            colors = ButtonDefaults.buttonColors(containerColor = LuminaAccent)
                                        ) {
                                            Text("播放")
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}
