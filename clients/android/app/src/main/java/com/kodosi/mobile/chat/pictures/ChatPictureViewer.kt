package com.kodosi.mobile.chat.pictures

import android.content.ClipData
import android.content.Context
import android.content.Intent
import android.webkit.MimeTypeMap
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.safeDrawingPadding
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.pager.HorizontalPager
import androidx.compose.foundation.pager.rememberPagerState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.SideEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.LocalView
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.window.Dialog
import androidx.compose.ui.window.DialogProperties
import androidx.compose.ui.window.DialogWindowProvider
import androidx.core.content.FileProvider
import androidx.core.view.WindowCompat
import com.kodosi.mobile.R
import com.kodosi.mobile.chat.SessionChat
import com.kodosi.mobile.runtime.RuntimeFailure
import com.kodosi.mobile.ui.AppSymbol
import com.kodosi.mobile.ui.Elevation
import com.kodosi.mobile.ui.KodosiQuietKey
import com.kodosi.mobile.ui.KodosiTheme
import com.kodosi.mobile.ui.KodosiType
import com.kodosi.mobile.ui.Radius
import com.kodosi.mobile.ui.fade
import com.kodosi.mobile.ui.raised
import com.kodosi.mobile.ui.snappy
import java.io.File
import java.io.IOException
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.isActive
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext

private val FLING_CLOSES = 900.dp

internal val KEYS_ROOM = 56.dp

internal val BOTTOM_ROOM = 16.dp

private const val SHARED_PICTURES = "shared-pictures"

@Composable
internal fun PictureViewer(chat: SessionChat, pictures: List<ViewedPicture>, start: String, close: () -> Unit) {
    val closing by rememberUpdatedState(close)
    val first = remember { pictures.indexOfFirst { it.picture.name == start } }
    if (first < 0) {
        LaunchedEffect(Unit) { closing() }
        return
    }
    val scope = rememberCoroutineScope()
    val motion = remember { ViewerMotion(scope) { closing() } }
    val fading = fade<Float>()
    val settling = snappy<Float>()
    SideEffect {
        motion.fading = fading
        motion.settling = settling
    }
    LaunchedEffect(motion) { motion.enter() }
    LaunchedEffect(pictures.isEmpty()) { if (pictures.isEmpty()) motion.leave() }
    Dialog(
        onDismissRequest = { motion.leave() },
        properties = DialogProperties(
            usePlatformDefaultWidth = false,
            decorFitsSystemWindows = false,
            windowTitle = stringResource(R.string.chat_picture),
            scrimAlpha = 0f
        )
    ) {
        BarIcons(KodosiTheme.colors.isDark)
        Viewer(chat, pictures, first, motion)
    }
}

@Composable
private fun Viewer(chat: SessionChat, pictures: List<ViewedPicture>, first: Int, motion: ViewerMotion) {
    val colors = KodosiTheme.colors
    val pager = rememberPagerState(first) { pictures.size }
    var arrived by remember { mutableStateOf(emptySet<String>()) }
    val flingCloses = with(LocalDensity.current) { FLING_CLOSES.toPx() }
    BoxWithConstraints(Modifier.fillMaxSize()) {
        val height = constraints.maxHeight.toFloat()
        SideEffect {
            motion.height = height
            motion.flingCloses = flingCloses
        }
        Box(
            Modifier.fillMaxSize()
                .graphicsLayer { alpha = motion.shown.value * (1 - motion.fallen) }
                .background(colors.ground)
        )
        HorizontalPager(
            pager,
            Modifier.fillMaxSize().graphicsLayer {
                val scale = (0.96f + 0.04f * motion.shown.value) * (1 - 0.2f * motion.fallen)
                alpha = motion.shown.value
                scaleX = scale
                scaleY = scale
                translationY = motion.fall
            },
            pageSpacing = 16.dp,
            beyondViewportPageCount = 1,
            key = { pictures[it].picture.name }
        ) { index ->
            val viewed = pictures[index]
            PicturePage(chat, viewed, index == pager.settledPage, motion) {
                arrived = arrived + viewed.picture.name
            }
        }
        val current = pictures.getOrNull(pager.currentPage)
        Column(
            Modifier.fillMaxSize().safeDrawingPadding().graphicsLayer {
                alpha = motion.shown.value * (1 - motion.fallen * 3).coerceAtLeast(0f)
            }
        ) {
            Row(
                Modifier.fillMaxWidth().height(KEYS_ROOM).padding(horizontal = 4.dp),
                verticalAlignment = Alignment.CenterVertically
            ) {
                KodosiQuietKey(AppSymbol.CLOSE, stringResource(R.string.close), { motion.leave() })
                if (pictures.size > 1) {
                    Text(
                        stringResource(R.string.chat_picture_of, pager.currentPage + 1, pictures.size),
                        style = KodosiType.footnote,
                        color = colors.inkMuted
                    )
                }
                Spacer(Modifier.weight(1f))
                ShareKey(chat, current?.picture?.name, enabled = current != null && current.picture.name in arrived)
            }
            Spacer(Modifier.weight(1f))
            current?.words?.ifEmpty { null }?.let { Caption(it) }
        }
    }
}

