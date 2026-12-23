package com.kodosi.mobile.ui

import android.Manifest
import android.app.Activity
import android.content.Context
import android.content.Intent
import android.content.pm.PackageManager
import android.net.Uri
import android.os.Build
import android.os.SystemClock
import android.provider.Settings
import androidx.activity.compose.LocalActivity
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.ActivityResultLauncher
import androidx.activity.result.contract.ActivityResultContracts
import androidx.annotation.StringRes
import androidx.compose.runtime.Composable
import androidx.compose.runtime.Stable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.stringResource
import androidx.lifecycle.compose.LifecycleResumeEffect
import com.kodosi.mobile.AppPreferences
import com.kodosi.mobile.KodosiApplication
import com.kodosi.mobile.R
import kotlinx.coroutines.launch

private const val SILENT_REJECT_MILLIS = 500L

internal fun appSettingsIntent(context: Context): Intent = Intent(
    Settings.ACTION_APPLICATION_DETAILS_SETTINGS,
    Uri.fromParts("package", context.packageName, null)
)

internal fun notificationSettingsIntent(context: Context, channelId: String? = null): Intent = if (channelId != null) {
    Intent(Settings.ACTION_CHANNEL_NOTIFICATION_SETTINGS)
        .putExtra(Settings.EXTRA_APP_PACKAGE, context.packageName)
        .putExtra(Settings.EXTRA_CHANNEL_ID, channelId)
} else {
    Intent(Settings.ACTION_APP_NOTIFICATION_SETTINGS)
        .putExtra(Settings.EXTRA_APP_PACKAGE, context.packageName)
}

internal fun appPreferences(context: Context): AppPreferences =
    (context.applicationContext as? KodosiApplication)?.preferences ?: AppPreferences(context)

/** Something that the system guards. Whoever asks says in the same place what follows the answer. */
@Stable
internal class RuntimePermission(
    private val permission: String,
    private val context: Context,
    private val activity: Activity?,
    private val preferences: AppPreferences,
    private val settings: (Context) -> Intent
) {
    private enum class Access { GRANTED, WANTS_REASON, UNDECIDED, BLOCKED }

    private class Question(val reasoned: Boolean, val opensSettings: Boolean, val answered: (Boolean) -> Unit) {
        val askedAt = SystemClock.elapsedRealtime()
    }

    internal lateinit var launcher: ActivityResultLauncher<String>
    private var question: Question? = null
    private var access by mutableStateOf(read())

    val granted: Boolean get() = access == Access.GRANTED

    /** The person said No once. The system asks again, after a reason. */
    val shouldExplain: Boolean get() = access == Access.WANTS_REASON

    /** The system does not ask again. Only its settings help. */
    val permanentlyDenied: Boolean get() = access == Access.BLOCKED

    private val wantsReason: Boolean get() = activity?.shouldShowRequestPermissionRationale(permission) == true

    private fun read(): Access {
        val access = when {
            context.checkSelfPermission(permission) == PackageManager.PERMISSION_GRANTED -> Access.GRANTED
            wantsReason -> Access.WANTS_REASON
            preferences.permissionBlocked(permission) -> return Access.BLOCKED
            else -> return Access.UNDECIDED
        }
        preferences.setPermissionBlocked(permission, false)
        return access
    }

    internal fun refresh() {
        access = read()
    }

    /** [opensSettings] when the system refuses without a word, as it does after a second No. */
    fun request(opensSettings: Boolean = false, answered: (Boolean) -> Unit = {}) {
        refresh()
        if (granted) return answered(true)
        question = Question(shouldExplain, opensSettings, answered)
        launcher.launch(permission)
    }

    internal fun answer(allowed: Boolean) {
        val question = question ?: return refresh()
        this.question = null
        val refused = !allowed && !wantsReason
        val silent = refused && !question.reasoned &&
            SystemClock.elapsedRealtime() - question.askedAt < SILENT_REJECT_MILLIS
        preferences.setPermissionBlocked(permission, refused && (question.reasoned || silent))
        refresh()
        question.answered(allowed)
        if (silent && question.opensSettings) openSettings()
    }

    fun openSettings() = context.startActivity(settings(context))
}

@Composable
internal fun rememberRuntimePermission(
    permission: String,
    preferences: AppPreferences,
    settings: (Context) -> Intent = ::appSettingsIntent
): RuntimePermission {
    val context = LocalContext.current
    val activity = LocalActivity.current
    val state = remember(permission, preferences, context) {
        RuntimePermission(permission, context, activity, preferences, settings)
    }
    state.launcher = rememberLauncherForActivityResult(ActivityResultContracts.RequestPermission(), state::answer)
    LifecycleResumeEffect(state) {
        state.refresh()
        onPauseOrDispose {}
    }
    return state
}

/** Null where the system does not guard the local network. */
@Composable
internal fun rememberLocalNetworkPermission(preferences: AppPreferences): RuntimePermission? =
    if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.CINNAMON_BUN) {
        rememberRuntimePermission(Manifest.permission.ACCESS_LOCAL_NETWORK, preferences)
    } else {
        null
    }

/** Says once why the app looks into the local network, and goes on whatever the answer is. */
@Composable
internal fun rememberLocalNetworkGate(
    preferences: AppPreferences,
    @StringRes title: Int,
    @StringRes reason: Int,
    permission: RuntimePermission? = rememberLocalNetworkPermission(preferences),
    declined: () -> Unit = preferences::localNetworkAsked
): (() -> Unit) -> Unit {
    var waiting by remember { mutableStateOf<(() -> Unit)?>(null) }
    waiting?.let { action ->
        ConfirmDialog(
            stringResource(title),
            stringResource(reason),
            stringResource(R.string.local_network_continue),
            { waiting = null },
            decline = {
                declined()
                action()
            }
        ) {
            preferences.localNetworkAsked()
            permission?.request { action() }
        }
    }
    return { action ->
        val settled = permission == null || permission.granted || permission.permanentlyDenied ||
            preferences.localNetworkAsked
        if (settled) action() else waiting = action
    }
}

/** The gate for waking a computer. A No counts for this page only: without it, waking rarely works. */
@Composable
internal fun rememberWakeGate(
    preferences: AppPreferences,
    permission: RuntimePermission? = rememberLocalNetworkPermission(preferences)
): (() -> Unit) -> Unit {
    var declined by remember { mutableStateOf(false) }
    val gate = rememberLocalNetworkGate(
        preferences,
        R.string.local_network_wake_title,
        R.string.local_network_wake_reason,
        permission
    ) { declined = true }
    return { action -> if (declined) action() else gate(action) }
}
