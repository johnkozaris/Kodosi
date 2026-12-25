package com.kodosi.mobile.ui

import androidx.compose.foundation.Image
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.material3.Icon
import androidx.compose.runtime.Composable
import androidx.compose.runtime.remember
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.ColorFilter
import androidx.compose.ui.graphics.Path
import androidx.compose.ui.graphics.drawscope.DrawScope
import androidx.compose.ui.graphics.drawscope.scale
import androidx.compose.ui.graphics.painter.Painter
import androidx.compose.ui.graphics.vector.PathParser
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import com.kodosi.mobile.R
import com.kodosi.mobile.account.ComputerPower
import java.util.concurrent.ConcurrentHashMap

@Composable
fun AppIcon(
    symbol: AppSymbol,
    modifier: Modifier = Modifier,
    description: String? = null,
    tint: Color = KodosiTheme.colors.inkMuted,
    solid: Boolean = false
) {
    Icon(
        painter = remember(symbol, solid) { OutlinePainter(outline(if (solid) symbol.solid else symbol.line)) },
        contentDescription = description,
        tint = tint,
        modifier = modifier.size(16.dp)
    )
}

fun computerSymbol(system: ComputerPower.System?): AppSymbol = when (system) {
    ComputerPower.System.MAC -> AppSymbol.COMPUTER_MAC
    ComputerPower.System.WINDOWS -> AppSymbol.COMPUTER_WINDOWS
    ComputerPower.System.LINUX -> AppSymbol.COMPUTER_LINUX
    null -> AppSymbol.COMPUTER
}

private val outlines = ConcurrentHashMap<String, Path>()

internal fun outline(data: String): Path = outlines.getOrPut(data) { PathParser().parsePathString(data).toPath() }

private class OutlinePainter(private val shape: Path) : Painter() {
    private var alpha = 1f
    private var filter: ColorFilter? = null

    override val intrinsicSize = Size(GRID, GRID)

    override fun applyAlpha(alpha: Float): Boolean {
        this.alpha = alpha
        return true
    }

    override fun applyColorFilter(colorFilter: ColorFilter?): Boolean {
        filter = colorFilter
        return true
    }

    override fun DrawScope.onDraw() = scale(size.width / GRID, size.height / GRID, Offset.Zero) {
        drawPath(shape, Color.Black, alpha, colorFilter = filter)
    }
}

private const val GRID = 24f

@Composable
fun Wordmark(height: Dp) {
    Image(
        painterResource(R.drawable.kodosi_wordmark),
        contentDescription = stringResource(R.string.app_name),
        modifier = Modifier.height(height * 1.2f).width(height * 1.2f * WORDMARK_ASPECT)
    )
}

private const val WORDMARK_ASPECT = 729f / 160f
