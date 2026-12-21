package com.kodosi.mobile.dosi

import android.service.quicksettings.Tile
import android.service.quicksettings.TileService
import com.kodosi.mobile.KodosiApplication

class DosiTalkTile : TileService() {
    private val talk get() = (application as KodosiApplication).model.dosiTalk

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
        tile.state = when {
            talk.phase != DosiTalk.Phase.OFF -> Tile.STATE_ACTIVE
            talk.available -> Tile.STATE_INACTIVE
            else -> Tile.STATE_UNAVAILABLE
        }
        tile.updateTile()
    }
}
