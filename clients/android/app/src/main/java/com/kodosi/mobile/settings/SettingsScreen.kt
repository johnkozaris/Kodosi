package com.kodosi.mobile.settings

import android.Manifest
import android.os.Build
import androidx.activity.compose.LocalActivity
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.SideEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.LifecycleResumeEffect
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import com.kodosi.mobile.AppModel
import com.kodosi.mobile.BarLayout
import com.kodosi.mobile.BuildConfig
import com.kodosi.mobile.Place
import com.kodosi.mobile.R
import com.kodosi.mobile.RestPlaces
import com.kodosi.mobile.account.AppLock
import com.kodosi.mobile.notifications.FirebaseConfiguration
import com.kodosi.mobile.sessions.TerminalPreview
import com.kodosi.mobile.ui.AppIcon
import com.kodosi.mobile.ui.AppSymbol
import com.kodosi.mobile.ui.ButtonKind
import com.kodosi.mobile.ui.ButtonSize
import com.kodosi.mobile.ui.ConfirmDialog
import com.kodosi.mobile.ui.CountBadge
import com.kodosi.mobile.ui.IconTile
import com.kodosi.mobile.ui.KodosiButton
import com.kodosi.mobile.ui.KodosiTextButton
import com.kodosi.mobile.ui.KodosiTheme
import com.kodosi.mobile.ui.KodosiType
import com.kodosi.mobile.ui.ListButton
import com.kodosi.mobile.ui.ListGroup
import com.kodosi.mobile.ui.ListLine
import com.kodosi.mobile.ui.LocalLinkOpener
import com.kodosi.mobile.ui.PageHeader
import com.kodosi.mobile.ui.PersonAvatar
import com.kodosi.mobile.ui.RowArrow
import com.kodosi.mobile.ui.SwitchRow
import com.kodosi.mobile.ui.TileTint
import com.kodosi.mobile.ui.notificationSettingsIntent
import com.kodosi.mobile.ui.raised
import com.kodosi.mobile.ui.rememberRuntimePermission
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.launch

