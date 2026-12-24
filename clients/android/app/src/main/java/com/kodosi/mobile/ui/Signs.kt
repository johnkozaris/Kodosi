package com.kodosi.mobile.ui

import android.graphics.RenderNode
import android.os.SystemClock
import android.view.Choreographer
import android.view.View
import androidx.annotation.StringRes
import androidx.compose.animation.core.Animatable
import androidx.compose.animation.core.EaseOut
import androidx.compose.animation.core.FastOutSlowInEasing
import androidx.compose.animation.core.repeatable
import androidx.compose.animation.core.tween
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.requiredSize
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.wrapContentSize
import androidx.compose.foundation.progressSemantics
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.SideEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.MotionDurationScale
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.drawBehind
import androidx.compose.ui.draw.drawWithCache
import androidx.compose.ui.geometry.CornerRadius
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Rect
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Canvas as ComposeCanvas
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.Paint
import androidx.compose.ui.graphics.SolidColor
import androidx.compose.ui.graphics.StrokeCap
import androidx.compose.ui.graphics.drawscope.CanvasDrawScope
import androidx.compose.ui.graphics.drawscope.DrawScope
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.graphics.drawscope.drawIntoCanvas
import androidx.compose.ui.graphics.drawscope.inset
import androidx.compose.ui.graphics.drawscope.scale
import androidx.compose.ui.graphics.drawscope.withTransform
import androidx.compose.ui.graphics.nativeCanvas
import androidx.compose.ui.platform.LocalView
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.compose.LocalLifecycleOwner
import androidx.lifecycle.repeatOnLifecycle
import com.kodosi.mobile.R
import com.kodosi.mobile.sessions.SessionSign
import kotlin.coroutines.resume
import kotlin.math.ceil
import kotlin.math.roundToInt
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.delay
import kotlinx.coroutines.suspendCancellableCoroutine
import kotlinx.coroutines.withContext

@Composable
private fun signsMove(): Boolean = !reducedMotion() && !powerSaving()

@Composable
private fun SignSteps(step: (phase: Float) -> Unit) {
    val stepping by rememberUpdatedState(step)
    val lifecycle = LocalLifecycleOwner.current.lifecycle
    SideEffect { stepping(signPhaseAt(SystemClock.uptimeMillis(), SIGN_STEP_MILLIS)) }
    LaunchedEffect(lifecycle) {
        val scale = coroutineContext[MotionDurationScale]?.scaleFactor ?: 1f
        val millis = (SIGN_STEP_MILLIS * scale).toLong().coerceAtLeast(1)
        lifecycle.whileShown {
            while (true) {
                delay(millis - SystemClock.uptimeMillis() % millis)
                displayFrameMillis()
                stepping(signPhaseAt(SystemClock.uptimeMillis(), millis))
            }
        }
    }
}

private fun signPhaseAt(now: Long, step: Long): Float = (now / step % SIGN_STEPS) / SIGN_STEPS.toFloat()

private fun breathAlpha(phase: Float): Float =
    0.45f + 0.55f * FastOutSlowInEasing.transform(if (phase < 0.5f) phase * 2 else (1 - phase) * 2)

private const val SIGN_STEPS = 32

private const val SIGN_STEP_MILLIS = 2400L / SIGN_STEPS

private const val BREATHS = 3

private const val SPIN_MILLIS = 800L

private const val SPIN_REST_MILLIS = 28L

@Composable
fun KodosiSpinner(modifier: Modifier = Modifier) {
    val colors = KodosiTheme.colors
    val sign = rememberSignNode()
    if (signsMove()) SpinnerSteps(sign) else SideEffect { sign.turn(0f) }
    Spacer(
        modifier
            .size(14.dp)
            .progressSemantics()
            .drawBehind { spinnerArc(colors.hairline, 360f) }
            .sign(sign) { spinnerArc(colors.accent, 100.8f) }
    )
}

