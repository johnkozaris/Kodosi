package com.kodosi.mobile.ui

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.RowScope
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.Dp

/** Things beside each other, all in the middle of the row. */
@Composable
fun SpacedRow(gap: Dp, modifier: Modifier = Modifier, content: @Composable RowScope.() -> Unit) {
    Row(modifier, Arrangement.spacedBy(gap), Alignment.CenterVertically, content)
}

/** Words that never take a second line. What does not fit is cut off where [cut] says. */
@Composable
fun OneLine(
    text: String,
    style: TextStyle,
    color: Color,
    modifier: Modifier = Modifier,
    cut: TextOverflow = TextOverflow.Ellipsis
) {
    Text(text, modifier, color, style = style, overflow = cut, maxLines = 1)
}
