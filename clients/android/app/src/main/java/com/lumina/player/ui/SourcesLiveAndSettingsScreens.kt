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
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.LazyRow
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.Button
import androidx.compose.material3.ButtonDefaults
import androidx.compose.material3.FilterChip
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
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
import uniffi.lumina_ffi.FfiSyncConfigInput

@Composable
fun ExternalSourcesScreen(
    state: LuminaUiState,
    vm: LuminaViewModel
) {
    var showForm by remember { mutableStateOf(false) }
    var name by remember { mutableStateOf("小雅 / Alist WebDAV") }
    var endpoint by remember { mutableStateOf("https://") }
    var username by remember { mutableStateOf("") }
    var password by remember { mutableStateOf("") }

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
                    Text(if (showForm) "收起表单" else "+ 挂载 WebDAV 存储源")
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
                        Text("添加 WebDAV 存储源（Alist / OpenList / 群晖 NAS）", fontWeight = FontWeight.Bold)
                        OutlinedTextField(
                            value = name,
                            onValueChange = { name = it },
                            label = { Text("挂载源名称") },
                            singleLine = true,
                            modifier = Modifier.fillMaxWidth()
                        )
                        OutlinedTextField(
                            value = endpoint,
                            onValueChange = { endpoint = it },
                            label = { Text("WebDAV 目录地址") },
                            singleLine = true,
                            modifier = Modifier.fillMaxWidth()
                        )
                        OutlinedTextField(
                            value = username,
                            onValueChange = { username = it },
                            label = { Text("用户名（选填）") },
                            singleLine = true,
                            modifier = Modifier.fillMaxWidth()
                        )
                        OutlinedTextField(
                            value = password,
                            onValueChange = { password = it },
                            label = { Text("密码（Android Keystore 硬件加密保存）") },
                            visualTransformation = PasswordVisualTransformation(),
                            singleLine = true,
                            modifier = Modifier.fillMaxWidth()
                        )
                        Button(
                            onClick = {
                                vm.addWebDavSource(name, endpoint, username, password)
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
                            Button(
                                onClick = { vm.launchExternalPlayback(group, group.episodes.firstOrNull()) },
                                colors = ButtonDefaults.buttonColors(containerColor = LuminaAccent)
                            ) {
                                Text("通过本地 Range 流中继播放")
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

                    val buildInput = {
                        FfiSyncConfigInput(
                            provider = syncProvider,
                            endpoint = syncEndpoint,
                            username = syncUsername.ifBlank { null },
                            gistId = syncGistId.ifBlank { null },
                            secretToken = syncToken.ifBlank { null },
                            passphrase = syncPassphrase.ifBlank { null },
                            autoSyncOnStartup = true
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
