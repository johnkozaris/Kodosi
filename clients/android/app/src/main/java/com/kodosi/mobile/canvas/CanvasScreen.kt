package com.kodosi.mobile.canvas

import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.statusBarsPadding
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.SideEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalWindowInfo
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import com.kodosi.mobile.AppModel
import com.kodosi.mobile.R
import com.kodosi.mobile.canvas.browser.BrowserScreen
import com.kodosi.mobile.canvas.files.CanvasItemView
import com.kodosi.mobile.canvas.files.CanvasShelf
import com.kodosi.mobile.canvas.files.FileView
import com.kodosi.mobile.canvas.files.rememberFileActions
import com.kodosi.mobile.canvas.marks.Marked
import com.kodosi.mobile.canvas.marks.MarkedThing
import com.kodosi.mobile.canvas.marks.MarksKey
import com.kodosi.mobile.canvas.marks.PictureCamera
import com.kodosi.mobile.canvas.screen.ScreenView
import com.kodosi.mobile.runtime.NativeRuntime
import com.kodosi.mobile.runtime.RuntimeFailure
import com.kodosi.mobile.runtime.fields
import com.kodosi.mobile.sessions.RuntimeSession
import com.kodosi.mobile.ui.AppSymbol
import com.kodosi.mobile.ui.DockItem
import com.kodosi.mobile.ui.EmptyState
import com.kodosi.mobile.ui.KodosiButton
import com.kodosi.mobile.ui.KodosiTheme
import com.kodosi.mobile.ui.KodosiType
import com.kodosi.mobile.ui.LocalLinkOpener
import com.kodosi.mobile.ui.PageHeader
import com.kodosi.mobile.ui.ProgressCaption
import com.kodosi.mobile.ui.SectionDock
import com.kodosi.mobile.ui.Unfolding
import com.kodosi.mobile.ui.agentLabel
import com.kodosi.mobile.ui.compactIme
import com.kodosi.mobile.ui.rememberHideKeyboard

