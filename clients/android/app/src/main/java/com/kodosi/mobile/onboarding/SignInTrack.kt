package com.kodosi.mobile.onboarding

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.drawBehind
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.SolidColor
import androidx.compose.ui.graphics.StrokeCap
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.stateDescription
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.dp
import com.kodosi.mobile.R
import com.kodosi.mobile.ui.AppIcon
import com.kodosi.mobile.ui.AppSymbol
import com.kodosi.mobile.ui.KodosiTheme
import com.kodosi.mobile.ui.KodosiType
import com.kodosi.mobile.ui.Popping
import com.kodosi.mobile.ui.WorkingLight
import com.kodosi.mobile.ui.raised
import com.kodosi.mobile.ui.well

/** The three parts of signing in. What is done is lit, and light turns around the one in work. */
@Composable
internal fun SignInTrack(done: Int, modifier: Modifier = Modifier) {
    val progress = stringResource(R.string.sign_in_progress)
    val steps = stringResource(R.string.sign_in_steps_done, done)
    Row(
        modifier.widthIn(max = 360.dp).fillMaxWidth().clearAndSetSemantics {
            contentDescription = progress
            stateDescription = steps
            liveRegion = LiveRegionMode.Polite
        }
    ) {
        Part(done, 0, AppSymbol.PERSON, stringResource(R.string.you))
        Way(done, 1, Modifier.weight(1f))
        Part(done, 1, AppSymbol.ABOUT, stringResource(R.string.app_name))
        Way(done, 2, Modifier.weight(1f))
        Part(done, 2, if (done > 2) AppSymbol.CHECK else AppSymbol.PHONE, stringResource(R.string.this_device))
    }
}

@Composable
private fun Part(done: Int, at: Int, symbol: AppSymbol, name: String) {
    val colors = KodosiTheme.colors
    val reached = done > at
    val working = done == at
    Column(Modifier.width(86.dp), Arrangement.spacedBy(2.dp), Alignment.CenterHorizontally) {
        Box(Modifier.size(60.dp), contentAlignment = Alignment.Center) {
            if (working) WorkingLight(colors.accent, 60.dp, corner = 30.dp, line = 2.5.dp)
            Popping(reached) { lit ->
                val face = if (lit) {
                    Modifier.raised(colors, CircleShape, fill = colors.accent)
                } else {
                    Modifier.well(colors, CircleShape)
                }
                Box(Modifier.size(48.dp).then(face), contentAlignment = Alignment.Center) {
                    val ink = when {
                        lit -> colors.onAccent
                        working -> colors.ink
                        else -> colors.inkFaint
                    }
                    AppIcon(symbol, Modifier.size(20.dp), tint = ink, solid = true)
                }
            }
        }
        Text(
            name,
            style = KodosiType.caption,
            color = if (reached || working) colors.ink else colors.inkFaint,
            textAlign = TextAlign.Center
        )
    }
}

/** The way to the next part. It is lit when that part is done, and lights up while it is in work. */
@Composable
private fun Way(done: Int, to: Int, modifier: Modifier) {
    val colors = KodosiTheme.colors
    Box(
        modifier.height(60.dp).drawBehind {
            val reach = 10.dp.toPx()
            val middle = size.height / 2
            val lit = listOf(colors.accent, colors.accentSoft)
            val brush = when {
                done > to -> SolidColor(colors.accent)
                done == to -> Brush.horizontalGradient(lit, -reach, size.width + reach)
                else -> SolidColor(colors.accentSoft)
            }
            drawLine(
                brush,
                Offset(-reach, middle),
                Offset(size.width + reach, middle),
                strokeWidth = 3.dp.toPx(),
                cap = StrokeCap.Round
            )
        }
    )
}
