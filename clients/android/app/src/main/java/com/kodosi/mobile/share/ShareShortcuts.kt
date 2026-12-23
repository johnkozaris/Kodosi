package com.kodosi.mobile.share

import android.app.Person
import android.content.Context
import android.content.Intent
import android.content.pm.ShortcutInfo
import android.content.pm.ShortcutManager
import android.graphics.drawable.Icon
import androidx.annotation.MainThread
import androidx.annotation.WorkerThread
import com.kodosi.mobile.AppModel
import com.kodosi.mobile.MainActivity
import com.kodosi.mobile.R
import com.kodosi.mobile.dosi.computer
import com.kodosi.mobile.sessions.RuntimeSession
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.flow.distinctUntilChanged
import kotlinx.coroutines.flow.mapNotNull
import kotlinx.coroutines.flow.merge
import kotlinx.coroutines.withContext

internal val RuntimeSession.shareable: Boolean
    get() = !hidden && !dosi && !startingChat && canOpen && status != RuntimeSession.Status.OFFLINE

internal object ShareShortcuts {
    const val DOSI = "share-dosi"
    const val SESSION_PREFIX = "share-session-"
    private const val CATEGORY = "com.kodosi.mobile.category.SHARE_TARGET"
    private const val MAX_SESSIONS = 3

    /** Keeps Dosi and a few sessions in the system's share sheet, for as long as the app runs. */
    suspend fun follow(context: Context, model: AppModel) {
        merge(model.account.state, model.sessions.state, model.dosi.state, model.preferences.state)
            .mapNotNull { wanted(context, model) }.distinctUntilChanged()
            .collect { withContext(Dispatchers.IO) { publish(context, it) } }
    }

    /** What the share sheet offers now. Null as long as nobody knows the sessions of this account. */
    @MainThread
    private fun wanted(context: Context, model: AppModel): List<Pair<String, String>>? {
        val account = model.account.state.value
        val sessions = model.sessions.state.value
        return when {
            !account.authResolved || (account.isReady && !sessions.loaded) -> null

            !account.isReady || model.preferences.state.value.lock -> emptyList()

            else -> {
                val dosi = listOf(DOSI to context.getString(R.string.dosi))
                dosi.takeIf { model.dosi.state.value.computer(account) != null }.orEmpty() + targets(sessions.sessions)
            }
        }
    }

    private fun targets(sessions: List<RuntimeSession>): List<Pair<String, String>> = sessions
        .filter { it.shareable && it.name.isNotBlank() }
        .sortedWith(
            compareByDescending<RuntimeSession> { it.isOwner }
                .thenByDescending { it.needsUser }
                .thenBy(String.CASE_INSENSITIVE_ORDER) { it.name }
        )
        .take(MAX_SESSIONS)
        .map { session ->
            val folder = session.folderName?.takeIf { it.isNotBlank() && it != session.name }
            SESSION_PREFIX + session.id to (if (folder == null) session.name else "$folder \u00b7 ${session.name}")
        }

    @WorkerThread
    private fun publish(context: Context, wanted: List<Pair<String, String>>) {
        val manager = context.getSystemService(ShortcutManager::class.java) ?: return
        val keep = wanted.map { it.first }.toSet()
        val stale = manager.dynamicShortcuts
            .map { it.id }
            .filter { (it == DOSI || it.startsWith(SESSION_PREFIX)) && it !in keep }
        if (stale.isNotEmpty()) {
            manager.removeDynamicShortcuts(stale)
            manager.removeLongLivedShortcuts(stale)
        }
        wanted.forEachIndexed { index, (id, label) ->
            val icon = Icon.createWithResource(
                context,
                if (id == DOSI) R.mipmap.ic_shortcut_dosi else R.mipmap.ic_launcher
            )
            val person = Person.Builder().setName(label).setIcon(icon).build()
            val shortcut = ShortcutInfo.Builder(context, id)
                .setShortLabel(label)
                .setLongLabel(label)
                .setIcon(icon)
                .setPerson(person)
                .setLongLived(true)
                .setRank(index)
                .setCategories(setOf(CATEGORY))
                .setIntent(Intent(context, MainActivity::class.java).setAction(Intent.ACTION_MAIN))
                .build()
            manager.pushDynamicShortcut(shortcut)
        }
    }
}
