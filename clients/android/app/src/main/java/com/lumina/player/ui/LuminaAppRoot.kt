package com.lumina.player.ui

import android.content.res.Configuration
import androidx.activity.compose.BackHandler
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.filled.CloudSync
import androidx.compose.material.icons.filled.FolderShared
import androidx.compose.material.icons.filled.Home
import androidx.compose.material.icons.filled.LiveTv
import androidx.compose.material.icons.filled.Search
import androidx.compose.material.icons.filled.VideoLibrary
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.NavigationBar
import androidx.compose.material3.NavigationBarItem
import androidx.compose.material3.NavigationRail
import androidx.compose.material3.NavigationRailItem
import androidx.compose.material3.Scaffold
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.material3.darkColorScheme
import androidx.compose.runtime.Composable
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.platform.LocalConfiguration
import androidx.compose.ui.unit.dp
import com.lumina.player.core.LuminaViewModel
import com.lumina.player.player.ExoPlayerScreen

val LuminaCanvasBg = Color(0xFF0A0B10)
val LuminaSurface = Color(0xFF151822)
val LuminaAccent = Color(0xFF5CA3FC)

private val LuminaDarkColors = darkColorScheme(
    primary = LuminaAccent,
    background = LuminaCanvasBg,
    surface = LuminaSurface,
    onPrimary = Color.White,
    onBackground = Color.White,
    onSurface = Color.White
)

private data class NavDestination(val label: String, val icon: ImageVector)

private val Destinations = listOf(
    NavDestination("首页", Icons.Default.Home),
    NavDestination("媒体库", Icons.Default.VideoLibrary),
    NavDestination("挂载源", Icons.Default.FolderShared),
    NavDestination("电视直播", Icons.Default.LiveTv),
    NavDestination("搜索", Icons.Default.Search),
    NavDestination("同步与设置", Icons.Default.CloudSync)
)

@Composable
fun LuminaAppRoot(vm: LuminaViewModel) {
    val state by vm.uiState.collectAsState()
    var currentTab by rememberSaveable { mutableIntStateOf(0) }

    val config = LocalConfiguration.current
    val isTelevision =
        (config.uiMode and Configuration.UI_MODE_TYPE_MASK) == Configuration.UI_MODE_TYPE_TELEVISION
    val useSideRail = isTelevision || config.screenWidthDp >= 720

    MaterialTheme(colorScheme = LuminaDarkColors) {
        val activeTicket = state.activePlayback
        if (activeTicket != null) {
            BackHandler { vm.closePlayer() }
            ExoPlayerScreen(
                ticket = activeTicket,
                vm = vm,
                isTelevision = isTelevision,
                onClose = { vm.closePlayer() }
            )
            return@MaterialTheme
        }

        val personRoute = state.personRoute
        if (personRoute != null) {
            BackHandler { vm.closePersonCredits() }
            PersonCreditsScreen(
                route = personRoute,
                vm = vm,
                isTelevision = isTelevision,
                onBack = { vm.closePersonCredits() }
            )
            return@MaterialTheme
        }

        val detailRoute = state.detailRoute
        if (detailRoute != null) {
            BackHandler { vm.closeMediaDetail() }
            MediaDetailScreen(
                route = detailRoute,
                vm = vm,
                isTelevision = isTelevision,
                onBack = { vm.closeMediaDetail() }
            )
            return@MaterialTheme
        }

        Box(
            modifier = Modifier
                .fillMaxSize()
                .background(LuminaCanvasBg)
        ) {
            Scaffold(
                containerColor = LuminaCanvasBg,
                bottomBar = {
                    if (!useSideRail) {
                        NavigationBar(containerColor = Color(0xFF0F1119)) {
                            Destinations.forEachIndexed { index, dest ->
                                NavigationBarItem(
                                    selected = currentTab == index,
                                    onClick = { currentTab = index },
                                    icon = { Icon(dest.icon, contentDescription = dest.label) },
                                    label = { Text(dest.label, maxLines = 1) }
                                )
                            }
                        }
                    }
                }
            ) { innerPadding ->
                Row(
                    modifier = Modifier
                        .fillMaxSize()
                        .padding(innerPadding)
                ) {
                    if (useSideRail) {
                        NavigationRail(
                            modifier = Modifier.fillMaxHeight(),
                            containerColor = Color(0xFF0F1119)
                        ) {
                            Destinations.forEachIndexed { index, dest ->
                                NavigationRailItem(
                                    selected = currentTab == index,
                                    onClick = { currentTab = index },
                                    icon = { Icon(dest.icon, contentDescription = dest.label) },
                                    label = { Text(dest.label) }
                                )
                            }
                        }
                    }

                    Box(modifier = Modifier.fillMaxSize()) {
                        when (currentTab) {
                            0 -> HomeScreen(state = state, vm = vm, isTelevision = isTelevision)
                            1 -> LibraryScreen(state = state, vm = vm, isTelevision = isTelevision)
                            2 -> ExternalSourcesScreen(state = state, vm = vm)
                            3 -> LiveTvScreen(state = state, vm = vm)
                            4 -> SearchScreen(state = state, vm = vm, isTelevision = isTelevision)
                            else -> SettingsSyncScreen(state = state, vm = vm)
                        }
                    }
                }
            }

            state.toastMessage?.let { msg ->
                Surface(
                    modifier = Modifier
                        .align(Alignment.TopCenter)
                        .padding(top = 24.dp, start = 20.dp, end = 20.dp),
                    shape = RoundedCornerShape(999.dp),
                    color = if (state.isErrorToast) Color(0xFFD9383A) else Color(0xFF1F2937)
                ) {
                    Row(
                        modifier = Modifier.padding(horizontal = 18.dp, vertical = 8.dp),
                        verticalAlignment = Alignment.CenterVertically
                    ) {
                        Text(
                            text = msg,
                            color = Color.White,
                            style = MaterialTheme.typography.bodyMedium,
                            modifier = Modifier.weight(1f, fill = false)
                        )
                        TextButton(onClick = { vm.dismissToast() }) {
                            Text("关闭", color = Color.White)
                        }
                    }
                }
            }
        }
    }
}