@Composable
internal fun SettingsScreen(
    model: AppModel,
    back: (() -> Unit)?,
    narrow: Boolean,
    rest: List<Place>,
    count: (Place) -> Int,
    open: (Place) -> Unit,
    friends: () -> Unit,
    licenses: () -> Unit,
    computer: (String) -> Unit
) {
    val account by model.account.state.collectAsStateWithLifecycle()
    val people by model.people.state.collectAsStateWithLifecycle()
    val preferences by model.preferences.state.collectAsStateWithLifecycle()
    val launchers = account.computers.map { model.launcher(it.deviceId) }
    val launched = launchers.map { launcher ->
        key(launcher.computer) { launcher.state.collectAsStateWithLifecycle().value }
    }
    val colors = KodosiTheme.colors
    val activity = LocalActivity.current ?: return
    val scope = rememberCoroutineScope()
    var signOut by remember { mutableStateOf(false) }
    var delete by remember { mutableStateOf(false) }
    val asks = remember(account.userId) { DeviceAsks() }
    val links = LocalLinkOpener.current
    var canLock by remember { mutableStateOf(AppLock.canLock(activity)) }
    var allowed by remember { mutableStateOf(NotificationAccess(model.notifications)) }
    val notificationPermission = rememberRuntimePermission(
        Manifest.permission.POST_NOTIFICATIONS,
        model.preferences,
        ::notificationSettingsIntent
    ) {
        allowed = NotificationAccess(model.notifications)
        model.updatePush(force = true)
    }
    val localNetworkPermission = if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.CINNAMON_BUN) {
        rememberRuntimePermission(Manifest.permission.ACCESS_LOCAL_NETWORK, model.preferences)
    } else {
        null
    }
    LifecycleResumeEffect(Unit) {
        canLock = AppLock.canLock(activity)
        allowed = NotificationAccess(model.notifications)
        onPauseOrDispose {}
    }
    LaunchedEffect(launchers) {
        launchers.forEach { launcher ->
            launch {
                try {
                    launcher.agents()
                } catch (cancelled: CancellationException) {
                    throw cancelled
                } catch (_: Exception) {
                    // Without an answer the page shows nothing of that computer's agents.
                }
            }
        }
    }
    SideEffect(account.deletionPage) {
        account.deletionPage?.let {
            links.open(it)
            model.account.openedDeletionPage()
        }
    }
    Column(Modifier.fillMaxSize(), horizontalAlignment = Alignment.CenterHorizontally) {
        PageHeader(stringResource(R.string.settings), back)
        LazyColumn(
            Modifier.weight(1f).widthIn(max = 760.dp).fillMaxWidth(),
            contentPadding = PaddingValues(start = 16.dp, end = 16.dp, bottom = 24.dp),
            verticalArrangement = Arrangement.spacedBy(22.dp)
        ) {
            item {
                val name = account.displayName ?: stringResource(R.string.you)
                FlowRow(
                    Modifier.fillMaxWidth().raised(colors, RoundedCornerShape(18.dp)).padding(16.dp),
                    horizontalArrangement = Arrangement.spacedBy(14.dp),
                    verticalArrangement = Arrangement.spacedBy(14.dp),
                    itemVerticalAlignment = Alignment.CenterVertically
                ) {
                    Row(
                        verticalAlignment = Alignment.CenterVertically,
                        horizontalArrangement = Arrangement.spacedBy(14.dp)
                    ) {
                        PersonAvatar(name, own = true, size = 52.dp)
                        Column(verticalArrangement = Arrangement.spacedBy(3.dp)) {
                            Text(name, style = KodosiType.title, color = colors.ink, maxLines = 2)
                            Row(
                                horizontalArrangement = Arrangement.spacedBy(5.dp),
                                verticalAlignment = Alignment.CenterVertically
                            ) {
                                AppIcon(AppSymbol.LOCK, Modifier.size(11.dp), solid = true)
                                Text(
                                    stringResource(R.string.encrypted_end_to_end),
                                    style = KodosiType.footnote,
                                    color = colors.inkMuted
                                )
                            }
                        }
                    }
                    KodosiButton(
                        stringResource(R.string.sign_out),
                        { signOut = true },
                        kind = ButtonKind.SECONDARY,
                        size = ButtonSize.SMALL
                    )
                }
            }
            if (rest.isNotEmpty()) {
                item { RestPlaces(rest, count, open) }
            }
            item {
                ListGroup {
                    ListButton(friends) {
                        ListLine(stringResource(R.string.friends), leading = {
                            IconTile(AppSymbol.FRIENDS, TileTint.blue)
                        }) {
                            if (people.incoming.isNotEmpty()) {
                                CountBadge(people.incoming.size)
                            }
                            RowArrow()
                        }
                    }
                }
            }
            item { DeviceList(model, account, asks, computer) }
            item { RecoveryKeySettings(asks) }
            item { AppearanceSettings(model, preferences) }
            item { TerminalPreview(preferences.textSize) }
            item { SessionSettings(model, preferences) }
            if (launched.any { state -> state.agents.any { it.chat } }) {
                item { AgentViews(model, launchers, launched) }
            }
            if (account.isReady) {
                item { key(account.userId) { SpeechSettings(model.speech) } }
            }
            item {
                ListGroup(title = stringResource(R.string.privacy)) {
                    SwitchRow(
                        stringResource(R.string.app_lock),
                        preferences.lock && canLock,
                        { on -> scope.launch { model.lock.enable(activity, on) } },
                        leading = { IconTile(AppSymbol.LOCK, TileTint.green) },
                        subtitle = stringResource(if (canLock) R.string.app_lock_message else R.string.set_device_lock),
                        enabled = canLock
                    )
                }
            }
            item { DocumentSettings(model, preferences) }
            if (narrow) {
                item {
                    ListGroup(title = stringResource(R.string.next_to_sessions)) {
                        BarKeys(BarLayout.of(preferences.barLayout)) { next ->
                            model.preferences.update { it.copy(barLayout = next.saved) }
                        }
                    }
                }
            }
            item { LanguageSettings() }
            if (FirebaseConfiguration.available) {
                item { NotificationSettings(model, preferences, notificationPermission, allowed) }
            }
            if (localNetworkPermission != null) {
                item { LocalNetworkSettings(model, localNetworkPermission) }
            }
            item {
                ListGroup(title = stringResource(R.string.about)) {
                    ListLine(
                        stringResource(R.string.version),
                        leading = { IconTile(AppSymbol.ABOUT, TileTint.blue) }
                    ) { Text(BuildConfig.VERSION_NAME, style = KodosiType.body, color = colors.inkMuted) }
                    ListButton(licenses) {
                        ListLine(stringResource(R.string.licenses), leading = {
                            IconTile(AppSymbol.FILE, TileTint.graphite)
                        }) {
                            RowArrow()
                        }
                    }
                    listOf(
                        Triple(R.string.privacy_policy, AppSymbol.SHIELD_LOCK, "https://kodosi.com/privacy"),
                        Triple(R.string.terms_of_use, AppSymbol.TEXT, "https://kodosi.com/terms"),
                        Triple(R.string.support, AppSymbol.SUPPORT, "https://kodosi.com/support")
                    ).forEachIndexed { index, (label, symbol, address) ->
                        ListButton({ links.open(address) }) {
                            ListLine(stringResource(label), leading = {
                                IconTile(symbol, listOf(TileTint.teal, TileTint.purple, TileTint.orange)[index])
                            }) {
                                RowArrow()
                            }
                        }
                    }
                }
            }
            item {
                if (account.deleting) {
                    ListGroup {
                        ListLine(stringResource(R.string.confirm_account_deletion), leading = {
                            IconTile(AppSymbol.TRASH, TileTint.red)
                        }) {
                            KodosiTextButton(onClick = model.account::cancelDeletion) {
                                Text(stringResource(R.string.cancel))
                            }
                        }
                    }
                } else {
                    KodosiTextButton(onClick = { delete = true }) {
                        Text(stringResource(R.string.delete_account), color = KodosiTheme.colors.danger)
                    }
                }
            }
        }
    }
    if (signOut) {
        ConfirmDialog(
            stringResource(
                R.string.sign_out_title
            ),
            stringResource(R.string.sign_out_message),
            stringResource(R.string.sign_out),
            {
                signOut =
                    false
            },
            {
                signOut = false
                model.account.signOut()
            },
            destructive = true
        )
    }
    if (delete) {
        ConfirmDialog(
            stringResource(
                R.string.delete_account_title
            ),
            stringResource(R.string.delete_account_message),
            stringResource(R.string.delete_account),
            {
                delete =
                    false
            },
            {
                delete = false
                model.account.deleteAccount()
            },
            destructive = true
        )
    }
    DeviceQuestions(model, account, asks)
}
