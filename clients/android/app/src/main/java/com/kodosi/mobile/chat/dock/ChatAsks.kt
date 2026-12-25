package com.kodosi.mobile.chat.dock

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.selection.selectable
import androidx.compose.foundation.selection.selectableGroup
import androidx.compose.foundation.selection.toggleable
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.input.TextFieldLineLimits
import androidx.compose.foundation.text.selection.SelectionContainer
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.remember
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.hapticfeedback.HapticFeedbackType
import androidx.compose.ui.layout.Layout
import androidx.compose.ui.platform.LocalConfiguration
import androidx.compose.ui.platform.LocalHapticFeedback
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.text.AnnotatedString
import androidx.compose.ui.text.SpanStyle
import androidx.compose.ui.text.buildAnnotatedString
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import com.kodosi.mobile.R
import com.kodosi.mobile.chat.AskAlways
import com.kodosi.mobile.chat.AskBody
import com.kodosi.mobile.chat.ChatAnswer
import com.kodosi.mobile.chat.ChatAsk
import com.kodosi.mobile.chat.ChatOption
import com.kodosi.mobile.chat.ChatQuestion
import com.kodosi.mobile.chat.ChatReply
import com.kodosi.mobile.chat.ChatToolDetail
import com.kodosi.mobile.chat.ChatToolKind
import com.kodosi.mobile.chat.ChatType
import com.kodosi.mobile.chat.ChatView
import com.kodosi.mobile.chat.ChatWords
import com.kodosi.mobile.chat.CodeWell
import com.kodosi.mobile.chat.PlanChoice
import com.kodosi.mobile.chat.PoppingSign
import com.kodosi.mobile.chat.QuestionDraft
import com.kodosi.mobile.chat.SessionChat
import com.kodosi.mobile.chat.WavingHand
import com.kodosi.mobile.chat.prose.ChatProse
import com.kodosi.mobile.chat.steps.ChangeLines
import com.kodosi.mobile.sessions.AgentKind
import com.kodosi.mobile.sessions.SessionSign
import com.kodosi.mobile.ui.AgentMark
import com.kodosi.mobile.ui.AppIcon
import com.kodosi.mobile.ui.AppSymbol
import com.kodosi.mobile.ui.ButtonKind
import com.kodosi.mobile.ui.Elevation
import com.kodosi.mobile.ui.KodosiButton
import com.kodosi.mobile.ui.KodosiField
import com.kodosi.mobile.ui.KodosiTheme
import com.kodosi.mobile.ui.KodosiType
import com.kodosi.mobile.ui.Popping
import com.kodosi.mobile.ui.Radius
import com.kodosi.mobile.ui.SlidingFace
import com.kodosi.mobile.ui.compactIme
import com.kodosi.mobile.ui.raised
import com.kodosi.mobile.ui.rememberTouch
import com.kodosi.mobile.ui.sinking
import com.kodosi.mobile.ui.well

@Composable
internal fun ChatAskCard(
    chat: SessionChat,
    view: ChatView,
    reply: ChatReply,
    agent: AgentKind,
    showTerminal: () -> Unit
) {
    val colors = KodosiTheme.colors
    val ask = reply.ask
    val body = ask.body
    Box(
        Modifier.fillMaxWidth()
            .raised(colors, RoundedCornerShape(Radius.lg), fill = colors.raised, elevation = Elevation.LIFTED)
            .padding(horizontal = 12.dp, vertical = 11.dp)
    ) {
        when (body) {
            AskBody.Terminal -> KodosiButton(stringResource(R.string.chat_answer_terminal), onClick = showTerminal)

            is AskBody.Permission -> {
                val tool = body.tool
                ChatAskLayout(
                    header = {
                        AskHeader(agent, ChatWords.symbol(tool.kind), cue = ask.id, helper = body.helper) {
                            Text(tool.target.ifEmpty { tool.name }, style = ChatType.mono, color = colors.ink)
                        }
                    },
                    body = { PermissionBody(body.reason, tool.detail) },
                    keys = { PermissionKeys(chat, view, ask, body.always) }
                )
            }

            is AskBody.Plan -> ChatAskLayout(
                header = {
                    AskHeader(agent, ChatWords.symbol(ChatToolKind.PLAN), cue = ask.id) {
                        Text(stringResource(R.string.chat_mode_plan), style = KodosiType.subhead, color = colors.ink)
                    }
                },
                body = {
                    if (body.text.isNotEmpty()) {
                        Box(Modifier.verticalScroll(rememberScrollState())) {
                            SelectionContainer { ChatProse(body.text, live = false) }
                        }
                    }
                },
                keys = { PlanKeys(chat, view, ask, body.choices) }
            )

            is AskBody.Question -> Questions(chat, view, ask, requireNotNull(reply.form), agent)
        }
    }
}

