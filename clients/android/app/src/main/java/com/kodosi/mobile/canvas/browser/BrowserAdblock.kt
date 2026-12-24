package com.kodosi.mobile.canvas.browser

import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.defaultMinSize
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
import androidx.compose.ui.res.pluralStringResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.stateDescription
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import com.kodosi.mobile.R
import com.kodosi.mobile.ui.AppIcon
import com.kodosi.mobile.ui.AppSymbol
import com.kodosi.mobile.ui.KodosiMenu
import com.kodosi.mobile.ui.KodosiSwitch
import com.kodosi.mobile.ui.KodosiTheme
import com.kodosi.mobile.ui.KodosiType
import com.kodosi.mobile.ui.OneLine
import com.kodosi.mobile.ui.Radius
import com.kodosi.mobile.ui.SpacedRow
import com.kodosi.mobile.ui.raised
import com.kodosi.mobile.ui.rememberTouch
import com.kodosi.mobile.ui.sinking

/** What the ad blocker does on the page in view. Without a [host] there is no page to stop it for. */
private class Adblock(val on: Boolean, val paused: Boolean, val blocked: Int, val host: String?) {
    val blocks: Boolean get() = on && !paused
    val symbol: AppSymbol get() = if (blocks) AppSymbol.SHIELD else AppSymbol.SHIELD_OFF
}

@Composable
private fun Adblock.status(): String = when {
    !on -> stringResource(R.string.adblock_off)
    paused -> stringResource(R.string.adblock_paused)
    blocked > 0 -> pluralStringResource(R.plurals.adblock_blocked, blocked, blocked)
    else -> stringResource(R.string.adblock_none)
}

/** [onChange] gets whether it blocks, and whether that is for the page in view only. */
@Composable
internal fun BrowserAdblockKey(
    enabled: Boolean,
    adblockEnabled: Boolean,
    adblockPaused: Boolean,
    blocked: Int,
    address: String,
    onChange: (Boolean, Boolean) -> Unit
) {
    var open by remember { mutableStateOf(false) }
    val adblock = Adblock(adblockEnabled, adblockPaused, blocked, remember(address) { pageHost(address) })
    Box {
        AdblockShield(adblock, enabled, open) { open = !open }
        KodosiMenu(open, { open = false }) { AdblockMenu(adblock, onChange) }
    }
}

@Composable
private fun AdblockShield(adblock: Adblock, enabled: Boolean, open: Boolean, toggle: () -> Unit) {
    val colors = KodosiTheme.colors
    val touch = rememberTouch()
    val label = stringResource(R.string.adblock)
    val status = adblock.status()
    val badge = when {
        !adblock.blocks || adblock.blocked == 0 -> null
        adblock.blocked > 99 -> "99+"
        else -> adblock.blocked.toString()
    }
    val faceWidth = when {
        badge == null -> 32.dp
        adblock.blocked > 99 -> 42.dp
        else -> 38.dp
    }
    val iconTint = when {
        !enabled -> colors.inkFaint.copy(alpha = 0.4f)
        adblock.paused -> colors.caution
        !adblock.on -> if (open) colors.inkMuted else colors.inkFaint
        open || touch.pressed -> colors.accentStrong
        else -> colors.inkMuted
    }
    Box(
        Modifier.defaultMinSize(minWidth = 48.dp, minHeight = 48.dp)
            .clickable(touch.source, null, enabled = enabled, role = Role.Button, onClick = toggle)
            .semantics {
                contentDescription = label
                stateDescription = status
            },
        contentAlignment = Alignment.Center
    ) {
        val shape = RoundedCornerShape(9.dp)
        Box(
            Modifier.size(faceWidth, 32.dp).sinking(touch.pressed, to = 0.9f)
                .then(if (open) Modifier.raised(colors, shape, fill = colors.lifted) else Modifier)
        ) {
            AppIcon(
                adblock.symbol,
                Modifier.align(Alignment.Center).offset(x = if (badge != null) (-3).dp else 0.dp).size(18.dp),
                tint = iconTint,
                solid = open
            )
            if (badge != null) {
                // A ring in the color of the ground sets the badge off from the shield.
                val ground = if (open) colors.lifted else colors.surface
                AdblockBadge(
                    badge,
                    open,
                    Modifier.align(Alignment.BottomEnd).offset(x = 0.5.dp, y = 0.5.dp)
                        .background(ground, RoundedCornerShape(5.dp)).padding(1.5.dp)
                )
            }
        }
    }
}

