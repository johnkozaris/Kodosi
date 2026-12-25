package com.kodosi.mobile.dosi

import android.Manifest
import androidx.activity.compose.LocalActivity
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.platform.LocalView
import androidx.lifecycle.compose.LifecycleResumeEffect
import com.kodosi.mobile.AppModel
import com.kodosi.mobile.R
import com.kodosi.mobile.talk.PermissionNote
import com.kodosi.mobile.talk.TalkNote
import com.kodosi.mobile.talk.TalkStart
import com.kodosi.mobile.talk.rememberTalkStart
import com.kodosi.mobile.ui.Unfolding
import com.kodosi.mobile.ui.notificationSettingsIntent
import com.kodosi.mobile.ui.rememberRuntimePermission

/** The key that starts a talk with [computer]. A talk that was wanted starts once the page shows, and ends with it. */
@Composable
internal fun rememberDosiTalk(model: AppModel, reachable: Boolean, computer: DosiComputer?): TalkStart {
    val talk = model.dosiTalk
    val draft = model.dosi.draft
    val talking = talk.phase != DosiTalk.Phase.OFF
    val canTalk = talk.available && reachable
    var visible by remember { mutableStateOf(false) }
    LifecycleResumeEffect(Unit) {
        visible = true
        model.screen.dosi = true
        onPauseOrDispose {
            visible = false
            model.screen.dosi = false
        }
    }
    val start = key(draft, computer?.device) {
        rememberTalkStart({ talk.note = TalkNote.MICROPHONE }) {
            if (model.dosi.draft === draft && computer != null) model.startDosiTalk(computer.device)
        }
    }
    LaunchedEffect(talk.wanted, canTalk, visible) {
        if (talk.wanted && canTalk && visible) {
            talk.forgetWish()
            if (!talking) start()
        }
    }
    val screen = LocalView.current
    val activity = LocalActivity.current
    DisposableEffect(talk) {
        onDispose {
            val leaves =
                activity?.isChangingConfigurations != true && model.presence.inFront && !model.lock.locked.value
            if (leaves) talk.end()
        }
    }
    DisposableEffect(talking) {
        screen.keepScreenOn = talking
        onDispose { screen.keepScreenOn = false }
    }
    return start
}

/** A talk that goes on in the background needs a notification to end it. */
@Composable
internal fun TalkNotificationNote(model: AppModel, talking: Boolean) {
    val permission = rememberRuntimePermission(
        Manifest.permission.POST_NOTIFICATIONS,
        model.preferences,
        ::notificationSettingsIntent
    )
    var enabled by remember { mutableStateOf(model.notifications.notificationsEnabled) }
    var dismissed by remember(talking) { mutableStateOf(false) }
    LifecycleResumeEffect(Unit) {
        enabled = model.notifications.notificationsEnabled
        if (permission.granted && enabled) DosiTalkService.refresh()
        onPauseOrDispose {}
    }
    Unfolding(talking && !(permission.granted && enabled) && !dismissed) {
        val canAsk = !permission.granted && !permission.permanentlyDenied
        PermissionNote(R.string.dosi_talk_notifications_off, canAsk, { dismissed = true }) {
            if (permission.granted) {
                permission.openSettings()
            } else {
                model.preferences.notificationPermissionAsked()
                permission.request(opensSettings = true) { granted ->
                    enabled = model.notifications.notificationsEnabled
                    if (granted) {
                        DosiTalkService.refresh()
                        model.updatePush(force = true)
                    }
                }
            }
        }
    }
}
