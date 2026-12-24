package com.kodosi.mobile.dosi

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.LazyListState
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.lazy.itemsIndexed
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.input.TextFieldLineLimits
import androidx.compose.foundation.text.input.TextFieldState
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.input.nestedscroll.nestedScroll
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.dp
import com.kodosi.mobile.AppModel
import com.kodosi.mobile.R
import com.kodosi.mobile.chat.CanvasResult
import com.kodosi.mobile.chat.ChatProse
import com.kodosi.mobile.chat.ChatWords
import com.kodosi.mobile.chat.DraftActions
import com.kodosi.mobile.chat.FileTiles
import com.kodosi.mobile.chat.LocalDraftActions
import com.kodosi.mobile.chat.LocalFindPassage
import com.kodosi.mobile.chat.MessageActions
import com.kodosi.mobile.chat.MessageKeys
import com.kodosi.mobile.chat.MineShape
import com.kodosi.mobile.chat.PersonWords
import com.kodosi.mobile.chat.Reasoning
import com.kodosi.mobile.chat.ThreadFind
import com.kodosi.mobile.chat.WorkingLabel
import com.kodosi.mobile.chat.matchMark
import com.kodosi.mobile.runtime.string
import com.kodosi.mobile.sessions.RuntimeSession
import com.kodosi.mobile.ui.AppIcon
import com.kodosi.mobile.ui.AppSymbol
import com.kodosi.mobile.ui.ButtonKind
import com.kodosi.mobile.ui.ButtonSize
import com.kodosi.mobile.ui.DosiFace
import com.kodosi.mobile.ui.DosiMood
import com.kodosi.mobile.ui.Elevation
import com.kodosi.mobile.ui.EndFollowing
import com.kodosi.mobile.ui.KodosiButton
import com.kodosi.mobile.ui.KodosiField
import com.kodosi.mobile.ui.KodosiTextButton
import com.kodosi.mobile.ui.KodosiTheme
import com.kodosi.mobile.ui.KodosiType
import com.kodosi.mobile.ui.LinkOpener
import com.kodosi.mobile.ui.LocalLinkOpener
import com.kodosi.mobile.ui.Radius
import com.kodosi.mobile.ui.SpacedRow
import com.kodosi.mobile.ui.moving
import com.kodosi.mobile.ui.raised
import com.kodosi.mobile.ui.rememberWork

