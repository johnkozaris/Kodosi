package com.kodosi.mobile.ui

import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.foundation.border
import androidx.compose.foundation.interaction.MutableInteractionSource
import androidx.compose.foundation.interaction.collectIsFocusedAsState
import androidx.compose.foundation.interaction.collectIsHoveredAsState
import androidx.compose.foundation.interaction.collectIsPressedAsState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.Stable
import androidx.compose.runtime.State
import androidx.compose.runtime.getValue
import androidx.compose.runtime.remember
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.Shape
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.graphics.lerp
import androidx.compose.ui.semantics.CustomAccessibilityAction
import androidx.compose.ui.unit.dp

/** What a finger, a mouse or the keyboard does with a control now. */
@Stable
class Touch internal constructor(
    val source: MutableInteractionSource,
    pressed: State<Boolean>,
    hovered: State<Boolean>,
    focused: State<Boolean>
) {
    val pressed by pressed
    val hovered by hovered
    val focused by focused
    val lit: Boolean get() = pressed || hovered || focused
}

@Composable
fun rememberTouch(): Touch {
    val source = remember { MutableInteractionSource() }
    val pressed = source.collectIsPressedAsState()
    val hovered = source.collectIsHoveredAsState()
    val focused = source.collectIsFocusedAsState()
    return remember { Touch(source, pressed, hovered, focused) }
}

/** A held control gets smaller. Paper shows a press with its fill or outline instead. */
@Composable
fun Modifier.sinking(held: Boolean, to: Float = 0.97f): Modifier {
    val scale by animateFloatAsState(if (held && !KodosiTheme.colors.paper) to else 1f, snappy(), label = "press")
    return graphicsLayer {
        scaleX = scale
        scaleY = scale
    }
}

/** What shows under a quiet control that is held or has a pointer over it. */
internal fun KodosiColors.haze(held: Boolean, lit: Boolean): Color = when {
    held -> ink.copy(alpha = 0.13f)
    lit -> ink.copy(alpha = 0.08f)
    else -> Color.Transparent
}

internal val KodosiColors.litLift: Color get() = lerp(lifted, ink, if (isDark) 0.05f else 0.03f)

/** The ring around what holds the focus. */
@Composable
fun Modifier.ring(
    shown: Boolean,
    shape: Shape,
    color: Color = KodosiTheme.colors.accent.copy(alpha = 0.55f)
): Modifier = border(1.5.dp, if (shown) color else Color.Transparent, shape)

/** What a screen reader offers beside the tap. */
internal fun spokenAction(label: String, run: () -> Unit) = CustomAccessibilityAction(label) {
    run()
    true
}
