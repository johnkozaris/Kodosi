package com.kodosi.mobile.sessions

import androidx.compose.foundation.clickable
import androidx.compose.foundation.combinedClickable
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.safeDrawingPadding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.LazyListScope
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.text.input.TextFieldLineLimits
import androidx.compose.foundation.text.input.TextFieldState
import androidx.compose.foundation.text.input.rememberTextFieldState
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import com.kodosi.mobile.R
import com.kodosi.mobile.account.ComputerPower
import com.kodosi.mobile.launcher.NewSessionRequest
import com.kodosi.mobile.people.Person
import com.kodosi.mobile.ui.ActionIcon
import com.kodosi.mobile.ui.AppIcon
import com.kodosi.mobile.ui.AppSymbol
import com.kodosi.mobile.ui.KodosiField
import com.kodosi.mobile.ui.KodosiSpinner
import com.kodosi.mobile.ui.KodosiTextButton
import com.kodosi.mobile.ui.KodosiTheme
import com.kodosi.mobile.ui.KodosiType
import com.kodosi.mobile.ui.OneLine
import com.kodosi.mobile.ui.PullToLoad
import com.kodosi.mobile.ui.RowArrow
import com.kodosi.mobile.ui.SectionTitle
import com.kodosi.mobile.ui.SpacedRow
import com.kodosi.mobile.ui.agentLabel
import com.kodosi.mobile.ui.computerSymbol
import com.kodosi.mobile.ui.moving
import com.kodosi.mobile.ui.rememberHideKeyboard

@Composable
fun SessionsScreen(
    store: SessionStore,
    power: Map<String, ComputerPower>,
    wake: (String) -> Unit,
    online: Boolean,
    summaryFirst: Boolean,
    groupUnreads: Boolean,
    viewers: (RuntimeSession) -> List<Person>,
    open: (String) -> Unit,
    computer: (String) -> Unit,
    start: (NewSessionRequest) -> Unit
) {
    val colors = KodosiTheme.colors
    val state by store.state.collectAsStateWithLifecycle()
    val query = rememberTextFieldState()
    val hideKeyboard = rememberHideKeyboard()
    var folded by rememberSaveable { mutableStateOf(emptySet<String>()) }
    val agents = AgentKind.entries.associateWith { agentLabel(it) }
    val byId = state.sessions.associateBy { it.id }
    val search = SessionSearch(query.text.toString())
    val computers = if (search.asks) {
        state.computers.keeping { id -> byId[id]?.let { search.finds(it, agents.getValue(it.agent)) } == true }
    } else {
        state.computers
    }
    val unreads = if (groupUnreads) {
        computers.asSequence().flatMap { it.folders }.flatMap { it.sessionIds }
            .filter { byId[it]?.unseen == true }.toSet()
    } else {
        emptySet()
    }

    fun LazyListScope.cards(ids: Collection<String>, list: SessionList) {
        items(ids.mapNotNull(byId::get), key = { it.id }) { session ->
            SessionCard(
                session,
                summaryFirst,
                viewers(session),
                list,
                onClick = {
                    hideKeyboard()
                    open(session.id)
                },
                modifier = Modifier.moving(this).padding(vertical = 5.dp),
                markUnread = { store.markUnread(session.id, it) }
            )
        }
    }
    PullToLoad(store::refresh, Modifier.fillMaxSize().safeDrawingPadding()) {
        LazyColumn(
            contentPadding = PaddingValues(start = 16.dp, end = 16.dp, bottom = 24.dp),
            modifier = Modifier.fillMaxSize()
        ) {
            item {
                Row(verticalAlignment = Alignment.CenterVertically, modifier = Modifier.fillMaxWidth()) {
                    Text(
                        stringResource(R.string.sessions),
                        style = KodosiType.large,
                        color = colors.ink,
                        modifier = Modifier.weight(1f).padding(top = 24.dp, bottom = 14.dp).semantics { heading() }
                    )
                    ActionIcon(AppSymbol.ADD, R.string.new_session, { start(NewSessionRequest()) })
                }
            }
            item { SearchField(query) }
            if (unreads.isNotEmpty()) {
                item(key = "unreads") { SectionTitle(stringResource(R.string.unreads), Modifier.moving(this)) }
                cards(unreads, SessionList.UNREAD)
            }
            for (group in computers) {
                val id = group.deviceId ?: continue
                val own = group.owner == null
                // Keep the computer's controls even when all its sessions are at the top.
                if (!own && group.folders.all { unreads.containsAll(it.sessionIds) }) continue
                fun starting(folder: String?) = { start(NewSessionRequest(id, folder)) }.takeIf { group.canStart }
                item(key = "computer-$id") {
                    ComputerHeader(
                        group,
                        starting(null),
                        power[id].takeIf { own },
                        open = {
                            hideKeyboard()
                            computer(id)
                        }.takeIf { own && id in power },
                        wake = { wake(id) },
                        Modifier.moving(this)
                    )
                }
                for (folder in group.folders) {
                    val ids = if (unreads.isEmpty()) folder.sessionIds else folder.sessionIds - unreads
                    if (ids.isEmpty()) continue
                    if (folder.directory != null) {
                        item(key = "folder-${folder.id}") {
                            FolderRow(
                                folder.name ?: folder.directory,
                                hidden = ids.size.takeIf { folder.id in folded },
                                fold = { folded = if (folder.id in folded) folded - folder.id else folded + folder.id },
                                starting(folder.directory),
                                Modifier.moving(this)
                            )
                        }
                    }
                    if (folder.id !in folded || search.asks) {
                        cards(ids, SessionList.FOLDER)
                    }
                }
            }
            if (computers.isEmpty()) {
                item { NothingListed(awaited = !state.listed && online, search.asks) }
            }
        }
    }
}

