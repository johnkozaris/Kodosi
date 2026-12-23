package com.kodosi.mobile.ui

import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.defaultMinSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.statusBarsPadding
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.dp
import com.kodosi.mobile.R

@Composable
fun PageHeader(
    title: String,
    back: (() -> Unit)? = null,
    titleContent: (@Composable () -> Unit)? = null,
    actions: @Composable () -> Unit = {}
) {
    val colors = KodosiTheme.colors
    if (back == null) {
        Row(
            Modifier.fillMaxWidth().statusBarsPadding().padding(start = 16.dp, end = 12.dp),
            verticalAlignment = Alignment.CenterVertically
        ) {
            OneLine(
                title,
                KodosiType.large,
                colors.ink,
                Modifier.weight(1f).padding(top = 24.dp, bottom = 14.dp).semantics { heading() }
            )
            actions()
        }
        return
    }
    Row(
        Modifier.fillMaxWidth().statusBarsPadding().defaultMinSize(minHeight = 56.dp).padding(horizontal = 12.dp),
        verticalAlignment = Alignment.CenterVertically
    ) {
        ActionIcon(AppSymbol.BACK, R.string.back, back)
        Box(Modifier.weight(1f).padding(start = 12.dp)) {
            if (titleContent != null) {
                titleContent()
            } else {
                OneLine(title, KodosiType.headline, colors.ink, Modifier.semantics { heading() })
            }
        }
        actions()
    }
}
