package com.kodosi.mobile.dosi

import android.app.Activity
import android.app.PendingIntent
import android.content.Context
import android.content.Intent
import android.content.pm.ShortcutInfo
import android.content.pm.ShortcutManager
import android.graphics.drawable.Icon
import android.os.Bundle
import android.service.quicksettings.Tile
import android.service.quicksettings.TileService
import com.kodosi.mobile.KodosiApplication
import com.kodosi.mobile.MainActivity
import com.kodosi.mobile.R

class DosiTalkTile : TileService() {
    private val model get() = (application as KodosiApplication).model
    private val talk get() = model.dosiTalk

    override fun onStartListening() = show()

    override fun onClick() {
        if (talk.phase != DosiTalk.Phase.OFF) {
            talk.end()
            show()
        } else {
            startActivityAndCollapse(DosiTalkStartActivity.pending(this))
        }
    }

    private fun show() {
        val tile = qsTile ?: return
        val dosi = model.dosi.state.value
        tile.state = when {
            talk.phase != DosiTalk.Phase.OFF -> Tile.STATE_ACTIVE

            // The tile often starts the app, before anything is known of Dosi.
            talk.available && (dosi.status.on || !dosi.known) -> Tile.STATE_INACTIVE

            else -> Tile.STATE_UNAVAILABLE
        }
        tile.updateTile()
    }
}

// Not exported: an app that starts a talk could give Dosi orders through the loudspeaker.
class DosiTalkStartActivity : Activity() {
    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        (application as KodosiApplication).model.wantTalk()
        startActivity(Intent(this, MainActivity::class.java).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK))
        finish()
    }

    companion object {
        private const val SHORTCUT = "talk"
        private var offered: String? = null
        private var checked = false

        private fun intent(context: Context): Intent = Intent(context, DosiTalkStartActivity::class.java)
            .setAction(Intent.ACTION_VIEW)
            .addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)

        fun pending(context: Context): PendingIntent =
            PendingIntent.getActivity(context, 0, intent(context), PendingIntent.FLAG_IMMUTABLE)

        fun offer(context: Context, can: Boolean) {
            val label = context.getString(R.string.dosi_talk_start).takeIf { can }
            if (checked && label == offered) return
            checked = true
            offered = label
            val shortcuts = context.getSystemService(ShortcutManager::class.java)
            if (label == null) {
                shortcuts.removeDynamicShortcuts(listOf(SHORTCUT))
                return
            }
            shortcuts.pushDynamicShortcut(
                ShortcutInfo.Builder(context, SHORTCUT)
                    .setShortLabel(context.getString(R.string.talk))
                    .setLongLabel(label)
                    .setIcon(Icon.createWithResource(context, R.mipmap.ic_shortcut_dosi))
                    .setIntent(intent(context))
                    .build()
            )
        }
    }
}