@Composable
private fun NothingListed(awaited: Boolean, searching: Boolean) = when {
    awaited -> Box(Modifier.fillMaxWidth().padding(top = 64.dp), contentAlignment = Alignment.Center) {
        KodosiSpinner(Modifier.size(22.dp))
    }

    searching -> Text(
        stringResource(R.string.nothing_matches),
        style = KodosiType.footnote,
        color = KodosiTheme.colors.inkMuted,
        textAlign = TextAlign.Center,
        modifier = Modifier.fillMaxWidth().padding(top = 40.dp)
    )

    else -> EmptySessions()
}

/** [hidden] is how many sessions a folded one holds. A long press starts another one in the folder. */
@Composable
private fun FolderRow(name: String, hidden: Int?, fold: () -> Unit, start: (() -> Unit)?, modifier: Modifier) {
    val colors = KodosiTheme.colors
    SpacedRow(
        8.dp,
        modifier.fillMaxWidth().heightIn(min = 48.dp).combinedClickable(onClick = fold, onLongClick = start)
    ) {
        AppIcon(AppSymbol.FOLDER, tint = colors.inkFaint)
        OneLine(name, KodosiType.footnote, colors.inkMuted, Modifier.weight(1f))
        if (hidden != null) Text(hidden.toString(), style = KodosiType.caption, color = colors.inkFaint)
    }
}

@Composable
private fun SearchField(query: TextFieldState) {
    KodosiField(
        query,
        placeholder = stringResource(R.string.search_sessions),
        lineLimits = TextFieldLineLimits.SingleLine,
        modifier = Modifier.fillMaxWidth(),
        leading = {
            AppIcon(AppSymbol.SEARCH, Modifier.size(18.dp))
        }
    )
}

@Composable
private fun ComputerHeader(
    group: SessionComputer,
    start: (() -> Unit)?,
    power: ComputerPower?,
    open: (() -> Unit)?,
    wake: () -> Unit,
    modifier: Modifier = Modifier
) {
    val colors = KodosiTheme.colors
    val title = group.title.orEmpty()
    Row(
        verticalAlignment = Alignment.CenterVertically,
        modifier = modifier.fillMaxWidth().padding(top = 18.dp, bottom = 4.dp)
    ) {
        Row(
            verticalAlignment = Alignment.CenterVertically,
            modifier = Modifier.weight(1f)
                .then(if (open != null) Modifier.clickable(onClick = open) else Modifier)
                .semantics(mergeDescendants = true) { heading() }
        ) {
            val friend = group.owner != null
            AppIcon(
                if (friend) AppSymbol.PERSON else computerSymbol(power?.system),
                Modifier.size(18.dp),
                tint = if (group.away) colors.inkFaint else colors.inkMuted,
                solid = friend
            )
            Spacer(Modifier.width(7.dp))
            OneLine(title, KodosiType.subhead, colors.inkMuted, Modifier.weight(1f))
            Spacer(Modifier.width(7.dp))
            Text(
                group.folders.sumOf {
                    it.sessionIds.size
                }.toString(),
                style = KodosiType.caption,
                color = colors.inkFaint
            )
            if (open != null) {
                Spacer(Modifier.width(6.dp))
                RowArrow()
            }
        }
        if (power?.waking == true) {
            Spacer(Modifier.width(10.dp))
            Text(stringResource(R.string.waking), style = KodosiType.caption, color = colors.inkMuted)
        } else if (power?.canWake == true) {
            val wakeName = stringResource(R.string.wake_named, title)
            KodosiTextButton(
                stringResource(R.string.wake_computer),
                Modifier.semantics { contentDescription = wakeName },
                onClick = wake
            )
        }
        if (start != null) ActionIcon(AppSymbol.ADD, R.string.new_session, start)
    }
}
