package com.lumina.player.ui

import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.LazyRow
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Button
import androidx.compose.material3.ButtonDefaults
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.FilterChip
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Surface
import androidx.compose.material3.Switch
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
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
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.PasswordVisualTransformation
import androidx.compose.ui.unit.dp
import coil.compose.AsyncImage
import com.lumina.player.core.LuminaUiState
import com.lumina.player.core.LuminaViewModel
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import uniffi.lumina_ffi.FfiContentFilterUpdate
import uniffi.lumina_ffi.FfiExternalMediaGroup
import uniffi.lumina_ffi.FfiPlayerPreferencesUpdate
import uniffi.lumina_ffi.FfiSyncConfigInput
import uniffi.lumina_ffi.FfiTmdbCandidate

@Composable
fun ExternalSourcesScreen(
    state: LuminaUiState,
    vm: LuminaViewModel
) {
    var showForm by remember { mutableStateOf(false) }
    var kind by remember { mutableStateOf("openlist") }
    var name by remember { mutableStateOf("") }
    var endpoint by remember { mutableStateOf("http://") }
    var username by remember { mutableStateOf("") }
    var password by remember { mutableStateOf("") }
    var fixMatchTarget by remember { mutableStateOf<FfiExternalMediaGroup?>(null) }

    LazyColumn(
        contentPadding = PaddingValues(20.dp),
        verticalArrangement = Arrangement.spacedBy(16.dp),
        modifier = Modifier.fillMaxSize()
    ) {
        item {
            Row(horizontalArrangement = Arrangement.spacedBy(12.dp)) {
                Button(
                    onClick = { showForm = !showForm },
                    colors = ButtonDefaults.buttonColors(containerColor = LuminaAccent)
                ) {
                    Text(if (showForm) "收起表单" else "+ 挂载存储源 (OpenList / WebDAV / SMB)")
                }
                if (state.externalState.groups.isNotEmpty()) {
                    OutlinedButton(onClick = { vm.rescrapeTmdb() }) {
                        Text("TMDB 自动刮削海报", color = Color.White)
                    }
                }
            }
        }

        if (showForm) {
            item {
                Surface(
                    color = LuminaSurface,
                    shape = RoundedCornerShape(16.dp),
                    modifier = Modifier.fillMaxWidth()
                ) {
                    Column(
                        verticalArrangement = Arrangement.spacedBy(10.dp),
                        modifier = Modifier.padding(16.dp)
                    ) {
                        Text("挂载直连存储（OpenList v3 极速直链 / WebDAV / SMB 2&3 免挂载）", fontWeight = FontWeight.Bold)
                        Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                            listOf(
                                "openlist" to "OpenList / Alist",
                                "webdav" to "WebDAV",
                                "smb" to "SMB 2/3 NAS"
                            ).forEach { (k, label) ->
                                FilterChip(
                                    selected = kind == k,
                                    onClick = {
                                        kind = k
                                        endpoint = if (k == "smb") "smb://" else "http://"
                                    },
                                    label = { Text(label) }
                                )
                            }
                        }
                        OutlinedTextField(
                            value = name,
                            onValueChange = { name = it },
                            label = { Text("挂载源名称（选填）") },
                            singleLine = true,
                            modifier = Modifier.fillMaxWidth()
                        )
                        OutlinedTextField(
                            value = endpoint,
                            onValueChange = { endpoint = it },
                            label = {
                                Text(
                                    when (kind) {
                                        "openlist" -> "OpenList / Alist 地址（如 http://192.168.1.10:5244/Movies）"
                                        "smb" -> "SMB 共享路径（如 smb://192.168.1.10/Media/Movies）"
                                        else -> "WebDAV 目录地址"
                                    }
                                )
                            },
                            singleLine = true,
                            modifier = Modifier.fillMaxWidth()
                        )
                        OutlinedTextField(
                            value = username,
                            onValueChange = { username = it },
                            label = { Text(if (kind == "openlist") "用户名（填 Token 可留空）" else "用户名（选填 / guest）") },
                            singleLine = true,
                            modifier = Modifier.fillMaxWidth()
                        )
                        OutlinedTextField(
                            value = password,
                            onValueChange = { password = it },
                            label = { Text("密码或 API Token（Android Keystore 硬件加密保存）") },
                            visualTransformation = PasswordVisualTransformation(),
                            singleLine = true,
                            modifier = Modifier.fillMaxWidth()
                        )
                        Button(
                            onClick = {
                                vm.addExternalSource(name, kind, endpoint, username, password)
                                showForm = false
                            },
                            colors = ButtonDefaults.buttonColors(containerColor = LuminaAccent)
                        ) {
                            Text("保存并扫描影库")
                        }
                    }
                }
            }
        }

        items(state.externalState.groups, key = { it.id }) { group ->
            Surface(
                color = LuminaSurface,
                shape = RoundedCornerShape(16.dp),
                modifier = Modifier.fillMaxWidth()
            ) {
                Column(
                    verticalArrangement = Arrangement.spacedBy(10.dp),
                    modifier = Modifier.padding(14.dp)
                ) {
                    Row(
                        horizontalArrangement = Arrangement.spacedBy(14.dp),
                        verticalAlignment = Alignment.Top
                    ) {
                        AsyncImage(
                            model = group.posterUrl,
                            contentDescription = group.title,
                            contentScale = ContentScale.Crop,
                            modifier = Modifier
                                .size(78.dp, 117.dp)
                                .clip(RoundedCornerShape(10.dp))
                        )
                        Column(
                            verticalArrangement = Arrangement.spacedBy(6.dp),
                            modifier = Modifier.weight(1f)
                        ) {
                            Text(group.title, style = MaterialTheme.typography.titleMedium, fontWeight = FontWeight.Bold)
                            group.overview?.takeIf { it.isNotBlank() }?.let {
                                Text(it, style = MaterialTheme.typography.bodySmall, color = Color.White.copy(alpha = 0.7f), maxLines = 3)
                            }
                            Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                                Button(
                                    onClick = { vm.launchExternalPlayback(group, group.episodes.firstOrNull()) },
                                    colors = ButtonDefaults.buttonColors(containerColor = LuminaAccent)
                                ) {
                                    Text("免转码直连播放")
                                }
                                OutlinedButton(onClick = { fixMatchTarget = group }) {
                                    Text("修正匹配", color = Color.White)
                                }
                            }
                        }
                    }
                    if (group.episodes.size > 1) {
                        LazyRow(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                            items(group.episodes, key = { it.id }) { ep ->
                                OutlinedButton(onClick = { vm.launchExternalPlayback(group, ep) }) {
                                    Text(
                                        "S%02dE%02d".format(ep.seasonNumber.toInt(), ep.episodeNumber.toInt()),
                                        color = Color.White
                                    )
                                }
                            }
                        }
                    }
                }
            }
        }
    }

    fixMatchTarget?.let { target ->
        AndroidTmdbFixMatchDialog(
            group = target,
            vm = vm,
            onDismiss = { fixMatchTarget = null }
        )
    }
}

