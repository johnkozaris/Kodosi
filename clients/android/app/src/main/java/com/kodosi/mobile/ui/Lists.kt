package com.kodosi.mobile.ui

import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.LazyItemScope
import androidx.compose.foundation.lazy.LazyListScope
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateListOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.drawWithContent
import androidx.compose.ui.draw.shadow
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.Shape
import androidx.compose.ui.graphics.lerp
import androidx.compose.ui.graphics.shadow.Shadow
import androidx.compose.ui.layout.Layout
import androidx.compose.ui.layout.layout
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.Constraints
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.DpOffset
import androidx.compose.ui.unit.constrainHeight
import androidx.compose.ui.unit.dp
import com.kodosi.mobile.R

@Composable
fun ListGroup(
    modifier: Modifier = Modifier,
    title: String? = null,
    footer: String? = null,
    content: @Composable () -> Unit
) {
    val colors = KodosiTheme.colors
    val shape = RoundedCornerShape(Radius.xl)
    val separators = remember { mutableStateListOf<Int>() }
    Column(modifier, verticalArrangement = Arrangement.spacedBy(8.dp)) {
        title?.let {
            Text(
                it,
                style = KodosiType.subhead,
                color = colors.inkMuted,
                modifier = Modifier.padding(start = 4.dp).semantics { heading() }
            )
        }

        Layout(
            content = content,
            modifier = Modifier.fillMaxWidth().raised(colors, shape).clip(shape).drawWithContent {
                drawContent()
                separators.forEach { y ->
                    drawLine(
                        colors.hairline.copy(alpha = 0.55f),
                        Offset(54.dp.toPx(), y.toFloat()),
                        Offset(size.width, y.toFloat()),
                        0.5.dp.toPx()
                    )
                }
            }

        ) { rows, constraints ->
            val rowConstraints = constraints.copy(minHeight = 0, maxHeight = Constraints.Infinity)
            val measured = rows.map { it.measure(rowConstraints) }
            separators.clear()
            var height = 0
            measured.forEachIndexed { index, row ->
                if (index > 0) separators.add(height)
                height += row.height
            }
            layout(constraints.maxWidth, constraints.constrainHeight(height)) {
                var y = 0
                measured.forEach { row ->
                    row.placeRelative(0, y)
                    y += row.height
                }
            }
        }
        footer?.let {
            Text(
                it,
                style = KodosiType.caption,
                color = colors.inkFaint,
                modifier = Modifier.padding(horizontal = 4.dp)
            )
        }
    }
}

@Composable
fun ListLine(
    title: String,
    modifier: Modifier = Modifier,
    subtitle: String? = null,
    monoSubtitle: Boolean = false,
    titleColor: Color = Color.Unspecified,
    leading: (@Composable () -> Unit)? = null,
    trailing: @Composable () -> Unit = {}
) {
    val colors = KodosiTheme.colors
    val stacked = LocalDensity.current.fontScale >= 1.5f
    val hasSubtitle = !subtitle.isNullOrBlank()
    Layout(
        modifier = modifier.fillMaxWidth().padding(horizontal = 14.dp, vertical = 8.dp),
        content = {
            Box(contentAlignment = Alignment.Center) { leading?.invoke() }
            Text(
                title,
                style = KodosiType.body,
                color = if (titleColor ==
                    Color.Unspecified
                ) {
                    colors.ink
                } else {
                    titleColor
                }
            )
            if (hasSubtitle) {
                Text(
                    subtitle,
                    style = if (monoSubtitle) KodosiType.mono else KodosiType.footnote,
                    color = colors.inkMuted
                )
            }
            androidx.compose.foundation.layout.FlowRow(
                horizontalArrangement = Arrangement.spacedBy(8.dp),
                verticalArrangement = Arrangement.spacedBy(4.dp),
                itemVerticalAlignment = Alignment.CenterVertically
            ) {
                trailing()
            }
        }
    ) { items, constraints ->
        val bounded = constraints.hasBoundedWidth
        val loose = constraints.copy(minWidth = 0, minHeight = 0, maxHeight = Constraints.Infinity)
        val mark = items[0].measure(loose)
        val markSpace = if (leading == null) 0 else maxOf(28.dp.roundToPx(), mark.width) + 12.dp.roundToPx()
        val bodyWidth = if (bounded) (constraints.maxWidth - markSpace).coerceAtLeast(0) else Constraints.Infinity
        val accessory = items.last().measure(loose.copy(maxWidth = bodyWidth))
        val space = if (accessory.width > 0) 12.dp.roundToPx() else 0
        val inline = !stacked && (
            !bounded || accessory.width + space <= bodyWidth * 2 / 5 ||
                items[1].maxIntrinsicWidth(Constraints.Infinity) + accessory.width + space <= bodyWidth
            )
        val wordsWidth = if (bounded && inline) (bodyWidth - accessory.width - space).coerceAtLeast(0) else bodyWidth
        val words = items[1].measure(loose.copy(maxWidth = wordsWidth))
        val detail = if (hasSubtitle) items[2].measure(loose.copy(maxWidth = wordsWidth)) else null
        val wordsHeight = words.height + (detail?.let { it.height + 2.dp.roundToPx() } ?: 0)
        val accessorySpace = if (!inline && accessory.height > 0) 10.dp.roundToPx() else 0
        val height = maxOf(
            36.dp.roundToPx(),
            mark.height,
            if (inline) maxOf(wordsHeight, accessory.height) else wordsHeight + accessorySpace + accessory.height
        )
        val body = maxOf(words.width, detail?.width ?: 0)
        val width = when {
            bounded -> constraints.maxWidth
            inline -> markSpace + body + space + accessory.width
            else -> markSpace + maxOf(body, accessory.width)
        }
        layout(width, constraints.constrainHeight(height)) {
            val top = if (inline) (height - wordsHeight) / 2 else 0
            mark.placeRelative(0, if (inline) (height - mark.height) / 2 else 0)
            words.placeRelative(markSpace, top)
            detail?.placeRelative(markSpace, top + words.height + 2.dp.roundToPx())
            accessory.placeRelative(
                if (inline) width - accessory.width else markSpace,
                if (inline) (height - accessory.height) / 2 else wordsHeight + accessorySpace
            )
        }
    }
}

