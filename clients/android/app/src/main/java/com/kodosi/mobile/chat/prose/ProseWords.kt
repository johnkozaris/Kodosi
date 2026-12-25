package com.kodosi.mobile.chat.prose

import androidx.compose.runtime.Composable
import androidx.compose.runtime.remember
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.text.AnnotatedString
import androidx.compose.ui.text.SpanStyle
import androidx.compose.ui.text.buildAnnotatedString
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontStyle
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextDecoration
import androidx.compose.ui.unit.TextUnit
import androidx.compose.ui.unit.em
import com.kodosi.mobile.ui.KodosiColors
import com.kodosi.mobile.ui.KodosiTheme
import com.kodosi.mobile.ui.LinkOpener
import com.kodosi.mobile.ui.LocalLinkOpener
import com.kodosi.mobile.ui.linkTo
import java.net.URI

@Composable
internal fun rememberRuns(runs: List<ProseRun>): AnnotatedString {
    val colors = KodosiTheme.colors
    val links = LocalLinkOpener.current
    return remember(runs, colors, links) { buildAnnotatedString { appendRuns(runs, colors, links) } }
}

@Composable
internal fun rememberLines(text: String): AnnotatedString {
    val blocks = rememberBlocks(text, LocalProseFolder.current, LocalProseShown.current)
    val colors = KodosiTheme.colors
    val links = LocalLinkOpener.current
    return remember(blocks, colors, links) {
        buildAnnotatedString {
            for (block in blocks) {
                val runs = when (block.kind) {
                    ProseBlock.Kind.TEXT, ProseBlock.Kind.HEADING -> block.runs

                    ProseBlock.Kind.CODE -> listOf(ProseRun(block.text, code = true))

                    ProseBlock.Kind.TABLE -> (listOf(block.header) + block.rows).flatMapIndexed { index, row ->
                        val cells = row.flatMapIndexed { at, cell ->
                            if (at == 0) cell else listOf(ProseRun(", ")) + cell
                        }
                        if (index == 0) cells else listOf(ProseRun("\n")) + cells
                    }

                    ProseBlock.Kind.RULE -> emptyList()
                }
                if (runs.all { it.text.isEmpty() }) continue
                if (length > 0) append('\n')
                when (block.mark) {
                    ProseBlock.Mark.NUMBER -> append("${block.number}. ")
                    ProseBlock.Mark.DONE -> append("\u2713 ")
                    ProseBlock.Mark.BULLET, ProseBlock.Mark.TODO -> append("\u2022 ")
                    null -> Unit
                }
                appendRuns(runs, colors, links)
            }
        }
    }
}

private fun AnnotatedString.Builder.appendRuns(runs: List<ProseRun>, colors: KodosiColors, links: LinkOpener) {
    for (run in runs) appendRun(run, colors, links)
}

internal fun AnnotatedString.Builder.appendRun(run: ProseRun, colors: KodosiColors, links: LinkOpener) {
    val start = length
    append(run.text)
    if (run.strong || run.emphasis || run.code || run.struck) {
        addStyle(
            SpanStyle(
                fontWeight = if (run.strong) FontWeight.SemiBold else null,
                fontStyle = if (run.emphasis) FontStyle.Italic else null,
                fontFamily = if (run.code) FontFamily.Monospace else null,
                fontSize = if (run.code) 0.9.em else TextUnit.Unspecified,
                background = if (run.code) colors.ink.copy(alpha = 0.07f) else Color.Unspecified,
                textDecoration = if (run.struck) TextDecoration.LineThrough else null
            ),
            start,
            length
        )
    }
    (run.link ?: run.file?.let(::fileLink))?.let { addLink(linkTo(it, colors, links), start, length) }
}

internal fun fileLink(path: String): String? = when {
    path.startsWith("~/") -> path

    path.startsWith("/") -> URI("file", null, path, null).toString()

    path.length > 2 && path[0].lowercaseChar() in 'a'..'z' && path[1] == ':' && path[2] in "\\/" ->
        URI("file", "", "/" + path.replace('\\', '/'), null).toString()

    else -> null
}
