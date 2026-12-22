package com.kodosi.mobile.people

import android.content.Intent
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.text.input.TextFieldLineLimits
import androidx.compose.foundation.text.input.rememberTextFieldState
import androidx.compose.foundation.text.input.setTextAndPlaceCursorAtEnd
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.SideEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.pluralStringResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import com.kodosi.mobile.AppModel
import com.kodosi.mobile.R
import com.kodosi.mobile.sessions.RuntimeSession
import com.kodosi.mobile.sessions.SessionCard
import com.kodosi.mobile.ui.ActionIcon
import com.kodosi.mobile.ui.AgentMark
import com.kodosi.mobile.ui.AppIcon
import com.kodosi.mobile.ui.AppSymbol
import com.kodosi.mobile.ui.ButtonKind
import com.kodosi.mobile.ui.CodeScanDialog
import com.kodosi.mobile.ui.CodeScanWords
import com.kodosi.mobile.ui.ConfirmDialog
import com.kodosi.mobile.ui.EmptyState
import com.kodosi.mobile.ui.KodosiButton
import com.kodosi.mobile.ui.KodosiCard
import com.kodosi.mobile.ui.KodosiDialog
import com.kodosi.mobile.ui.KodosiField
import com.kodosi.mobile.ui.KodosiSpinner
import com.kodosi.mobile.ui.KodosiTextButton
import com.kodosi.mobile.ui.KodosiTheme
import com.kodosi.mobile.ui.KodosiType
import com.kodosi.mobile.ui.ListLine
import com.kodosi.mobile.ui.MarkActivity
import com.kodosi.mobile.ui.PageHeader
import com.kodosi.mobile.ui.PersonAvatar
import com.kodosi.mobile.ui.ProgressCaption
import com.kodosi.mobile.ui.Radius
import com.kodosi.mobile.ui.RowArrow
import com.kodosi.mobile.ui.ScanCode
import com.kodosi.mobile.ui.ScanCodeCard
import com.kodosi.mobile.ui.SectionTitle
import com.kodosi.mobile.ui.TextEntryDialog
import com.kodosi.mobile.ui.Utf8Limit
import com.kodosi.mobile.ui.WorkDialog
import com.kodosi.mobile.ui.canScanCodes
import com.kodosi.mobile.ui.copyText
import com.kodosi.mobile.ui.fade
import com.kodosi.mobile.ui.rememberWork
import com.kodosi.mobile.ui.snappy
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.launch

