package com.kodosi.mobile.chat

import android.icu.text.CompactDecimalFormat
import android.icu.text.MeasureFormat
import android.icu.util.Measure
import android.icu.util.MeasureUnit
import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.border
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.material3.LocalContentColor
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.remember
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.StrokeCap
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.graphics.lerp
import androidx.compose.ui.platform.LocalConfiguration
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.res.pluralStringResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import com.kodosi.mobile.R
import com.kodosi.mobile.runtime.number
import com.kodosi.mobile.runtime.string
import com.kodosi.mobile.ui.AppIcon
import com.kodosi.mobile.ui.AppSymbol
import com.kodosi.mobile.ui.KodosiMenu
import com.kodosi.mobile.ui.KodosiTheme
import com.kodosi.mobile.ui.KodosiType
import com.kodosi.mobile.ui.snappy
import com.kodosi.mobile.ui.tint
import kotlin.math.ceil

internal val ChatFacts.hasUsage: Boolean
    get() = context != null || limits.isNotEmpty() || (cost ?: 0.0) > 0 || credits != null

@Composable
internal fun UsageDial(limit: UsageLimit, size: Dp) {
    val colors = KodosiTheme.colors
    Box(Modifier.size(size), contentAlignment = Alignment.Center) {
        UsageRing(limit.used / 100f, limit.level, Modifier.size(size))
        Text(
            "${limit.used}",
            style = ChatType.monoCaption.copy(fontSize = with(LocalDensity.current) { (size * 0.36f).toSp() }),
            color = if (limit.level == UsageLevel.NORMAL) colors.ink else limit.level.tint(),
            maxLines = 1
        )
    }
}

@Composable
internal fun UsageRing(used: Float, level: UsageLevel, modifier: Modifier = Modifier, stroke: Dp = 1.75.dp) {
    val colors = KodosiTheme.colors
    val track = lerp(colors.surface, colors.ink, 0.12f)
    val tint = if (level == UsageLevel.NORMAL) colors.inkMuted else level.tint()
    val drawn by animateFloatAsState(used.coerceIn(0f, 1f), snappy(), label = "usage")
    Canvas(modifier) {
        val line = Stroke(stroke.toPx(), cap = StrokeCap.Round)
        val inset = line.width / 2
        val box = Size(size.width - line.width, size.height - line.width)
        drawArc(track, 0f, 360f, false, Offset(inset, inset), box, style = Stroke(line.width))
        if (drawn > 0f) drawArc(tint, -90f, 360f * drawn, false, Offset(inset, inset), box, style = line)
    }
}

@Composable
internal fun UsageLevel.tint() = when (this) {
    UsageLevel.NORMAL -> KodosiTheme.colors.inkMuted
    UsageLevel.NEAR -> KodosiTheme.colors.caution
    UsageLevel.REACHED -> KodosiTheme.colors.danger
}

@Composable
internal fun ChatUsageKey(facts: ChatFacts, form: FactsForm, open: Boolean, setOpen: (Boolean) -> Unit, menu: Boolean) {
    val words = stringResource(R.string.chat_usage)
    val nearest = UsageLimit.nearest(facts.limits)
    val single = (form == FactsForm.TIGHT || form == FactsForm.LEAST) && (facts.context != null || nearest != null)
    Box {
        FactKey({ setOpen(true) }, open, Modifier.semantics { contentDescription = words }) {
            if (single) {
                val (level, used) = listOfNotNull(
                    facts.context?.let { it.level to it.used },
                    nearest?.let { it.level to it.used }
                ).maxWith(compareBy({ it.first }, { it.second }))
                UsageMark(used / 100f, level, null, words)
            } else {
                facts.context?.let { context ->
                    val percent = context.used
                    UsageMark(
                        percent / 100f,
                        context.level,
                        when (form) {
                            FactsForm.WHOLE -> stringResource(R.string.chat_context_percent, percent)
                            FactsForm.SHORT, FactsForm.TIGHT -> "$percent%"
                            FactsForm.LEAST -> null
                        },
                        stringResource(R.string.chat_context_used, percent)
                    )
                }
                nearest?.let { limit ->
                    UsageMark(
                        limit.used / 100f,
                        limit.level,
                        when (form) {
                            FactsForm.WHOLE -> stringResource(
                                R.string.chat_limit_percent,
                                shortUsageWindow(limit.minutes, limit.scope),
                                limit.used
                            )

                            FactsForm.SHORT, FactsForm.TIGHT -> "${limit.used}%"

                            FactsForm.LEAST -> null
                        },
                        stringResource(R.string.chat_usage_used, usageWindow(limit.minutes, limit.scope), limit.used)
                    )
                }
            }
            if (facts.context == null && facts.limits.isEmpty()) {
                val shown = facts.cost?.takeIf { it > 0 }?.let { ChatWords.cost(it) }
                    ?: facts.credits?.let { stringResource(R.string.chat_credits, ChatWords.credits(it.used)) }
                shown?.let { Text(it, style = FactWords, maxLines = 1) }
            }
        }
        if (menu) KodosiMenu(open, { setOpen(false) }) { ChatUsage(facts) }
    }
}

