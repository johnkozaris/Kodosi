package com.kodosi.mobile.canvas

import androidx.compose.foundation.text.input.TextFieldState
import androidx.compose.foundation.text.input.setTextAndPlaceCursorAtEnd
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue

class BrowserAddress(tab: BrowserTab?) {
    val state = TextFieldState(shownAddress(tab?.url.orEmpty()))
    private var selected = tab?.id
    private var opening = false
    private var shown by mutableStateOf(state.text.toString())

    val edited: Boolean get() = state.text.toString() != shown

    fun newTab() {
        place("")
        opening = true
    }

    fun follow(tab: BrowserTab?) {
        val page = shownAddress(tab?.url.orEmpty())
        if (selected != tab?.id) {
            selected = tab?.id
            // Typing can precede the first window update for a newly requested blank tab.
            if (!opening || page.isNotEmpty()) place(page)
            opening = false
        } else if (!opening && !edited && page != shown) {
            place(page)
        }
    }

    fun place(address: String) {
        opening = false
        shown = shownAddress(address)
        state.setTextAndPlaceCursorAtEnd(shown)
    }
}

private fun shownAddress(address: String) = if (address == BLANK_PAGE) "" else address

private const val BLANK_PAGE = "about:blank"
