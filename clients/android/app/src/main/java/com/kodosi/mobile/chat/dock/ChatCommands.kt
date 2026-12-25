package com.kodosi.mobile.chat.dock

import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.LazyListState
import androidx.compose.foundation.lazy.itemsIndexed
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.remember
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.SpanStyle
import androidx.compose.ui.text.buildAnnotatedString
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.text.withStyle
import androidx.compose.ui.unit.dp
import com.kodosi.mobile.R
import com.kodosi.mobile.chat.ChatCommand
import com.kodosi.mobile.chat.ChatType
import com.kodosi.mobile.ui.AppIcon
import com.kodosi.mobile.ui.AppSymbol
import com.kodosi.mobile.ui.KodosiTheme
import com.kodosi.mobile.ui.KodosiType
import com.kodosi.mobile.ui.OneLine
import com.kodosi.mobile.ui.Radius
import com.kodosi.mobile.ui.SpacedRow
import com.kodosi.mobile.ui.raised

internal object ChatCommandMatch {
    fun commands(commands: List<ChatCommand>, draft: CharSequence): List<ChatCommand> {
        if (draft.isEmpty() || draft[0] != '/' || draft.length > 64 || draft.any { it.isWhitespace() }) {
            return emptyList()
        }
        val typed = draft.substring(1).lowercase()
        val (starting, rest) = commands.partition { it.name.startsWith(typed, ignoreCase = true) }
        if (typed.isEmpty()) return starting
        val (exact, prefix) = starting.partition { it.name.equals(typed, ignoreCase = true) }
        val (named, described) = rest.partition { it.name.contains(typed, ignoreCase = true) }
        return exact + prefix + named + described.filter { it.description.contains(typed, ignoreCase = true) }
    }
}

private val CommandRow = 48.dp

@Composable
internal fun ChatCommandList(
    commands: List<ChatCommand>,
    choose: (ChatCommand) -> Unit,
    modifier: Modifier = Modifier
) {
    val colors = KodosiTheme.colors
    val label = stringResource(R.string.chat_commands)
    // The list would stay with the row that was its first one, and the best match can stand above that.
    val state = remember(commands) { LazyListState() }
    LazyColumn(
        modifier.fillMaxWidth().heightIn(max = CommandRow * 6.5f)
            .raised(colors, RoundedCornerShape(Radius.lg), fill = colors.raised)
            .semantics { contentDescription = label },
        state,
        contentPadding = PaddingValues(4.dp)
    ) {
        itemsIndexed(commands, key = { _, command -> command.name }) { _, command ->
            Column(
                Modifier.fillMaxWidth().heightIn(min = CommandRow).clip(RoundedCornerShape(Radius.sm))
                    .clickable(role = Role.Button) { choose(command) }.padding(horizontal = 10.dp),
                verticalArrangement = Arrangement.Center
            ) {
                SpacedRow(8.dp) {
                    Text(
                        buildAnnotatedString {
                            append("/${command.name}")
                            command.hint?.let { withStyle(SpanStyle(color = colors.inkFaint)) { append(" $it") } }
                        },
                        Modifier.weight(1f, fill = false),
                        style = ChatType.mono,
                        color = colors.ink,
                        maxLines = 1,
                        overflow = TextOverflow.Ellipsis
                    )
                    if (command.terminal) NeedsTerminalView()
                }
                val detail = listOfNotNull(command.origin, command.description)
                    .filter(String::isNotBlank).joinToString("  ")
                if (detail.isNotEmpty()) {
                    OneLine(detail, KodosiType.caption, colors.inkMuted)
                }
            }
        }
    }
}

@Composable
internal fun NeedsTerminalView(modifier: Modifier = Modifier) {
    val colors = KodosiTheme.colors
    Row(
        modifier.background(colors.accentSoft, CircleShape).padding(horizontal = 10.dp, vertical = 4.dp),
        verticalAlignment = Alignment.CenterVertically
    ) {
        AppIcon(AppSymbol.TERMINAL, Modifier.size(11.dp), tint = colors.accentStrong)
        Spacer(Modifier.width(5.dp))
        Text(
            stringResource(R.string.chat_needs_terminal_view),
            style = KodosiType.caption,
            fontWeight = FontWeight.Medium,
            color = colors.accentStrong,
            maxLines = 1,
            overflow = TextOverflow.Ellipsis
        )
    }
}