private val BodyMin = 72.dp
private val BodyMost = 320.dp

@Composable
private fun AskHeader(
    agent: AgentKind,
    symbol: AppSymbol?,
    cue: String,
    helper: String = "",
    title: @Composable () -> Unit
) {
    val colors = KodosiTheme.colors
    Column(verticalArrangement = Arrangement.spacedBy(6.dp)) {
        Row(verticalAlignment = Alignment.CenterVertically) {
            AgentMark(agent, 20.dp)
            Spacer(Modifier.width(8.dp))
            symbol?.let {
                AppIcon(it, Modifier.size(12.dp), tint = colors.inkFaint)
                Spacer(Modifier.width(7.dp))
            }
            Box(Modifier.weight(1f)) { title() }
            Spacer(Modifier.width(8.dp))
            if (symbol != null) WavingHand(cue, 14.dp) else PoppingSign(SessionSign.QUESTION, 14.dp)
        }
        if (helper.isNotEmpty()) {
            Row(verticalAlignment = Alignment.CenterVertically) {
                AppIcon(AppSymbol.AGENTS, Modifier.size(11.dp), tint = colors.inkFaint)
                Spacer(Modifier.width(6.dp))
                Text(helper, style = KodosiType.caption, color = colors.inkFaint, maxLines = 1)
            }
        }
    }
}

@Composable
private fun PermissionBody(reason: String, detail: ChatToolDetail?) {
    Column(Modifier.verticalScroll(rememberScrollState()), verticalArrangement = Arrangement.spacedBy(8.dp)) {
        if (reason.isNotEmpty()) {
            SelectionContainer { Text(reason, style = KodosiType.footnote, color = KodosiTheme.colors.inkMuted) }
        }
        when (detail) {
            is ChatToolDetail.Command -> CodeWell(Modifier.fillMaxWidth()) {
                SelectionContainer { Text(detail.command, style = ChatType.mono, color = KodosiTheme.colors.ink) }
            }

            is ChatToolDetail.Change -> {
                val lines = remember(detail) { detail.files.flatMap { it.lines } }
                if (lines.isNotEmpty()) ChangeLines(lines)
            }

            else -> Unit
        }
    }
}

