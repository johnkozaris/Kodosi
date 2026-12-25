package com.kodosi.mobile.terminal

import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.defaultMinSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.lerp
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.selected
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import com.kodosi.mobile.R
import com.kodosi.mobile.sessions.TerminalLook
import com.kodosi.mobile.ui.AppIcon
import com.kodosi.mobile.ui.AppSymbol
import com.kodosi.mobile.ui.KodosiType
import com.kodosi.mobile.ui.Radius
import com.kodosi.mobile.ui.bezel
import com.kodosi.mobile.ui.colors
import com.kodosi.mobile.ui.rememberTouch
import com.kodosi.mobile.ui.ring

@Composable
internal fun KeyRow(view: TerminalView?, control: Boolean, look: TerminalLook, actions: @Composable () -> Unit) {
    FlowRow(
        horizontalArrangement = Arrangement.SpaceBetween,
        modifier = Modifier.fillMaxWidth().padding(horizontal = 6.dp, vertical = 4.dp)
    ) {
        KeyCap("esc", stringResource(R.string.key_escape), look = look) {
            view?.keyboard?.press(TerminalKernel.Key.ESCAPE)
        }
        KeyCap("tab", stringResource(R.string.key_tab), look = look) { view?.keyboard?.press(TerminalKernel.Key.TAB) }
        KeyCap("ctrl", stringResource(R.string.key_control), on = control, look = look) {
            view?.keyboard?.let { it.control = !it.control }
        }
        Spacer(Modifier.width(2.dp))
        KeyCap("", stringResource(R.string.key_left), symbol = AppSymbol.ARROW_LEFT, look = look) {
            view?.keyboard?.press(TerminalKernel.Key.LEFT)
        }
        KeyCap("", stringResource(R.string.key_up), symbol = AppSymbol.ARROW_UP, look = look) {
            view?.keyboard?.press(TerminalKernel.Key.UP)
        }
        KeyCap("", stringResource(R.string.key_down), symbol = AppSymbol.ARROW_DOWN, look = look) {
            view?.keyboard?.press(TerminalKernel.Key.DOWN)
        }
        KeyCap("", stringResource(R.string.key_right), symbol = AppSymbol.ARROW_RIGHT, look = look) {
            view?.keyboard?.press(TerminalKernel.Key.RIGHT)
        }
        Spacer(Modifier.width(2.dp))
        actions()
    }
}

@Composable
internal fun KeyCap(
    cap: String,
    label: String = cap,
    on: Boolean = false,
    symbol: AppSymbol? = null,
    look: TerminalLook,
    press: () -> Unit
) {
    val colors = look.colors
    val shape = RoundedCornerShape(Radius.sm)
    val touch = rememberTouch()
    val fill = when {
        on && colors.paper -> colors.ink
        on -> colors.accentSoft
        else -> colors.lifted
    }
    val ink = when {
        on && colors.paper -> colors.raised
        on -> colors.accentStrong
        else -> colors.inkMuted
    }
    Box(
        contentAlignment = Alignment.Center,
        modifier = Modifier
            .defaultMinSize(minWidth = 48.dp, minHeight = 48.dp)
            .clickable(touch.source, null, role = Role.Button, onClick = press)
            .semantics {
                contentDescription = label
                if (on) selected = true
            }
            .padding(horizontal = 4.dp, vertical = 3.dp)
    ) {
        Box(
            Modifier.defaultMinSize(minWidth = 32.dp, minHeight = 42.dp)
                .bezel(colors, shape, if (touch.pressed) lerp(fill, Color.Black, 0.08f) else fill, quiet = true)
                .ring(touch.focused, shape, colors.accentStrong)
                .padding(horizontal = 8.dp),
            contentAlignment = Alignment.Center
        ) {
            if (symbol == null) {
                Text(
                    cap,
                    style = KodosiType.footnote.copy(fontFamily = FontFamily.Monospace, fontSize = 12.5.sp),
                    color = ink,
                    maxLines = 1,
                    softWrap = false
                )
            } else {
                AppIcon(symbol, Modifier.size(12.dp), tint = ink)
            }
        }
    }
}
