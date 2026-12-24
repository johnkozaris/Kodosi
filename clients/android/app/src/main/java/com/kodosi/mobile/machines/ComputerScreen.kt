package com.kodosi.mobile.machines

import androidx.annotation.StringRes
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.SideEffect
import androidx.compose.runtime.Stable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.selected
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import com.kodosi.mobile.AppModel
import com.kodosi.mobile.R
import com.kodosi.mobile.account.ComputerPower
import com.kodosi.mobile.account.Device
import com.kodosi.mobile.sessions.SessionSign
import com.kodosi.mobile.ui.AppIcon
import com.kodosi.mobile.ui.AppSymbol
import com.kodosi.mobile.ui.ButtonKind
import com.kodosi.mobile.ui.ButtonSize
import com.kodosi.mobile.ui.ConfirmDialog
import com.kodosi.mobile.ui.ErrorNote
import com.kodosi.mobile.ui.IconTile
import com.kodosi.mobile.ui.KodosiButton
import com.kodosi.mobile.ui.KodosiTextButton
import com.kodosi.mobile.ui.KodosiTheme
import com.kodosi.mobile.ui.KodosiType
import com.kodosi.mobile.ui.ListButton
import com.kodosi.mobile.ui.ListGroup
import com.kodosi.mobile.ui.ListLine
import com.kodosi.mobile.ui.PageHeader
import com.kodosi.mobile.ui.RuntimePermission
import com.kodosi.mobile.ui.StatusSign
import com.kodosi.mobile.ui.TileTint
import com.kodosi.mobile.ui.WhileResumed
import com.kodosi.mobile.ui.rememberLocalNetworkPermission
import com.kodosi.mobile.ui.rememberWakeGate

private class AwakeChoice(val value: String, @StringRes val title: Int, val symbol: AppSymbol, val tint: Color)

private val awakeChoices = listOf(
    AwakeChoice("agents", R.string.keep_awake_agents, AppSymbol.AGENTS, TileTint.blue),
    AwakeChoice("always", R.string.keep_awake_always, AppSymbol.AWAKE, TileTint.orange),
    AwakeChoice("never", R.string.keep_awake_never, AppSymbol.ASLEEP, TileTint.purple)
)

@Composable
fun ComputerScreen(model: AppModel, id: String, back: (() -> Unit)?, terminal: (String) -> Unit) {
    key(id) { ComputerDetail(model, id, back, terminal) }
}

@Composable
private fun ComputerDetail(model: AppModel, id: String, back: (() -> Unit)?, terminal: (String) -> Unit) {
    val account by model.account.state.collectAsStateWithLifecycle()
    val device = account.otherDevice(id)
    val power = account.power[id]
    val online = device != null && account.isOnline(id)
    val ready = account.readyForSleep(id)
    // A question is about the computer as the person saw it.
    val asks = remember(ready) { SleepAsks() }
    var removing by remember { mutableStateOf(false) }
    val localNetwork = rememberLocalNetworkPermission(model.preferences)
    val wakeGate = rememberWakeGate(model.preferences, localNetwork)
    val launcher = model.launcher(id)
    val launched by launcher.state.collectAsStateWithLifecycle()
    SideEffect(device == null) {
        if (device == null) back?.invoke()
    }
    WhileResumed(launcher, online) { if (online) launcher.look(updates = true) }
    Column(Modifier.fillMaxSize(), horizontalAlignment = Alignment.CenterHorizontally) {
        PageHeader(device?.label.orEmpty(), back)
        if (device == null) return@Column
        LazyColumn(
            Modifier.weight(1f).widthIn(max = 760.dp).fillMaxWidth(),
            contentPadding = PaddingValues(start = 16.dp, end = 16.dp, top = 8.dp, bottom = 24.dp),
            verticalArrangement = Arrangement.spacedBy(22.dp)
        ) {
            item {
                ComputerHead(device, power, online, canSleep = ready != null, sleep = { asks.sleep = true }) {
                    wakeGate { model.account.wakeComputer(id) }
                }
            }
            if (power?.problem != null) item { ComputerProblem(model, power, localNetwork) }
            if (power?.keepAwake != null) item { StayAwake(model, power, enabled = ready != null) }
            if (power?.wakes != null) {
                item { WakeFromSleep(power, test = { asks.test = true }.takeIf { ready?.canTest == true }) }
            }
            if (online && launched.allAgents.isNotEmpty()) {
                item { ComputerAgents(model, launcher, launched, terminal) }
            }
            if (device.deviceId != account.selfDeviceId) {
                item {
                    KodosiTextButton(
                        stringResource(R.string.remove),
                        Modifier.padding(start = 4.dp),
                        danger = true
                    ) { removing = true }
                }
            }
        }
    }
    if (device == null) return
    if (ready != null) SleepQuestions(model, device, ready, asks, wakeGate)
    if (removing) {
        ConfirmDialog(
            stringResource(R.string.remove),
            stringResource(R.string.remove_device_message),
            stringResource(R.string.remove),
            { removing = false },
            destructive = true
        ) { model.act { model.account.revokeDevice(device) } }
    }
}

