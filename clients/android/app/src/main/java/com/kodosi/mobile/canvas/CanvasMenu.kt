package com.kodosi.mobile.canvas

import androidx.compose.foundation.layout.Box
import androidx.compose.runtime.Composable
import androidx.compose.ui.res.stringResource
import com.kodosi.mobile.AppModel
import com.kodosi.mobile.R
import com.kodosi.mobile.ui.ActionIcon
import com.kodosi.mobile.ui.AppSymbol
import com.kodosi.mobile.ui.KodosiMenu

/** The menu is open, for the file that was held or else for the one in view. */
internal class CanvasMenu(val item: CanvasItem?)

/** The key with what a person can do with a file of the canvas, or with the page of its browser. */
@Composable
internal fun CanvasMenuKey(
    model: AppModel,
    sessionId: String,
    open: Boolean,
    item: CanvasItem?,
    several: Boolean,
    show: () -> Unit,
    close: () -> Unit,
    save: (CanvasItem) -> Unit,
    ask: (() -> Unit)?,
    mark: (() -> Unit)?
) {
    Box {
        ActionIcon(AppSymbol.MORE, R.string.more, show, open = open)
        KodosiMenu(open, close) {
            if (item != null && !item.missing) Item(stringResource(R.string.save_copy)) { save(item) }
            if (ask != null) Item(stringResource(R.string.ask_about_this), choose = ask)
            if (mark != null) Item(stringResource(R.string.markup), choose = mark)
            if (item != null) {
                Item(stringResource(R.string.remove_from_canvas)) {
                    model.act { model.canvas.remove(sessionId, item.key) }
                }
                if (several) {
                    Item(stringResource(R.string.remove_all_from_canvas)) {
                        model.act { model.canvas.removeAll(sessionId) }
                    }
                }
                if (!item.missing) {
                    Item(stringResource(R.string.move_to_trash)) {
                        model.act { model.canvas.trash(sessionId, item.key) }
                    }
                }
            }
        }
    }
}
