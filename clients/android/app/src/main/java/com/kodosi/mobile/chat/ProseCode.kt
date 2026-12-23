package com.kodosi.mobile.chat

import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.selection.DisableSelection
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.layout.Layout
import androidx.compose.ui.text.AnnotatedString
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.Constraints
import androidx.compose.ui.unit.dp
import com.kodosi.mobile.ui.KodosiColors
import com.kodosi.mobile.ui.KodosiTheme
import com.kodosi.mobile.ui.KodosiType
import com.kodosi.mobile.ui.Radius

@Composable
internal fun ProseCode(language: String, text: String, modifier: Modifier) {
    val colors = KodosiTheme.colors
    CodeWell(modifier.fillMaxWidth(), padding = PaddingValues()) {
        Column {
            DisableSelection {
                Row(
                    Modifier.fillMaxWidth().height(CodeBarHeight).padding(start = CodePadding),
                    verticalAlignment = Alignment.CenterVertically
                ) {
                    Text(
                        language,
                        Modifier.weight(1f),
                        style = ChatType.mono,
                        color = colors.inkFaint,
                        maxLines = 1,
                        overflow = TextOverflow.Ellipsis
                    )
                    CopyKey(text, 24.dp)
                }
            }
            Box(Modifier.fillMaxWidth().height(Hairline).background(colors.hairline))
            PassageText(
                AnnotatedString(text),
                Modifier.horizontalScroll(rememberScrollState())
                    .padding(horizontal = CodePadding, vertical = CodeLinePadding),
                style = ChatType.mono,
                color = colors.ink,
                softWrap = false
            )
        }
    }
}

private val KodosiColors.band: Color get() = if (isDark) raised else ground

@Composable
internal fun ProseTableView(block: ProseBlock, modifier: Modifier) {
    val colors = KodosiTheme.colors
    val rows = remember(block) { listOf(block.header) + block.rows }
    val columns = block.sides.size
    val frame = RoundedCornerShape(Radius.md)
    BoxWithConstraints(modifier) {
        val room = constraints.maxWidth
        Layout(
            content = {
                Box(Modifier.background(colors.band))
                repeat(rows.size - 1) { Box(Modifier.background(colors.hairline)) }
                rows.forEachIndexed { row, cells ->
                    repeat(columns) { column -> TableCell(cells[column], block.sides[column], title = row == 0) }
                }
            },
            modifier = Modifier.horizontalScroll(rememberScrollState())
                .clip(frame)
                .background(colors.surface)
                .border(Hairline, colors.hairline, frame)
        ) { measurables, _ ->
            if (columns == 0) return@Layout layout(0, 0) {}
            val cells = measurables.drop(rows.size).chunked(columns)
            val ideal = List(columns) { column ->
                minOf(WidestColumn.roundToPx(), cells.maxOf { it[column].maxIntrinsicWidth(Constraints.Infinity) })
            }
            val widths = columnWidths(ideal, room, NarrowestColumn.roundToPx(), ScrolledColumn.roundToPx())
            val placed = cells.map { row ->
                row.mapIndexed { column, cell -> cell.measure(Constraints.fixedWidth(widths[column])) }
            }
            val heights = placed.map { row -> row.maxOf { it.height } }
            val width = widths.sum()
            val band = measurables.first().measure(Constraints.fixed(width, heights.first()))
            val line = Hairline.roundToPx().coerceAtLeast(1)
            val lines = measurables.subList(1, rows.size).map { it.measure(Constraints.fixed(width, line)) }
            layout(width, heights.sum()) {
                band.placeRelative(0, 0)
                var y = 0
                placed.forEachIndexed { row, cellsOfRow ->
                    if (row > 0) lines[row - 1].placeRelative(0, y)
                    var x = 0
                    cellsOfRow.forEachIndexed { column, cell ->
                        cell.placeRelative(x, y)
                        x += widths[column]
                    }
                    y += heights[row]
                }
            }
        }
    }
}

private fun columnWidths(ideal: List<Int>, room: Int, narrowest: Int, scrolled: Int): List<Int> {
    if (ideal.sum() <= room) return ideal
    val widths = ideal.toMutableList()
    var left = room
    var waiting = ideal.size
    for (column in ideal.indices.sortedBy { ideal[it] }) {
        widths[column] = minOf(ideal[column], left / waiting)
        left -= widths[column]
        waiting -= 1
    }
    val reads = widths.indices.all { widths[it] >= minOf(ideal[it], narrowest) }
    return if (reads) widths else ideal.map { minOf(it, scrolled) }
}

@Composable
private fun TableCell(runs: List<ProseRun>, side: ProseBlock.Side, title: Boolean) {
    PassageText(
        rememberRuns(runs),
        Modifier.padding(horizontal = CellPadding, vertical = CellLinePadding),
        style = if (title) KodosiType.subhead else CellType,
        color = KodosiTheme.colors.ink,
        textAlign = when (side) {
            ProseBlock.Side.START -> TextAlign.Start
            ProseBlock.Side.CENTER -> TextAlign.Center
            ProseBlock.Side.END -> TextAlign.End
        }
    )
}

private val CellType get() = KodosiType.subhead.copy(fontWeight = FontWeight.Normal)

private val Hairline = 0.5.dp

private val CodeBarHeight = 32.dp

private val CodePadding = 10.dp

private val CodeLinePadding = 9.dp

private val CellPadding = 10.dp

private val CellLinePadding = 6.dp

private val WidestColumn = 420.dp

private val NarrowestColumn = 96.dp

private val ScrolledColumn = 240.dp