private fun DrawScope.spinnerArc(color: Color, sweep: Float) {
    val stroke = Stroke(1.5.dp.toPx(), cap = StrokeCap.Round)
    val inset = stroke.width / 2
    val diameter = Size(size.width - stroke.width, size.height - stroke.width)
    drawArc(color, 0f, sweep, false, Offset(inset, inset), diameter, style = stroke)
}

@Composable
private fun SpinnerSteps(sign: SignNode) {
    val lifecycle = LocalLifecycleOwner.current.lifecycle
    LaunchedEffect(sign, lifecycle) {
        val scale = coroutineContext[MotionDurationScale]?.scaleFactor ?: 1f
        val period = (SPIN_MILLIS * scale).toLong().coerceAtLeast(1)
        lifecycle.whileShown {
            val start = displayFrameMillis()
            while (true) {
                sign.turn(360f * ((displayFrameMillis() - start) % period) / period)
                delay(SPIN_REST_MILLIS)
            }
        }
    }
}

private fun SignNode.breathe(phase: Float) = breathe(1f + 1.4f * phase, 1f - phase)

@Composable
fun BreathingDot(color: Color, modifier: Modifier = Modifier) {
    val still = reducedMotion() || powerSaving()
    val sign = rememberSignNode()
    val breath = remember { Animatable(1f) }
    SideEffect { sign.breathe(breath.value) }
    LaunchedEffect(sign, still) {
        breath.snapTo(if (still) 1f else 0f)
        sign.breathe(breath.value)
        if (!still) breath.animateTo(1f, repeatable(BREATHS, tween(1600, easing = EaseOut))) { sign.breathe(value) }
    }
    Box(modifier.size(7.dp).drawBehind { drawCircle(color) }, contentAlignment = Alignment.Center) {
        Spacer(
            Modifier
                .wrapContentSize(unbounded = true)
                .requiredSize(21.dp)
                .sign(sign) { drawCircle(color.copy(alpha = 0.55f), 3.5.dp.toPx(), style = Stroke(1.5.dp.toPx())) }
        )
    }
}

val SessionSign.words: Int
    @StringRes get() = when (this) {
        SessionSign.CHANGED -> R.string.sign_changed
        SessionSign.HAND -> R.string.sign_hand
        SessionSign.QUESTION -> R.string.sign_question
        SessionSign.KEY -> R.string.sign_key
        SessionSign.DONE -> R.string.sign_done
        SessionSign.FAILED -> R.string.sign_failed
    }

@Composable
fun StatusSign(form: SessionSign, size: Dp, modifier: Modifier = Modifier) {
    val colors = KodosiTheme.colors
    val label = stringResource(form.words)
    val area = modifier.size(size + 5.dp).semantics { contentDescription = label }
    val (symbol, tint) = when (form) {
        SessionSign.CHANGED -> {
            val sign = rememberSignNode()
            if (signsMove()) SignSteps { sign.fade(breathAlpha(it)) } else SideEffect { sign.fade(1f) }
            Spacer(area.sign(sign) { drawCircle(colors.accent, radius = size.toPx() * 0.31f) })
            return
        }

        SessionSign.HAND -> AppSymbol.WAVE to colors.accent

        SessionSign.QUESTION -> AppSymbol.ASK to colors.accent

        SessionSign.KEY -> AppSymbol.KEY to colors.accent

        SessionSign.DONE -> AppSymbol.CHECK to colors.ready

        SessionSign.FAILED -> AppSymbol.WARNING to colors.caution
    }
    Box(area, contentAlignment = Alignment.Center) { AppIcon(symbol, Modifier.size(size), tint = tint, solid = true) }
}

