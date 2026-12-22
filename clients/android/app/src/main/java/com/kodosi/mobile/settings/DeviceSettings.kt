package com.kodosi.mobile.settings

import android.content.ClipData
import android.content.ClipDescription
import android.content.ClipboardManager
import android.os.PersistableBundle
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.width
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.Stable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.unit.dp
import com.kodosi.mobile.AppModel
import com.kodosi.mobile.R
import com.kodosi.mobile.account.AccountState
import com.kodosi.mobile.account.Device
import com.kodosi.mobile.account.DeviceCode
import com.kodosi.mobile.machines.computerKind
import com.kodosi.mobile.machines.computerSymbol
import com.kodosi.mobile.ui.AppIcon
import com.kodosi.mobile.ui.AppSymbol
import com.kodosi.mobile.ui.ButtonKind
import com.kodosi.mobile.ui.ButtonSize
import com.kodosi.mobile.ui.CodeScanDialog
import com.kodosi.mobile.ui.CodeScanWords
import com.kodosi.mobile.ui.ConfirmDialog
import com.kodosi.mobile.ui.IconTile
import com.kodosi.mobile.ui.KodosiButton
import com.kodosi.mobile.ui.KodosiDialog
import com.kodosi.mobile.ui.KodosiTextButton
import com.kodosi.mobile.ui.KodosiTheme
import com.kodosi.mobile.ui.KodosiType
import com.kodosi.mobile.ui.ListButton
import com.kodosi.mobile.ui.ListGroup
import com.kodosi.mobile.ui.ListLine
import com.kodosi.mobile.ui.RowArrow
import com.kodosi.mobile.ui.TextEntryDialog
import com.kodosi.mobile.ui.TileTint
import com.kodosi.mobile.ui.canScanCodes

/** What someone is asked about their devices. The page holds it, because the list drops what scrolls away. */
@Stable
internal class DeviceAsks {
    var approving by mutableStateOf(false)
    var scanning by mutableStateOf(false)
    var checked by mutableStateOf<Pair<String, String>?>(null)
    var removing by mutableStateOf<Device?>(null)
    var creatingRecovery by mutableStateOf(false)
    var recovery by mutableStateOf<String?>(null)
}

@Composable
internal fun DeviceList(model: AppModel, account: AccountState, asks: DeviceAsks, computer: (String) -> Unit) {
    val colors = KodosiTheme.colors
    ListGroup(title = stringResource(R.string.your_devices)) {
        account.reset?.takeIf { !it.thisDevice }?.let { reset ->
            ListLine(
                reset.deviceLabel,
                subtitle = stringResource(
                    R.string.start_fresh_wait,
                    java.text.DateFormat.getDateTimeInstance().format(java.util.Date(reset.readyAtMs))
                ),
                leading = { IconTile(AppSymbol.WARNING, TileTint.amber) }
            ) {
                KodosiButton(
                    stringResource(R.string.stop_reset),
                    model.account::stopReset,
                    kind = ButtonKind.SECONDARY,
                    size = ButtonSize.SMALL
                )
            }
        }
        account.devices.sortedBy {
            when {
                it.deviceId == account.selfDeviceId -> 0
                it.recoveryKey -> 2
                else -> 1
            }
        }.forEach { device ->
            val power = account.power[device.deviceId]
            if (power != null && device.deviceId != account.selfDeviceId) {
                ListButton({ computer(device.deviceId) }) {
                    ListLine(
                        device.label,
                        subtitle = computerKind(power, device.deviceId in account.onlineHosts),
                        leading = { IconTile(computerSymbol(power.system), TileTint.graphite) }
                    ) {
                        if (power.busy != null) {
                            Text(
                                stringResource(
                                    if (power.waking) R.string.waking else R.string.checking_wake
                                ),
                                style = KodosiType.footnote,
                                color = colors.inkMuted
                            )
                        }
                        RowArrow()
                    }
                }
            } else {
                ListLine(
                    if (device.recoveryKey) stringResource(R.string.recovery_key) else device.label,
                    subtitle = when {
                        device.deviceId == account.selfDeviceId -> stringResource(R.string.this_device)
                        device.recoveryKey -> stringResource(R.string.recovery_message)
                        else -> null
                    },
                    leading = {
                        IconTile(
                            when {
                                device.recoveryKey -> AppSymbol.KEY
                                device.deviceId == account.selfDeviceId -> AppSymbol.PHONE
                                else -> AppSymbol.PAIR
                            },
                            if (device.recoveryKey) TileTint.amber else TileTint.graphite
                        )
                    }
                ) {
                    if (device.deviceId != account.selfDeviceId) {
                        KodosiTextButton(stringResource(R.string.remove)) { asks.removing = device }
                    }
                }
            }
        }
        account.requests.forEach { request ->
            ListLine(
                request.deviceLabel,
                subtitle = stringResource(R.string.waiting_for_approval),
                leading = { IconTile(AppSymbol.PAIR, TileTint.blue) }
            ) {
                KodosiButton(
                    stringResource(R.string.approve),
                    { asks.approving = true },
                    size = ButtonSize.SMALL
                )
            }
        }
        ListButton({ asks.approving = true }) {
            ListLine(stringResource(R.string.add_device), leading = {
                IconTile(AppSymbol.PAIR, TileTint.blue)
            }) {
                RowArrow()
            }
        }
    }
}

