package com.kodosi.mobile.terminal

import android.view.ActionMode
import android.view.Menu
import android.view.MenuItem
import android.view.View
import com.kodosi.mobile.R
import com.kodosi.mobile.ui.copyText

/** The words that a person marks in a terminal, and the bar that copies them. */
internal class TerminalSelection(
    private val view: View,
    private val kernel: TerminalKernel,
    private val changed: () -> Unit,
    private val paste: () -> Unit
) {
    var onChanged: (Boolean) -> Unit = {}
    private var bar: ActionMode? = null

    /** The finger that marked a word still rests, and marks more as it moves. */
    var growing = false

    fun word(column: Int, row: Int) {
        kernel.select(column, row, word = true)
        show()
        growing = bar != null
        changed()
    }

    fun all() {
        kernel.select(-1, -1, word = true)
        show()
        changed()
    }

    fun growTo(column: Int, row: Int) {
        kernel.select(column, row, word = false)
        changed()
    }

    fun end() {
        bar?.finish()
    }

    private fun show() {
        if (bar != null) return
        bar = view.startActionMode(
            object : ActionMode.Callback {
                override fun onCreateActionMode(mode: ActionMode, menu: Menu): Boolean {
                    menu.add(0, 1, 0, R.string.copy)
                    menu.add(0, 2, 1, R.string.paste)
                    return true
                }
                override fun onPrepareActionMode(mode: ActionMode, menu: Menu) = false
                override fun onActionItemClicked(mode: ActionMode, item: MenuItem): Boolean {
                    if (item.itemId == 1) {
                        kernel.selected()?.let { view.context.copyText(it) }
                    } else {
                        paste()
                    }
                    mode.finish()
                    return true
                }
                override fun onDestroyActionMode(mode: ActionMode) {
                    bar = null
                    growing = false
                    kernel.clearSelection()
                    changed()
                    onChanged(false)
                }
            },
            ActionMode.TYPE_FLOATING
        )
        onChanged(bar != null)
    }
}
