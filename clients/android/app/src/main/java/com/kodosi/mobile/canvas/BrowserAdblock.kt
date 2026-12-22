package com.kodosi.mobile.canvas

import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.interaction.MutableInteractionSource
import androidx.compose.foundation.interaction.collectIsPressedAsState
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.defaultMinSize
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.drawWithContent
import androidx.compose.ui.geometry.CornerRadius
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.BlendMode
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.CompositingStrategy
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.res.pluralStringResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.stateDescription
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import com.kodosi.mobile.R
import com.kodosi.mobile.runtime.string
import com.kodosi.mobile.ui.AppIcon
import com.kodosi.mobile.ui.AppSymbol
import com.kodosi.mobile.ui.KodosiColors
import com.kodosi.mobile.ui.KodosiMenu
import com.kodosi.mobile.ui.KodosiSwitch
import com.kodosi.mobile.ui.KodosiTheme
import com.kodosi.mobile.ui.KodosiType
import com.kodosi.mobile.ui.Radius
import com.kodosi.mobile.ui.raised
import com.kodosi.mobile.ui.snappy
import com.kodosi.mobile.ui.well

@Composable
internal fun BrowserAdblockKey(
    enabled: Boolean,
    adblockEnabled: Boolean,
    adblockPaused: Boolean,
    blocked: Int,
    address: String,
    onChange: (Boolean, Boolean) -> Unit
) {
    val colors = KodosiTheme.colors
    var open by remember { mutableStateOf(false) }
    val blocking = adblockEnabled && !adblockPaused
    val host = remember(address) { pageHost(address) }
    val badge = if (blocking && blocked > 0) (if (blocked > 99) "99+" else blocked.toString()) else null
    val status = when {
        !adblockEnabled -> stringResource(R.string.adblock_off)
        adblockPaused -> stringResource(R.string.adblock_paused)
        blocked > 0 -> pluralStringResource(R.plurals.adblock_blocked, blocked, blocked)
        else -> stringResource(R.string.adblock_none)
    }
    val label = stringResource(R.string.adblock)
    val interaction = remember { MutableInteractionSource() }
    val pressed by interaction.collectIsPressedAsState()
    val scale by animateFloatAsState(if (pressed && !colors.paper) 0.9f else 1f, snappy(), label = "adblock press")
    val faceWidth = when {
        badge == null -> 32.dp
        blocked > 99 -> 42.dp
        else -> 38.dp
    }
    val iconTint = when {
        !enabled -> colors.inkFaint.copy(alpha = 0.4f)
        adblockPaused -> colors.caution
        !adblockEnabled -> if (open) colors.inkMuted else colors.inkFaint
        open || pressed -> colors.accentStrong
        else -> colors.inkMuted
    }
    Box {
        Box(
            Modifier.defaultMinSize(minWidth = 48.dp, minHeight = 48.dp)
                .clickable(interaction, indication = null, enabled = enabled, role = Role.Button) { open = !open }
                .semantics {
                    contentDescription = label
                    stateDescription = status
                },
            contentAlignment = Alignment.Center
        ) {
            val shape = RoundedCornerShape(9.dp)
            Box(
                Modifier.size(faceWidth, 32.dp)
                    .graphicsLayer {
                        scaleX = scale
                        scaleY = scale
                    }
                    .then(if (open) Modifier.raised(colors, shape, fill = colors.lifted) else Modifier)
            ) {
                Box(
                    Modifier.fillMaxSize().graphicsLayer {
                        compositingStrategy = CompositingStrategy.Offscreen
                    }
                ) {
                    AppIcon(
                        if (blocking) AppSymbol.SHIELD else AppSymbol.SHIELD_OFF,
                        Modifier.align(Alignment.Center)
                            .offset(x = if (badge != null) (-3).dp else 0.dp)
                            .size(18.dp),
                        tint = iconTint,
                        solid = open
                    )
                    if (badge != null) {
                        Box(
                            Modifier.align(Alignment.BottomEnd)
                                .padding(end = 1.dp, bottom = 1.dp)
                                .drawWithContent {
                                    val gap = 1.5.dp.toPx()
                                    val radius = 3.5.dp.toPx() + gap
                                    drawRoundRect(
                                        Color.Black,
                                        topLeft = Offset(-gap, -gap),
                                        size = Size(size.width + gap * 2, size.height + gap * 2),
                                        cornerRadius = CornerRadius(radius, radius),
                                        blendMode = BlendMode.DstOut
                                    )
                                }
                        ) {
                            AdblockBadge(badge, open, colors, Modifier.alpha(0f))
                        }
                    }
                }
                if (badge != null) {
                    AdblockBadge(
                        badge,
                        open,
                        colors,
                        Modifier.align(Alignment.BottomEnd).padding(end = 1.dp, bottom = 1.dp)
                    )
                }
            }
        }
        KodosiMenu(expanded = open, onDismissRequest = { open = false }) {
            val siteMode = adblockEnabled && host != null
            val title = if (adblockEnabled && host != null) host else label
            val tileFill = when {
                !adblockEnabled -> colors.well
                adblockPaused -> if (colors.paper) colors.well else colors.caution.copy(alpha = 0.18f)
                else -> colors.readySoft
            }
            val tileInk = when {
                !adblockEnabled -> colors.inkFaint
                adblockPaused -> colors.caution
                else -> colors.ready
            }
            val toggleLabel = stringResource(
                if (siteMode) R.string.adblock_site else R.string.adblock_all
            )
            Column(
                Modifier.width(264.dp).padding(horizontal = 14.dp, vertical = 10.dp),
                verticalArrangement = Arrangement.spacedBy(12.dp)
            ) {
                Row(
                    horizontalArrangement = Arrangement.spacedBy(10.dp),
                    verticalAlignment = Alignment.CenterVertically
                ) {
                    Box(
                        Modifier.size(32.dp).clip(RoundedCornerShape(Radius.sm)).background(tileFill),
                        contentAlignment = Alignment.Center
                    ) {
                        AppIcon(
                            if (blocking) AppSymbol.SHIELD else AppSymbol.SHIELD_OFF,
                            Modifier.size(16.dp),
                            tint = tileInk,
                            solid = adblockEnabled
                        )
                    }
                    Column(Modifier.weight(1f)) {
                        Text(
                            title,
                            style = KodosiType.footnote.copy(fontWeight = FontWeight.SemiBold),
                            color = colors.ink,
                            maxLines = 1,
                            overflow = TextOverflow.Ellipsis
                        )
                        Text(
                            status,
                            style = KodosiType.caption,
                            color = if (adblockPaused) colors.caution else colors.inkMuted,
                            maxLines = 1
                        )
                    }
                }
                Row(
                    Modifier.fillMaxWidth()
                        .raised(colors, RoundedCornerShape(Radius.md), fill = colors.raised)
                        .padding(horizontal = 12.dp, vertical = 10.dp),
                    horizontalArrangement = Arrangement.spacedBy(8.dp),
                    verticalAlignment = Alignment.CenterVertically
                ) {
                    Text(
                        toggleLabel,
                        Modifier.weight(1f),
                        style = KodosiType.footnote.copy(fontWeight = FontWeight.Medium),
                        color = colors.ink,
                        maxLines = 1,
                        overflow = TextOverflow.Ellipsis
                    )
                    KodosiSwitch(
                        checked = if (siteMode) !adblockPaused else adblockEnabled,
                        onCheckedChange = { onChange(it, siteMode) },
                        label = toggleLabel
                    )
                }
                if (host != null) {
                    Box(Modifier.fillMaxWidth().height(0.5.dp).background(colors.hairline.copy(alpha = 0.6f)))
                    Row(
                        Modifier.fillMaxWidth(),
                        horizontalArrangement = Arrangement.spacedBy(8.dp),
                        verticalAlignment = Alignment.CenterVertically
                    ) {
                        if (adblockEnabled) {
                            Text(
                                stringResource(R.string.adblock_turn_off),
                                Modifier.clickable(role = Role.Button) { onChange(false, false) }
                                    .padding(vertical = 4.dp),
                                style = KodosiType.caption.copy(fontWeight = FontWeight.Medium),
                                color = colors.inkMuted
                            )
                        }
                        Spacer(Modifier.weight(1f))
                        Text(
                            stringResource(R.string.adblock_reloads),
                            style = KodosiType.caption,
                            color = colors.inkFaint
                        )
                    }
                }
            }
        }
    }
}

@Composable
private fun AdblockBadge(text: String, open: Boolean, colors: KodosiColors, modifier: Modifier = Modifier) {
    val shape = RoundedCornerShape(3.5.dp)
    Box(
        modifier.defaultMinSize(minWidth = 13.dp, minHeight = 13.dp)
            .clip(shape)
            .background(if (open) colors.accent else colors.lifted)
            .then(if (open) Modifier else Modifier.border(0.5.dp, colors.hairline, shape))
            .padding(horizontal = 3.5.dp),
        contentAlignment = Alignment.Center
    ) {
        Text(
            text,
            style = KodosiType.caption.copy(fontSize = 9.sp, lineHeight = 11.sp, fontWeight = FontWeight.Bold),
            color = if (open) colors.onAccent else colors.ink,
            maxLines = 1
        )
    }
}
