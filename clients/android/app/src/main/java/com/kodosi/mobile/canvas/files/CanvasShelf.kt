package com.kodosi.mobile.canvas.files

import android.graphics.Bitmap
import android.graphics.ImageDecoder
import android.text.Html
import android.text.format.Formatter
import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.animation.core.snap
import androidx.compose.animation.core.spring
import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.combinedClickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.layout.wrapContentWidth
import androidx.compose.foundation.lazy.grid.GridCells
import androidx.compose.foundation.lazy.grid.LazyVerticalGrid
import androidx.compose.foundation.lazy.grid.items
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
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
import androidx.compose.ui.draw.drawWithContent
import androidx.compose.ui.geometry.CornerRadius
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.PathEffect
import androidx.compose.ui.graphics.asImageBitmap
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import com.kodosi.mobile.R
import com.kodosi.mobile.canvas.CanvasItem
import com.kodosi.mobile.canvas.CanvasStore
import com.kodosi.mobile.scale
import com.kodosi.mobile.ui.Elevation
import com.kodosi.mobile.ui.FileIcon
import com.kodosi.mobile.ui.KodosiTheme
import com.kodosi.mobile.ui.KodosiType
import com.kodosi.mobile.ui.OneLine
import com.kodosi.mobile.ui.Radius
import com.kodosi.mobile.ui.raised
import com.kodosi.mobile.ui.reducedMotion
import com.kodosi.mobile.ui.rememberTouch
import java.io.File
import java.nio.ByteBuffer
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext

@Composable
internal fun CanvasShelf(
    files: List<CanvasItem>,
    store: CanvasStore,
    session: String,
    choose: (CanvasItem) -> Unit,
    actions: (CanvasItem) -> Unit
) {
    LazyVerticalGrid(
        GridCells.Adaptive(104.dp),
        Modifier.fillMaxSize().padding(horizontal = 16.dp, vertical = 18.dp),
        horizontalArrangement = Arrangement.spacedBy(14.dp),
        verticalArrangement = Arrangement.spacedBy(16.dp)
    ) {
        items(files.asReversed(), key = { it.key }) { file ->
            CanvasCard(file, store.files.stored(session, file), { choose(file) }, { actions(file) })
        }
    }
}

/** A file as a small sheet with its name, which lifts under a pointer. */
@Composable
private fun CanvasCard(file: CanvasItem, content: ByteArray?, choose: () -> Unit, actions: () -> Unit) {
    val touch = rememberTouch()
    Column(
        Modifier.wrapContentWidth().widthIn(max = 120.dp)
            .combinedClickable(touch.source, null, role = Role.Button, onLongClick = actions, onClick = choose),
        horizontalAlignment = Alignment.CenterHorizontally,
        verticalArrangement = Arrangement.spacedBy(8.dp)
    ) {
        CardSheet(file, content, lifted = touch.hovered || touch.focused)
        Column(horizontalAlignment = Alignment.CenterHorizontally, verticalArrangement = Arrangement.spacedBy(2.dp)) {
            val colors = KodosiTheme.colors
            Text(
                file.name,
                style = KodosiType.footnote.copy(fontWeight = FontWeight.Medium),
                color = if (file.missing) colors.inkFaint else colors.ink,
                maxLines = 1,
                textAlign = TextAlign.Center,
                overflow = TextOverflow.MiddleEllipsis
            )
            val size = Formatter.formatShortFileSize(LocalContext.current, file.bytes)
            val ending = file.name.substringAfterLast('.', "").uppercase()
            val about = when {
                file.missing -> stringResource(R.string.file_unavailable)
                ending.isEmpty() -> size
                else -> "$ending \u00b7 $size"
            }
            OneLine(about, KodosiType.caption, colors.inkFaint)
        }
    }
}

