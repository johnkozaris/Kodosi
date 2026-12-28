package com.kodosi.mobile.people

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.pluralStringResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import com.kodosi.mobile.AppModel
import com.kodosi.mobile.R
import com.kodosi.mobile.sessions.RuntimeSession
import com.kodosi.mobile.sessions.SessionCard
import com.kodosi.mobile.sessions.SessionList
import com.kodosi.mobile.ui.AgentMark
import com.kodosi.mobile.ui.AppIcon
import com.kodosi.mobile.ui.AppSymbol
import com.kodosi.mobile.ui.ConfirmDialog
import com.kodosi.mobile.ui.KodosiCard
import com.kodosi.mobile.ui.KodosiTextButton
import com.kodosi.mobile.ui.KodosiTheme
import com.kodosi.mobile.ui.KodosiType
import com.kodosi.mobile.ui.ListLine
import com.kodosi.mobile.ui.MarkActivity
import com.kodosi.mobile.ui.OneLine
import com.kodosi.mobile.ui.PageHeader
import com.kodosi.mobile.ui.PersonAvatar
import com.kodosi.mobile.ui.Radius
import com.kodosi.mobile.ui.RowArrow
import com.kodosi.mobile.ui.SectionTitle
import com.kodosi.mobile.ui.SpacedRow
import com.kodosi.mobile.ui.TextEntryDialog

@Composable
fun FriendScreen(model: AppModel, id: String, back: () -> Unit, terminal: (String) -> Unit) {
    val people by model.people.state.collectAsStateWithLifecycle()
    val catalog by model.sessions.state.collectAsStateWithLifecycle()
    val account by model.account.state.collectAsStateWithLifecycle()
    val preferences by model.preferences.state.collectAsStateWithLifecycle()
    val person = people.friends.firstOrNull { it.userId == id }
    val shared = catalog.sharedBy(id)
    val viewers = rememberViewers(model)
    var verifying by remember { mutableStateOf(false) }
    var trusting by remember { mutableStateOf(false) }
    var removing by remember { mutableStateOf(false) }
    val safety = remember { PersonSafety() }
    Column(Modifier.fillMaxSize()) {
        PageHeader(person?.name ?: stringResource(R.string.friends), back)
        if (person == null) return@Column
        LazyColumn(Modifier.weight(1f).padding(horizontal = 16.dp)) {
            item {
                FriendCard(person, shared)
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
            if (person.identityChanged && !person.inviteNeeded) {
                item {
                    KodosiTextButton(stringResource(R.string.trust_identity), enabled = !trusting) {
                        trusting = true
                        model.act {
                            try {
                                model.people.act("friends.identity.trust", person.handle)
                            } finally {
                                trusting = false
                            }
                        }
                    }
                }
            }
            item { SectionTitle(stringResource(R.string.sessions)) }
            items(shared, key = { it.id }) { session ->
                SessionCard(
                    session,
                    preferences.summaryFirst,
                    viewers(session),
                    SessionList.FRIEND,
                    onClick = { terminal(session.id) },
                    modifier = Modifier.padding(vertical = 5.dp)
                )
            }
            item {
                KodosiTextButton(stringResource(R.string.remove_friend), danger = true) { removing = true }
                KodosiTextButton(stringResource(R.string.block), danger = true) { safety.block(person) }
                KodosiTextButton(stringResource(R.string.report), danger = true) { safety.report(person) }
            }
        }
    }
    safety.Questions(model, blocked = back)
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
            stringResource(R.string.remove_title, person.name),
            stringResource(R.string.remove_friend_message),
            stringResource(R.string.remove),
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

@Composable
fun FriendCard(person: Person, shared: List<RuntimeSession>, open: (() -> Unit)? = null) {
    val colors = KodosiTheme.colors
    KodosiCard(Modifier.fillMaxWidth(), onClick = open, radius = Radius.xl) {
        Column(Modifier.padding(16.dp), verticalArrangement = Arrangement.spacedBy(14.dp)) {
            Row(horizontalArrangement = Arrangement.spacedBy(12.dp), verticalAlignment = Alignment.Top) {
                PersonAvatar(person.name, person.userId, 46.dp)
                Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(2.dp)) {
                    SpacedRow(5.dp) {
                        OneLine(person.name, KodosiType.headline, colors.ink, Modifier.weight(1f, fill = false))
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
            if (person.identityChanged) {
                val advice =
                    if (person.inviteNeeded) R.string.identity_changed_invite else R.string.identity_changed_trust
                Text(stringResource(advice), style = KodosiType.footnote, color = colors.caution)
            } else if (shared.isEmpty()) {
                Text(stringResource(R.string.nothing_shared), style = KodosiType.footnote, color = colors.inkFaint)
            } else {
                SpacedRow(6.dp) {
                    shared.take(4).forEach {
                        AgentMark(
                            it,
                            24.dp,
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
