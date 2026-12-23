package com.kodosi.mobile.ui

import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.Stable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.setValue
import androidx.compose.ui.res.stringResource
import androidx.lifecycle.compose.LifecycleResumeEffect
import com.kodosi.mobile.R
import com.kodosi.mobile.runtime.failureOf
import kotlinx.coroutines.launch

/** Something that a page fetches: when it opens, for every new key, and again when a person asks. */
@Stable
class Loading<T : Any> internal constructor() {
    var value by mutableStateOf<T?>(null)
        private set
    var failure by mutableStateOf<String?>(null)
        private set
    var busy by mutableStateOf(true)
        private set
    internal var round by mutableIntStateOf(0)
        private set

    fun again() {
        round++
    }

    internal suspend fun run(didNotWork: String, load: suspend () -> T) {
        busy = true
        failure = null
        failure = failureOf(didNotWork) { value = load() }
        if (failure != null) value = null
        busy = false
    }
}

@Composable
fun <T : Any> rememberLoading(vararg keys: Any?, load: suspend () -> T): Loading<T> {
    val didNotWork = stringResource(R.string.did_not_work)
    val loading = remember { Loading<T>() }
    LaunchedEffect(*keys, loading.round) { loading.run(didNotWork, load) }
    return loading
}

/** Does [work] while the page is in front, and again when it comes back. */
@Composable
fun WhileResumed(vararg keys: Any?, work: suspend () -> Unit) {
    val scope = rememberCoroutineScope()
    val doing by rememberUpdatedState(work)
    LifecycleResumeEffect(*keys) {
        val running = scope.launch { doing() }
        onPauseOrDispose { running.cancel() }
    }
}