@Composable
fun PeopleScreen(
    model: AppModel,
    back: () -> Unit,
    addFriend: Boolean,
    addFriendOpened: () -> Unit,
    open: (String) -> Unit
) {
    val state by model.people.state.collectAsStateWithLifecycle()
    val catalog by model.sessions.state.collectAsStateWithLifecycle()
    val opened by model.friendInvite.collectAsStateWithLifecycle()
    var adding by remember { mutableStateOf(false) }
    var showingInvite by remember { mutableStateOf(false) }
    var blocking by remember { mutableStateOf<Person?>(null) }
    var reporting by remember { mutableStateOf<Person?>(null) }
    var sending by remember { mutableStateOf(emptySet<String>()) }
    val scope = rememberCoroutineScope()
    fun befriend(operation: String, handle: String) {
        if (handle in sending) return
        sending = sending + handle
        scope.launch {
            try {
                model.runAction { model.people.act(operation, handle) }
            } finally {
                sending = sending - handle
            }
        }
    }
    SideEffect(addFriend) {
        if (!addFriend) return@SideEffect
        adding = true
        addFriendOpened()
    }
    LaunchedEffect(opened) {
        val invite = opened ?: return@LaunchedEffect
        if (!model.friendInvite.compareAndSet(invite, null)) return@LaunchedEffect
        adding = false
        showingInvite = false
        befriend("friends.befriend", invite)
    }
    Column(Modifier.fillMaxSize()) {
        PageHeader(stringResource(R.string.friends), back, actions = {
            ActionIcon(AppSymbol.REFRESH, R.string.refresh, model.people::refresh)
            ActionIcon(AppSymbol.QR_CODE, R.string.show_invite, { showingInvite = true })
            ActionIcon(AppSymbol.PERSON_ADD, R.string.add_friend, { adding = true })
        })
        LazyColumn(Modifier.weight(1f).padding(horizontal = 16.dp), verticalArrangement = Arrangement.spacedBy(6.dp)) {
            if (!state.loaded) {
                item(key = "loading") {
                    ProgressCaption(
                        stringResource(R.string.loading),
                        Modifier.animateItem(fade(), snappy(), fade()).padding(24.dp)
                    )
                }
            }
            if (state.incoming.isNotEmpty()) {
                item(key = "incoming") {
                    SectionTitle(
                        stringResource(R.string.incoming_requests),
                        Modifier.animateItem(fade(), snappy(), fade())
                    )
                }
            }
            items(state.incoming, key = { "incoming-${it.userId}" }) { person ->
                KodosiCard(Modifier.animateItem(fade(), snappy(), fade()), radius = Radius.xl) {
                    ListLine(person.name, subtitle = "@${person.handle}", leading = {
                        PersonAvatar(person.name, person.userId, 40.dp)
                    }) {
                        KodosiTextButton(stringResource(R.string.report), danger = true) { reporting = person }
                        KodosiTextButton(stringResource(R.string.block), danger = true) { blocking = person }
                        val answering = person.handle in sending
                        KodosiTextButton(stringResource(R.string.decline), enabled = !answering) {
                            model.act { model.people.act("friends.request.reject", person.handle) }
                        }
                        KodosiButton(
                            onClick = { befriend("friends.request.accept", person.handle) },
                            enabled = !answering
                        ) { Text(stringResource(R.string.accept)) }
                    }
                }
            }
            if (state.friends.isNotEmpty()) {
                item(key = "friends") {
                    SectionTitle(stringResource(R.string.friends), Modifier.animateItem(fade(), snappy(), fade()))
                }
            }
            items(state.friends, key = { it.userId }) { person ->
                FriendCard(
                    person,
                    catalog.sessions.filter { it.ownerUserId == person.userId && !it.hidden },
                    Modifier.animateItem(fade(), snappy(), fade())
                ) {
                    open(person.userId)
                }
            }
            if (state.outgoing.isNotEmpty()) {
                item(key = "outgoing") {
                    SectionTitle(
                        stringResource(R.string.outgoing_requests),
                        Modifier.animateItem(fade(), snappy(), fade())
                    )
                }
            }
            items(state.outgoing, key = { "outgoing-${it.userId}" }) { person ->
                Box(Modifier.animateItem(fade(), snappy(), fade())) {
                    ListLine(person.name, subtitle = "@${person.handle}") {
                        KodosiTextButton(stringResource(R.string.cancel_request)) {
                            model.act { model.people.act("friends.request.cancel", person.handle) }
                        }
                    }
                }
            }
            if (state.blocked.isNotEmpty()) {
                item(key = "blocked") {
                    SectionTitle(
                        stringResource(R.string.blocked_people),
                        Modifier.animateItem(fade(), snappy(), fade())
                    )
                }
            }
            items(state.blocked, key = { "blocked-${it.userId}" }) { person ->
                Box(Modifier.animateItem(fade(), snappy(), fade())) {
                    ListLine(person.name, subtitle = "@${person.handle}") {
                        KodosiTextButton(stringResource(R.string.unblock)) {
                            model.act { model.people.act("friends.unblock", person.handle) }
                        }
                    }
                }
            }
            if (state.loaded && state.friends.isEmpty() && state.incoming.isEmpty() && state.outgoing.isEmpty()) {
                item(key = "empty") {
                    Box(Modifier.animateItem(fade(), snappy(), fade())) {
                        EmptyState(
                            stringResource(R.string.friends_empty_title),
                            stringResource(R.string.friends_empty_message),
                            AppSymbol.FRIENDS
                        ) {
                            KodosiButton(stringResource(R.string.add_friend), { adding = true })
                            KodosiButton(
                                stringResource(R.string.show_invite),
                                { showingInvite = true },
                                kind = ButtonKind.SECONDARY
                            )
                        }
                    }
                }
            }
        }
    }
    if (adding) AddFriendDialog(model) { adding = false }
    if (showingInvite) InviteDialog(model) { showingInvite = false }
    blocking?.let { BlockDialog(model, it, close = { blocking = null }) }
    reporting?.let { ReportDialog(model, it) { reporting = null } }
}

@Composable
private fun AddFriendDialog(model: AppModel, close: () -> Unit) {
    val context = LocalContext.current
    val camera = remember(context) { canScanCodes(context) }
    val text = rememberTextFieldState()
    var scanning by remember { mutableStateOf(false) }
    val work = rememberWork()
    val send = {
        work.start {
            model.people.act("friends.befriend", text.text.toString().trim())
            close()
        }
    }
    WorkDialog(
        stringResource(R.string.add_friend),
        stringResource(R.string.add_friend),
        work,
        close,
        send,
        ready = text.text.isNotBlank()
    ) {
        KodosiField(text, label = stringResource(R.string.username_invite), enabled = !work.busy)
        if (camera) {
            KodosiTextButton(onClick = { scanning = true }, enabled = !work.busy) {
                AppIcon(AppSymbol.SCAN, tint = KodosiTheme.colors.accent)
                Spacer(Modifier.width(8.dp))
                Text(stringResource(R.string.scan_invite))
            }
        }
    }
    if (scanning) {
        CodeScanDialog(
            CodeScanWords(
                title = stringResource(R.string.scan_invite),
                hint = stringResource(R.string.point_at_invite),
                other = stringResource(R.string.not_an_invite),
                unavailable = stringResource(R.string.scanner_unavailable)
            ),
            accepts = PeopleStore::invite,
            found = { invite ->
                scanning = false
                text.setTextAndPlaceCursorAtEnd(invite)
                send()
            },
            dismiss = { scanning = false }
        )
    }
}