/** Hands the picture to another app, one at a time. */
@Composable
private fun ShareKey(chat: SessionChat, name: String?, enabled: Boolean) {
    val context = LocalContext.current
    val scope = rememberCoroutineScope()
    var sharing by remember { mutableStateOf<Job?>(null) }
    DisposableEffect(Unit) { onDispose { File(context.cacheDir, SHARED_PICTURES).deleteRecursively() } }
    KodosiQuietKey(
        AppSymbol.SHARE,
        stringResource(R.string.share),
        {
            if (name != null && sharing?.isActive != true) {
                sharing = scope.launch { sharePicture(context, chat, name) }
            }
        },
        enabled = enabled
    )
}

@Composable
private fun Caption(words: String) {
    val colors = KodosiTheme.colors
    Box(Modifier.fillMaxWidth().padding(bottom = BOTTOM_ROOM), contentAlignment = Alignment.Center) {
        Text(
            words,
            Modifier.widthIn(max = 560.dp).padding(horizontal = 24.dp)
                .raised(colors, RoundedCornerShape(Radius.md), fill = colors.raised, Elevation.LIFTED)
                .padding(horizontal = 12.dp, vertical = 8.dp)
                .clearAndSetSemantics {},
            style = KodosiType.footnote,
            color = colors.inkMuted,
            textAlign = TextAlign.Center,
            maxLines = 3,
            overflow = TextOverflow.Ellipsis
        )
    }
}

@Composable
private fun BarIcons(dark: Boolean) {
    val view = LocalView.current
    val window = (view.parent as? DialogWindowProvider)?.window ?: return
    SideEffect {
        WindowCompat.getInsetsController(window, view).apply {
            isAppearanceLightStatusBars = !dark
            isAppearanceLightNavigationBars = !dark
        }
    }
}

private suspend fun sharePicture(context: Context, chat: SessionChat, name: String) {
    val copy = try {
        val file = chat.pictureFile(name, small = false)
        withContext(Dispatchers.IO) {
            val folder = File(context.cacheDir, SHARED_PICTURES)
            folder.deleteRecursively()
            folder.mkdirs()
            file.copyTo(File(folder, file.name)).also { if (!isActive) it.delete() }
        }
    } catch (_: RuntimeFailure) {
        return
    } catch (_: IOException) {
        return
    }
    val uri = FileProvider.getUriForFile(context, "${context.packageName}.files", copy)
    val type = MimeTypeMap.getSingleton().getMimeTypeFromExtension(copy.extension.lowercase()) ?: "image/*"
    val send = Intent(Intent.ACTION_SEND).setType(type).putExtra(Intent.EXTRA_STREAM, uri)
        .addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION)
    send.clipData = ClipData.newRawUri(null, uri)
    context.startActivity(Intent.createChooser(send, null))
}