/** Light that turns around something at work, inside its edge. */
@Composable
internal fun WorkingLight(
    light: Color,
    size: Dp,
    modifier: Modifier = Modifier,
    corner: Dp = size * 0.3f,
    line: Dp = maxOf(size * 0.07f, 1.5.dp)
) {
    val moving = signsMove()
    val sign = rememberSignNode()
    if (moving) SignSteps { sign.turn(360f * it) } else SideEffect { sign.turn(0f) }
    Spacer(
        modifier
            .size(size)
            .clip(RoundedCornerShape(corner))
            .sign(sign, reach = size * 0.21f) {
                val brush = if (moving) {
                    Brush.sweepGradient(listOf(Color.Transparent, light.copy(alpha = 0.2f), light, Color.Transparent))
                } else {
                    SolidColor(light)
                }
                drawRoundRect(brush, cornerRadius = CornerRadius(corner.toPx()), style = Stroke(line.toPx() * 2))
            }
    )
}

// Compose layers do not clip damage rects, so the indicator animates in a fixed-size RenderNode frame instead.
internal class SignNode(private val view: View) {
    val frame = RenderNode("sign frame")
    val node = RenderNode("sign").apply { setHasOverlappingRendering(false) }

    fun turn(degrees: Float) = show(node.setRotationZ(degrees))

    fun fade(alpha: Float) = show(node.setAlpha(alpha))

    fun breathe(scale: Float, alpha: Float) =
        show(node.setScaleX(scale) or node.setScaleY(scale) or node.setAlpha(alpha))

    private fun show(changed: Boolean) {
        if (changed) view.parent?.onDescendantInvalidated(view, view)
    }
}

@Composable
internal fun rememberSignNode(): SignNode {
    val view = LocalView.current
    val sign = remember(view) { SignNode(view) }
    DisposableEffect(sign) {
        onDispose {
            sign.frame.discardDisplayList()
            sign.node.discardDisplayList()
        }
    }
    return sign
}

internal fun Modifier.sign(sign: SignNode, reach: Dp = 0.dp, draw: DrawScope.() -> Unit): Modifier = drawWithCache {
    val node = sign.node
    val pad = ceil(reach.toPx()).toInt()
    val width = size.width.roundToInt()
    val height = size.height.roundToInt()
    node.setPosition(-pad, -pad, width + pad, height + pad)
    val recording = node.beginRecording()
    try {
        val area = Size((width + 2 * pad).toFloat(), (height + 2 * pad).toFloat())
        CanvasDrawScope().draw(this, layoutDirection, ComposeCanvas(recording), area) {
            inset(pad.toFloat()) { draw() }
        }
    } finally {
        node.endRecording()
    }
    sign.frame.setPosition(0, 0, width, height)
    sign.frame.beginRecording().apply { drawRenderNode(node) }
    sign.frame.endRecording()
    val bounds = Rect(-pad.toFloat(), -pad.toFloat(), (width + pad).toFloat(), (height + pad).toFloat())
    onDrawBehind {
        drawIntoCanvas { canvas ->
            if (canvas.nativeCanvas.isHardwareAccelerated) {
                canvas.nativeCanvas.drawRenderNode(sign.frame)
            } else {
                withTransform({
                    clipRect()
                    rotate(node.rotationZ)
                    scale(node.scaleX, node.scaleY)
                }) {
                    canvas.saveLayer(bounds, Paint().apply { alpha = node.alpha })
                    draw()
                    canvas.restore()
                }
            }
        }
    }
}

internal suspend fun Lifecycle.whileShown(steps: suspend CoroutineScope.() -> Unit) =
    repeatOnLifecycle(Lifecycle.State.STARTED) { withContext(Dispatchers.Main.immediate, steps) }

internal suspend fun displayFrameMillis(): Long = suspendCancellableCoroutine { waiting ->
    val choreographer = Choreographer.getInstance()
    val frame = Choreographer.FrameCallback { nanos -> waiting.resume(nanos / 1_000_000) }
    choreographer.postFrameCallback(frame)
    waiting.invokeOnCancellation { choreographer.removeFrameCallback(frame) }
}
