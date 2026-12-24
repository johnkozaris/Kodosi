package com.kodosi.mobile.machines

import androidx.compose.runtime.Composable
import androidx.compose.ui.res.stringResource
import com.kodosi.mobile.AppModel
import com.kodosi.mobile.R
import com.kodosi.mobile.account.Device
import com.kodosi.mobile.ui.ConfirmDialog

internal val Device.name: String
    @Composable get() = if (recoveryKey) stringResource(R.string.recovery_key) else label

/** Asks before a device loses its access. */
@Composable
internal fun RemoveDeviceDialog(model: AppModel, device: Device, close: () -> Unit) = ConfirmDialog(
    stringResource(R.string.remove_title, device.name),
    device.removal,
    stringResource(R.string.remove),
    close,
    destructive = true
) { model.act { model.account.revokeDevice(device) } }
