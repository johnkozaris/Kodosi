package com.kodosi.mobile.ui

import androidx.compose.animation.AnimatedContent
import androidx.compose.animation.AnimatedVisibility
import androidx.compose.animation.SizeTransform
import androidx.compose.animation.core.CubicBezierEasing
import androidx.compose.animation.core.FiniteAnimationSpec
import androidx.compose.animation.core.snap
import androidx.compose.animation.core.spring
import androidx.compose.animation.core.tween
import androidx.compose.animation.expandVertically
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.animation.scaleIn
import androidx.compose.animation.scaleOut
import androidx.compose.animation.shrinkVertically
import androidx.compose.animation.togetherWith
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.SideEffect
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.unit.IntSize

@Composable
fun reducedMotion(): Boolean = LocalReducedMotion.current

@Composable
internal fun powerSaving(): Boolean = LocalPowerSaving.current

@Composable
fun Still(content: @Composable () -> Unit) {
    CompositionLocalProvider(LocalReducedMotion provides true, content = content)
}

private val FadeEasing = CubicBezierEasing(0.23f, 1f, 0.32f, 1f)

@Composable
fun <T> fade(): FiniteAnimationSpec<T> = if (reducedMotion()) snap() else tween(200, easing = FadeEasing)

@Composable
fun <T> snappy(): FiniteAnimationSpec<T> =
    if (reducedMotion()) snap() else spring(dampingRatio = 0.8f, stiffness = 620f)

/** `still` opens it at once, for a scroll that needs the final size. */
@Composable
fun Unfolding(
    visible: Boolean,
    modifier: Modifier = Modifier,
    still: Boolean = false,
    content: @Composable () -> Unit
) {
    val fading = if (still) snap() else fade<Float>()
    val sizing = if (still) snap() else fade<IntSize>()
    AnimatedVisibility(
        visible,
        modifier,
        enter = fadeIn(fading) + expandVertically(sizing),
        exit = fadeOut(fading) + shrinkVertically(sizing),
        label = "unfolding"
    ) { content() }
}

/** Keeps the last value in view while it folds away. */
@Composable
fun <T : Any> Unfolding(value: T?, modifier: Modifier = Modifier, content: @Composable (T) -> Unit) {
    val last = remember { mutableStateOf(value) }
    SideEffect { if (value != null) last.value = value }
    Unfolding(value != null, modifier) { (value ?: last.value)?.let { content(it) } }
}

/** Fades from one content to the next. It has the size of the next one at once, unless [sizing] leads there. */
@Composable
fun <T> Fading(
    content: T,
    modifier: Modifier = Modifier,
    align: Alignment = Alignment.TopStart,
    sizing: FiniteAnimationSpec<IntSize>? = null,
    key: (T) -> Any? = { it },
    draw: @Composable (T) -> Unit
) {
    val fading = fade<Float>()
    AnimatedContent(
        content,
        modifier,
        transitionSpec = {
            fadeIn(fading) togetherWith fadeOut(fading) using sizing?.let { SizeTransform(clip = false) { _, _ -> it } }
        },
        contentAlignment = align,
        contentKey = key,
        label = "fading"
    ) { draw(it) }
}

/** The next sign pops up where the last one was. */
@Composable
fun <T> Popping(
    sign: T,
    modifier: Modifier = Modifier,
    from: Float = 0.6f,
    key: (T) -> Any? = { it },
    draw: @Composable (T) -> Unit
) {
    val fading = fade<Float>()
    val popping = snappy<Float>()
    val sizing = snappy<IntSize>()
    AnimatedContent(
        sign,
        modifier,
        transitionSpec = {
            (fadeIn(fading) + scaleIn(popping, from)) togetherWith (fadeOut(fading) + scaleOut(popping, from)) using
                SizeTransform(clip = false) { _, _ -> sizing }
        },
        contentKey = key,
        label = "popping"
    ) { draw(it) }
}