@Composable
private fun PermissionKeys(chat: SessionChat, view: ChatView, ask: ChatAsk, always: AskAlways?) {
    val colors = KodosiTheme.colors
    FlowRow(horizontalArrangement = Arrangement.spacedBy(8.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
        AnswerKey(
            chat,
            view,
            ask,
            ChatAnswer.Allow,
            ButtonKind.PRIMARY,
            AnnotatedString(stringResource(R.string.chat_allow))
        )
        AnswerKey(
            chat,
            view,
            ask,
            ChatAnswer.Deny(null),
            ButtonKind.SECONDARY,
            AnnotatedString(stringResource(R.string.chat_deny))
        )
        if (always == null) return@FlowRow
        val (offer, monospaced) = when (always) {
            is AskAlways.Rule -> always.text to true
            is AskAlways.Mode -> ChatWords.mode(always.mode) to false
        }
        val words = stringResource(if (always.session) R.string.chat_this_session else R.string.chat_always, offer)
        val label = remember(words, offer, monospaced, colors.inkMuted) {
            buildAnnotatedString {
                append(words)
                val start = words.indexOf(offer)
                if (monospaced && start >= 0) {
                    addStyle(
                        SpanStyle(fontFamily = ChatType.mono.fontFamily, color = colors.inkMuted),
                        start,
                        start + offer.length
                    )
                }
            }
        }
        AnswerKey(chat, view, ask, ChatAnswer.Always, ButtonKind.SECONDARY, label)
    }
}

@Composable
private fun PlanKeys(chat: SessionChat, view: ChatView, ask: ChatAsk, choices: List<PlanChoice>) {
    // A phone on its side is wide and low, so there the keys stand side by side.
    Keys(stacked = LocalConfiguration.current.screenWidthDp < 600) { modifier ->
        choices.forEachIndexed { index, choice ->
            AnswerKey(
                chat,
                view,
                ask,
                ChatAnswer.Plan(choice),
                if (index == 0) ButtonKind.PRIMARY else ButtonKind.SECONDARY,
                AnnotatedString(planLabel(choice)),
                modifier
            )
        }
        AnswerKey(
            chat,
            view,
            ask,
            ChatAnswer.Deny(null),
            ButtonKind.SECONDARY,
            AnnotatedString(stringResource(R.string.chat_keep_planning)),
            modifier
        )
    }
}

@Composable
private fun Keys(stacked: Boolean, content: @Composable (Modifier) -> Unit) {
    if (stacked) {
        Column(Modifier.fillMaxWidth(), verticalArrangement = Arrangement.spacedBy(8.dp)) {
            content(Modifier.fillMaxWidth())
        }
    } else {
        FlowRow(horizontalArrangement = Arrangement.spacedBy(8.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
            content(Modifier)
        }
    }
}

@Composable
private fun planLabel(choice: PlanChoice): String = stringResource(
    when (choice) {
        PlanChoice.GO -> R.string.approve
        PlanChoice.ASK -> R.string.chat_approve_ask
        PlanChoice.EDITS -> R.string.chat_approve_edits
        PlanChoice.AUTO -> R.string.chat_approve_auto
        PlanChoice.ALONE -> R.string.chat_approve_alone
        PlanChoice.HELPERS -> R.string.chat_approve_helpers
        PlanChoice.LEAVE -> R.string.chat_leave_plan
    }
)

@Composable
private fun AnswerKey(
    chat: SessionChat,
    view: ChatView,
    ask: ChatAsk,
    answer: ChatAnswer,
    kind: ButtonKind,
    label: AnnotatedString,
    modifier: Modifier = Modifier
) {
    val haptics = LocalHapticFeedback.current
    KodosiButton(
        onClick = {
            if (chat.answer(ask, answer)) {
                haptics.performHapticFeedback(HapticFeedbackType.Confirm)
            }
        },
        modifier = modifier,
        kind = kind,
        enabled = view.canWrite && view.question == ask
    ) {
        Text(label, textAlign = TextAlign.Center)
    }
}

@Composable
private fun Questions(chat: SessionChat, view: ChatView, ask: ChatAsk, draft: QuestionDraft, agent: AgentKind) {
    val colors = KodosiTheme.colors
    val haptics = LocalHapticFeedback.current
    val questions = draft.questions
    val direct = draft.direct
    val markRequired = questions.any { it.optional }
    val active = view.canWrite && view.question == ask
    val headers = questions.map { it.header }.filter { it.isNotEmpty() }.joinToString(" · ")
    val title = headers.ifEmpty { stringResource(R.string.sign_question) }
    // With a keyboard over a phone on its side there is no room for a key that stays, so all of it scrolls.
    val low = compactIme()
    val whole = rememberScrollState()
    val part = rememberScrollState()
    Column(
        Modifier.heightIn(max = BodyMost + 80.dp).then(if (low) Modifier.verticalScroll(whole) else Modifier),
        verticalArrangement = Arrangement.spacedBy(10.dp)
    ) {
        Column(
            if (low) Modifier else Modifier.weight(1f, fill = false).verticalScroll(part),
            verticalArrangement = Arrangement.spacedBy(12.dp)
        ) {
            AskHeader(agent, symbol = null, cue = ask.id) {
                Text(
                    title,
                    style = KodosiType.subhead,
                    color = colors.ink,
                    maxLines = 2,
                    overflow = TextOverflow.Ellipsis
                )
            }
            questions.forEachIndexed { index, question ->
                Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
                    val field = draft.fields[index]
                    val label = if (markRequired && !question.optional) "${question.question} *" else question.question
                    if (field != null) {
                        KodosiField(
                            state = field,
                            label = label,
                            enabled = active,
                            lineLimits = TextFieldLineLimits.SingleLine
                        )
                    } else {
                        SelectionContainer {
                            Text(label, style = KodosiType.callout, color = colors.ink)
                        }
                    }
                    if (question.options.isNotEmpty()) {
                        Options(question, draft.picked[index].orEmpty(), active, direct) {
                            if (direct) {
                                if (chat.answer(ask, ChatAnswer.Answers(listOf(listOf(it.label))))) {
                                    haptics.performHapticFeedback(HapticFeedbackType.Confirm)
                                }
                            } else {
                                val now = draft.picked[index].orEmpty()
                                draft.picked[index] = when {
                                    question.optional && it.label in now -> now - it.label
                                    !question.multiple -> listOf(it.label)
                                    it.label in now -> now - it.label
                                    else -> now + it.label
                                }
                            }
                        }
                    }
                }
            }
        }
        if (!direct) {
            KodosiButton(
                onClick = {
                    if (chat.answer(ask, draft.answers())) {
                        haptics.performHapticFeedback(HapticFeedbackType.Confirm)
                    }
                },
                enabled = active && draft.complete
            ) { Text(stringResource(R.string.send)) }
        }
    }
}

@Composable
private fun Options(
    question: ChatQuestion,
    chosen: List<String>,
    open: Boolean,
    direct: Boolean,
    choose: (ChatOption) -> Unit
) {
    val colors = KodosiTheme.colors
    val chosenFace: @Composable (Modifier) -> Unit = { Box(it.raised(colors, RoundedCornerShape(7.dp))) }
    SlidingFace(chosenFace) { face ->
        Column(
            Modifier.fillMaxWidth().well(colors, RoundedCornerShape(10.dp)).padding(3.dp)
                .then(if (question.multiple) Modifier else Modifier.selectableGroup()),
            verticalArrangement = Arrangement.spacedBy(2.dp)
        ) {
            question.options.forEach { option ->
                val on = option.label in chosen
                val touch = rememberTouch()
                Box(
                    Modifier.fillMaxWidth().sinking(touch.pressed).then(
                        if (question.multiple) {
                            Modifier.toggleable(on, touch.source, null, open, Role.Checkbox) { choose(option) }
                        } else {
                            val role = if (direct) Role.Button else Role.RadioButton
                            Modifier.selectable(on, touch.source, null, open, role) { choose(option) }
                        }
                    )
                ) {
                    if (on) {
                        val place = Modifier.matchParentSize()
                        if (question.multiple) chosenFace(place) else face(place)
                    }
                    Row(
                        Modifier.fillMaxWidth().heightIn(min = 40.dp).padding(horizontal = 10.dp, vertical = 7.dp),
                        verticalAlignment = Alignment.CenterVertically
                    ) {
                        Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(1.dp)) {
                            Text(
                                option.label,
                                style = KodosiType.subhead,
                                color = if (on) colors.ink else colors.inkMuted
                            )
                            if (option.description.isNotEmpty()) {
                                Text(
                                    option.description,
                                    style = KodosiType.footnote,
                                    color = colors.inkFaint,
                                    maxLines = 3,
                                    overflow = TextOverflow.Ellipsis
                                )
                            }
                        }
                        if (question.multiple) {
                            Spacer(Modifier.width(10.dp))
                            CheckCircle(on)
                        }
                    }
                }
            }
        }
    }
}

