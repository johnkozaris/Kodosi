package com.kodosi.mobile.launcher

import androidx.compose.runtime.Composable
import androidx.compose.ui.res.stringResource
import com.kodosi.mobile.R
import com.kodosi.mobile.account.AccountState
import com.kodosi.mobile.account.ComputerPower
import com.kodosi.mobile.ui.IconTile
import com.kodosi.mobile.ui.MenuPicker
import com.kodosi.mobile.ui.TileTint
import com.kodosi.mobile.ui.computerSymbol

/** The computers that can start a session, and the ones that can be woken for it. */
@Composable
internal fun ComputerPicker(
    account: AccountState,
    chosen: String,
    enabled: Boolean,
    wake: (String) -> Unit,
    choose: (String) -> Unit
) {
    val online = account.computers.firstOrNull { it.deviceId == chosen }
    val label = online?.label
        ?: account.otherDevice(chosen)?.let { stringResource(R.string.computer_offline, it.label) }
        ?: stringResource(R.string.offline)
    val options = buildList {
        if (online == null) add(chosen to label)
        account.computers.forEach { add(it.deviceId to it.label) }
        account.asleep.forEach { add(WAKE + it.deviceId to wakeName(it)) }
    }
    MenuPicker(
        stringResource(R.string.computer),
        label,
        options,
        leading = { IconTile(computerSymbol(account.power[chosen]?.system), TileTint.graphite) },
        enabled = enabled
    ) { picked ->
        val sleeper = picked.removePrefix(WAKE)
        when {
            sleeper == picked -> choose(picked)
            account.power[sleeper]?.waking != true -> wake(sleeper)
        }
    }
}

@Composable
internal fun wakeName(asleep: ComputerPower): String =
    stringResource(if (asleep.waking) R.string.waking_named else R.string.wake_named, asleep.label)

private const val WAKE = "wake:"
