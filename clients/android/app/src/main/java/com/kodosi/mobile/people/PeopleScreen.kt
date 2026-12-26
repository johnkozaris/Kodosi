package com.kodosi.mobile.people

import androidx.annotation.StringRes
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.LazyListScope
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.text.input.rememberTextFieldState
import androidx.compose.foundation.text.input.setTextAndPlaceCursorAtEnd
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.SideEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import com.kodosi.mobile.AppModel
import com.kodosi.mobile.R
import com.kodosi.mobile.account.ScannedCode
import com.kodosi.mobile.sessions.SessionsState
import com.kodosi.mobile.ui.ActionIcon
import com.kodosi.mobile.ui.AppIcon
import com.kodosi.mobile.ui.AppSymbol
import com.kodosi.mobile.ui.ButtonKind
import com.kodosi.mobile.ui.CodeScanDialog
import com.kodosi.mobile.ui.CodeScanWords
import com.kodosi.mobile.ui.EmptyState
import com.kodosi.mobile.ui.KodosiButton
import com.kodosi.mobile.ui.KodosiCard
import com.kodosi.mobile.ui.KodosiDialog
import com.kodosi.mobile.ui.KodosiField
import com.kodosi.mobile.ui.KodosiSpinner
import com.kodosi.mobile.ui.KodosiTextButton
import com.kodosi.mobile.ui.KodosiTheme
import com.kodosi.mobile.ui.ListLine
import com.kodosi.mobile.ui.PageHeader
import com.kodosi.mobile.ui.PersonAvatar
import com.kodosi.mobile.ui.PullToLoad
import com.kodosi.mobile.ui.Radius
import com.kodosi.mobile.ui.ScanCode
import com.kodosi.mobile.ui.ScanCodeCard
import com.kodosi.mobile.ui.SectionTitle
import com.kodosi.mobile.ui.WorkDialog
import com.kodosi.mobile.ui.canScanCodes
import com.kodosi.mobile.ui.copyText
import com.kodosi.mobile.ui.emptyRow
import com.kodosi.mobile.ui.loadingRow
import com.kodosi.mobile.ui.moving
import com.kodosi.mobile.ui.rememberLoading
import com.kodosi.mobile.ui.rememberWork
import com.kodosi.mobile.ui.shareText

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
    val safety = remember { PersonSafety() }
    var sending by remember { mutableStateOf(emptySet<String>()) }
    fun befriend(operation: String, handle: String) {
        if (handle in sending) return
        sending += handle
        model.act {
            try {
                model.people.act(operation, handle)
            } finally {
                sending -= handle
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
            ActionIcon(AppSymbol.QR_CODE, R.string.show_invite, { showingInvite = true })
            ActionIcon(AppSymbol.PERSON_ADD, R.string.add_friend, { adding = true })
        })
        PullToLoad(model.people::refresh, Modifier.weight(1f)) {
            LazyColumn(
                Modifier.fillMaxSize().padding(horizontal = 16.dp),
                verticalArrangement = Arrangement.spacedBy(6.dp)
            ) {
                loadingRow(!state.loaded)
                people("incoming", R.string.incoming_requests, state.incoming) { person ->
                    KodosiCard(radius = Radius.xl) {
                        ListLine(person.name, subtitle = "@${person.handle}", leading = {
                            PersonAvatar(person.name, person.userId, 40.dp)
                        }) {
                            KodosiTextButton(stringResource(R.string.report), danger = true) { safety.report(person) }
                            KodosiTextButton(stringResource(R.string.block), danger = true) { safety.block(person) }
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
                people("friends", R.string.friends, state.friends) { person ->
                    FriendCard(person, catalog.sharedBy(person.userId)) { open(person.userId) }
                }
                people("outgoing", R.string.outgoing_requests, state.outgoing) { person ->
                    ListLine(person.name, subtitle = "@${person.handle}") {
                        KodosiTextButton(stringResource(R.string.cancel_request)) {
                            model.act { model.people.act("friends.request.cancel", person.handle) }
                        }
                    }
                }
                people("blocked", R.string.blocked_people, state.blocked) { person ->
                    ListLine(person.name, subtitle = "@${person.handle}") {
                        KodosiTextButton(stringResource(R.string.unblock)) {
                            model.act { model.people.act("friends.unblock", person.handle) }
                        }
                    }
                }
                emptyRow(
                    state.loaded && state.friends.isEmpty() && state.incoming.isEmpty() && state.outgoing.isEmpty()
                ) {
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
    if (adding) AddFriendDialog(model) { adding = false }
    if (showingInvite) InviteDialog(model) { showingInvite = false }
    safety.Questions(model)
}

private fun LazyListScope.people(
    key: String,
    @StringRes title: Int,
    people: List<Person>,
    row: @Composable (Person) -> Unit
) {
    if (people.isEmpty()) return
    item(key = key) { SectionTitle(stringResource(title), Modifier.moving(this)) }
    items(people, key = { "$key-${it.userId}" }) { person -> Box(Modifier.moving(this)) { row(person) } }
}

internal fun SessionsState.sharedBy(person: String) = sessions.filter { it.ownerUserId == person && !it.hidden }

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
            accepts = ScannedCode.INVITE,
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
private fun InviteDialog(model: AppModel, close: () -> Unit) {
    val context = LocalContext.current
    val label = stringResource(R.string.your_invite)
    val loading = rememberLoading { model.people.invite() }
    val invite = loading.value
    KodosiDialog(label, close, keys = {
        KodosiTextButton(stringResource(R.string.copy_invite), enabled = invite != null) {
            invite?.let { context.copyText(it.text, label) }
        }
        KodosiButton(
            stringResource(R.string.share),
            { invite?.let { context.shareText(it.text) } },
            enabled = invite != null
        )
    }) {
        InviteCode(invite?.code, loading.failure != null, loading::again)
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
