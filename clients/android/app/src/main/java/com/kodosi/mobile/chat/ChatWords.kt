package com.kodosi.mobile.chat

import android.icu.text.MeasureFormat
import android.icu.text.NumberFormat
import android.icu.util.Currency
import android.icu.util.Measure
import android.icu.util.MeasureUnit
import android.text.format.DateUtils
import androidx.compose.runtime.Composable
import androidx.compose.runtime.remember
import androidx.compose.ui.platform.LocalConfiguration
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.stringResource
import com.kodosi.mobile.R
import com.kodosi.mobile.launcher.AgentModel
import com.kodosi.mobile.launcher.AgentPermissions
import com.kodosi.mobile.launcher.label
import com.kodosi.mobile.ui.AppSymbol
import java.time.Instant
import java.time.LocalDate
import java.time.ZoneId
import java.util.Locale
import kotlin.math.roundToLong

internal object ChatWords {
    fun symbol(kind: ChatToolKind): AppSymbol = when (kind) {
        ChatToolKind.COMMAND -> AppSymbol.PROMPT
        ChatToolKind.READ -> AppSymbol.FILE
        ChatToolKind.EDIT -> AppSymbol.PENCIL
        ChatToolKind.WRITE -> AppSymbol.COMPOSE
        ChatToolKind.SEARCH -> AppSymbol.SEARCH
        ChatToolKind.WEB -> AppSymbol.WEB
        ChatToolKind.AGENT -> AppSymbol.AGENTS
        ChatToolKind.SKILL -> AppSymbol.TOOLS
        ChatToolKind.QUESTION -> AppSymbol.ASK
        ChatToolKind.PLAN -> AppSymbol.TASKS
        ChatToolKind.OTHER -> AppSymbol.TOOLS
    }

    fun modeSymbol(mode: ChatMode): AppSymbol = when (mode) {
        ChatMode.ASK -> AppSymbol.ASK
        ChatMode.EDITS -> AppSymbol.PENCIL
        ChatMode.PLAN -> AppSymbol.TASKS
        ChatMode.AUTO -> AppSymbol.WAND
        ChatMode.RULES -> AppSymbol.LOCK
        ChatMode.UNRESTRICTED -> AppSymbol.UNRESTRICTED
    }

    fun modelName(id: String, models: List<AgentModel>?): String {
        val known = models ?: return id
        known.firstOrNull { it.id == id }?.let { return it.label }
        val parts = id.substringBefore('[').split('-')
        for (model in known) {
            val at = parts.indexOf(model.id)
            if (at < 0) continue
            val version = parts.drop(at + 1).takeWhile { part -> part.length in 1..2 && part.all(Char::isDigit) }
            return if (version.isEmpty()) model.label else "${model.label} ${version.joinToString(".")}"
        }
        return id
    }

    fun monospaced(kind: ChatToolKind): Boolean = kind in setOf(
        ChatToolKind.COMMAND,
        ChatToolKind.READ,
        ChatToolKind.EDIT,
        ChatToolKind.WRITE,
        ChatToolKind.SEARCH
    )

    @Composable
    fun now(view: ChatView): String = when (val now = view.now) {
        ChatNow.Writing -> stringResource(R.string.chat_writing)

        ChatNow.Waiting -> stringResource(R.string.chat_waiting)

        ChatNow.Retrying -> stringResource(R.string.chat_retrying)

        ChatNow.Compacting -> stringResource(R.string.chat_compacting)

        is ChatNow.Tool -> (view.item(now.item)?.body as? ChatBody.Tool)?.tool?.takeIf { it.state.isOpen }
            ?.words ?: stringResource(R.string.chat_thinking)

        ChatNow.Thinking, null -> stringResource(R.string.chat_thinking)
    }

    @Composable
    fun mode(mode: ChatMode): String = when (mode) {
        ChatMode.ASK -> AgentPermissions.ASK.label()
        ChatMode.AUTO -> AgentPermissions.AUTO.label()
        ChatMode.UNRESTRICTED -> AgentPermissions.UNRESTRICTED.label()
        ChatMode.EDITS -> stringResource(R.string.chat_mode_edits)
        ChatMode.PLAN -> stringResource(R.string.chat_mode_plan)
        ChatMode.RULES -> stringResource(R.string.chat_mode_rules)
    }

    @Composable
    fun duration(ms: Long): String {
        val locale = locale()
        return remember(ms, locale) {
            val seconds = (ms / 1000.0).roundToLong()
            val parts = listOfNotNull(
                (seconds / 3600).takeIf { it > 0 }?.let { Measure(it, MeasureUnit.HOUR) },
                (seconds / 60 % 60).takeIf { it > 0 }?.let { Measure(it, MeasureUnit.MINUTE) },
                (seconds % 60).takeIf { it > 0 || seconds == 0L }?.let { Measure(it, MeasureUnit.SECOND) }
            )
            MeasureFormat.getInstance(locale, MeasureFormat.FormatWidth.NARROW).formatMeasures(*parts.toTypedArray())
        }
    }

    @Composable
    fun cost(dollars: Double): String {
        val locale = locale()
        return remember(dollars, locale) {
            NumberFormat.getCurrencyInstance(locale).apply {
                currency = Currency.getInstance("USD")
                minimumFractionDigits = 2
                maximumFractionDigits = 2
            }.format(dollars)
        }
    }

    @Composable
    fun credits(amount: Double): String {
        val locale = locale()
        return remember(amount, locale) {
            NumberFormat.getInstance(locale).apply { maximumFractionDigits = 2 }.format(amount)
        }
    }

    @Composable
    fun time(at: Long): String {
        val context = LocalContext.current
        val locale = locale()
        return remember(at, locale) { DateUtils.formatDateTime(context, at, DateUtils.FORMAT_SHOW_TIME) }
    }

    @Composable
    fun day(at: Long): String {
        val context = LocalContext.current
        val locale = locale()
        val today = stringResource(R.string.today)
        val yesterday = stringResource(R.string.yesterday)
        return remember(at, locale, today, yesterday) {
            val zone = ZoneId.systemDefault()
            val date = Instant.ofEpochMilli(at).atZone(zone).toLocalDate()
            val now = Instant.now().atZone(zone).toLocalDate()
            when (date) {
                now -> today

                now.minusDays(1) -> yesterday

                else -> DateUtils.formatDateTime(
                    context,
                    at,
                    DateUtils.FORMAT_SHOW_WEEKDAY or DateUtils.FORMAT_SHOW_DATE or DateUtils.FORMAT_NO_YEAR
                )
            }
        }
    }

    fun dayOf(at: Long): LongRange {
        val zone = ZoneId.systemDefault()
        val date = Instant.ofEpochMilli(at).atZone(zone).toLocalDate()
        fun start(day: LocalDate) = day.atStartOfDay(zone).toInstant().toEpochMilli()
        return start(date)..<start(date.plusDays(1))
    }

    @Composable
    private fun locale(): Locale = LocalConfiguration.current.locales[0]
}
