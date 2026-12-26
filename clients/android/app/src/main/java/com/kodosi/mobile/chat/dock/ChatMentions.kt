package com.kodosi.mobile.chat.dock

import androidx.compose.foundation.combinedClickable
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.input.TextFieldState
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.customActions
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.TextRange
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import com.kodosi.mobile.R
import com.kodosi.mobile.chat.ChatPeer
import com.kodosi.mobile.sessions.AgentKind
import com.kodosi.mobile.ui.AgentMark
import com.kodosi.mobile.ui.KodosiMenu
import com.kodosi.mobile.ui.KodosiTheme
import com.kodosi.mobile.ui.KodosiType
import com.kodosi.mobile.ui.OneLine
import com.kodosi.mobile.ui.Radius
import com.kodosi.mobile.ui.SpacedRow
import com.kodosi.mobile.ui.raised
import com.kodosi.mobile.ui.spokenAction

internal object ChatMentionMatch {
    private const val MOST_TYPED = 40
    private const val MOST_WORDS = 3
    private const val MOST_SHOWN = 6

    fun query(draft: CharSequence, caret: Int): String? {
        if (caret <= 0 || caret > draft.length) return null
        val start = maxOf(0, caret - MOST_TYPED - 2)
        var at = -1
        for (i in (caret - 1) downTo start) {
            val ch = draft[i]
            if (ch == '\n' || ch == '\r') return null
            if (ch == '@') {
                at = i
                break
            }
        }
        if (at < 0 || (at > 0 && draft[at - 1].inWord)) return null
        val typed = draft.substring(at + 1, caret)
        val fits = typed.codePointCount(0, typed.length) <= MOST_TYPED &&
            typed.count { it == ' ' } < MOST_WORDS
        return typed.takeIf { fits }
    }

    fun peers(peers: List<ChatPeer>, query: String): List<ChatPeer> {
        val typed = query.lowercase()
        val (starting, others) = peers.partition { it.name.lowercase().startsWith(typed) }
        return (starting + others.filter { typed in it.name.lowercase() }).take(MOST_SHOWN)
    }

    fun complete(draft: TextFieldState, peer: ChatPeer?) {
        draft.edit {
            if (!selection.collapsed) return@edit
            val caret = selection.end
            val typed = query(asCharSequence(), caret) ?: return@edit
            val start = caret - typed.length - 1
            val next = asCharSequence().getOrNull(caret)
            val insertion = peer?.let { "@${it.name}" + if (next == null || next.inWord) " " else "" }.orEmpty()
            replace(start, caret, insertion)
            selection = TextRange(start + insertion.length + if (peer != null && next?.isWhitespace() == true) 1 else 0)
        }
    }

    private val Char.inWord: Boolean get() = isLetterOrDigit() || this == '_'
}

private val PeerRow = 48.dp

@Composable
internal fun ChatPeerList(
    peers: List<ChatPeer>,
    pick: (ChatPeer) -> Unit,
    modifier: Modifier = Modifier,
    handOff: ((ChatPeer) -> Unit)? = null
) {
    val colors = KodosiTheme.colors
    LazyColumn(
        modifier.fillMaxWidth().heightIn(max = PeerRow * 5.5f)
            .raised(colors, RoundedCornerShape(Radius.lg), fill = colors.raised),
        contentPadding = PaddingValues(4.dp)
    ) {
        items(peers, key = { it.terminal }) { peer ->
            PeerLine(peer, { pick(peer) }, handOff?.let { hand -> { hand(peer) } })
        }
    }
}

@Composable
private fun PeerLine(peer: ChatPeer, pick: () -> Unit, handOff: (() -> Unit)?) {
    val colors = KodosiTheme.colors
    val mention = stringResource(R.string.chat_mention)
    val handOffWords = stringResource(R.string.chat_hand_off)
    var menu by remember { mutableStateOf(false) }
    Box {
        SpacedRow(
            10.dp,
            Modifier.fillMaxWidth().heightIn(min = PeerRow).clip(RoundedCornerShape(Radius.sm))
                .combinedClickable(
                    onClickLabel = mention,
                    role = Role.Button,
                    onLongClick = if (handOff != null) ({ menu = true }) else null,
                    onClick = pick
                )
                .semantics {
                    if (handOff != null) customActions = listOf(spokenAction(handOffWords, handOff))
                }
                .padding(horizontal = 10.dp)
        ) {
            AgentMark(AgentKind.of(peer.agent), 24.dp)
            Text(
                peer.name,
                style = KodosiType.body,
                fontWeight = FontWeight.Medium,
                color = colors.ink,
                maxLines = 1,
                overflow = TextOverflow.Ellipsis
            )
            if (peer.place.isNotEmpty()) {
                OneLine(peer.place, PlaceWords, colors.inkFaint, Modifier.weight(1f, fill = false))
            }
        }
        if (handOff != null) {
            KodosiMenu(menu, { menu = false }) {
                Item(mention, choose = pick)
                Item(handOffWords, choose = handOff)
            }
        }
    }
}

private val PlaceWords get() = KodosiType.caption.copy(fontWeight = FontWeight.Normal)