@Composable
fun BlockDialog(model: AppModel, person: Person, close: () -> Unit, blocked: () -> Unit = {}) {
    ConfirmDialog(
        stringResource(R.string.block_person, person.name),
        stringResource(R.string.block_message),
        stringResource(R.string.block),
        close,
        destructive = true
    ) {
        model.act {
            model.people.act("friends.block", person.handle)
            blocked()
        }
    }
}

@Composable
fun ReportDialog(model: AppModel, person: Person, close: () -> Unit) {
    val received = stringResource(R.string.report_received)
    val note = rememberTextFieldState()
    val work = rememberWork()
    WorkDialog(
        stringResource(R.string.report_person, person.name),
        stringResource(R.string.report),
        work,
        close,
        start = {
            work.start {
                model.people.report(person.handle, note.text.toString())
                close()
                model.notify(received)
            }
        },
        destructive = true
    ) {
        Text(stringResource(R.string.report_message))
        KodosiField(
            note,
            label = stringResource(R.string.report_note),
            enabled = !work.busy,
            lineLimits = TextFieldLineLimits.MultiLine(minHeightInLines = 3),
            inputTransformation = Utf8Limit(REPORT_NOTE_BYTES)
        )
    }
}

private const val REPORT_NOTE_BYTES = 1000

@Composable
private fun InviteDialog(model: AppModel, close: () -> Unit) {
    val context = LocalContext.current
    val label = stringResource(R.string.your_invite)
    var invite by remember { mutableStateOf<Invite?>(null) }
    var failed by remember { mutableStateOf(false) }
    var attempt by remember { mutableIntStateOf(0) }
    LaunchedEffect(attempt) {
        failed = false
        try {
            invite = model.people.invite()
            failed = invite == null
        } catch (cancelled: CancellationException) {
            throw cancelled
        } catch (failure: Exception) {
            failed = true
        }
    }
    KodosiDialog(label, close, keys = {
        KodosiTextButton(stringResource(R.string.copy_invite), enabled = invite != null) {
            invite?.let { context.copyText(it.text, label) }
        }
        KodosiButton(stringResource(R.string.share), {
            invite?.let {
                context.startActivity(
                    Intent.createChooser(
                        Intent(Intent.ACTION_SEND).setType("text/plain").putExtra(Intent.EXTRA_TEXT, it.text),
                        null
                    )
                )
            }
        }, enabled = invite != null)
    }) {
        InviteCode(invite?.code, failed) { attempt++ }
        Text(stringResource(R.string.invite_code_hint), Modifier.fillMaxWidth(), textAlign = TextAlign.Center)
    }
}

@Composable
private fun InviteCode(rows: List<String>?, failed: Boolean, retry: () -> Unit) {
    val description = stringResource(R.string.invite_code_description)
    ScanCodeCard(Modifier.widthIn(max = 360.dp).fillMaxWidth()) {
        when {
            !rows.isNullOrEmpty() -> ScanCode(rows, description)
            failed -> KodosiTextButton(stringResource(R.string.try_again), onClick = retry)
            else -> KodosiSpinner(Modifier.size(20.dp))
        }
    }
}