@Composable
fun CanvasScreen(model: AppModel, sessionId: String, back: () -> Unit, ask: () -> Unit, initialKey: String?) {
    val catalog by model.sessions.state.collectAsStateWithLifecycle()
    val dosi by model.dosi.state.collectAsStateWithLifecycle()
    val views by model.canvas.drawn.collectAsStateWithLifecycle()
    val session =
        catalog.sessions.firstOrNull { it.id == sessionId } ?: dosi.canvases.firstOrNull { it.id == sessionId }
    val canvas = session?.canvas
    val drawn = views[sessionId] ?: CanvasDrawn()
    val part = if (drawn.emptyFiles) CanvasPart.FILES else drawn.current?.let(CanvasPart::of)
    val shownFile = canvas?.items?.firstOrNull { it.key == drawn.current }
    val shelf = shownFile != null && drawn.shelf
    val marks = model.marks
    val open = marks.page != null
    // A file that people draw on waits with its next version.
    val held = marks.page?.thing?.item?.takeIf { it.key == shownFile?.key }
    val item = (held ?: shownFile).takeIf { !shelf }
    var opening by rememberSaveable(sessionId) { mutableStateOf(true) }
    var menu by remember(sessionId, session?.incarnationId) { mutableStateOf<CanvasMenu?>(null) }
    val menuItem = menu?.item ?: item

    val choose: (CanvasItem) -> Unit = { model.canvas.pick(sessionId, it.key) }
    val actions: (CanvasItem) -> Unit = { menu = CanvasMenu(it) }
    val files = rememberFileActions(model, sessionId, canvas, session?.canControl == true)
    var view by remember(item?.key) { mutableStateOf(FileView()) }
    // Only the file in front has a view.
    val menuView = if (menuItem == item) view else FileView()
    val preferences by model.preferences.state.collectAsStateWithLifecycle()
    val hideKeyboard = rememberHideKeyboard()

    fun askAbout(key: String?, words: suspend () -> String?) {
        val current = session ?: return
        model.act {
            model.askAbout(current, key, words)
            ask()
        }
    }
    val show: (CanvasPart) -> Unit = { wanted ->
        if (wanted != CanvasPart.FILES) model.video.choose(sessionId, wanted.key)
        if (wanted == CanvasPart.FILES || canvas?.has(wanted) == true) {
            model.canvas.show(sessionId, wanted)
        } else {
            model.act { model.canvas.start(sessionId, wanted) }
        }
    }
    LaunchedEffect(sessionId, initialKey) {
        if (!opening) return@LaunchedEffect
        if (part != null && part != CanvasPart.FILES) model.video.choose(sessionId, part.key)
        opening = false
        val opensBrowser = initialKey == CanvasPart.BROWSER.key && canvas?.browser == null
        if (opensBrowser && session?.canControl == true) show(CanvasPart.BROWSER)
    }
    CanvasWatched(model, sessionId, part, drawn.current)
    val parts = canvasParts(session, drawn, part)
    val browser = canvas?.browser?.takeIf { part == CanvasPart.BROWSER }
    val asks = session?.canAsk == true && (menuItem != null || browser != null)
    val takesMarks = session?.canAsk == true &&
        (item?.takesMarks(preferences.disabledViewers) ?: (browser?.takesMarks == true))
    val thing = if (takesMarks) markedThing(model, session, item, view, ask) else null
    val waiting = canvas?.marks?.firstOrNull { it.key == drawn.current }
    // Marks that are open can always be put away, also without a connection.
    val mark = {
        hideKeyboard()
        marks.press(thing)
    }.takeIf { takesMarks || open }
    val marked: @Composable (@Composable () -> Unit) -> Unit = {
        Marked(marks, front = sessionId to drawn.current, thing, waiting, it)
    }
    // On a small phone the parts of the canvas need the header, and More has the marks too. Marks that wait still show there.
    val showsMarks = open || waiting != null || LocalWindowInfo.current.containerDpSize.width >= 390.dp
    // On its side the keyboard leaves room only for what the person writes.
    val low = compactIme()
    Box(Modifier.fillMaxSize()) {
        Column(Modifier.fillMaxSize().background(KodosiTheme.colors.sheet).statusBarsPadding()) {
            if (!low) {
                PageHeader(stringResource(R.string.canvas), back, titleContent = {
                    if (parts.isEmpty()) {
                        Text(stringResource(R.string.canvas), style = KodosiType.headline)
                    } else {
                        SectionDock(parts.map { it.second }, parts.indexOfFirst { it.first == part }) {
                            show(parts[it].first)
                        }
                    }
                }, actions = {
                    if (mark != null && showsMarks) MarksKey(open, waits = !open && waiting != null, mark)
                    if (menuItem != null || asks) {
                        CanvasMenuKey(
                            model,
                            sessionId,
                            open = menu != null,
                            item = menuItem,
                            several = (canvas?.items?.size ?: 0) > 1,
                            show = { menu = CanvasMenu(null) },
                            close = { menu = null },
                            save = files.save,
                            ask = { askAbout(menuItem?.key, menuView.words) }.takeIf { asks },
                            mark = mark.takeIf { menuItem == item }
                        )
                    }
                })
            }
            if (shownFile != null && !low) {
                CanvasFilesBar(
                    canvas.tabs,
                    shownFile.key,
                    shelf,
                    { model.canvas.shelf(sessionId, !shelf) },
                    choose,
                    remove = { file -> model.act { model.canvas.remove(sessionId, file.key) } },
                    actions = actions,
                    add = files.add
                )
            }
            Unfolding(files.working) { ProgressCaption(stringResource(R.string.uploading)) }
            Unfolding(drawn.opening) { ProgressCaption(stringResource(R.string.loading)) }
            CompositionLocalProvider(LocalLinkOpener provides rememberSessionLinks(model, session)) {
                Box(Modifier.weight(1f).fillMaxWidth()) {
                    when {
                        shelf -> CanvasShelf(canvas.items, model.canvas, sessionId, choose, actions)

                        item != null -> marked { CanvasItemView(model, sessionId, item) { view = it } }

                        browser != null -> BrowserScreen(
                            model,
                            sessionId,
                            browser,
                            session.hostLabel,
                            session.hostOffline,
                            profile = session.hostDeviceId?.takeUnless { browser.ownSignIns } ?: sessionId,
                            ask = if (session.canAsk) ({ words -> askAbout(null) { words } }) else null,
                            marked = marked
                        )

                        part == CanvasPart.SCREEN && canvas?.screen != null ->
                            ScreenView(model, sessionId, session.hostLabel, canvas.screen.shared, session.hostOffline)

                        !drawn.opening -> EmptyCanvas(files.add, ofFiles = drawn.emptyFiles)
                    }
                }
            }
        }
    }
}