/** What was said and done. [welcome] shows before the first words. */
@Composable
internal fun DosiThread(
    model: AppModel,
    state: DosiState,
    rows: List<DosiRow>,
    find: ThreadFind,
    scroll: LazyListState,
    following: EndFollowing,
    drafts: DraftActions?,
    canvas: (RuntimeSession, String?) -> Unit,
    target: (DosiTarget) -> Unit,
    welcome: @Composable () -> Unit
) {
    val keysAt = remember(rows) { state.keysAt(rows) }

    fun openConfirmed(item: DosiItem, displayed: DosiCanvasTarget?) {
        val latest = model.dosi.state.value
        val receipt = latest.items.singleOrNull { it.id == item.id } ?: return
        if (displayed == null || latest.canvasShowing(receipt) != displayed) return
        latest.canvases.singleOrNull { it.id == displayed.session }?.let { canvas(it, displayed.key) }
    }
    LazyColumn(
        state = scroll,
        modifier = Modifier.fillMaxSize().nestedScroll(following),
        contentPadding = PaddingValues(start = 16.dp, top = 16.dp, end = 16.dp, bottom = 1.dp),
        verticalArrangement = Arrangement.spacedBy(14.dp)
    ) {
        if (state.earlier) {
            item(key = "earlier") {
                KodosiTextButton(stringResource(R.string.load_older)) { model.act { model.dosi.earlier() } }
            }
        }
        if (state.snapshot != null && state.items.isEmpty()) {
            item(key = "empty") {
                Box(Modifier.fillParentMaxSize().moving(this), Alignment.Center) { welcome() }
            }
        }
        itemsIndexed(rows, key = { _, row -> row.key }) { index, row ->
            val said = (row as? DosiRow.One)?.item?.body as? DosiBody.Person
            val first = row.items.firstOrNull()
            val hit = find.hit(index)
            val hold = { following.on = false }
            LinksOf(first?.computer) {
                Column(Modifier.moving(this).matchMark(hit != null)) {
                    if (row.startsTurn && said == null && first != null) {
                        TurnHead(if (first.turn == state.status.turn) state.mood() else DosiMood.RESTING, first.at)
                    }
                    // A web page whose browser is gone opens as a link.
                    val open: (DosiItem) -> Unit = { item ->
                        val shown = state.canvasShowing(item)
                        if (shown != null) {
                            openConfirmed(item, shown)
                        } else {
                            (item.body as? DosiBody.Tool)?.target?.let(target)
                        }
                    }
                    Box(if (said != null) Modifier else Modifier.padding(start = 30.dp)) {
                        when (row) {
                            is DosiRow.File -> if (row.shown.fileName != null) {
                                val outputs = remember(row.items) {
                                    row.items.mapNotNull {
                                        (it.body as? DosiBody.Tool)?.output?.takeIf(String::isNotBlank)
                                    }
                                }
                                CanvasResult(row.shown.fileName, true, outputs, hold, reveal = hit != null) {
                                    openConfirmed(row.items.first(), row.shown)
                                }
                            }

                            is DosiRow.Work -> DosiWork(
                                model,
                                row,
                                findTarget = hit?.targetId,
                                hold = hold,
                                open = open,
                                onCanvas = { state.canvasShowing(it) != null },
                                openTarget = target
                            )

                            is DosiRow.Foot -> if (row.key == keysAt) {
                                (row.item.body as? DosiBody.Text)?.let { MessageKeys(it.text) }
                            }

                            is DosiRow.One -> CompositionLocalProvider(
                                LocalDraftActions provides drafts,
                                LocalFindPassage provides find.passage(hit != null)
                            ) { DosiItemView(model, row.item, row.key == keysAt, reveal = hit != null, hold) }
                        }
                    }
                    row.items.forEach { item ->
                        state.snapshot?.asks?.firstOrNull { it.item == item.id }?.let { ask ->
                            Row(
                                Modifier.fillMaxWidth(),
                                horizontalArrangement = Arrangement.End,
                                verticalAlignment = Alignment.CenterVertically
                            ) {
                                Text(
                                    ask.cancellation ?: stringResource(R.string.queued_message),
                                    style = KodosiType.footnote,
                                    color = KodosiTheme.colors.inkMuted,
                                    modifier = Modifier.weight(1f, fill = false)
                                )
                                if (ask.cancellation == null) {
                                    KodosiTextButton(stringResource(R.string.take_back)) {
                                        model.dosi.takeBack(item.id)
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
        if (state.status.pending) {
            item(key = "thinking") {
                WorkingLabel(stringResource(R.string.thinking), Modifier.moving(this))
            }
        }
        if (state.status.workingOn != null) {
            item(key = "away") {
                SpacedRow(7.dp, Modifier.moving(this).padding(start = 30.dp)) {
                    AppIcon(AppSymbol.PLACE_MACHINES, Modifier.size(12.dp), tint = KodosiTheme.colors.inkFaint)
                    Text(state.status.line, style = KodosiType.caption, color = KodosiTheme.colors.inkFaint)
                }
            }
        }
        item(key = "tail") { Spacer(Modifier.height(1.dp)) }
    }
}

@Composable
internal fun DosiWelcome(mood: DosiMood, enabled: Boolean, ask: (String) -> Unit) {
    Column(
        Modifier.padding(24.dp),
        horizontalAlignment = Alignment.CenterHorizontally,
        verticalArrangement = Arrangement.spacedBy(14.dp)
    ) {
        DosiFace(mood, 58.dp)
        Text(
            stringResource(R.string.dosi_welcome),
            style = KodosiType.subhead,
            color = KodosiTheme.colors.inkMuted,
            textAlign = TextAlign.Center
        )
        Column(horizontalAlignment = Alignment.CenterHorizontally, verticalArrangement = Arrangement.spacedBy(6.dp)) {
            for (words in listOf(R.string.dosi_ask_needs_me, R.string.dosi_ask_projects, R.string.dosi_ask_finished)) {
                val asked = stringResource(words)
                KodosiButton(
                    asked,
                    { ask(asked) },
                    kind = ButtonKind.SECONDARY,
                    size = ButtonSize.SMALL,
                    enabled = enabled
                )
            }
        }
    }
}

@Composable
private fun LinksOf(computer: String?, content: @Composable () -> Unit) {
    val links = LocalLinkOpener.current
    val opener = remember(links, computer) { LinkOpener { address, _ -> links.open(address, computer) } }
    CompositionLocalProvider(LocalLinkOpener provides opener, content = content)
}

@Composable
private fun TurnHead(mood: DosiMood, at: Long) {
    val colors = KodosiTheme.colors
    SpacedRow(8.dp, Modifier.padding(bottom = 6.dp)) {
        DosiFace(mood, 22.dp, still = true)
        Text(stringResource(R.string.dosi), style = KodosiType.caption, color = colors.inkMuted)
        if (at > 0) Text(ChatWords.time(at), style = KodosiType.caption, color = colors.inkFaint)
    }
}

@Composable
private fun DosiItemView(model: AppModel, item: DosiItem, showKeys: Boolean, reveal: Boolean, hold: () -> Unit) {
    val colors = KodosiTheme.colors
    val writing = if (item.body.live) model.dosi.writing(item.id) else null
    when (val body = item.body) {
        is DosiBody.Person -> Box(Modifier.fillMaxWidth().padding(start = 48.dp), Alignment.CenterEnd) {
            MessageActions(body.text, hold) {
                Column(
                    Modifier.raised(colors, MineShape, fill = colors.lifted)
                        .padding(horizontal = 12.dp, vertical = 8.dp),
                    verticalArrangement = Arrangement.spacedBy(4.dp)
                ) {
                    if (body.attachments.isNotEmpty()) FileTiles(body.attachments, colors.lifted)
                    if (body.text.isNotEmpty()) PersonWords(body.text, emptyList(), colors.lifted)
                }
            }
        }

        is DosiBody.Text -> Column {
            MessageActions(body.text, hold, live = body.live) { ChatProse(body.text, body.live, writing = writing) }
            if (showKeys && body.text.isNotEmpty()) MessageKeys(body.text)
        }

        is DosiBody.Notice -> DosiNoticeView(body)

        is DosiBody.Reasoning ->
            Reasoning(item.id, body.text, body.live, hold, body.seconds, reveal = reveal, writing = writing)

        is DosiBody.Question -> Column(
            Modifier.fillMaxWidth()
                .raised(colors, RoundedCornerShape(Radius.lg), elevation = Elevation.LIFTED)
                .padding(horizontal = 12.dp, vertical = 11.dp),
            verticalArrangement = Arrangement.spacedBy(9.dp)
        ) { DosiQuestion(model, item, body) }

        is DosiBody.Tool -> Unit
    }
}

@Composable
private fun DosiQuestion(model: AppModel, item: DosiItem, asked: DosiBody.Question) {
    var choices by rememberSaveable(item.id) { mutableStateOf<Set<String>>(emptySet()) }
    val own = rememberSaveable(item.id, saver = TextFieldState.Saver) { TextFieldState() }
    val work = rememberWork()
    fun answer(values: List<String>) = work.start { model.runAction { model.dosi.answer(item, values) } }
    Text(asked.question, style = KodosiType.subhead, color = KodosiTheme.colors.ink)
    FlowRow(horizontalArrangement = Arrangement.spacedBy(6.dp), verticalArrangement = Arrangement.spacedBy(6.dp)) {
        asked.options.forEach { option ->
            KodosiButton(
                option,
                onClick = {
                    if (asked.multiple) {
                        choices = if (option in choices) choices - option else choices + option
                    } else {
                        answer(listOf(option))
                    }
                },
                kind = if (option in choices) ButtonKind.TINTED else ButtonKind.SECONDARY,
                size = ButtonSize.SMALL,
                enabled = !work.busy
            )
        }
    }
    SpacedRow(6.dp) {
        KodosiField(
            own,
            modifier = Modifier.weight(1f),
            placeholder = stringResource(R.string.your_answer),
            lineLimits = TextFieldLineLimits.SingleLine,
            enabled = !work.busy,
            compact = true,
            textStyle = KodosiType.footnote
        )
        if (asked.multiple || own.text.isNotBlank()) {
            val values = asked.options.filter(choices::contains) +
                listOfNotNull(own.text.toString().trim().takeIf(String::isNotEmpty))
            KodosiButton(
                stringResource(R.string.send),
                { answer(values) },
                size = ButtonSize.SMALL,
                enabled = !work.busy && values.isNotEmpty()
            )
        }
    }
}
