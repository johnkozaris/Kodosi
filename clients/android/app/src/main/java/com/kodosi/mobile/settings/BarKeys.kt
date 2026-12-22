package com.kodosi.mobile.settings

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.RowScope
import androidx.compose.foundation.layout.defaultMinSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.stateDescription
import androidx.compose.ui.unit.dp
import com.kodosi.mobile.BarLayout
import com.kodosi.mobile.Place
import com.kodosi.mobile.R
import com.kodosi.mobile.ui.AppIcon
import com.kodosi.mobile.ui.AppSymbol
import com.kodosi.mobile.ui.ButtonKind
import com.kodosi.mobile.ui.KodosiButton
import com.kodosi.mobile.ui.KodosiMenu
import com.kodosi.mobile.ui.KodosiTheme
import com.kodosi.mobile.ui.MenuScope

@Composable
internal fun BarKeys(layout: BarLayout, change: (BarLayout) -> Unit) {
    val colors = KodosiTheme.colors
    val sessions = stringResource(Place.SESSIONS.title)
    val none = stringResource(R.string.bar_no_place)
    Row(
        Modifier.fillMaxWidth().padding(horizontal = 12.dp, vertical = 10.dp),
        horizontalArrangement = Arrangement.spacedBy(8.dp),
        verticalAlignment = Alignment.CenterVertically
    ) {
        Box(
            Modifier.weight(1f).defaultMinSize(minHeight = 48.dp).semantics { contentDescription = sessions },
            contentAlignment = Alignment.Center
        ) {
            AppIcon(Place.SESSIONS.key, Modifier.size(20.dp), tint = colors.inkFaint)
        }
        layout.slots.forEachIndexed { slot, place ->
            BarKey(
                stringResource(R.string.bar_key, slot + 2),
                place?.key ?: AppSymbol.EMPTY,
                place?.let { stringResource(it.title) } ?: none,
                place != null
            ) {
                Item(none, leading = { ChoiceIcon(AppSymbol.EMPTY) }, chosen = place == null) {
                    change(layout.put(null, slot))
                }
                BarLayout.choices.forEach { choice ->
                    Item(
                        stringResource(choice.title),
                        leading = { ChoiceIcon(choice.symbol) },
                        chosen = choice == place
                    ) { change(layout.put(choice, slot)) }
                }
            }
        }
        BarKey(
            stringResource(R.string.bar_last_key),
            layout.last.key,
            stringResource(layout.last.title),
            true
        ) {
            listOf(Place.MORE, Place.SETTINGS).forEach { last ->
                Item(
                    stringResource(last.title),
                    leading = { ChoiceIcon(last.symbol) },
                    chosen = last == layout.last
                ) { change(layout.copy(endsWithSettings = last == Place.SETTINGS)) }
            }
        }
    }
}

@Composable
private fun RowScope.BarKey(
    name: String,
    symbol: AppSymbol,
    value: String,
    filled: Boolean,
    choices: @Composable MenuScope.() -> Unit
) {
    var expanded by remember { mutableStateOf(false) }
    Box(Modifier.weight(1f)) {
        KodosiButton(
            { expanded = true },
            Modifier.fillMaxWidth().semantics {
                contentDescription = name
                stateDescription = value
            },
            kind = if (filled) ButtonKind.SECONDARY else ButtonKind.GHOST
        ) {
            AppIcon(
                symbol,
                Modifier.size(20.dp),
                tint = if (filled) KodosiTheme.colors.ink else KodosiTheme.colors.inkFaint
            )
        }
        KodosiMenu(expanded, { expanded = false }, content = choices)
    }
}

@Composable
private fun ChoiceIcon(symbol: AppSymbol) = AppIcon(symbol, Modifier.size(18.dp))