@Composable
fun ListButton(
    onClick: () -> Unit,
    modifier: Modifier = Modifier,
    enabled: Boolean = true,
    content: @Composable () -> Unit
) {
    val colors = KodosiTheme.colors
    val touch = rememberTouch()
    Box(
        modifier.fillMaxWidth()
            .background(if (enabled && touch.lit) colors.lifted else Color.Transparent)
            .clickable(touch.source, null, enabled = enabled, role = Role.Button, onClick = onClick)
    ) { content() }
}

/** The arrow at the end of a row that opens something. */
@Composable
fun RowArrow(modifier: Modifier = Modifier) =
    AppIcon(AppSymbol.FORWARD, modifier.size(10.dp), tint = KodosiTheme.colors.inkFaint)

@Composable
fun SwitchRow(
    title: String,
    checked: Boolean,
    onCheckedChange: (Boolean) -> Unit,
    leading: @Composable () -> Unit,
    subtitle: String? = null,
    enabled: Boolean = true
) {
    ListLine(title, subtitle = subtitle, leading = leading) {
        KodosiSwitch(checked, onCheckedChange, title, enabled)
    }
}

@Composable
fun MenuPicker(
    title: String,
    value: String,
    options: List<Pair<String, String>>,
    leading: (@Composable () -> Unit)? = null,
    enabled: Boolean = true,
    subtitle: String? = null,
    details: Map<String, String> = emptyMap(),
    onOpen: (() -> Unit)? = null,
    choose: (String) -> Unit
) {
    val colors = KodosiTheme.colors
    var expanded by remember { mutableStateOf(false) }
    val opens = options.size > 1 || onOpen != null
    Box {
        val row: @Composable () -> Unit = {
            ListLine(title, subtitle = subtitle, leading = leading) {
                androidx.compose.foundation.layout.Row(
                    horizontalArrangement = Arrangement.spacedBy(7.dp),
                    verticalAlignment = Alignment.CenterVertically
                ) {
                    OneLine(value, KodosiType.body, colors.inkMuted, Modifier.weight(1f, fill = false))
                    if (opens) AppIcon(AppSymbol.CHEVRONS, Modifier.size(10.dp), tint = colors.inkFaint)
                }
            }
        }
        if (opens) {
            ListButton(onClick = {
                expanded = true
                onOpen?.invoke()
            }, enabled = enabled, content = row)
        } else {
            row()
        }
        Box(Modifier.align(Alignment.BottomEnd)) {
            KodosiMenu(expanded && enabled, { expanded = false }) {
                options.forEach { (id, name) -> Item(name, detail = details[id]) { choose(id) } }
            }
        }
    }
}

@Composable
fun SectionTitle(text: String, modifier: Modifier = Modifier) {
    Text(
        text,
        style = KodosiType.headline,
        color = KodosiTheme.colors.ink,
        modifier = modifier.padding(top = 22.dp, bottom = 10.dp).semantics { heading() }
    )
}

/** The motion of a row that comes, goes or gets another place. */
@Composable
fun LazyItemScope.moving(): Modifier = Modifier.animateItem(fade(), snappy(), fade())

fun LazyListScope.loadingRow(shown: Boolean) {
    if (shown) item("loading") { ProgressCaption(stringResource(R.string.loading), moving().padding(24.dp)) }
}

/** What stands in a list that has nothing. */
fun LazyListScope.emptyRow(shown: Boolean, content: @Composable () -> Unit) {
    if (shown) item("empty") { Box(moving()) { content() } }
}

object TileTint {
    val orange = Color(0xFFD98A5F)
    val amber = Color(0xFFD9A441)
    val green = Color(0xFF5FA57E)
    val teal = Color(0xFF4F9BB0)
    val blue = Color(0xFF5B82C9)
    val purple = Color(0xFF8C7BD1)
    val red = Color(0xFFCF6A62)
    val graphite = Color(0xFF6B6560)
}

@Composable
fun IconTile(symbol: AppSymbol, tint: Color, size: Dp = 28.dp) {
    val colors = KodosiTheme.colors
    val shape = RoundedCornerShape(size * 0.3f)
    Box(
        Modifier.size(size)
            .then(
                if (colors.paper) {
                    Modifier.background(tint, shape)
                } else {
                    Modifier.dropShadow(
                        shape,
                        Shadow(
                            size * 0.08f,
                            colors.shadow.copy(alpha = if (colors.isDark) 0.4f else 0.18f),
                            offset = DpOffset(1.dp, 2.dp)
                        )
                    ).litTile(tint, shape)
                }
            ),
        contentAlignment = Alignment.Center
    ) {
        AppIcon(symbol, Modifier.size(size * 0.46f), tint = Color.White)
    }
}

internal fun Modifier.litTile(tint: Color, shape: Shape): Modifier = background(
    Brush.linearGradient(listOf(lerp(tint, Color.White, 0.22f), tint, lerp(tint, Color.Black, 0.2f))),
    shape
).border(
    BorderStroke(
        0.75.dp,
        Brush.linearGradient(listOf(Color.White.copy(alpha = 0.4f), Color.Transparent, Color.Black.copy(alpha = 0.18f)))
    ),
    shape
)
