package com.kodosi.mobile.chat.dock

import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.gestures.detectTapGestures
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.RowScope
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.LocalContentColor
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.CornerRadius
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.graphics.lerp
import androidx.compose.ui.hapticfeedback.HapticFeedbackType
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.layout.SubcomposeLayout
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.LocalHapticFeedback
import androidx.compose.ui.res.pluralStringResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.Constraints
import androidx.compose.ui.unit.IntOffset
import androidx.compose.ui.unit.dp
import androidx.compose.ui.window.Popup
import com.kodosi.mobile.R
import com.kodosi.mobile.chat.ChatControl
import com.kodosi.mobile.chat.ChatFacts
import com.kodosi.mobile.chat.ChatMode
import com.kodosi.mobile.chat.ChatWords
import com.kodosi.mobile.launcher.AgentModels
import com.kodosi.mobile.launcher.effortLabel
import com.kodosi.mobile.ui.AppIcon
import com.kodosi.mobile.ui.AppSymbol
import com.kodosi.mobile.ui.Elevation
import com.kodosi.mobile.ui.KodosiMenu
import com.kodosi.mobile.ui.KodosiTheme
import com.kodosi.mobile.ui.KodosiType
import com.kodosi.mobile.ui.Radius
import com.kodosi.mobile.ui.SpacedRow
import com.kodosi.mobile.ui.bezel
import com.kodosi.mobile.ui.litLift
import com.kodosi.mobile.ui.raised
import com.kodosi.mobile.ui.rememberTouch
import com.kodosi.mobile.ui.snappy
import kotlinx.coroutines.delay

/** Which menu of the keys is open. [show] opens another one, and closes it with null. */
internal class FactsMenus(val open: ChatControl?, val show: (ChatControl?) -> Unit, val agent: @Composable () -> Unit)

@Composable
internal fun ChatFactKeys(
    facts: ChatFacts,
    models: AgentModels?,
    changesAgent: Boolean,
    menus: FactsMenus,
    openSettings: (() -> Unit)?
) {
    SubcomposeLayout { constraints ->
        val form = listOf(FactsForm.WHOLE, FactsForm.SHORT, FactsForm.TIGHT).firstOrNull { form ->
            val width = subcompose(form) { FactsLine(facts, models, form, changesAgent, null, openSettings) }
                .maxOfOrNull { it.measure(Constraints()).width } ?: 0
            width <= constraints.maxWidth
        } ?: FactsForm.LEAST
        val shown = subcompose(Unit) { FactsLine(facts, models, form, changesAgent, menus, openSettings) }
            .map { it.measure(constraints.copy(minWidth = 0, minHeight = 0)) }
        layout(constraints.maxWidth, shown.maxOfOrNull { it.height } ?: 0) {
            shown.forEach { it.placeRelative(0, 0) }
        }
    }
}

@Composable
private fun FactsLine(
    facts: ChatFacts,
    models: AgentModels?,
    form: FactsForm,
    changesAgent: Boolean,
    menus: FactsMenus?,
    openSettings: (() -> Unit)?
) {
    val model = facts.model
    val mode = facts.mode
    Row(verticalAlignment = Alignment.CenterVertically) {
        if (model != null) {
            ChatModelKey(
                models?.models?.firstOrNull { it.id == model }?.label?.takeIf { it.isNotBlank() && it != model }
                    ?: facts.modelName ?: model,
                facts.effort,
                models?.levels(model).orEmpty(),
                mode,
                form,
                changesAgent,
                menus?.open == ChatControl.MODEL,
                { menus?.show(if (it) ChatControl.MODEL else null) },
                menus?.agent,
                if (form == FactsForm.LEAST) Modifier.weight(1f, fill = false) else Modifier
            )
        } else if (mode != null) {
            Tipped(ChatWords.mode(mode)) {
                FactKey(null, open = false) { ChatModeLabel(mode, form == FactsForm.WHOLE, FactWords) }
            }
        }
        if (facts.hasUsage) {
            ChatUsageKey(
                facts,
                form,
                menus?.open == ChatControl.USAGE,
                { menus?.show(if (it) ChatControl.USAGE else null) },
                menus != null
            )
        }
        if (openSettings != null) {
            val words = stringResource(R.string.settings)
            FactKey({
                if (menus != null) {
                    openSettings()
                }
            }, open = false, Modifier.semantics { contentDescription = words }) {
                AppIcon(AppSymbol.SETTINGS, Modifier.size(14.dp), tint = LocalContentColor.current)
            }
        }
        if (facts.background > 0) {
            FactKey(null, open = false) {
                Count(
                    AppSymbol.SYNC,
                    facts.background,
                    pluralStringResource(R.plurals.chat_background_commands, facts.background, facts.background)
                )
            }
        }
    }
}

@Composable
private fun Count(symbol: AppSymbol, count: Int, words: String) {
    val colors = KodosiTheme.colors
    Tipped(words) {
        Row(
            Modifier.clearAndSetSemantics { contentDescription = words },
            verticalAlignment = Alignment.CenterVertically
        ) {
            AppIcon(symbol, Modifier.size(14.dp), tint = colors.inkMuted)
            Spacer(Modifier.width(4.dp))
            Text("$count", style = FactWords, color = colors.inkMuted, maxLines = 1)
        }
    }
}

@Composable
internal fun EffortBars(level: Int, count: Int, modifier: Modifier = Modifier) {
    val colors = KodosiTheme.colors
    val quiet = lerp(colors.surface, colors.ink, 0.2f)
    Canvas(modifier.size(width = (count * 4 - 1.5f).dp, height = 10.dp)) {
        val bar = 2.5.dp.toPx()
        val gap = 1.5.dp.toPx()
        for (index in 0 until count) {
            val height = size.height * (0.35f + 0.65f * index / (count - 1).coerceAtLeast(1))
            drawRoundRect(
                if (index <= level) colors.accent else quiet,
                topLeft = Offset(index * (bar + gap), size.height - height),
                size = Size(bar, height),
                cornerRadius = CornerRadius(bar * 0.4f)
            )
        }
    }
}