/** What the file shows of itself. A file that is gone leaves a dashed outline. */
@Composable
private fun CardSheet(file: CanvasItem, content: ByteArray?, lifted: Boolean) {
    val colors = KodosiTheme.colors
    val shape = RoundedCornerShape(Radius.md)
    val cache = LocalContext.current.cacheDir
    val lift by animateFloatAsState(
        if (lifted) 1f else 0f,
        if (reducedMotion()) snap() else spring(dampingRatio = 0.8f, stiffness = 420f),
        label = "file lift"
    )
    var preview by remember(file.key) { mutableStateOf<ShelfPreview?>(null) }
    LaunchedEffect(file.revision, content) {
        preview = content?.let { withContext(Dispatchers.IO) { shelfPreview(it, file.kind, cache) } }
    }
    val elevation = if (lifted) Elevation.LIFTED else Elevation.RESTING
    Box(
        Modifier.fillMaxWidth().height(76.dp).graphicsLayer {
            translationY = -2.dp.toPx() * lift
            rotationZ = -1.2f * lift
        }.then(
            if (file.missing) {
                Modifier.dashedOutline(colors.hairline)
            } else {
                Modifier.raised(colors, shape, fill = colors.lifted, elevation = elevation)
            }
        ).clip(shape),
        contentAlignment = Alignment.Center
    ) {
        when (val shown = preview) {
            is ShelfPreview.Picture -> Image(
                shown.bitmap.asImageBitmap(),
                null,
                Modifier.fillMaxSize(),
                contentScale = ContentScale.Crop
            )

            is ShelfPreview.Title -> TitledSheet(shown.title)

            null -> FileIcon(file.name, file.kind, missing = file.missing)
        }
    }
}

private fun Modifier.dashedOutline(color: Color) = drawWithContent {
    drawContent()
    val dashes = PathEffect.dashPathEffect(floatArrayOf(5.dp.toPx(), 4.dp.toPx()))
    drawRoundRect(
        color,
        cornerRadius = CornerRadius(Radius.md.toPx()),
        style = Stroke(1.5.dp.toPx(), pathEffect = dashes)
    )
}

/** A page by its title, over lines that stand for its words. */
@Composable
private fun TitledSheet(title: String) = Column(
    Modifier.fillMaxSize().padding(9.dp),
    verticalArrangement = Arrangement.spacedBy(5.dp)
) {
    val colors = KodosiTheme.colors
    Text(
        title,
        style = KodosiType.caption.copy(fontWeight = FontWeight.Bold),
        color = colors.ink,
        maxLines = 2,
        overflow = TextOverflow.Ellipsis
    )
    listOf(0.92f, 0.8f, 0.86f, 0.5f).forEach {
        Box(Modifier.fillMaxWidth(it).height(3.dp).background(colors.inkFaint.copy(alpha = 0.35f), CircleShape))
    }
}

private sealed interface ShelfPreview {
    data class Picture(val bitmap: Bitmap) : ShelfPreview
    data class Title(val title: String) : ShelfPreview
}

private fun shelfPreview(content: ByteArray, kind: CanvasItem.Kind, directory: File): ShelfPreview? = runCatching {
    when (kind) {
        CanvasItem.Kind.PICTURE -> ShelfPreview.Picture(
            ImageDecoder.decodeBitmap(
                ImageDecoder.createSource(ByteBuffer.wrap(content))
            ) { decoder, info, _ ->
                decoder.scale(info.size, 360f / maxOf(info.size.width, info.size.height))
            }
        )

        CanvasItem.Kind.PDF -> {
            val file = File.createTempFile("canvas-preview-", ".pdf", directory)
            try {
                file.writeBytes(content)
                pdfPage(file, 0, side = 360f)?.let { (picture) -> ShelfPreview.Picture(picture) }
            } finally {
                file.delete()
            }
        }

        CanvasItem.Kind.PAGE -> {
            val head = content.decodeToString(endIndex = minOf(content.size, 64 * 1024))
            listOf("title", "h1").firstNotNullOfOrNull { tag ->
                Regex("<$tag\\b[^>]*>(.*?)</$tag>", setOf(RegexOption.IGNORE_CASE, RegexOption.DOT_MATCHES_ALL))
                    .find(head)?.groupValues?.get(1)?.let {
                        Html.fromHtml(it, Html.FROM_HTML_MODE_LEGACY).toString().replace(Regex("\\s+"), " ")
                            .trim().take(240).takeIf(String::isNotEmpty)
                    }
            }?.let { ShelfPreview.Title(it) }
        }

        else -> null
    }
}.getOrNull()
