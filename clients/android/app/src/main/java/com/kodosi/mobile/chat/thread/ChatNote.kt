package com.kodosi.mobile.chat.thread

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.text.selection.SelectionContainer
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.dp
import com.kodosi.mobile.R
import com.kodosi.mobile.chat.ChatNote
import com.kodosi.mobile.chat.ChatType
import com.kodosi.mobile.chat.DayCapsule
import com.kodosi.mobile.sessions.SessionSign
import com.kodosi.mobile.ui.AppIcon
import com.kodosi.mobile.ui.AppSymbol
import com.kodosi.mobile.ui.KodosiTheme
import com.kodosi.mobile.ui.KodosiType
import com.kodosi.mobile.ui.SelectableWords
import com.kodosi.mobile.ui.StatusSign

@Composable
internal fun Note(note: ChatNote) {
    val colors = KodosiTheme.colors
    when (note) {
        ChatNote.Compacted ->
            DayCapsule(stringResource(R.string.chat_compacted), Modifier.fillMaxWidth().padding(vertical = 12.dp))

        ChatNote.Reverted -> Text(
            stringResource(R.string.chat_reverted),
            modifier = Modifier.fillMaxWidth().padding(vertical = 12.dp),
            style = KodosiType.caption,
            color = colors.inkMuted,
            textAlign = TextAlign.Center
        )

        is ChatNote.Failed -> Trouble(SessionSign.FAILED, note.error, ChatType.monoCaption) {
            if (note.text.isNotEmpty()) SelectableWords(note.text)
        }

        ChatNote.SignedOut -> Trouble(SessionSign.KEY, stringResource(R.string.sign_key), KodosiType.caption) {
            Text(stringResource(R.string.chat_signed_out_detail), style = KodosiType.caption, color = colors.inkMuted)
        }

        is ChatNote.Recap -> Row(Modifier.fillMaxWidth().semantics(mergeDescendants = true) {}) {
            AppIcon(AppSymbol.TEXT_APPEND, Modifier.padding(top = 3.dp).size(12.dp), tint = colors.inkFaint)
            Spacer(Modifier.width(8.dp))
            Column(verticalArrangement = Arrangement.spacedBy(3.dp)) {
                Text(
                    stringResource(R.string.chat_recap),
                    style = KodosiType.footnote,
                    fontWeight = FontWeight.SemiBold,
                    color = colors.inkMuted
                )
                SelectionContainer { Text(note.text, style = KodosiType.footnote, color = colors.inkMuted) }
            }
        }
    }
}

@Composable
private fun Trouble(sign: SessionSign, title: String, style: TextStyle, detail: @Composable () -> Unit) {
    Column(verticalArrangement = Arrangement.spacedBy(4.dp)) {
        Row(verticalAlignment = Alignment.CenterVertically) {
            StatusSign(sign, 12.dp)
            Spacer(Modifier.width(6.dp))
            Text(title, style = style, color = KodosiTheme.colors.ink)
        }
        detail()
    }
}