@Composable
private fun FriendCard(
    person: Person,
    shared: List<RuntimeSession>,
    modifier: Modifier = Modifier,
    open: (() -> Unit)? = null
) {
    val colors = KodosiTheme.colors
    KodosiCard(modifier.fillMaxWidth(), onClick = open, radius = Radius.xl) {
        Column(Modifier.padding(16.dp), verticalArrangement = Arrangement.spacedBy(14.dp)) {
            Row(horizontalArrangement = Arrangement.spacedBy(12.dp), verticalAlignment = Alignment.Top) {
                PersonAvatar(person.name, person.userId, 46.dp)
                Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(2.dp)) {
                    Row(
                        horizontalArrangement = Arrangement.spacedBy(5.dp),
                        verticalAlignment = Alignment.CenterVertically
                    ) {
                        Text(
                            person.name,
                            Modifier.weight(1f, fill = false),
                            style = KodosiType.headline,
                            color = colors.ink,
                            maxLines = 1,
                            overflow = TextOverflow.Ellipsis
                        )
                        if (person.trusted) {
                            AppIcon(
                                AppSymbol.VERIFIED,
                                Modifier.size(13.dp),
                                description = stringResource(R.string.verified),
                                tint = colors.ready,
                                solid = true
                            )
                        }
                    }
                    Text("@${person.handle}", style = KodosiType.footnote, color = colors.inkMuted)
                }
                if (open != null) RowArrow(Modifier.padding(top = 4.dp))
            }
            if (person.identityState == "changed") {
                Text(stringResource(R.string.identity_changed), style = KodosiType.footnote, color = colors.caution)
            } else if (shared.isEmpty()) {
                Text(stringResource(R.string.nothing_shared), style = KodosiType.footnote, color = colors.inkFaint)
            } else {
                Row(
                    horizontalArrangement = Arrangement.spacedBy(6.dp),
                    verticalAlignment = Alignment.CenterVertically
                ) {
                    shared.take(4).forEach {
                        AgentMark(
                            it.agent,
                            24.dp,
                            account = it.programAccount,
                            activity = if (it.isWorking) MarkActivity.WORKING else MarkActivity.AWAKE
                        )
                    }
                    Text(
                        pluralStringResource(R.plurals.session_count, shared.size, shared.size),
                        style = KodosiType.footnote,
                        color = colors.inkMuted
                    )
                }
            }
        }
    }
}

@Composable
fun FriendScreen(model: AppModel, id: String, back: () -> Unit, terminal: (String) -> Unit) {
    val people by model.people.state.collectAsStateWithLifecycle()
    val catalog by model.sessions.state.collectAsStateWithLifecycle()
    val account by model.account.state.collectAsStateWithLifecycle()
    val preferences by model.preferences.state.collectAsStateWithLifecycle()
    val person = people.friends.firstOrNull { it.userId == id }
    var verifying by remember { mutableStateOf(false) }
    var trusting by remember { mutableStateOf(false) }
    var removing by remember { mutableStateOf(false) }
    var blocking by remember { mutableStateOf<Person?>(null) }
    var reporting by remember { mutableStateOf<Person?>(null) }
    val scope = rememberCoroutineScope()
    Column(Modifier.fillMaxSize()) {
        PageHeader(person?.name ?: stringResource(R.string.friends), back)
        if (person == null) return@Column
        LazyColumn(Modifier.weight(1f).padding(horizontal = 16.dp)) {
            item {
                FriendCard(person, catalog.sessions.filter { it.ownerUserId == id && !it.hidden })
            }
            if (person.trusted) {
                item {
                    ListLine(
                        stringResource(R.string.verified),
                        subtitle = stringResource(R.string.invite_matches_identity, person.name),
                        leading = { AppIcon(AppSymbol.VERIFIED, tint = KodosiTheme.colors.ready, solid = true) }
                    )
                }
            } else {
                item {
                    KodosiTextButton(stringResource(R.string.verify_identity)) { verifying = true }
                }
            }
            if (person.identityState == "changed") {
                item {
                    KodosiTextButton(stringResource(R.string.trust_identity), enabled = !trusting) {
                        trusting = true
                        scope.launch {
                            try {
                                model.runAction { model.people.act("friends.identity.trust", person.handle) }
                            } finally {
                                trusting = false
                            }
                        }
                    }
                }
            }
            item { SectionTitle(stringResource(R.string.sessions)) }
            items(catalog.sessions.filter { it.ownerUserId == id && !it.hidden }, key = { it.id }) { session ->
                SessionCard(
                    session,
                    account.online,
                    summaryFirst = preferences.summaryFirst,
                    onClick = { terminal(session.id) },
                    modifier = Modifier.padding(vertical = 5.dp)
                )
            }
            item {
                KodosiTextButton(stringResource(R.string.remove_friend), danger = true) { removing = true }
                KodosiTextButton(stringResource(R.string.block), danger = true) { blocking = person }
                KodosiTextButton(stringResource(R.string.report), danger = true) { reporting = person }
            }
        }
    }
    blocking?.let { BlockDialog(model, it, close = { blocking = null }, blocked = back) }
    reporting?.let { ReportDialog(model, it) { reporting = null } }
    if (verifying && person != null) {
        TextEntryDialog(
            stringResource(R.string.verify_identity),
            stringResource(R.string.verify_invite),
            action = stringResource(R.string.verify_identity),
            close = { verifying = false }
        ) { model.people.act("friends.verify", person.handle, it) }
    }
    if (removing && person != null) {
        ConfirmDialog(
            stringResource(R.string.remove_friend),
            stringResource(R.string.remove_friend_message),
            stringResource(R.string.remove_friend),
            { removing = false },
            destructive = true
        ) {
            model.act {
                model.people.act("friends.remove", person.handle)
                back()
            }
        }
    }
}