@Composable
private fun Tipped(words: String, content: @Composable () -> Unit) {
    val colors = KodosiTheme.colors
    val haptics = LocalHapticFeedback.current
    var shown by remember { mutableStateOf(false) }
    val lift = with(LocalDensity.current) { 34.dp.roundToPx() }
    LaunchedEffect(shown) {
        if (shown) {
            delay(1600)
            shown = false
        }
    }
    Box(
        Modifier.heightIn(min = 36.dp).semantics(mergeDescendants = true) { contentDescription = words }
            .pointerInput(words) {
                detectTapGestures(onLongPress = {
                    haptics.performHapticFeedback(HapticFeedbackType.LongPress)
                    shown = true
                })
            },
        contentAlignment = Alignment.Center
    ) {
        content()
        if (shown) {
            Popup(alignment = Alignment.TopCenter, offset = IntOffset(0, -lift)) {
                Text(
                    words,
                    style = KodosiType.caption,
                    color = colors.ink,
                    maxLines = 1,
                    modifier = Modifier.raised(colors, RoundedCornerShape(Radius.sm), elevation = Elevation.FLOATING)
                        .padding(horizontal = 10.dp, vertical = 6.dp)
                )
            }
        }
    }
}

internal enum class FactsForm {
    WHOLE,

    SHORT,

    TIGHT,

    LEAST
}

internal val FactWords get() = KodosiType.footnote.copy(fontWeight = FontWeight.Medium, fontFeatureSettings = "tnum")

@Composable
internal fun ChatModelKey(
    name: String,
    effort: String?,
    levels: List<String>,
    mode: ChatMode?,
    form: FactsForm,
    changes: Boolean,
    open: Boolean,
    setOpen: (Boolean) -> Unit,
    menu: (@Composable () -> Unit)?,
    modifier: Modifier = Modifier
) {
    if (!changes) {
        FactKey(null, open = false, modifier) { ModelFace(name, effort, levels, mode, form) }
        return
    }
    Box(modifier) {
        FactKey({ setOpen(true) }, open, boxed = true) {
            ModelFace(name, effort, levels, mode, form)
            KeyChevron(open)
        }
        if (menu != null) KodosiMenu(open, { setOpen(false) }) { menu() }
    }
}

@Composable
internal fun FactKey(
    onClick: (() -> Unit)?,
    open: Boolean,
    modifier: Modifier = Modifier,
    boxed: Boolean = false,
    content: @Composable RowScope.() -> Unit
) {
    val colors = KodosiTheme.colors
    val touch = rememberTouch()
    val lit = onClick != null && (touch.pressed || open)
    val pressable = if (onClick == null) {
        Modifier
    } else {
        Modifier.clickable(touch.source, null, role = Role.Button, onClick = onClick)
    }
    val shape = if (boxed) RoundedCornerShape(Radius.sm) else CircleShape
    val face = when {
        lit -> Modifier.bezel(colors, shape, colors.litLift, quiet = true)
        boxed -> Modifier.background(colors.ink.copy(alpha = 0.06f), shape)
        else -> Modifier
    }
    CompositionLocalProvider(LocalContentColor provides if (lit) colors.ink else colors.inkMuted) {
        Box(modifier.heightIn(min = 48.dp).then(pressable), contentAlignment = Alignment.Center) {
            Row(
                Modifier.heightIn(min = 30.dp).then(face).padding(horizontal = 10.dp),
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.spacedBy(6.dp),
                content = content
            )
        }
    }
}

@Composable
private fun RowScope.ModelFace(name: String, effort: String?, levels: List<String>, mode: ChatMode?, form: FactsForm) {
    Text(
        name,
        style = FactWords,
        maxLines = 1,
        overflow = TextOverflow.MiddleEllipsis,
        modifier = when (form) {
            FactsForm.TIGHT -> Modifier.widthIn(max = 96.dp)
            FactsForm.LEAST -> Modifier.weight(1f, fill = false)
            FactsForm.WHOLE, FactsForm.SHORT -> Modifier
        }
    )
    effort?.let {
        val words = effortLabel(it)
        val level = levels.indexOf(it)
        if (level >= 0 && levels.size > 1) {
            EffortBars(level, levels.size, Modifier.clearAndSetSemantics { contentDescription = words })
        } else if (form != FactsForm.LEAST) {
            Text(words, style = FactWords, maxLines = 1)
        }
    }
    mode?.let {
        ChatModeLabel(it, form == FactsForm.WHOLE, FactWords)
    }
}

@Composable
internal fun ChatModeLabel(mode: ChatMode, named: Boolean, style: TextStyle) {
    val words = ChatWords.mode(mode)
    SpacedRow(4.dp, Modifier.clearAndSetSemantics { contentDescription = words }) {
        AppIcon(ChatWords.modeSymbol(mode), Modifier.size(14.dp), tint = LocalContentColor.current)
        if (named) Text(words, style = style, maxLines = 1)
    }
}

@Composable
private fun KeyChevron(open: Boolean) {
    val colors = KodosiTheme.colors
    val turn by animateFloatAsState(if (open) 180f else 0f, snappy(), label = "chevron")
    AppIcon(
        AppSymbol.CHEVRON_DOWN,
        Modifier.size(11.dp).graphicsLayer { rotationZ = turn },
        tint = if (open) colors.accentStrong else colors.inkFaint
    )
}
