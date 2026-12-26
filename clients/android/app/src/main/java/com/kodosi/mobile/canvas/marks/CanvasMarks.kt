package com.kodosi.mobile.canvas.marks

import android.content.Context
import androidx.activity.compose.BackHandler
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.exclude
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.ime
import androidx.compose.foundation.layout.isImeVisible
import androidx.compose.foundation.layout.navigationBars
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.systemGestureExclusion
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.Stable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.layout.layout
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.semantics.selected
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.stateDescription
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.LifecycleStartEffect
import com.kodosi.mobile.AppModel
import com.kodosi.mobile.R
import com.kodosi.mobile.canvas.Canvas
import com.kodosi.mobile.notes.InkPageView
import com.kodosi.mobile.runtime.quietly
import com.kodosi.mobile.ui.ActionIcon
import com.kodosi.mobile.ui.AppSymbol
import com.kodosi.mobile.ui.KodosiTheme
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.launch

/** The marks that people draw on what a canvas shows. One thing is in front, and its marks are open here or not. */
@Stable
internal class CanvasMarks(
    private val context: Context,
    private val model: AppModel,
    private val scope: CoroutineScope
) {
    /** The page over the thing in front, while its marks are open. */
    var page by mutableStateOf<MarksPage?>(null)
        private set

    /** With those out of sight that have a stroke which nobody heard yet. */
    private val pages = mutableListOf<MarksPage>()

    /** The person opens the marks on a thing, or puts them away. */
    fun press(thing: MarkedThing?) {
        page?.dismiss() ?: thing?.let { open(it, asked = true) }
    }

    /** Opens them where somebody draws, if the engine says so. */
    fun look(thing: MarkedThing, typing: Boolean) {
        if (page == null && model.canvas.look(thing.session.id, typing)) open(thing, asked = false)
    }

    private fun open(thing: MarkedThing, asked: Boolean) {
        val waits = pages.firstOrNull { it.thing.session.id == thing.session.id && it.thing.key == thing.key }
        val opened = waits ?: MarksPage(context, scope, model, thing, asked, ::ended).also(pages::add)
        opened.over(thing)
        page = opened
    }

    /** The thing went out of sight, and its marks with it. The person did not put them away. */
    fun leave() {
        val left = page ?: return
        page = null
        left.dismiss()
    }

    private fun ended(page: MarksPage, end: MarksEnd) {
        if (this.page != page) {
            if (!end.waits) close(page)
            return
        }
        model.canvas.putAwayMarks(page.thing.session.id, page.thing.key, end.drawn)
        scope.launch {
            // It lies over the thing until that is as it was.
            quietly { page.thing.camera.rest(end.line) }
            if (this@CanvasMarks.page == page) this@CanvasMarks.page = null
            if (!end.waits) close(page)
        }
    }

    private fun close(page: MarksPage) {
        pages -= page
        page.close()
    }

    fun reset() {
        page = null
        pages.toList().forEach(::close)
    }
}

/**
 * Lays the marks over the thing in front while they are open, and opens them where somebody draws. [drawn] is what the
 * canvas knows of them. There is no [thing] while the person cannot draw.
 */
@Composable
internal fun Marked(
    marks: CanvasMarks,
    front: Any,
    thing: MarkedThing?,
    drawn: Canvas.Marks?,
    content: @Composable () -> Unit
) {
    val page = marks.page
    val typing = WindowInsets.isImeVisible
    val current by rememberUpdatedState(thing)
    LaunchedEffect(thing != null, drawn, typing, page == null) { current?.let { marks.look(it, typing) } }
    DisposableEffect(front) { onDispose(marks::leave) }
    // The words of the marks bring up the keyboard, which goes after them. Nothing under them gets smaller for it.
    val keyboard = WindowInsets.ime.exclude(WindowInsets.navigationBars).getBottom(LocalDensity.current)
    val still = remember { BooleanArray(1) }
    still[0] = page != null || (still[0] && keyboard > 0)
    val spared = if (still[0]) keyboard else 0
    Box(Modifier.fillMaxSize()) {
        val whole = Modifier.layout { below, room ->
            val height = room.maxHeight + spared
            val placed = below.measure(room.copy(minHeight = height, maxHeight = height))
            layout(placed.width, room.maxHeight) { placed.place(0, 0) }
        }
        Box(if (page == null) whole else whole.clearAndSetSemantics {}, propagateMinConstraints = true) { content() }
        if (page != null) MarksView(page)
    }
}

/** What it covers stays in sight until there is something to see on it, and hears of no touch. */
@Composable
private fun MarksView(page: MarksPage) {
    val context = LocalContext.current
    val top = with(LocalDensity.current) { page.top.toDp() }
    BackHandler(onBack = page::dismiss)
    DisposableEffect(page) {
        page.bind(context)
        onDispose(page::unbind)
    }
    LifecycleStartEffect(page) {
        page.show()
        onStopOrDispose { page.hide() }
    }
    Box(
        Modifier.fillMaxSize().pointerInput(Unit) {}.padding(top = top).alpha(if (page.covers) 1f else 0f)
            // A stroke from the edge of the screen goes back no page.
            .systemGestureExclusion()
    ) {
        InkPageView(page)
    }
}

/** The switch for the marks on what a canvas shows. It is lit while they are open, and has a dot while they wait. */
@Composable
internal fun MarksKey(open: Boolean, waits: Boolean, press: () -> Unit) {
    val hint = stringResource(R.string.marks_wait)
    Box {
        val spoken = Modifier.semantics {
            selected = open
            if (waits) stateDescription = hint
        }
        ActionIcon(AppSymbol.PENCIL, R.string.markup, press, modifier = spoken, open = open)
        if (waits) {
            val dot = Modifier.align(Alignment.TopEnd).padding(9.dp).size(7.dp)
            Box(dot.background(KodosiTheme.colors.glowOrange, CircleShape))
        }
    }
}