/** What is in front, for those who draw on it, once it can make pictures of itself. */
@Composable
private fun markedThing(
    model: AppModel,
    session: RuntimeSession,
    item: CanvasItem?,
    view: FileView,
    ask: () -> Unit
): MarkedThing? {
    val files = model.canvas.files
    val camera = when {
        item == null -> PictureCamera { files.browser(session.id) }
        item.kind == CanvasItem.Kind.PICTURE && !item.isPage -> PictureCamera { files.content(session.id, item) }
        else -> view.camera ?: return null
    }
    val title = item?.name ?: session.canvas?.browser?.title ?: stringResource(R.string.browser)
    val agent = if (session.dosi) stringResource(R.string.dosi) else agentLabel(session.agent)
    // The words stand in the terminal then, and the person sends them there.
    return MarkedThing(session, item, title, agent, camera) { if (!session.dosi && !session.chats) ask() }
}

/** The canvas counts as looked at while it shows, and so does what is on it. */
@Composable
private fun CanvasWatched(model: AppModel, session: String, part: CanvasPart?, current: String?) {
    SideEffect(part) {
        if (part == CanvasPart.FILES) model.video.forget(session)
    }
    DisposableEffect(session) {
        model.canvas.watch(session)
        onDispose {
            model.canvas.shut(session)
            model.video.forget(session)
        }
    }
    LaunchedEffect(current) { current?.let { model.canvas.saw(session, it) } }
}

@Composable
private fun EmptyCanvas(add: (() -> Unit)?, ofFiles: Boolean) {
    Box(Modifier.fillMaxSize(), contentAlignment = Alignment.Center) {
        EmptyState(
            stringResource(if (ofFiles) R.string.files_empty else R.string.canvas_empty),
            symbol = if (ofFiles) AppSymbol.STACK else AppSymbol.CANVAS
        ) {
            add?.let { KodosiButton(stringResource(R.string.add_file), it) }
        }
    }
}

/** Puts a question about something on the canvas where a person writes to the session: Dosi, its chat or its terminal. */
private suspend fun AppModel.askAbout(session: RuntimeSession, key: String?, selected: suspend () -> String?) {
    val address = session.canvas?.browser?.tabs?.firstOrNull { it.active }?.url.orEmpty()
    val question = NativeRuntime.canvasQuestion(
        session.workingDir.orEmpty().encodeToByteArray(),
        (key ?: CanvasPart.BROWSER.key).encodeToByteArray(),
        address.encodeToByteArray(),
        selected().orEmpty().encodeToByteArray()
    )?.decodeToString() ?: throw RuntimeFailure(words.didNotWork)
    if (session.dosi) {
        dosi.ask(question)
    } else if (session.chats) {
        chats.chat(session.id).begin(question)
    } else {
        sessions.act("session.input", session, fields("text" to question))
    }
}

/** What the dock of a canvas offers: its files, the browser and the screen, each with its sign for something new. */
@Composable
private fun canvasParts(
    session: RuntimeSession?,
    drawn: CanvasDrawn,
    shown: CanvasPart?
): List<Pair<CanvasPart, DockItem>> {
    val canvas = session?.canvas
    return CanvasPart.entries.mapNotNull { part ->
        val held = canvas?.has(part) == true
        val offered = when (part) {
            CanvasPart.FILES -> session != null
            CanvasPart.BROWSER -> session?.canControl == true
            CanvasPart.SCREEN -> session?.showsScreen == true
        }
        if (!held && !offered) return@mapNotNull null
        val news = part != shown && drawn.fresh.any { CanvasPart.of(it) == part }
        part to when (part) {
            CanvasPart.FILES -> DockItem(
                stringResource(R.string.files),
                AppSymbol.STACK,
                canvas?.items.orEmpty().size,
                faint = !held && !drawn.emptyFiles,
                news = news
            )

            CanvasPart.BROWSER ->
                DockItem(stringResource(R.string.browser), AppSymbol.BROWSER, faint = !held, news = news)

            CanvasPart.SCREEN ->
                DockItem(stringResource(R.string.screen), AppSymbol.DISPLAY, faint = !held, news = news)
        }
    }
}