@Composable
private fun UsageMark(used: Float, level: UsageLevel, shown: String?, spoken: String) {
    Row(
        Modifier.clearAndSetSemantics { contentDescription = spoken },
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(4.dp)
    ) {
        UsageRing(used, level, Modifier.size(14.dp), stroke = 2.dp)
        if (shown != null) {
            Text(
                shown,
                style = FactWords,
                color = if (level == UsageLevel.NORMAL) LocalContentColor.current else level.tint(),
                maxLines = 1
            )
        }
    }
}

@Composable
internal fun ChatUsage(facts: ChatFacts) {
    val colors = KodosiTheme.colors
    Column(
        Modifier.widthIn(min = 240.dp).padding(horizontal = 14.dp, vertical = 8.dp),
        verticalArrangement = Arrangement.spacedBy(12.dp)
    ) {
        facts.context?.let { context ->
            val percent = context.used
            UsageLine(
                { UsageRing(percent / 100f, context.level, Modifier.size(20.dp), stroke = 2.5.dp) },
                stringResource(R.string.chat_context_used, percent),
                stringResource(
                    R.string.chat_tokens_of,
                    ChatWords.tokens(context.tokens),
                    ChatWords.tokens(context.window)
                )
            )
        }
        facts.limits.forEach { limit ->
            UsageLine(
                { UsageDial(limit, 22.dp) },
                stringResource(R.string.chat_usage_used, usageWindow(limit.minutes, limit.scope), limit.used),
                ChatWords.resetIn(limit)?.let { stringResource(R.string.chat_resets_in, it) }
            )
        }
        facts.credits?.let { credits ->
            val limit = credits.limit
            UsageLine(
                {
                    val share = credits.share
                    if (share != null) {
                        UsageRing(share / 100f, credits.level, Modifier.size(20.dp), stroke = 2.5.dp)
                    } else {
                        CircledSign { AppIcon(AppSymbol.COST, Modifier.size(12.dp), tint = colors.inkMuted) }
                    }
                },
                stringResource(R.string.chat_credits, ChatWords.credits(credits.used)),
                if (limit != null) {
                    stringResource(R.string.chat_credits_limit, ChatWords.credits(limit))
                } else {
                    stringResource(R.string.chat_this_conversation)
                }
            )
        }
        facts.cost?.takeIf { it > 0 }?.let { cost ->
            UsageLine(
                { CircledSign { Text("$", style = KodosiType.caption, color = colors.inkMuted) } },
                stringResource(R.string.chat_this_conversation),
                ChatWords.cost(cost)
            )
        }
    }
}

@Composable
private fun CircledSign(content: @Composable () -> Unit) {
    Box(
        Modifier.size(20.dp).border(1.5.dp, KodosiTheme.colors.inkMuted, CircleShape),
        contentAlignment = Alignment.Center
    ) { content() }
}