@Composable
private fun AdblockMenu(adblock: Adblock, onChange: (Boolean, Boolean) -> Unit) {
    val colors = KodosiTheme.colors
    Column(
        Modifier.width(264.dp).padding(horizontal = 14.dp, vertical = 10.dp),
        verticalArrangement = Arrangement.spacedBy(12.dp)
    ) {
        AdblockTitle(adblock)
        AdblockSwitch(adblock, onChange)
        if (adblock.host != null) {
            Box(Modifier.fillMaxWidth().height(0.5.dp).background(colors.hairline.copy(alpha = 0.6f)))
            SpacedRow(8.dp, Modifier.fillMaxWidth()) {
                if (adblock.on) {
                    Text(
                        stringResource(R.string.adblock_turn_off),
                        Modifier.clickable(role = Role.Button) { onChange(false, false) }.padding(vertical = 4.dp),
                        style = KodosiType.caption.copy(fontWeight = FontWeight.Medium),
                        color = colors.inkMuted
                    )
                }
                Spacer(Modifier.weight(1f))
                Text(stringResource(R.string.adblock_reloads), style = KodosiType.caption, color = colors.inkFaint)
            }
        }
    }
}

@Composable
private fun AdblockTitle(adblock: Adblock) {
    val colors = KodosiTheme.colors
    val (fill, ink) = when {
        !adblock.on -> colors.well to colors.inkFaint
        adblock.paused -> (if (colors.paper) colors.well else colors.caution.copy(alpha = 0.18f)) to colors.caution
        else -> colors.readySoft to colors.ready
    }
    SpacedRow(10.dp) {
        Box(
            Modifier.size(32.dp).clip(RoundedCornerShape(Radius.sm)).background(fill),
            contentAlignment = Alignment.Center
        ) {
            AppIcon(adblock.symbol, Modifier.size(16.dp), tint = ink, solid = adblock.on)
        }
        Column(Modifier.weight(1f)) {
            OneLine(
                adblock.host?.takeIf { adblock.on } ?: stringResource(R.string.adblock),
                KodosiType.footnote.copy(fontWeight = FontWeight.SemiBold),
                colors.ink
            )
            Text(
                adblock.status(),
                style = KodosiType.caption,
                color = if (adblock.paused) colors.caution else colors.inkMuted,
                maxLines = 1
            )
        }
    }
}

/** Stops the ad blocker for the site in view, or for all of them when there is none. */
@Composable
private fun AdblockSwitch(adblock: Adblock, onChange: (Boolean, Boolean) -> Unit) {
    val colors = KodosiTheme.colors
    val forSite = adblock.on && adblock.host != null
    val label = stringResource(if (forSite) R.string.adblock_site else R.string.adblock_all)
    SpacedRow(
        8.dp,
        Modifier.fillMaxWidth()
            .raised(colors, RoundedCornerShape(Radius.md), fill = colors.raised)
            .padding(horizontal = 12.dp, vertical = 10.dp)
    ) {
        OneLine(label, KodosiType.footnote.copy(fontWeight = FontWeight.Medium), colors.ink, Modifier.weight(1f))
        KodosiSwitch(
            checked = if (forSite) !adblock.paused else adblock.on,
            onCheckedChange = { onChange(it, forSite) },
            label = label
        )
    }
}

@Composable
private fun AdblockBadge(text: String, open: Boolean, modifier: Modifier) {
    val colors = KodosiTheme.colors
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
