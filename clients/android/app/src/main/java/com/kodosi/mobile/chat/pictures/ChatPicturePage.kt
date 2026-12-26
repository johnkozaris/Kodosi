package com.kodosi.mobile.chat.pictures

import androidx.compose.animation.Crossfade
import androidx.compose.foundation.Image
import androidx.compose.foundation.gestures.detectTapGestures
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.asPaddingValues
import androidx.compose.foundation.layout.calculateEndPadding
import androidx.compose.foundation.layout.calculateStartPadding
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.safeDrawing
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.SideEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.geometry.Rect
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.ImageBitmap
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.LocalLayoutDirection
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.unit.dp
import com.kodosi.mobile.R
import com.kodosi.mobile.chat.ChatPicture
import com.kodosi.mobile.chat.SessionChat
import com.kodosi.mobile.ui.AppIcon
import com.kodosi.mobile.ui.AppSymbol
import com.kodosi.mobile.ui.Elevation
import com.kodosi.mobile.ui.KodosiTheme
import com.kodosi.mobile.ui.Radius
import com.kodosi.mobile.ui.fade
import com.kodosi.mobile.ui.raised
import com.kodosi.mobile.ui.snappy
import kotlin.math.roundToInt

@Composable
internal fun PicturePage(
    chat: SessionChat,
    viewed: ViewedPicture,
    current: Boolean,
    motion: ViewerMotion,
    arrived: () -> Unit
) {
    val colors = KodosiTheme.colors
    val name = viewed.picture.name
    val words = viewed.words.ifEmpty { stringResource(R.string.chat_picture) }
    val zoom = remember(name) { PageZoom() }
    val scope = rememberCoroutineScope()
    val zooming = snappy<Float>()
    val fading = fade<Float>()
    LaunchedEffect(current) { if (!current) zoom.reset() }
    val room = pictureRoom(captioned = viewed.words.isNotEmpty())
    val layout = LocalLayoutDirection.current
    BoxWithConstraints(
        Modifier.fillMaxSize()
            .pointerInput(zoom) { detectTapGestures(onDoubleTap = { at -> zoom.toggle(at, scope) }) }
            .pointerInput(zoom, motion) { pictureGestures(zoom, motion) }
    ) {
        val area = with(LocalDensity.current) {
            Rect(
                room.calculateLeftPadding(layout).toPx(),
                room.calculateTopPadding().toPx(),
                constraints.maxWidth - room.calculateRightPadding(layout).toPx(),
                constraints.maxHeight - room.calculateBottomPadding().toPx()
            )
        }
        val small = shownPicture(chat, PictureKey(name, small = true, Int.MAX_VALUE, Int.MAX_VALUE, fills = false))
        val full = if (current) {
            val box = Size(constraints.maxWidth.toFloat(), constraints.maxHeight.toFloat()) * TAP_ZOOM
            val key = PictureKey(name, small = false, box.width.roundToInt(), box.height.roundToInt(), fills = true)
            shownPicture(chat, key)
        } else {
            PictureShown()
        }
        val arriving by rememberUpdatedState(arrived)
        LaunchedEffect(full.image != null) { if (full.image != null) arriving() }
        val shown = full.image ?: small.image
        val fit = fitted(viewed.picture, shown, area.size)
        SideEffect {
            zoom.area = area
            zoom.fit = fit
            zoom.natural = viewed.picture.width / fit.width
            zoom.spec = zooming
        }
        val shape = RoundedCornerShape(Radius.md)
        Box(Modifier.fillMaxSize().padding(room), contentAlignment = Alignment.Center) {
            Box(
                Modifier.size(with(LocalDensity.current) { fit.toDpSize() })
                    .graphicsLayer {
                        scaleX = zoom.scale
                        scaleY = zoom.scale
                        translationX = zoom.offset.x
                        translationY = zoom.offset.y
                    }
                    .raised(colors, shape, fill = colors.surface, Elevation.FLOATING)
                    .clip(shape),
                contentAlignment = Alignment.Center
            ) {
                Crossfade(shown, animationSpec = fading, label = "picture") { image ->
                    when {
                        image != null -> Image(image, words, Modifier.fillMaxSize(), contentScale = ContentScale.Fit)

                        small.lost && full.lost ->
                            Box(Modifier.fillMaxSize(), contentAlignment = Alignment.Center) {
                                AppIcon(AppSymbol.PICTURE, Modifier.size(28.dp), tint = colors.inkMuted)
                            }
                    }
                }
            }
        }
    }
}

@Composable
private fun pictureRoom(captioned: Boolean): PaddingValues {
    val bars = WindowInsets.safeDrawing.asPaddingValues()
    val layout = LocalLayoutDirection.current
    return PaddingValues(
        start = bars.calculateStartPadding(layout) + SIDE_ROOM,
        top = bars.calculateTopPadding() + KEYS_ROOM,
        end = bars.calculateEndPadding(layout) + SIDE_ROOM,
        bottom = bars.calculateBottomPadding() + BOTTOM_ROOM + if (captioned) CAPTION_ROOM else 0.dp
    )
}

private fun fitted(picture: ChatPicture, shown: ImageBitmap?, room: Size): Size {
    val known = picture.width > 0 && picture.height > 0
    val shape = when {
        known -> Size(picture.width.toFloat(), picture.height.toFloat())
        shown != null -> Size(shown.width.toFloat(), shown.height.toFloat())
        else -> return Size(room.minDimension / 2, room.minDimension / 2)
    }
    val scale = minOf(room.width / shape.width, room.height / shape.height, if (known) MOST_GROWTH else Float.MAX_VALUE)
    return Size(shape.width * scale, shape.height * scale)
}

private const val MOST_GROWTH = 2f

private val CAPTION_ROOM = 76.dp

private val SIDE_ROOM = 8.dp