/** What the page asks before the computer sleeps, or tries to wake. */
@Stable
private class SleepAsks {
    var sleep by mutableStateOf(false)
    var test by mutableStateOf(false)
}

@Composable
private fun ComputerHead(
    device: Device,
    power: ComputerPower?,
    online: Boolean,
    canSleep: Boolean,
    sleep: () -> Unit,
    wake: () -> Unit
) {
    val colors = KodosiTheme.colors
    Column(
        Modifier.fillMaxWidth(),
        horizontalAlignment = Alignment.CenterHorizontally,
        verticalArrangement = Arrangement.spacedBy(8.dp)
    ) {
        IconTile(computerSymbol(power?.system), TileTint.graphite, 56.dp)
        Text(device.label, style = KodosiType.title, color = colors.ink, textAlign = TextAlign.Center)
        val kind = power?.kind ?: if (online) "" else stringResource(R.string.offline)
        if (kind.isNotEmpty()) {
            Text(kind, style = KodosiType.footnote, color = colors.inkMuted, textAlign = TextAlign.Center)
        }
        if (power?.busy != null) {
            Text(
                stringResource(if (power.waking) R.string.waking else R.string.checking_wake),
                style = KodosiType.footnote,
                color = colors.inkMuted
            )
        } else if (power?.canWake == true) {
            KodosiButton(stringResource(R.string.wake_computer), wake)
        } else if (canSleep) {
            KodosiButton(stringResource(R.string.sleep_computer), sleep, kind = ButtonKind.SECONDARY)
        }
    }
}

/** Why the computer does not wake, with the key for the permission that is missing. */
@Composable
private fun ComputerProblem(model: AppModel, power: ComputerPower, localNetwork: RuntimePermission?) {
    val missing = localNetwork?.takeIf { power.checkLocalNetwork && !it.granted }
    val allow: (@Composable () -> Unit)? = missing?.let { permission ->
        {
            val blocked = permission.permanentlyDenied
            KodosiTextButton(stringResource(if (blocked) R.string.open_settings else R.string.permission_allow)) {
                model.preferences.localNetworkAsked()
                permission.request(opensSettings = true) { allowed ->
                    if (allowed && power.canWake) model.account.wakeComputer(power.deviceId)
                }
            }
        }
    }
    ErrorNote(power.problem.orEmpty(), Modifier.fillMaxWidth(), allow)
}

@Composable
private fun StayAwake(model: AppModel, power: ComputerPower, enabled: Boolean) {
    ListGroup(
        title = stringResource(R.string.stay_awake),
        footer = stringResource(R.string.stay_awake_battery).takeIf { power.keepAwake == "always" }
    ) {
        awakeChoices.forEach { choice ->
            val chosen = power.keepAwake == choice.value
            ListButton(
                { if (!chosen) model.account.keepAwake(power.deviceId, choice.value) },
                Modifier.semantics { selected = chosen },
                enabled = enabled
            ) {
                ListLine(stringResource(choice.title), leading = { IconTile(choice.symbol, choice.tint) }) {
                    if (chosen) {
                        AppIcon(AppSymbol.CHECK, Modifier.size(14.dp), tint = KodosiTheme.colors.accentStrong)
                    }
                }
            }
        }
    }
}

/** Whether the computer wakes when it is asked. [test] tries it. */
@Composable
private fun WakeFromSleep(power: ComputerPower, test: (() -> Unit)?) {
    ListGroup {
        ListLine(
            stringResource(R.string.wake_from_sleep),
            subtitle = power.note.takeIf { power.wakes == "blocked" },
            leading = { IconTile(AppSymbol.ALARM, TileTint.teal) }
        ) {
            when (power.wakes) {
                "tested" -> StatusSign(SessionSign.DONE, 14.dp)
                "blocked" -> StatusSign(SessionSign.FAILED, 14.dp)
            }
            if (test != null) {
                KodosiButton(
                    stringResource(R.string.check_wake),
                    test,
                    kind = ButtonKind.SECONDARY,
                    size = ButtonSize.SMALL
                )
            }
        }
    }
}

@Composable
private fun SleepQuestions(
    model: AppModel,
    device: Device,
    ready: ComputerPower,
    asks: SleepAsks,
    wakeGate: (() -> Unit) -> Unit
) {
    if (asks.sleep) {
        ConfirmDialog(
            stringResource(R.string.sleep_computer_title, device.label),
            listOfNotNull(stringResource(R.string.sleep_computer_message), ready.sleepWarning).joinToString("\n\n"),
            stringResource(R.string.sleep_computer),
            { asks.sleep = false }
        ) { model.act { model.account.sleepComputer(ready) } }
    }
    if (asks.test && ready.canTest) {
        ConfirmDialog(
            stringResource(R.string.check_wake_title, device.label),
            stringResource(R.string.check_wake_message),
            stringResource(R.string.check_wake),
            { asks.test = false }
        ) { wakeGate { model.account.testWake(ready) } }
    }
}
