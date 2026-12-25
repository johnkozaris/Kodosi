package com.kodosi.mobile.ui

import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.defaultMinSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.selection.selectable
import androidx.compose.foundation.selection.toggleable
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.BasicTextField
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.text.input.InputTransformation
import androidx.compose.foundation.text.input.KeyboardActionHandler
import androidx.compose.foundation.text.input.TextFieldBuffer
import androidx.compose.foundation.text.input.TextFieldLineLimits
import androidx.compose.foundation.text.input.TextFieldState
import androidx.compose.foundation.text.input.delete
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.SolidColor
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.graphics.shadow.Shadow
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.selected
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.DpOffset
import androidx.compose.ui.unit.IntOffset
import androidx.compose.ui.unit.dp
import com.kodosi.mobile.runtime.clippedUtf8

@Composable
fun KodosiField(
    state: TextFieldState,
    modifier: Modifier = Modifier,
    label: String? = null,
    placeholder: String? = null,
    enabled: Boolean = true,
    lineLimits: TextFieldLineLimits = TextFieldLineLimits.Default,
    textStyle: TextStyle = KodosiType.body,
    keyboardOptions: KeyboardOptions = KeyboardOptions.Default,
    onKeyboardAction: KeyboardActionHandler? = null,
    inputTransformation: InputTransformation? = null,
    compact: Boolean = false,
    leading: (@Composable () -> Unit)? = null
) {
    val colors = KodosiTheme.colors
    val touch = rememberTouch()
    val shape = RoundedCornerShape(if (compact) Radius.sm else Radius.control)
    Column(modifier, verticalArrangement = Arrangement.spacedBy(6.dp)) {
        if (label != null) {
            Text(
                label,
                style = KodosiType.footnote,
                color = colors.inkMuted,
                modifier = Modifier.clearAndSetSemantics {}
            )
        }
        BasicTextField(
            state,
            enabled = enabled,
            lineLimits = lineLimits,
            inputTransformation = inputTransformation,
            textStyle = textStyle.copy(color = if (enabled) colors.ink else colors.inkFaint),
            cursorBrush = SolidColor(colors.accent),
            interactionSource = touch.source,
            keyboardOptions = keyboardOptions,
            onKeyboardAction = onKeyboardAction,
            modifier = Modifier.fillMaxWidth().defaultMinSize(minHeight = if (compact) 34.dp else 48.dp)
                .well(colors, shape)
                .ring(touch.focused, shape)
                .padding(horizontal = 12.dp, vertical = if (compact) 8.dp else 12.dp)
                .semantics { (label ?: placeholder)?.let { contentDescription = it } },
            decorator = { input ->
                SpacedRow(10.dp) {
                    leading?.invoke()
                    Box(Modifier.weight(1f)) {
                        if (state.text.isEmpty() && placeholder != null) {
                            val lines = if (lineLimits == TextFieldLineLimits.SingleLine) 1 else Int.MAX_VALUE
                            Text(
                                placeholder,
                                style = textStyle,
                                color = colors.inkMuted,
                                maxLines = lines,
                                overflow = TextOverflow.Ellipsis
                            )
                        }
                        input()
                    }
                }
            }
        )
    }
}

class Utf8Limit(private val bytes: Int) : InputTransformation {
    override fun TextFieldBuffer.transformInput() {
        val kept = asCharSequence().toString().clippedUtf8(bytes).length
        if (kept < length) delete(kept, length)
    }
}

@Composable
fun KodosiSwitch(checked: Boolean, onCheckedChange: (Boolean) -> Unit, label: String, enabled: Boolean = true) {
    val colors = KodosiTheme.colors
    val touch = rememberTouch()
    val position by animateFloatAsState(if (checked) 1f else 0f, snappy(), label = "switch")
    Box(
        Modifier.defaultMinSize(minWidth = 48.dp, minHeight = 48.dp).semantics { contentDescription = label }
            .toggleable(checked, touch.source, null, enabled, Role.Switch, onCheckedChange),
        contentAlignment = Alignment.Center
    ) {
        Box(
            Modifier.size(46.dp, 28.dp).graphicsLayer { alpha = if (enabled) 1f else 0.45f }
                .well(colors, CircleShape)
                .background(if (checked) colors.accent else Color.Transparent, CircleShape)
                .ring(touch.focused, CircleShape, colors.accentStrong),
            contentAlignment = Alignment.CenterStart
        ) {
            Box(
                Modifier.offset { IntOffset((2.dp + 18.dp * position).roundToPx(), 0) }.size(24.dp)
                    .then(
                        if (colors.paper) {
                            Modifier.border(1.dp, colors.hairline, CircleShape)
                        } else {
                            Modifier.dropShadow(
                                CircleShape,
                                Shadow(1.5.dp, Color.Black.copy(alpha = 0.25f), offset = DpOffset(0.dp, 1.dp))
                            )
                        }
                    )
                    .background(Color.White, CircleShape)
            )
        }
    }
}

/** One of a few things to choose from, side by side. */
@Composable
fun ChoicePill(
    label: String,
    selected: Boolean,
    enabled: Boolean,
    choose: () -> Unit,
    modifier: Modifier = Modifier,
    mark: @Composable () -> Unit
) {
    val colors = KodosiTheme.colors
    val touch = rememberTouch()
    SpacedRow(
        8.dp,
        modifier
            .selectable(selected, touch.source, null, enabled, Role.RadioButton, choose)
            .sinking(touch.pressed)
            .then(
                if (selected) {
                    Modifier.raised(colors, CircleShape, fill = colors.lifted)
                } else {
                    Modifier.well(colors, CircleShape)
                }
            )
            .ring(touch.focused || (touch.pressed && colors.paper), CircleShape, colors.accentStrong)
            .defaultMinSize(minHeight = 38.dp).padding(start = 8.dp, end = 13.dp, top = 4.dp, bottom = 4.dp)
    ) {
        mark()
        OneLine(
            label,
            KodosiType.subhead,
            if (selected) colors.ink else colors.inkMuted,
            Modifier.weight(1f, fill = false)
        )
        if (selected) AppIcon(AppSymbol.CHECK, Modifier.size(10.dp), tint = colors.accentStrong)
    }
}

@Composable
fun CheckRow(
    title: String,
    checked: Boolean,
    change: (Boolean) -> Unit,
    enabled: Boolean,
    modifier: Modifier = Modifier,
    subtitle: String? = null,
    leading: (@Composable () -> Unit)? = null
) {
    val colors = KodosiTheme.colors
    val touch = rememberTouch()
    Box(
        modifier.fillMaxWidth()
            .background(if (touch.lit) colors.lifted else Color.Transparent, RoundedCornerShape(Radius.sm))
            .toggleable(checked, touch.source, null, enabled, Role.Checkbox, change)
    ) {
        ListLine(title, subtitle = subtitle, leading = leading) {
            val shape = RoundedCornerShape(5.dp)
            Box(
                Modifier.size(20.dp).well(colors, shape)
                    .background(if (checked) colors.accent else Color.Transparent, shape)
                    .ring(touch.focused, shape, colors.accentStrong),
                contentAlignment = Alignment.Center
            ) {
                if (checked) AppIcon(AppSymbol.CHECK, Modifier.size(12.dp), tint = colors.onAccent)
            }
        }
    }
}
