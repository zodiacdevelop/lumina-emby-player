package com.lumina.player

import android.app.PictureInPictureParams
import android.content.res.Configuration
import android.os.Build
import android.os.Bundle
import android.util.Rational
import androidx.activity.ComponentActivity
import androidx.activity.compose.setContent
import androidx.activity.enableEdgeToEdge
import androidx.lifecycle.ViewModel
import androidx.lifecycle.ViewModelProvider
import com.lumina.player.core.LuminaViewModel
import com.lumina.player.ui.LuminaAppRoot

class MainActivity : ComponentActivity() {
    private var viewModelRef: LuminaViewModel? = null

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        enableEdgeToEdge()

        val appCtx = applicationContext
        val factory = object : ViewModelProvider.Factory {
            @Suppress("UNCHECKED_CAST")
            override fun <T : ViewModel> create(modelClass: Class<T>): T {
                return LuminaViewModel(appCtx) as T
            }
        }
        val vm = ViewModelProvider(this, factory)[LuminaViewModel::class.java]
        viewModelRef = vm

        setContent {
            LuminaAppRoot(vm = vm)
        }
    }

    override fun onUserLeaveHint() {
        super.onUserLeaveHint()
        val isTv = (resources.configuration.uiMode and Configuration.UI_MODE_TYPE_MASK) ==
            Configuration.UI_MODE_TYPE_TELEVISION
        if (!isTv &&
            Build.VERSION.SDK_INT >= Build.VERSION_CODES.O &&
            viewModelRef?.uiState?.value?.activePlayback != null
        ) {
            enterLuminaPip()
        }
    }

    override fun onPictureInPictureModeChanged(
        isInPictureInPictureMode: Boolean,
        newConfig: Configuration
    ) {
        super.onPictureInPictureModeChanged(isInPictureInPictureMode, newConfig)
        viewModelRef?.setInPipMode(isInPictureInPictureMode)
    }

    fun enterLuminaPip() {
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.O) {
            try {
                val params = PictureInPictureParams.Builder()
                    .setAspectRatio(Rational(16, 9))
                    .build()
                enterPictureInPictureMode(params)
            } catch (_: Exception) {
            }
        }
    }
}