@Composable
internal fun RecoveryKeySettings(asks: DeviceAsks) {
    ListGroup(
        title = stringResource(R.string.recovery_key),
        footer = stringResource(R.string.recovery_message)
    ) {
        ListButton({ asks.creatingRecovery = true }) {
            ListLine(stringResource(R.string.create_recovery_key), leading = {
                IconTile(AppSymbol.KEY, TileTint.amber)
            }) {
                RowArrow()
            }
        }
    }
}

@Composable
internal fun DeviceQuestions(model: AppModel, account: AccountState, asks: DeviceAsks) {
    val context = LocalContext.current
    val colors = KodosiTheme.colors
    val scope = rememberCoroutineScope()
    val camera = remember(context) { canScanCodes(context) }
    if (asks.approving) {
        TextEntryDialog(
            stringResource(R.string.add_device),
            stringResource(R.string.device_code),
            action = stringResource(R.string.check_device),
            extra = {
                if (camera) {
                    KodosiTextButton(onClick = { asks.scanning = true }) {
                        AppIcon(AppSymbol.SCAN, tint = colors.accent)
                        Spacer(Modifier.width(8.dp))
                        Text(stringResource(R.string.scan_code))
                    }
                }
            },
            close = { asks.approving = false }
        ) { code -> model.account.checkDevice(code)?.let { asks.checked = code to it } }
    }
    if (asks.scanning) {
        CodeScanDialog(
            CodeScanWords(
                title = stringResource(R.string.scan_code),
                hint = stringResource(R.string.point_at_device_code),
                other = stringResource(R.string.not_a_new_device_code),
                unavailable = stringResource(R.string.code_scanner_unavailable)
            ),
            accepts = DeviceCode::approve,
            found = { code ->
                asks.scanning = false
                asks.approving = false
                model.act { model.account.checkDevice(code)?.let { asks.checked = code to it } }
            },
            dismiss = { asks.scanning = false }
        )
    }
    asks.checked?.let { (code, label) ->
        ConfirmDialog(
            stringResource(R.string.approve_device_title),
            label,
            stringResource(R.string.approve),
            { asks.checked = null }
        ) { model.act { model.account.approveDevice(code) } }
    }
    asks.removing?.let { device ->
        ConfirmDialog(
            stringResource(R.string.remove),
            stringResource(
                if (device.recoveryKey) R.string.replace_recovery_key_message else R.string.remove_device_message
            ),
            stringResource(R.string.remove),
            { asks.removing = null },
            destructive = true
        ) { model.act { model.account.revokeDevice(device) } }
    }
    if (asks.creatingRecovery) {
        val replaces = account.devices.any { it.recoveryKey }
        ConfirmDialog(
            stringResource(R.string.create_recovery_key),
            stringResource(if (replaces) R.string.replace_recovery_key_message else R.string.recovery_message),
            stringResource(R.string.create),
            { asks.creatingRecovery = false }
        ) { model.act { asks.recovery = model.account.createRecoveryKey() } }
    }
    asks.recovery?.let { key ->
        val label = stringResource(R.string.recovery_key)
        KodosiDialog(label, { asks.recovery = null }, keys = {
            KodosiTextButton(stringResource(R.string.copy)) {
                val clip = ClipData.newPlainText(label, key)
                clip.description.extras =
                    PersistableBundle().apply { putBoolean(ClipDescription.EXTRA_IS_SENSITIVE, true) }
                context.getSystemService(ClipboardManager::class.java).setPrimaryClip(clip)
            }
            KodosiTextButton(stringResource(R.string.close)) { asks.recovery = null }
        }, secure = true) {
            Text(stringResource(R.string.keep_recovery_key))
            // Copy only through the action that marks the clipboard content sensitive.
            Text(key, style = KodosiType.body, color = colors.ink)
        }
    }
}
