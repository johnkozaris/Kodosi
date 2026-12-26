package com.kodosi.mobile.canvas

import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import com.kodosi.mobile.AppModel
import com.kodosi.mobile.sessions.RuntimeSession
import com.kodosi.mobile.ui.LinkOpener
import com.kodosi.mobile.ui.LinkPolicy
import com.kodosi.mobile.ui.LinkReview
import com.kodosi.mobile.ui.LocalLinkOpener

/**
 * Follows the links of a session, wherever a person presses them: in its terminal, in its chat or on its canvas. They
 * belong to its [computer]. A file of that computer goes on the canvas, and [open] opens the canvas there.
 */
@Composable
internal fun rememberSessionLinks(
    model: AppModel,
    session: RuntimeSession?,
    computer: String? = session?.hostName,
    open: (String) -> Unit = {}
): LinkOpener {
    val links = LocalLinkOpener.current
    val opening by rememberUpdatedState(open)
    val id = session?.id
    return remember(links, model, id, computer) {
        LinkOpener { address, _ ->
            val review = LinkPolicy.review(address, computer)
            if (id != null && review is LinkReview.OnComputer && review.file) {
                model.act { model.canvas.showFile(id, address)?.let(opening) }
            } else {
                links.open(address, computer)
            }
        }
    }
}