@Composable
private fun CheckCircle(on: Boolean) {
    val colors = KodosiTheme.colors
    Popping(on) { checked ->
        if (checked) {
            AppIcon(AppSymbol.DONE, Modifier.size(20.dp), tint = colors.accent, solid = true)
        } else {
            AppIcon(AppSymbol.CIRCLE, Modifier.size(20.dp), tint = colors.inkFaint)
        }
    }
}

@Composable
internal fun ChatAskLayout(header: @Composable () -> Unit, body: @Composable () -> Unit, keys: @Composable () -> Unit) {
    BoxWithConstraints {
        val viewport = constraints
        Layout(
            contents = listOf(header, body, keys),
            modifier = Modifier.verticalScroll(rememberScrollState())
        ) { (headers, bodies, keyRows), loose ->
            val gap = 10.dp.roundToPx()
            val top = headers.map { it.measure(loose) }
            val bottom = keyRows.map { it.measure(loose) }
            val room = if (viewport.hasBoundedHeight) {
                val fixed = top.sumOf { it.height } + bottom.sumOf { it.height } + gap * 2
                (viewport.maxHeight - fixed).coerceAtLeast(BodyMin.roundToPx())
            } else {
                BodyMost.roundToPx()
            }
            val middle = bodies.map { it.measure(loose.copy(maxHeight = room)) }
            val parts = listOf(top, middle, bottom).filter { part -> part.any { it.height > 0 } }
            val height = parts.sumOf { part -> part.sumOf { it.height } } + gap * (parts.size - 1).coerceAtLeast(0)
            layout(loose.maxWidth, height) {
                var y = 0
                parts.forEach { part ->
                    part.forEach {
                        it.placeRelative(0, y)
                        y += it.height
                    }
                    y += gap
                }
            }
        }
    }
}
