package com.kodosi.mobile.canvas.browser

import androidx.compose.foundation.text.input.TextFieldState
import androidx.compose.foundation.text.input.setTextAndPlaceCursorAtEnd
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.core.net.toUri
import com.kodosi.mobile.canvas.BrowserTab

internal fun pageHost(address: String, includePort: Boolean = false): String? {
    val parsed = runCatching { address.toUri() }.getOrNull() ?: return null
    val scheme = parsed.scheme?.lowercase() ?: return null
    if (scheme != "http" && scheme != "https") return null
    val host = parsed.host?.trimEnd('.')?.lowercase()?.takeIf { it.isNotEmpty() } ?: return null
    return if (includePort && parsed.port >= 0) "$host:${parsed.port}" else host
}

class BrowserAddress(tab: BrowserTab?) {
    val state = TextFieldState(tab.pageAddress)
    var focused by mutableStateOf(false)
        private set
    private var selected = tab?.id
    private var opening = false
    private var shown by mutableStateOf(state.text.toString())

    val edited: Boolean get() = state.text.toString() != shown

    fun newTab() {
        place("")
        opening = true
    }

    fun follow(tab: BrowserTab?) {
        if (tab == null) return
        val page = tab.pageAddress
        if (selected != tab.id) {
            selected = tab.id
            // Typing can precede the first window update for a newly requested blank tab.
            if (!opening || page.isNotEmpty()) place(page)
            opening = false
        } else if (!opening && !edited && page != shown) {
            place(page)
        }
    }

    fun focus(editing: Boolean, tab: BrowserTab?) {
        if (focused && !editing) place(tab.pageAddress)
        focused = editing
    }

    private fun place(address: String) {
        opening = false
        shown = address
        state.setTextAndPlaceCursorAtEnd(shown)
    }
}

internal val BrowserTab?.pageAddress: String
    get() = this?.url?.takeUnless { it == "about:blank" }.orEmpty()
