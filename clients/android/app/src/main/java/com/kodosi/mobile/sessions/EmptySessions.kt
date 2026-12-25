package com.kodosi.mobile.sessions

import androidx.compose.foundation.Canvas
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.CornerRadius
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Path
import androidx.compose.ui.graphics.StrokeCap
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.dp
import com.kodosi.mobile.R
import com.kodosi.mobile.ui.AgentMark
import com.kodosi.mobile.ui.DarkColors
import com.kodosi.mobile.ui.KodosiTheme
import com.kodosi.mobile.ui.KodosiType
import com.kodosi.mobile.ui.MarkActivity
import com.kodosi.mobile.ui.Radius
import com.kodosi.mobile.ui.Still
import com.kodosi.mobile.ui.raised

/** What the list shows before the first session. */
@Composable
internal fun EmptySessions() {
    val colors = KodosiTheme.colors
    Column(
        horizontalAlignment = Alignment.CenterHorizontally,
        verticalArrangement = Arrangement.spacedBy(10.dp),
        modifier = Modifier.fillMaxWidth().padding(top = 64.dp)
    ) {
        SessionsArt()
        Spacer(Modifier.size(6.dp))
        Text(
            stringResource(R.string.sessions_empty_title),
            style = KodosiType.headline,
            color = colors.ink,
            textAlign = TextAlign.Center
        )
        Text(
            stringResource(R.string.sessions_empty_message),
            style = KodosiType.callout,
            color = colors.inkMuted,
            textAlign = TextAlign.Center,
            modifier = Modifier.widthIn(max = 340.dp)
        )
    }
}

@Composable
private fun SessionsArt() {
    val colors = DarkColors
    val shape = RoundedCornerShape(Radius.tile)
    Box(Modifier.size(142.dp, 98.dp)) {
        Canvas(Modifier.size(128.dp, 84.dp).raised(colors, shape, fill = colors.terminal)) {
            repeat(3) { drawCircle(colors.hairline, 3.dp.toPx(), Offset((17 + it * 10).dp.toPx(), 17.dp.toPx())) }
            val prompt = Path().apply {
                moveTo(14.dp.toPx(), 34.dp.toPx())
                lineTo(19.dp.toPx(), 39.dp.toPx())
                lineTo(14.dp.toPx(), 44.dp.toPx())
            }
            drawPath(prompt, colors.inkMuted, style = Stroke(2.dp.toPx(), cap = StrokeCap.Round))
            drawRoundRect(
                colors.accent,
                Offset(26.dp.toPx(), 32.dp.toPx()),
                Size(8.dp.toPx(), 15.dp.toPx()),
                CornerRadius(1.dp.toPx())
            )
        }
        Still {
            AgentMark(
                AgentKind.CLAUDE,
                34.dp,
                activity = MarkActivity.WORKING,
                modifier = Modifier.align(Alignment.BottomEnd)
            )
        }
    }
}