@Composable
private fun UsageLine(sign: @Composable () -> Unit, title: String, detail: String?) {
    val colors = KodosiTheme.colors
    Row(
        Modifier.semantics(mergeDescendants = true) {},
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(10.dp)
    ) {
        Box(Modifier.size(22.dp), contentAlignment = Alignment.Center) { sign() }
        Column(verticalArrangement = Arrangement.spacedBy(2.dp)) {
            Text(title, style = KodosiType.footnote, color = colors.ink)
            detail?.let { Text(it, style = KodosiType.caption, color = colors.inkMuted) }
        }
    }
}

@Composable
internal fun ChatWords.resetIn(limit: UsageLimit): String? {
    val resets = limit.resetsAtMs ?: return null
    val locale = LocalConfiguration.current.locales[0]
    val left = (resets - System.currentTimeMillis()) / 1000.0
    if (left <= 0) return null
    return remember(resets / 60_000, locale) {
        val minutes = maxOf(1.0, ceil(left / 60)).toLong()
        val parts = when {
            minutes >= 24 * 60 -> {
                val hours = ceil(left / 3600).toLong()
                listOf(Measure(hours / 24, MeasureUnit.DAY), Measure(hours % 24, MeasureUnit.HOUR))
            }

            minutes >= 60 -> listOf(Measure(minutes / 60, MeasureUnit.HOUR), Measure(minutes % 60, MeasureUnit.MINUTE))

            else -> listOf(Measure(minutes, MeasureUnit.MINUTE))
        }.filter { it.number.toLong() > 0 }
        MeasureFormat.getInstance(locale, MeasureFormat.FormatWidth.WIDE).formatMeasures(*parts.toTypedArray())
    }
}

@Composable
internal fun ChatWords.tokens(count: Long): String {
    val locale = LocalConfiguration.current.locales[0]
    return remember(count, locale) {
        CompactDecimalFormat.getInstance(locale, CompactDecimalFormat.CompactStyle.SHORT).format(count)
    }
}

@Composable
internal fun usageWindow(minutes: Int?, scope: String?): String {
    if (minutes != null && minutes % 60 != 0) {
        val duration = minuteWindow(minutes, MeasureFormat.FormatWidth.WIDE)
        return listOfNotNull(scope, duration).joinToString(", ")
    }
    val hours = minutes?.div(60)
    val days = hours?.takeIf { it > DAY_HOURS && it % DAY_HOURS == 0 }?.div(DAY_HOURS)
    return if (scope == null) {
        when {
            hours == null -> stringResource(R.string.usage_month)
            hours == WEEK_HOURS -> stringResource(R.string.usage_week)
            days != null -> pluralStringResource(R.plurals.usage_days, days, days)
            else -> pluralStringResource(R.plurals.usage_hours, hours, hours)
        }
    } else {
        when {
            hours == null -> stringResource(R.string.usage_scope_month, scope)
            hours == WEEK_HOURS -> stringResource(R.string.usage_scope_week, scope)
            days != null -> pluralStringResource(R.plurals.usage_scope_days, days, scope, days)
            else -> pluralStringResource(R.plurals.usage_scope_hours, hours, scope, hours)
        }
    }
}

@Composable
internal fun shortUsageWindow(minutes: Int?, scope: String?): String {
    if (minutes == null) return scope ?: stringResource(R.string.usage_window_month)
    val hours = minutes / 60
    val period = when {
        minutes % 60 != 0 -> minuteWindow(minutes, MeasureFormat.FormatWidth.NARROW)
        hours == DAY_HOURS -> stringResource(R.string.usage_window_day)
        hours == WEEK_HOURS -> stringResource(R.string.usage_window_week)
        hours % DAY_HOURS == 0 -> stringResource(R.string.usage_window_days, hours / DAY_HOURS)
        else -> stringResource(R.string.usage_window_hours, hours)
    }
    return if (scope == null) period else "$scope · $period"
}

@Composable
private fun minuteWindow(minutes: Int, width: MeasureFormat.FormatWidth): String {
    val locale = LocalConfiguration.current.locales[0]
    return remember(minutes, width, locale) {
        MeasureFormat.getInstance(locale, width).format(Measure(minutes, MeasureUnit.MINUTE))
    }
}

private const val DAY_HOURS = 24
private const val WEEK_HOURS = 7 * DAY_HOURS
