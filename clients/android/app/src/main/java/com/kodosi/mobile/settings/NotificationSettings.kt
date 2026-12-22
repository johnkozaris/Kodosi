package com.kodosi.mobile.settings

import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.stringResource
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import com.kodosi.mobile.AppModel
import com.kodosi.mobile.EpaperMaker
import com.kodosi.mobile.Preferences
import com.kodosi.mobile.R
import com.kodosi.mobile.sessions.SessionNotifications
import com.kodosi.mobile.ui.AppSymbol
import com.kodosi.mobile.ui.IconTile
import com.kodosi.mobile.ui.ListButton
import com.kodosi.mobile.ui.ListGroup
import com.kodosi.mobile.ui.ListLine
import com.kodosi.mobile.ui.RowArrow
import com.kodosi.mobile.ui.RuntimePermission
import com.kodosi.mobile.ui.SwitchRow
import com.kodosi.mobile.ui.TileTint
import com.kodosi.mobile.ui.notificationSettingsIntent

/** What the system lets the app notify about. */
internal data class NotificationAccess(val enabled: Boolean, val waitingChannel: Boolean, val anyChannel: Boolean) {
    constructor(now: SessionNotifications) :
        this(now.notificationsEnabled, now.waitingChannelEnabled, now.anyChannelEnabled)
}

@Composable
internal fun NotificationSettings(
    model: AppModel,
    preferences: Preferences,
    permission: RuntimePermission,
    allowed: NotificationAccess
) {
    val context = LocalContext.current
    val issue by model.push.issue.collectAsStateWithLifecycle()
    val osAllowed = permission.granted && allowed.enabled
    val osBlocked = (!permission.granted && permission.permanentlyDenied) ||
        (permission.granted && !allowed.enabled)
    val effectiveOn = preferences.notifications && osAllowed && allowed.anyChannel
    val subtitle = when {
        issue != null -> issue
        osBlocked -> stringResource(R.string.notifications_off_system)
        !allowed.anyChannel -> stringResource(R.string.notifications_channels_off)
        !allowed.waitingChannel -> stringResource(R.string.notifications_waiting_off)
        else -> stringResource(R.string.notifications_description)
    }
    ListGroup(
        title = stringResource(R.string.notifications),
        footer = if (EpaperMaker.device == EpaperMaker.BOOX) {
            stringResource(R.string.boox_notifications)
        } else {
            null
        }
    ) {
        SwitchRow(
            stringResource(R.string.notifications),
            effectiveOn,
            { on ->
                if (on) {
                    model.preferences.update { it.copy(notifications = true) }
                    when {
                        !permission.granted -> {
                            model.preferences.notificationPermissionAsked()
                            permission.request(openSettingsOnSilentReject = true)
                        }

                        !allowed.enabled || !allowed.anyChannel ->
                            permission.openSettings()

                        !allowed.waitingChannel -> context.startActivity(
                            notificationSettingsIntent(context, SessionNotifications.WAITING)
                        )

                        else -> model.updatePush(force = true)
                    }
                } else {
                    model.preferences.update { it.copy(notifications = false) }
                    model.updatePush()
                }
            },
            leading = { IconTile(AppSymbol.NOTIFICATIONS, TileTint.red) },
            subtitle = subtitle
        )
        ListButton({ permission.openSettings() }) {
            ListLine(
                stringResource(R.string.open_settings),
                leading = { IconTile(AppSymbol.SETTINGS, TileTint.graphite) }
            ) { RowArrow() }
        }
    }
}
