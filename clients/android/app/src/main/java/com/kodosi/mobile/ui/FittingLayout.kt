package com.kodosi.mobile.ui

import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.runtime.Composable
import androidx.compose.ui.Modifier
import androidx.compose.ui.layout.Layout
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp

/** The most that the body of a [FittingLayout] takes where nothing else limits it. */
internal val BodyMost = 320.dp

private val BodyLeast = 72.dp

/** The body scrolls in the room that its header and its keys leave. Where that is too little, all of it scrolls. */
@Composable
internal fun FittingLayout(
    header: @Composable () -> Unit,
    body: @Composable () -> Unit,
    keys: @Composable () -> Unit,
    space: Dp = 10.dp
) {
    BoxWithConstraints {
        val viewport = constraints
        Layout(
            contents = listOf(header, body, keys),
            modifier = Modifier.verticalScroll(rememberScrollState())
        ) { (headers, bodies, keyRows), loose ->
            val gap = space.roundToPx()
            val top = headers.map { it.measure(loose) }
            val bottom = keyRows.map { it.measure(loose) }
            val room = if (viewport.hasBoundedHeight) {
                val fixed = top.sumOf { it.height } + bottom.sumOf { it.height } + gap * 2
                (viewport.maxHeight - fixed).coerceAtLeast(BodyLeast.roundToPx())
            } else {
                BodyMost.roundToPx()
            }
            val middle = bodies.map { it.measure(loose.copy(maxHeight = room)) }
            val parts = listOf(top, middle, bottom).filter { part -> part.any { it.height > 0 } }
            val height = parts.sumOf { part -> part.sumOf { it.height } } + gap * (parts.size - 1).coerceAtLeast(0)
            layout(loose.maxWidth, height) {
                var y = 0
                parts.forEach { part ->
                    part.forEach {
                        it.placeRelative(0, y)
                        y += it.height
                    }
                    y += gap
                }
            }
        }
    }
}
