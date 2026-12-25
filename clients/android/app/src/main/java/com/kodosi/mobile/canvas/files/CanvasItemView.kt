package com.kodosi.mobile.canvas.files

import android.graphics.Bitmap
import android.graphics.ImageDecoder
import androidx.compose.animation.Crossfade
import androidx.compose.foundation.Image
import androidx.compose.foundation.gestures.detectTransformGestures
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.padding
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableFloatStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.asImageBitmap
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import com.kodosi.mobile.AppModel
import com.kodosi.mobile.R
import com.kodosi.mobile.canvas.CanvasItem
import com.kodosi.mobile.scale
import com.kodosi.mobile.ui.AppSymbol
import com.kodosi.mobile.ui.EmptyState
import com.kodosi.mobile.ui.ErrorNote
import com.kodosi.mobile.ui.KodosiTextButton
import com.kodosi.mobile.ui.ProgressCaption
import com.kodosi.mobile.ui.fade
import com.kodosi.mobile.ui.rememberLoading
import java.nio.ByteBuffer
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext

/** One file of the canvas: its live document, or the file as it is. */
@Composable
internal fun CanvasItemView(
    model: AppModel,
    sessionId: String,
    item: CanvasItem,
    selection: (suspend () -> String?) -> Unit
) {
    val preferences by model.preferences.state.collectAsStateWithLifecycle()
    when {
        item.missing -> EmptyState(item.name, stringResource(R.string.file_unavailable), AppSymbol.FILE)

        item.view != null && item.view !in preferences.disabledViewers -> key(sessionId, item.key) {
            DocumentView(model, sessionId, item, Modifier.fillMaxSize(), selection = selection)
        }

        else -> key(sessionId, item.key) {
            CanvasFile(model, sessionId, item, Modifier.fillMaxSize(), selection = selection)
        }
    }
}

@Composable
private fun CanvasFile(
    model: AppModel,
    session: String,
    item: CanvasItem,
    modifier: Modifier,
    selection: (suspend () -> String?) -> Unit
) {
    val content = rememberLoading(item.revision) { model.canvas.files.content(session, item) }
    val bytes = content.value
    when {
        bytes != null && item.kind == CanvasItem.Kind.PAGE -> PreviewPage(bytes, modifier, selection)

        bytes != null && item.kind == CanvasItem.Kind.PICTURE -> Picture(bytes, item.name, modifier)

        bytes != null -> NativeFile(bytes, item.name, item.kind, modifier)

        content.failure != null -> Column(Modifier.padding(24.dp)) {
            ErrorNote(content.failure.orEmpty())
            KodosiTextButton(stringResource(R.string.try_again), onClick = content::again)
        }

        else -> Box(modifier, contentAlignment = Alignment.Center) { ProgressCaption(stringResource(R.string.loading)) }
    }
}

@Composable
private fun Picture(bytes: ByteArray, name: String, modifier: Modifier) {
    var decoded by remember { mutableStateOf<Result<Bitmap>?>(null) }
    var zoom by rememberSaveable { mutableFloatStateOf(1f) }
    var pan by remember { mutableStateOf(Offset.Zero) }
    LaunchedEffect(bytes) {
        decoded = withContext(Dispatchers.Default) {
            runCatching {
                ImageDecoder.decodeBitmap(ImageDecoder.createSource(ByteBuffer.wrap(bytes))) { decoder, info, _ ->
                    decoder.scale(info.size, 4096f / maxOf(info.size.width, info.size.height))
                }
            }
        }
    }
    Crossfade(decoded, modifier, fade(), label = "picture") { result ->
        val picture = result?.getOrNull()
        if (picture != null) {
            val imageBitmap = remember(picture) { picture.asImageBitmap() }
            Box(
                Modifier.fillMaxSize().pointerInput(Unit) {
                    detectTransformGestures { _, move, scale, _ ->
                        zoom = (zoom * scale).coerceIn(1f, 6f)
                        pan = if (zoom == 1f) Offset.Zero else pan + move
                    }
                }
            ) {
                Image(
                    imageBitmap,
                    name,
                    Modifier.fillMaxSize().graphicsLayer {
                        scaleX = zoom
                        scaleY = zoom
                        translationX = pan.x
                        translationY = pan.y
                    }
                )
            }
        } else if (result != null) {
            EmptyState(name, stringResource(R.string.file_unavailable), AppSymbol.FILE)
        }
    }
}