@Composable
private fun AndroidTmdbFixMatchDialog(
    group: FfiExternalMediaGroup,
    vm: LuminaViewModel,
    onDismiss: () -> Unit
) {
    val scope = rememberCoroutineScope()
    var query by remember(group.id) { mutableStateOf(group.title) }
    var yearStr by remember(group.id) { mutableStateOf(group.year?.toString() ?: "") }
    var candidates by remember { mutableStateOf<List<FfiTmdbCandidate>>(emptyList()) }
    var isSearching by remember { mutableStateOf(false) }

    val runSearch = {
        val rt = vm.runtime
        val kw = query.trim()
        if (rt != null && kw.isNotEmpty()) {
            isSearching = true
            scope.launch {
                try {
                    val yr = yearStr.trim().toUIntOrNull()
                    candidates = withContext(Dispatchers.IO) {
                        rt.searchTmdbCandidates(group.mediaType, kw, yr)
                    }
                } catch (e: Exception) {
                    vm.showToast(e.message ?: "搜索 TMDB 失败", isError = true)
                } finally {
                    isSearching = false
                }
            }
        }
    }

    LaunchedEffect(group.id) {
        runSearch()
    }

    AlertDialog(
        onDismissRequest = onDismiss,
        containerColor = LuminaSurface,
        title = { Text("手动修正 TMDB 匹配", color = Color.White) },
        text = {
            Column(verticalArrangement = Arrangement.spacedBy(10.dp)) {
                Row(
                    horizontalArrangement = Arrangement.spacedBy(8.dp),
                    verticalAlignment = Alignment.CenterVertically
                ) {
                    OutlinedTextField(
                        value = query,
                        onValueChange = { query = it },
                        label = { Text("片名") },
                        singleLine = true,
                        modifier = Modifier.weight(1f)
                    )
                    OutlinedTextField(
                        value = yearStr,
                        onValueChange = { yearStr = it },
                        label = { Text("年份") },
                        singleLine = true,
                        modifier = Modifier.size(width = 86.dp, height = 62.dp)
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
                    CircularProgressIndicator(color = LuminaAccent)
                } else {
                    LazyColumn(
                        verticalArrangement = Arrangement.spacedBy(6.dp),
                        modifier = Modifier.heightIn(max = 280.dp)
                    ) {
                        items(candidates, key = { it.tmdbId.toLong() }) { cand ->
                            Surface(
                                color = Color.White.copy(alpha = 0.06f),
                                shape = RoundedCornerShape(10.dp),
                                modifier = Modifier
                                    .fillMaxWidth()
                                    .clickable {
                                        vm.applyManualTmdbMatch(group.id, cand)
                                        onDismiss()
                                    }
                            ) {
                                Row(
                                    horizontalArrangement = Arrangement.spacedBy(10.dp),
                                    modifier = Modifier.padding(10.dp)
                                ) {
                                    AsyncImage(
                                        model = cand.posterUrl,
                                        contentDescription = cand.title,
                                        contentScale = ContentScale.Crop,
                                        modifier = Modifier
                                            .size(44.dp, 66.dp)
                                            .clip(RoundedCornerShape(6.dp))
                                    )
                                    Column {
                                        Text(
                                            text = buildString {
                                                append(cand.title)
                                                cand.year?.let { append(" ($it)") }
                                            },
                                            color = Color.White,
                                            fontWeight = FontWeight.Bold
                                        )
                                        cand.overview?.takeIf { it.isNotBlank() }?.let { ov ->
                                            Text(
                                                text = ov,
                                                color = Color.White.copy(alpha = 0.65f),
                                                style = MaterialTheme.typography.labelSmall,
                                                maxLines = 2
                                            )
                                        }
                                    }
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
fun LiveTvScreen(
    state: LuminaUiState,
    vm: LuminaViewModel
) {
    var selectedGroup by remember { mutableStateOf("全部") }
    var showImport by remember { mutableStateOf(false) }
    var subName by remember { mutableStateOf("IPTV 直播源") }
    var m3uUrl by remember { mutableStateOf("https://") }
    var epgUrl by remember { mutableStateOf("") }

    val filtered = remember(state.liveTvState, selectedGroup) {
        when (selectedGroup) {
            "收藏" -> state.liveTvState.channels.filter { it.isFavorite }
            "全部" -> state.liveTvState.channels
            else -> state.liveTvState.channels.filter { it.group == selectedGroup }
        }
    }

    LazyColumn(
        contentPadding = PaddingValues(20.dp),
        verticalArrangement = Arrangement.spacedBy(12.dp),
        modifier = Modifier.fillMaxSize()
    ) {
        item {
            Button(
                onClick = { showImport = !showImport },
                colors = ButtonDefaults.buttonColors(containerColor = LuminaAccent)
            ) {
                Text(if (showImport) "收起导入面板" else "+ 导入 M3U / M3U8 / TXT 直播源")
            }
        }

        if (showImport) {
            item {
                Surface(color = LuminaSurface, shape = RoundedCornerShape(16.dp)) {
                    Column(
                        verticalArrangement = Arrangement.spacedBy(10.dp),
                        modifier = Modifier.padding(16.dp)
                    ) {
                        OutlinedTextField(
                            value = subName,
                            onValueChange = { subName = it },
                            label = { Text("订阅名称") },
                            singleLine = true,
                            modifier = Modifier.fillMaxWidth()
                        )
                        OutlinedTextField(
                            value = m3uUrl,
                            onValueChange = { m3uUrl = it },
                            label = { Text("M3U / TXT 订阅地址") },
                            singleLine = true,
                            modifier = Modifier.fillMaxWidth()
                        )
                        OutlinedTextField(
                            value = epgUrl,
                            onValueChange = { epgUrl = it },
                            label = { Text("XMLTV EPG 节目单链接（选填）") },
                            singleLine = true,
                            modifier = Modifier.fillMaxWidth()
                        )
                        Button(
                            onClick = {
                                vm.addIptv(subName, m3uUrl, epgUrl)
                                showImport = false
                            },
                            colors = ButtonDefaults.buttonColors(containerColor = LuminaAccent)
                        ) {
                            Text("确认导入")
                        }
                    }
                }
            }
        }

        if (state.liveTvState.groups.isNotEmpty()) {
            item {
                LazyRow(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                    items(listOf("全部", "收藏") + state.liveTvState.groups) { grp ->
                        FilterChip(
                            selected = selectedGroup == grp,
                            onClick = { selectedGroup = grp },
                            label = { Text(grp) }
                        )
                    }
                }
            }
        }

        items(filtered, key = { it.id }) { ch ->
            Surface(
                color = LuminaSurface,
                shape = RoundedCornerShape(14.dp),
                modifier = Modifier
                    .fillMaxWidth()
                    .clickable { vm.launchLiveChannel(ch) }
            ) {
                Row(
                    verticalAlignment = Alignment.CenterVertically,
                    horizontalArrangement = Arrangement.spacedBy(14.dp),
                    modifier = Modifier.padding(12.dp)
                ) {
                    AsyncImage(
                        model = ch.logoUrl,
                        contentDescription = ch.name,
                        contentScale = ContentScale.Fit,
                        modifier = Modifier
                            .size(48.dp)
                            .clip(RoundedCornerShape(8.dp))
                    )
                    Column(modifier = Modifier.weight(1f)) {
                        Text(ch.name, fontWeight = FontWeight.Bold, color = Color.White)
                        Text(
                            text = ch.nowTitle?.let { "正在播出：$it" } ?: ch.group,
                            style = MaterialTheme.typography.bodySmall,
                            color = Color.White.copy(alpha = 0.68f)
                        )
                    }
                    TextButton(
                        onClick = {
                            vm.runtime?.toggleIptvFavorite(ch.id)
                            vm.refreshLocalSnapshots()
                        }
                    ) {
                        Text(if (ch.isFavorite) "★" else "☆", color = Color(0xFFFBBF24))
                    }
                }
            }
        }
    }
}

@Composable
fun SettingsSyncScreen(
    state: LuminaUiState,
    vm: LuminaViewModel
) {
    var showAddServer by remember { mutableStateOf(false) }
    var proxyMode by remember { mutableStateOf("system") }
    var customProxyUrl by remember { mutableStateOf("http://127.0.0.1:7897") }
    var tmdbKey by remember { mutableStateOf("") }

    var syncProvider by remember { mutableStateOf("webdav") }
    var syncEndpoint by remember { mutableStateOf("") }
    var syncUsername by remember { mutableStateOf("") }
    var syncGistId by remember { mutableStateOf("") }
    var syncToken by remember { mutableStateOf("") }
    var syncPassphrase by remember { mutableStateOf("") }
    var autoSyncOnStartup by remember { mutableStateOf(true) }
    var autoPushOnChange by remember { mutableStateOf(true) }

    var autoFrameRateMatch by remember(state.playerPrefs) { mutableStateOf(state.playerPrefs.autoFrameRateMatch) }
    var skipIntroMode by remember(state.playerPrefs) { mutableStateOf(state.playerPrefs.skipIntroMode) }
    var opensubtitlesKey by remember { mutableStateOf("") }
    var assrtToken by remember { mutableStateOf("") }
    var traktEnabled by remember(state.playerPrefs) { mutableStateOf(state.playerPrefs.traktEnabled) }
    var traktClientId by remember(state.playerPrefs) { mutableStateOf(state.playerPrefs.traktClientId ?: "") }
    var traktToken by remember { mutableStateOf("") }
    var bangumiEnabled by remember(state.playerPrefs) { mutableStateOf(state.playerPrefs.bangumiEnabled) }
    var bangumiToken by remember { mutableStateOf("") }

    LaunchedEffect(Unit) {
        vm.readSettingsJsonObject()?.let { obj ->
            proxyMode = obj.optString("proxyMode", "system")
            customProxyUrl = obj.optString("customProxyUrl", customProxyUrl)
            tmdbKey = obj.optString("tmdbApiKey", "")
            obj.optJSONObject("cloudSync")?.let { cs ->
                syncProvider = cs.optString("provider", "webdav")
                syncEndpoint = cs.optString("endpoint", "")
                syncUsername = cs.optString("username", "")
                syncGistId = cs.optString("gistId", "")
                syncToken = cs.optString("secretToken", "")
                syncPassphrase = cs.optString("passphrase", "")
                autoSyncOnStartup = cs.optBoolean("autoSyncOnStartup", true)
                autoPushOnChange = cs.optBoolean("autoPushOnChange", false)
            }
        }
    }

    LazyColumn(
        contentPadding = PaddingValues(20.dp),
        verticalArrangement = Arrangement.spacedBy(20.dp),
        modifier = Modifier.fillMaxSize()
    ) {
        item {
            Row(verticalAlignment = Alignment.CenterVertically) {
                Text(
                    "媒体服务器与多线路测速",
                    style = MaterialTheme.typography.titleLarge,
                    fontWeight = FontWeight.Bold,
                    modifier = Modifier.weight(1f)
                )
                OutlinedButton(onClick = { showAddServer = !showAddServer }) {
                    Text(if (showAddServer) "收起" else "+ 添加服务器", color = Color.White)
                }
            }
        }

        if (showAddServer) {
            item { ServerLoginCard(vm = vm) }
        }

        items(state.servers, key = { it.id }) { srv ->
            Surface(
                color = LuminaSurface,
                shape = RoundedCornerShape(16.dp),
                border = BorderStroke(1.dp, Color.White.copy(alpha = 0.08f)),
                modifier = Modifier.fillMaxWidth()
            ) {
                Column(
                    verticalArrangement = Arrangement.spacedBy(8.dp),
                    modifier = Modifier.padding(14.dp)
                ) {
                    Row(verticalAlignment = Alignment.CenterVertically) {
                        Column(modifier = Modifier.weight(1f)) {
                            Text("${srv.name} (${srv.serverType.uppercase()})", fontWeight = FontWeight.Bold)
                            Text(
                                "${srv.username} · ${srv.activeUrl}",
                                style = MaterialTheme.typography.bodySmall,
                                color = Color.White.copy(alpha = 0.65f)
                            )
                        }
                        if (state.activeServerId != srv.id) {
                            TextButton(onClick = { vm.switchServer(srv.id) }) {
                                Text("切换", color = LuminaAccent)
                            }
                        }
                        TextButton(onClick = { vm.pingRoutes(srv.id) }) {
                            Text("并发测速", color = Color.White)
                        }
                        TextButton(onClick = { vm.removeServer(srv.id) }) {
                            Text("移除", color = Color(0xFFEF4444))
                        }
                    }

                    srv.routes.forEach { r ->
                        val ms = state.routePings[r.id]?.latencyMs ?: r.lastPingMs
                        Row(verticalAlignment = Alignment.CenterVertically) {
                            Text(
                                text = "${if (srv.activeRouteId == r.id) "●" else "○"} ${r.label} · ${r.url}",
                                style = MaterialTheme.typography.bodySmall,
                                color = Color.White.copy(alpha = 0.85f),
                                modifier = Modifier.weight(1f)
                            )
                            if (ms != null) {
                                Text(
                                    text = "${ms} ms",
                                    style = MaterialTheme.typography.labelSmall,
                                    color = Color(0xFF34D399)
                                )
                            }
                            if (srv.activeRouteId != r.id) {
                                TextButton(onClick = { vm.switchRoute(srv.id, r.id) }) {
                                    Text("启用", color = LuminaAccent)
                                }
                            }
                        }
                    }
                }
            }
        }

        // Family & Parent Category Filtering Section
        item {
            FamilyContentFilterAndroidCard(state = state, vm = vm)
        }

        // AFR, Online Subtitles & Trakt / Bangumi Scrobbling Section
        item {
            Surface(
                color = LuminaSurface,
                shape = RoundedCornerShape(18.dp),
                modifier = Modifier.fillMaxWidth()
            ) {
                Column(
                    verticalArrangement = Arrangement.spacedBy(10.dp),
                    modifier = Modifier.padding(16.dp)
                ) {
                    Text(
                        "Android TV 帧率匹配 (AFR)、在线字幕与追剧自动打卡",
                        style = MaterialTheme.typography.titleMedium,
                        fontWeight = FontWeight.Bold
                    )

                    Row(verticalAlignment = Alignment.CenterVertically) {
                        Column(modifier = Modifier.weight(1f)) {
                            Text("自动匹配影片原始帧率 (23.976Hz / 24Hz / 60Hz)", fontWeight = FontWeight.SemiBold)
                            Text(
                                "在支持 HDMI 帧率切换的 Android TV 电视上自动消除电影画面 3:2 抖动",
                                style = MaterialTheme.typography.bodySmall,
                                color = Color.White.copy(alpha = 0.65f)
                            )
                        }
                        Switch(checked = autoFrameRateMatch, onCheckedChange = { autoFrameRateMatch = it })
                    }

                    Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                        listOf("button" to "弹出跳过片头按钮", "auto" to "自动跳过片头", "off" to "关闭").forEach { (k, label) ->
                            FilterChip(
                                selected = skipIntroMode == k,
                                onClick = { skipIntroMode = k },
                                label = { Text(label) }
                            )
                        }
                    }

                    OutlinedTextField(
                        value = opensubtitlesKey,
                        onValueChange = { opensubtitlesKey = it },
                        label = { Text("OpenSubtitles API Key（在线搜字幕选填）") },
                        visualTransformation = PasswordVisualTransformation(),
                        singleLine = true,
                        modifier = Modifier.fillMaxWidth()
                    )
                    OutlinedTextField(
                        value = assrtToken,
                        onValueChange = { assrtToken = it },
                        label = { Text("射手网 Assrt API Token（中文在线字幕选填）") },
                        visualTransformation = PasswordVisualTransformation(),
                        singleLine = true,
                        modifier = Modifier.fillMaxWidth()
                    )

                    Row(verticalAlignment = Alignment.CenterVertically) {
                        Text("播放完成 85% 自动打卡至 Trakt.tv", modifier = Modifier.weight(1f))
                        Switch(checked = traktEnabled, onCheckedChange = { traktEnabled = it })
                    }
                    if (traktEnabled) {
                        OutlinedTextField(
                            value = traktClientId,
                            onValueChange = { traktClientId = it },
                            label = { Text("Trakt Client ID") },
                            singleLine = true,
                            modifier = Modifier.fillMaxWidth()
                        )
                        OutlinedTextField(
                            value = traktToken,
                            onValueChange = { traktToken = it },
                            label = { Text("Trakt Access Token（留空保持已保存凭证）") },
                            visualTransformation = PasswordVisualTransformation(),
                            singleLine = true,
                            modifier = Modifier.fillMaxWidth()
                        )
                    }

                    Row(verticalAlignment = Alignment.CenterVertically) {
                        Text("播放完成 85% 自动在 Bangumi (番组计划) 点格子", modifier = Modifier.weight(1f))
                        Switch(checked = bangumiEnabled, onCheckedChange = { bangumiEnabled = it })
                    }
                    if (bangumiEnabled) {
                        OutlinedTextField(
                            value = bangumiToken,
                            onValueChange = { bangumiToken = it },
                            label = { Text("Bangumi Personal Access Token（留空保持已保存凭证）") },
                            visualTransformation = PasswordVisualTransformation(),
                            singleLine = true,
                            modifier = Modifier.fillMaxWidth()
                        )
                    }

                    Button(
                        onClick = {
                            vm.savePlayerPreferences(
                                FfiPlayerPreferencesUpdate(
                                    uiLanguage = state.playerPrefs.uiLanguage,
                                    applePlayerEngine = state.playerPrefs.applePlayerEngine,
                                    autoFrameRateMatch = autoFrameRateMatch,
                                    skipIntroMode = skipIntroMode,
                                    holdSpeedMultiplier = state.playerPrefs.holdSpeedMultiplier,
                                    traktEnabled = traktEnabled,
                                    traktClientId = traktClientId.ifBlank { null },
                                    traktAccessToken = traktToken.ifBlank { null },
                                    bangumiEnabled = bangumiEnabled,
                                    bangumiAccessToken = bangumiToken.ifBlank { null },
                                    opensubtitlesApiKey = opensubtitlesKey.ifBlank { null },
                                    assrtApiToken = assrtToken.ifBlank { null }
                                )
                            )
                            opensubtitlesKey = ""
                            assrtToken = ""
                            traktToken = ""
                            bangumiToken = ""
                        },
                        colors = ButtonDefaults.buttonColors(containerColor = LuminaAccent)
                    ) {
                        Text("保存帧率、在线字幕与打卡配置")
                    }
                }
            }
        }

        // E2E Cloud Sync Section
        item {
            Surface(
                color = LuminaSurface,
                shape = RoundedCornerShape(18.dp),
                modifier = Modifier.fillMaxWidth()
            ) {
                Column(
                    verticalArrangement = Arrangement.spacedBy(10.dp),
                    modifier = Modifier.padding(16.dp)
                ) {
                    Text(
                        "端到端加密全量云同步 (ChaCha20-Poly1305)",
                        style = MaterialTheme.typography.titleMedium,
                        fontWeight = FontWeight.Bold
                    )
                    Text(
                        "与 Windows / macOS / iOS / tvOS 无缝互通媒体服务器、多线路、IPTV 直播源、WebDAV 挂载源与观看进度。",
                        style = MaterialTheme.typography.bodySmall,
                        color = Color.White.copy(alpha = 0.7f)
                    )

                    Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                        listOf("webdav" to "WebDAV", "gist" to "GitHub Gist", "s3_url" to "S3 / R2").forEach { (k, label) ->
                            FilterChip(
                                selected = syncProvider == k,
                                onClick = { syncProvider = k },
                                label = { Text(label) }
                            )
                        }
                    }

                    if (syncProvider != "gist") {
                        OutlinedTextField(
                            value = syncEndpoint,
                            onValueChange = { syncEndpoint = it },
                            label = { Text("同步地址 Endpoint URL") },
                            singleLine = true,
                            modifier = Modifier.fillMaxWidth()
                        )
                    } else {
                        OutlinedTextField(
                            value = syncGistId,
                            onValueChange = { syncGistId = it },
                            label = { Text("Gist ID（首次上传可留空自动创建）") },
                            singleLine = true,
                            modifier = Modifier.fillMaxWidth()
                        )
                    }

                    if (syncProvider == "webdav") {
                        OutlinedTextField(
                            value = syncUsername,
                            onValueChange = { syncUsername = it },
                            label = { Text("WebDAV 用户名") },
                            singleLine = true,
                            modifier = Modifier.fillMaxWidth()
                        )
                    }

                    OutlinedTextField(
                        value = syncToken,
                        onValueChange = { syncToken = it },
                        label = { Text(if (syncProvider == "gist") "GitHub PAT Token" else "访问密码 / Secret Token") },
                        visualTransformation = PasswordVisualTransformation(),
                        singleLine = true,
                        modifier = Modifier.fillMaxWidth()
                    )

                    OutlinedTextField(
                        value = syncPassphrase,
                        onValueChange = { syncPassphrase = it },
                        label = { Text("端到端加密主口令 (Passphrase)") },
                        visualTransformation = PasswordVisualTransformation(),
                        singleLine = true,
                        modifier = Modifier.fillMaxWidth()
                    )

                    Row(verticalAlignment = Alignment.CenterVertically) {
                        Text("App 启动时静默拉取并合并云端快照", modifier = Modifier.weight(1f))
                        Switch(checked = autoSyncOnStartup, onCheckedChange = { autoSyncOnStartup = it })
                    }
                    Row(verticalAlignment = Alignment.CenterVertically) {
                        Text("停止播放或新增存储源后自动静默防抖上云", modifier = Modifier.weight(1f))
                        Switch(checked = autoPushOnChange, onCheckedChange = { autoPushOnChange = it })
                    }

                    val buildInput = {
                        FfiSyncConfigInput(
                            provider = syncProvider,
                            endpoint = syncEndpoint,
                            username = syncUsername.ifBlank { null },
                            gistId = syncGistId.ifBlank { null },
                            secretToken = syncToken.ifBlank { null },
                            passphrase = syncPassphrase.ifBlank { null },
                            autoSyncOnStartup = autoSyncOnStartup,
                            autoPushOnChange = autoPushOnChange
                        )
                    }

                    Row(horizontalArrangement = Arrangement.spacedBy(12.dp)) {
                        Button(
                            onClick = { vm.syncPull(buildInput()) },
                            colors = ButtonDefaults.buttonColors(containerColor = LuminaAccent),
                            modifier = Modifier.weight(1f)
                        ) {
                            Text("拉取并合并")
                        }
                        OutlinedButton(
                            onClick = { vm.syncPush(buildInput()) },
                            modifier = Modifier.weight(1f)
                        ) {
                            Text("加密推送至云端", color = Color.White)
                        }
                    }
                }
            }
        }

        // Proxy & TMDB Settings
        item {
            Surface(
                color = LuminaSurface,
                shape = RoundedCornerShape(18.dp),
                modifier = Modifier.fillMaxWidth()
            ) {
                Column(
                    verticalArrangement = Arrangement.spacedBy(10.dp),
                    modifier = Modifier.padding(16.dp)
                ) {
                    Text(
                        "网络代理 (HTTP / 纯 SOCKS5 桥接) 与 TMDB 刮削",
                        style = MaterialTheme.typography.titleMedium,
                        fontWeight = FontWeight.Bold
                    )
                    Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                        listOf("system" to "系统代理", "custom" to "自定义 HTTP/SOCKS5", "direct" to "强制直连").forEach { (k, label) ->
                            FilterChip(
                                selected = proxyMode == k,
                                onClick = { proxyMode = k },
                                label = { Text(label) }
                            )
                        }
                    }
                    if (proxyMode == "custom") {
                        OutlinedTextField(
                            value = customProxyUrl,
                            onValueChange = { customProxyUrl = it },
                            label = { Text("如 http://192.168.1.2:7890 或 socks5://192.168.1.2:1080") },
                            singleLine = true,
                            modifier = Modifier.fillMaxWidth()
                        )
                    }
                    OutlinedTextField(
                        value = tmdbKey,
                        onValueChange = { tmdbKey = it },
                        label = { Text("TMDB API Key / Read Access Token（选填）") },
                        visualTransformation = PasswordVisualTransformation(),
                        singleLine = true,
                        modifier = Modifier.fillMaxWidth()
                    )
                    Button(
                        onClick = {
                            val rt = vm.runtime ?: return@Button
                            val st = rt.setProxyConfig(proxyMode, customProxyUrl)
                            if (tmdbKey.isNotBlank()) {
                                rt.setTmdbApiKey(tmdbKey)
                            }
                            vm.refreshLocalSnapshots()
                            vm.showToast("网络与刮削配置已生效（${st.summaryLabel}）")
                        },
                        colors = ButtonDefaults.buttonColors(containerColor = LuminaAccent)
                    ) {
                        Text("保存代理与刮削配置")
                    }
                }
            }
        }

        if (state.downloads.isNotEmpty()) {
            item {
                Text(
                    "离线缓存队列 (${state.downloads.size})",
                    style = MaterialTheme.typography.titleMedium,
                    fontWeight = FontWeight.Bold
                )
            }
            items(state.downloads, key = { it.id }) { task ->
                Surface(
                    color = LuminaSurface,
                    shape = RoundedCornerShape(14.dp),
                    modifier = Modifier.fillMaxWidth()
                ) {
                    Row(
                        verticalAlignment = Alignment.CenterVertically,
                        modifier = Modifier.padding(12.dp)
                    ) {
                        Column(modifier = Modifier.weight(1f)) {
                            Text(task.title, fontWeight = FontWeight.SemiBold)
                            val doneMb = task.downloadedBytes.toDouble() / 1_048_576.0
                            val totalMb = (task.totalBytes.toDouble() / 1_048_576.0).coerceAtLeast(1.0)
                            Text(
                                "${task.status} · %.1f / %.1f MB".format(doneMb, totalMb),
                                style = MaterialTheme.typography.bodySmall,
                                color = Color.White.copy(alpha = 0.65f)
                            )
                        }
                        Spacer(modifier = Modifier.size(8.dp))
                        TextButton(
                            onClick = {
                                vm.runtime?.deleteDownload(task.id)
                                vm.refreshLocalSnapshots()
                            }
                        ) {
                            Text("删除", color = Color(0xFFEF4444))
                        }
                    }
                }
            }
        }
    }
}

private val androidPresetFilterTags = listOf(
    "恐怖", "惊悚", "血腥", "成人", "情色", "动漫", "二次元", "购物", "测试"
)

@Composable
private fun FamilyContentFilterAndroidCard(
    state: LuminaUiState,
    vm: LuminaViewModel
) {
    val cf = state.contentFilter
    var unlockedPin by remember { mutableStateOf<String?>(null) }
    var pinAttempt by remember { mutableStateOf("") }

    var enabled by remember(cf) { mutableStateOf(cf.enabled) }
    var defaultEnabledOnSync by remember(cf) { mutableStateOf(cf.defaultEnabledOnSync) }
    var hideAdultContent by remember(cf) { mutableStateOf(cf.hideAdultContent) }
    var hiddenLibraryIds by remember(cf) { mutableStateOf(cf.hiddenLibraryIds) }
    var hiddenIptvGroups by remember(cf) { mutableStateOf(cf.hiddenIptvGroups) }
    var hiddenSourceIds by remember(cf) { mutableStateOf(cf.hiddenSourceIds) }
    var blockedCategories by remember(cf) { mutableStateOf(cf.blockedCategories) }
    var customTagInput by remember { mutableStateOf("") }
    var newPinInput by remember { mutableStateOf("") }

    val isLocked = cf.hasPin && unlockedPin == null

    LaunchedEffect(isLocked, state.activeServerId) {
        if (!isLocked) {
            vm.loadFilterCatalog()
        }
    }

    Surface(
        color = LuminaSurface,
        shape = RoundedCornerShape(18.dp),
        border = BorderStroke(1.dp, Color.White.copy(alpha = 0.08f)),
        modifier = Modifier.fillMaxWidth()
    ) {
        Column(
            verticalArrangement = Arrangement.spacedBy(12.dp),
            modifier = Modifier.padding(16.dp)
        ) {
            Row(verticalAlignment = Alignment.CenterVertically) {
                Text(
                    text = "家庭与长辈分类过滤（防误触与默认隐藏）",
                    style = MaterialTheme.typography.titleMedium,
                    fontWeight = FontWeight.Bold,
                    modifier = Modifier.weight(1f)
                )
                if (cf.hasPin && unlockedPin != null) {
                    TextButton(onClick = { unlockedPin = null }) {
                        Text("重新锁定", color = Color.White.copy(alpha = 0.8f))
                    }
                }
            }

            if (isLocked) {
                Text(
                    text = "已启用家庭分类过滤管理密码。输入 4–8 位数字密码后方可查看或修改已隐藏的媒体库与分类名称。",
                    style = MaterialTheme.typography.bodySmall,
                    color = Color.White.copy(alpha = 0.7f)
                )
                Row(
                    horizontalArrangement = Arrangement.spacedBy(10.dp),
                    verticalAlignment = Alignment.CenterVertically
                ) {
                    OutlinedTextField(
                        value = pinAttempt,
                        onValueChange = { pinAttempt = it },
                        label = { Text("输入 4-8 位数字密码") },
                        visualTransformation = PasswordVisualTransformation(),
                        singleLine = true,
                        modifier = Modifier.weight(1f)
                    )
                    Button(
                        onClick = {
                            val clean = pinAttempt.trim()
                            if (vm.verifyFilterPin(clean)) {
                                unlockedPin = clean
                                pinAttempt = ""
                                vm.loadFilterCatalog()
                            } else {
                                vm.showToast("分类过滤管理密码错误", isError = true)
                            }
                        },
                        colors = ButtonDefaults.buttonColors(containerColor = LuminaAccent)
                    ) {
                        Text("解锁配置")
                    }
                }
            } else {
                Row(verticalAlignment = Alignment.CenterVertically) {
                    Column(modifier = Modifier.weight(1f)) {
                        Text("在本机启用分类与媒体库过滤", fontWeight = FontWeight.SemiBold)
                        Text(
                            "从首页推荐、媒体库、全局搜索、电视直播与 WebDAV 中彻底隐藏所选分类",
                            style = MaterialTheme.typography.bodySmall,
                            color = Color.White.copy(alpha = 0.65f)
                        )
                    }
                    Switch(checked = enabled, onCheckedChange = { enabled = it })
                }

                Row(verticalAlignment = Alignment.CenterVertically) {
                    Column(modifier = Modifier.weight(1f)) {
                        Text("自动屏蔽 18+ / 成人分级与敏感标签", fontWeight = FontWeight.SemiBold)
                        Text(
                            "自动拦截 NC-17 / R-18 / Adult / NSFW / 成人 / 情色 等分级与标签",
                            style = MaterialTheme.typography.bodySmall,
                            color = Color.White.copy(alpha = 0.65f)
                        )
                    }
                    Switch(checked = hideAdultContent, onCheckedChange = { hideAdultContent = it })
                }

                Row(verticalAlignment = Alignment.CenterVertically) {
                    Column(modifier = Modifier.weight(1f)) {
                        Text("云同步至新设备时默认开启过滤", fontWeight = FontWeight.SemiBold)
                        Text(
                            "给父母的客厅电视 (Android TV / Apple TV) 拉取云同步配置时自动开启过滤",
                            style = MaterialTheme.typography.bodySmall,
                            color = Color.White.copy(alpha = 0.65f)
                        )
                    }
                    Switch(checked = defaultEnabledOnSync, onCheckedChange = { defaultEnabledOnSync = it })
                }

                if (state.filterCatalog.libraries.isNotEmpty()) {
                    Text(
                        "点击隐藏指定的媒体库（选中代表对家人隐藏）：",
                        style = MaterialTheme.typography.labelMedium,
                        color = Color.White.copy(alpha = 0.8f)
                    )
                    LazyRow(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                        items(state.filterCatalog.libraries, key = { it.id }) { lib ->
                            val hidden = hiddenLibraryIds.contains(lib.id)
                            FilterChip(
                                selected = hidden,
                                onClick = {
                                    hiddenLibraryIds = if (hidden) {
                                        hiddenLibraryIds - lib.id
                                    } else {
                                        hiddenLibraryIds + lib.id
                                    }
                                },
                                label = { Text(if (hidden) "已隐藏 · ${lib.name}" else lib.name) }
                            )
                        }
                    }
                }

                if (state.filterCatalog.iptvGroups.isNotEmpty()) {
                    Text(
                        "点击隐藏指定的电视直播分组：",
                        style = MaterialTheme.typography.labelMedium,
                        color = Color.White.copy(alpha = 0.8f)
                    )
                    LazyRow(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                        items(state.filterCatalog.iptvGroups) { grp ->
                            val hidden = hiddenIptvGroups.contains(grp)
                            FilterChip(
                                selected = hidden,
                                onClick = {
                                    hiddenIptvGroups = if (hidden) {
                                        hiddenIptvGroups - grp
                                    } else {
                                        hiddenIptvGroups + grp
                                    }
                                },
                                label = { Text(if (hidden) "已隐藏 · $grp" else grp) }
                            )
                        }
                    }
                }

                if (state.filterCatalog.externalSources.isNotEmpty()) {
                    Text(
                        "点击隐藏指定的 WebDAV 存储源：",
                        style = MaterialTheme.typography.labelMedium,
                        color = Color.White.copy(alpha = 0.8f)
                    )
                    LazyRow(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                        items(state.filterCatalog.externalSources, key = { it.id }) { src ->
                            val hidden = hiddenSourceIds.contains(src.id)
                            FilterChip(
                                selected = hidden,
                                onClick = {
                                    hiddenSourceIds = if (hidden) {
                                        hiddenSourceIds - src.id
                                    } else {
                                        hiddenSourceIds + src.id
                                    }
                                },
                                label = { Text(if (hidden) "已隐藏 · ${src.name}" else src.name) }
                            )
                        }
                    }
                }

                Text(
                    "按流派 / 分类标签屏蔽：",
                    style = MaterialTheme.typography.labelMedium,
                    color = Color.White.copy(alpha = 0.8f)
                )
                val allDisplayTags = remember(blockedCategories) {
                    (androidPresetFilterTags + blockedCategories).distinctBy { it.lowercase() }
                }
                LazyRow(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                    items(allDisplayTags) { tag ->
                        val active = blockedCategories.any { it.equals(tag, ignoreCase = true) }
                        FilterChip(
                            selected = active,
                            onClick = {
                                blockedCategories = if (active) {
                                    blockedCategories.filterNot { it.equals(tag, ignoreCase = true) }
                                } else {
                                    blockedCategories + tag
                                }
                            },
                            label = { Text(if (active) "已屏蔽 · $tag" else "+ $tag") }
                        )
                    }
                }

                Row(
                    horizontalArrangement = Arrangement.spacedBy(8.dp),
                    verticalAlignment = Alignment.CenterVertically
                ) {
                    OutlinedTextField(
                        value = customTagInput,
                        onValueChange = { customTagInput = it },
                        label = { Text("添加自定义屏蔽分类词条") },
                        singleLine = true,
                        modifier = Modifier.weight(1f)
                    )
                    OutlinedButton(
                        onClick = {
                            val clean = customTagInput.trim()
                            if (clean.isNotEmpty() && blockedCategories.none { it.equals(clean, ignoreCase = true) }) {
                                blockedCategories = blockedCategories + clean
                            }
                            customTagInput = ""
                        }
                    ) {
                        Text("添加", color = Color.White)
                    }
                }

                Row(
                    horizontalArrangement = Arrangement.spacedBy(8.dp),
                    verticalAlignment = Alignment.CenterVertically
                ) {
                    OutlinedTextField(
                        value = newPinInput,
                        onValueChange = { newPinInput = it },
                        label = {
                            Text(
                                if (cf.hasPin) "修改 4-8 位数字密码（留空保持不变）"
                                else "设置 4-8 位数字管理密码（选填，推荐）"
                            )
                        },
                        visualTransformation = PasswordVisualTransformation(),
                        singleLine = true,
                        modifier = Modifier.weight(1f)
                    )
                    if (cf.hasPin) {
                        TextButton(
                            onClick = {
                                vm.saveContentFilter(
                                    FfiContentFilterUpdate(
                                        enabled = enabled,
                                        defaultEnabledOnSync = defaultEnabledOnSync,
                                        hideAdultContent = hideAdultContent,
                                        hiddenLibraryIds = hiddenLibraryIds,
                                        hiddenIptvGroups = hiddenIptvGroups,
                                        hiddenSourceIds = hiddenSourceIds,
                                        blockedCategories = blockedCategories,
                                        currentPin = unlockedPin,
                                        newPin = null,
                                        clearPin = true
                                    )
                                ) {
                                    unlockedPin = null
                                    newPinInput = ""
                                }
                            }
                        ) {
                            Text("清除密码", color = Color(0xFFEF4444))
                        }
                    }
                }

                Button(
                    onClick = {
                        val trimmedNewPin = newPinInput.trim().ifEmpty { null }
                        vm.saveContentFilter(
                            FfiContentFilterUpdate(
                                enabled = enabled,
                                defaultEnabledOnSync = defaultEnabledOnSync,
                                hideAdultContent = hideAdultContent,
                                hiddenLibraryIds = hiddenLibraryIds,
                                hiddenIptvGroups = hiddenIptvGroups,
                                hiddenSourceIds = hiddenSourceIds,
                                blockedCategories = blockedCategories,
                                currentPin = unlockedPin,
                                newPin = trimmedNewPin,
                                clearPin = false
                            )
                        ) {
                            if (trimmedNewPin != null) {
                                unlockedPin = trimmedNewPin
                                newPinInput = ""
                            }
                        }
                    },
                    colors = ButtonDefaults.buttonColors(containerColor = LuminaAccent),
                    modifier = Modifier.fillMaxWidth()
                ) {
                    Text("保存家庭分类过滤并立即生效", fontWeight = FontWeight.Bold)
                }
            }
        }
    }
}
