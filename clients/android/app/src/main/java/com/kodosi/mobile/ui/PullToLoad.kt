package com.kodosi.mobile.ui

import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.pulltorefresh.PullToRefreshBox
import androidx.compose.material3.pulltorefresh.PullToRefreshDefaults
import androidx.compose.material3.pulltorefresh.rememberPullToRefreshState
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier

/** A list that loads again when a person pulls it down. The sign stays until the answer is there. */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun PullToLoad(load: suspend () -> Unit, modifier: Modifier = Modifier, list: @Composable () -> Unit) {
    val work = rememberWork()
    val state = rememberPullToRefreshState()
    PullToRefreshBox(
        work.busy,
        { work.start(load) },
        modifier,
        state,
        indicator = {
            PullToRefreshDefaults.IndicatorBox(
                state,
                work.busy,
                Modifier.align(Alignment.TopCenter),
                containerColor = KodosiTheme.colors.lifted
            ) { KodosiSpinner() }
        }
    ) { list() }
}
