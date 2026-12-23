package com.kodosi.mobile.ui

import android.os.SystemClock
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
import androidx.compose.ui.geometry.CornerRadius
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.SolidColor
import androidx.compose.ui.graphics.StrokeCap
import androidx.compose.ui.graphics.drawscope.DrawScope
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.graphics.drawscope.scale
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.LocalLifecycleOwner
import com.kodosi.mobile.R
import com.kodosi.mobile.sessions.StatusForm
import kotlinx.coroutines.delay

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

@Composable
fun StatusSign(form: StatusForm, size: Dp, modifier: Modifier = Modifier) {
    val colors = KodosiTheme.colors
    val label = stringResource(
        when (form) {
            StatusForm.CHANGED -> R.string.sign_changed
            StatusForm.HAND -> R.string.sign_hand
            StatusForm.QUESTION -> R.string.sign_question
            StatusForm.KEY -> R.string.sign_key
            StatusForm.DONE -> R.string.sign_done
            StatusForm.FAILED -> R.string.sign_failed
        }
    )
    val area = modifier.size(size + 5.dp).semantics { contentDescription = label }
    val (symbol, tint) = when (form) {
        StatusForm.CHANGED -> {
            val sign = rememberSignNode()
            if (signsMove()) SignSteps { sign.fade(breathAlpha(it)) } else SideEffect { sign.fade(1f) }
            Spacer(area.sign(sign) { drawCircle(colors.accent, radius = size.toPx() * 0.31f) })
            return
        }

        StatusForm.HAND -> AppSymbol.WAVE to colors.accent

        StatusForm.QUESTION -> AppSymbol.ASK to colors.accent

        StatusForm.KEY -> AppSymbol.KEY to colors.accent

        StatusForm.DONE -> AppSymbol.CHECK to colors.ready

        StatusForm.FAILED -> AppSymbol.WARNING to colors.caution
    }
    Box(area, contentAlignment = Alignment.Center) { AppIcon(symbol, Modifier.size(size), tint = tint, solid = true) }
}

@Composable
internal fun WorkingLight(colors: KodosiColors, size: Dp, modifier: Modifier) {
    val moving = signsMove()
    val sign = rememberSignNode()
    if (moving) SignSteps { sign.turn(360f * it) } else SideEffect { sign.turn(0f) }
    Spacer(
        modifier
            .clip(RoundedCornerShape(size * 0.3f))
            .sign(sign, reach = size * 0.21f) {
                val width = (size * 0.07f).toPx().coerceAtLeast(1.5.dp.toPx())
                val light = if (moving) {
                    val glow = colors.glowOrange
                    Brush.sweepGradient(listOf(Color.Transparent, glow.copy(alpha = 0.2f), glow, Color.Transparent))
                } else {
                    SolidColor(colors.glowOrange)
                }
                drawRoundRect(light, cornerRadius = CornerRadius((size * 0.3f).toPx()), style = Stroke(width * 2))
            }
    )
}
