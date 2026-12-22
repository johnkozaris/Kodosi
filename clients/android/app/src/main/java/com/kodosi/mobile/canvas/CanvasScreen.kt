package com.kodosi.mobile.canvas

import android.graphics.Bitmap
import android.graphics.ImageDecoder
import android.provider.DocumentsContract
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.animation.Crossfade
import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.gestures.detectTransformGestures
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.SideEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableFloatStateOf
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.asImageBitmap
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import com.kodosi.mobile.AppModel
import com.kodosi.mobile.R
import com.kodosi.mobile.SentFiles
import com.kodosi.mobile.runtime.NativeRuntime
import com.kodosi.mobile.runtime.RuntimeFailure
import com.kodosi.mobile.runtime.fields
import com.kodosi.mobile.scale
import com.kodosi.mobile.sessions.SessionFace
import com.kodosi.mobile.ui.ActionIcon
import com.kodosi.mobile.ui.AppSymbol
import com.kodosi.mobile.ui.DockItem
import com.kodosi.mobile.ui.EmptyState
import com.kodosi.mobile.ui.ErrorNote
import com.kodosi.mobile.ui.KodosiButton
import com.kodosi.mobile.ui.KodosiMenu
import com.kodosi.mobile.ui.KodosiMenuItem
import com.kodosi.mobile.ui.KodosiTextButton
import com.kodosi.mobile.ui.KodosiTheme
import com.kodosi.mobile.ui.KodosiType
import com.kodosi.mobile.ui.LinkOpener
import com.kodosi.mobile.ui.LocalLinkOpener
import com.kodosi.mobile.ui.PageHeader
import com.kodosi.mobile.ui.ProgressCaption
import com.kodosi.mobile.ui.SectionDock
import com.kodosi.mobile.ui.Unfolding
import com.kodosi.mobile.ui.fade
import java.nio.ByteBuffer
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext

@Composable
fun CanvasScreen(model: AppModel, sessionId: String, back: () -> Unit, ask: () -> Unit, initialKey: String? = null) {
    val catalog by model.sessions.state.collectAsStateWithLifecycle()
    val dosi by model.dosi.state.collectAsStateWithLifecycle()
    val preferences by model.preferences.state.collectAsStateWithLifecycle()
    val views by model.canvas.drawn.collectAsStateWithLifecycle()
    val session =
        catalog.sessions.firstOrNull { it.id == sessionId } ?: dosi.canvases.firstOrNull { it.id == sessionId }
    val canvas = session?.canvas
    val context = LocalContext.current
    val scope = rememberCoroutineScope()
    val drawn = views[sessionId] ?: CanvasDrawn()
    val part = if (drawn.emptyFiles) "files" else drawn.current?.let(::canvasPart)
    val shownFile = canvas?.items?.firstOrNull { it.key == drawn.current }
    val shelf = shownFile != null && drawn.shelf
    val item = shownFile?.takeIf { !shelf }
    var opening by rememberSaveable(sessionId) { mutableStateOf(true) }
    var menu by remember { mutableStateOf(false) }
    var actionItem by remember(sessionId, session?.incarnationId) { mutableStateOf<CanvasItem?>(null) }
    val menuItem = actionItem ?: item
    val links = LocalLinkOpener.current

    val choose: (CanvasItem) -> Unit = { model.canvas.pick(sessionId, it.key) }
    val actions: (CanvasItem) -> Unit = {
        actionItem = it
        menu = true
    }
    var working by remember { mutableStateOf(false) }
    var saving by rememberSaveable(sessionId) { mutableStateOf<String?>(null) }
    var selection by remember(item?.key) { mutableStateOf<suspend () -> String?>({ null }) }

    fun askAbout(key: String?, words: suspend () -> String?) {
        val current = session ?: return
        scope.launch {
            model.runAction {
                val address = canvas?.browser?.tabs?.firstOrNull { it.active }?.url.orEmpty()
                val question = NativeRuntime.canvasQuestion(
                    (key ?: "browser").encodeToByteArray(),
                    address.encodeToByteArray(),
                    words().orEmpty().encodeToByteArray()
                )?.decodeToString() ?: throw RuntimeFailure(model.words.didNotWork)
                if (current.dosi) {
                    model.dosi.ask(question)
                } else if (current.shownFace == SessionFace.CHAT && current.face != null) {
                    model.chats.chat(current.id).write(question)
                } else {
                    model.sessions.act("session.input", current, fields("text" to question))
                }
                ask()
            }
        }
    }
    val export = rememberLauncherForActivityResult(ActivityResultContracts.CreateDocument("*/*")) { uri ->
        val target = canvas?.items?.firstOrNull { it.key == saving }
        saving = null
        if (uri != null) {
            scope.launch {
                model.runAction {
                    try {
                        val file = target ?: throw RuntimeFailure(model.words.didNotWork)
                        val data = model.canvas.source(sessionId, file)
                        withContext(Dispatchers.IO) {
                            context.contentResolver.openOutputStream(uri, "wt")?.use { it.write(data) }
                                ?: throw RuntimeFailure(model.words.didNotWork)
                        }
                    } catch (error: Exception) {
                        // The system makes the file before its contents are here.
                        runCatching { DocumentsContract.deleteDocument(context.contentResolver, uri) }
                            .onFailure(error::addSuppressed)
                        throw error
                    }
                }
            }
        }
    }
    val add = rememberLauncherForActivityResult(ActivityResultContracts.OpenMultipleDocuments()) { uris ->
        scope.launch {
            working = true
            try {
                model.runAction {
                    for (uri in uris) {
                        SentFiles.withCopy(context, uri) { model.canvas.attach(sessionId, it.absolutePath) }?.let {
                            model.canvas.reveal(sessionId, it)
                        }
                    }
                }
            } finally {
                working = false
            }
        }
    }
    val addFile = { add.launch(arrayOf("*/*")) }.takeIf { session?.canControl == true && !working }
    val show: (String) -> Unit = { kind ->
        if (kind != "files") model.video.choose(sessionId, kind)
        if (kind == "files" || canvas?.has(kind) == true) {
            model.canvas.show(sessionId, kind)
        } else {
            scope.launch { model.runAction { model.canvas.start(sessionId, kind) } }
        }
    }
    LaunchedEffect(sessionId, initialKey) {
        if (!opening) return@LaunchedEffect
        if (part != null && part != "files") model.video.choose(sessionId, part)
        opening = false
        if (initialKey == "browser" && canvas?.browser == null && session?.canControl == true) show("browser")
    }
    SideEffect(part) {
        if (part == "files") model.video.forget(sessionId)
    }
    DisposableEffect(sessionId) {
        model.canvas.watch(sessionId)
        onDispose {
            model.canvas.shut(sessionId)
            model.video.forget(sessionId)
        }
    }
    LaunchedEffect(drawn.current) { drawn.current?.let { model.canvas.saw(sessionId, it) } }
    val parts = listOf("files", "browser", "screen").mapNotNull { kind ->
        val held = canvas?.has(kind) == true
        val offered = when (kind) {
            "files" -> session != null
            "screen" -> session?.showsScreen == true
            else -> session?.canControl == true
        }
        if (!held && !offered) return@mapNotNull null
        val news = kind != part && drawn.fresh.any { canvasPart(it) == kind }
        kind to when (kind) {
            "files" -> DockItem(
                stringResource(R.string.files),
                AppSymbol.STACK,
                canvas?.items.orEmpty().size,
                faint = !held && !drawn.emptyFiles,
                news = news
            )

            "browser" -> DockItem(stringResource(R.string.browser), AppSymbol.BROWSER, faint = !held, news = news)

            else -> DockItem(stringResource(R.string.screen), AppSymbol.DISPLAY, faint = !held, news = news)
        }
    }
    val asks = session?.asks == true && (menuItem != null || (part == "browser" && canvas?.browser != null))
    Column(Modifier.fillMaxSize().background(KodosiTheme.colors.sheet)) {
        PageHeader(stringResource(R.string.canvas), back, titleContent = {
            if (parts.isEmpty()) {
                Text(stringResource(R.string.canvas), style = KodosiType.headline)
            } else {
                SectionDock(parts.map { it.second }, parts.indexOfFirst { it.first == part }) { show(parts[it].first) }
            }
        }, actions = {
            if (menuItem != null || asks) {
                Box {
                    ActionIcon(AppSymbol.MORE, R.string.more, {
                        actionItem = null
                        menu = true
                    }, open = menu)
                    KodosiMenu(menu, onDismissRequest = {
                        menu = false
                        actionItem = null
                    }) {
                        if (menuItem != null && !menuItem.missing) {
                            KodosiMenuItem(text = { Text(stringResource(R.string.save_copy)) }, onClick = {
                                menu = false
                                saving = menuItem.key
                                export.launch(menuItem.name)
                            })
                        }
                        if (asks) {
                            KodosiMenuItem(text = { Text(stringResource(R.string.ask_about_this)) }, onClick = {
                                menu = false
                                val words = if (menuItem == item) selection else ({ null })
                                askAbout(menuItem?.key, words)
                            })
                        }
                        if (menuItem != null) {
                            KodosiMenuItem(text = { Text(stringResource(R.string.remove_from_canvas)) }, onClick = {
                                menu = false
                                scope.launch { model.runAction { model.canvas.remove(sessionId, menuItem.key) } }
                            })
                            if ((canvas?.items?.size ?: 0) > 1) {
                                KodosiMenuItem(text = {
                                    Text(stringResource(R.string.remove_all_from_canvas))
                                }, onClick = {
                                    menu = false
                                    scope.launch { model.runAction { model.canvas.removeAll(sessionId) } }
                                })
                            }
                            if (!menuItem.missing) {
                                KodosiMenuItem(text = { Text(stringResource(R.string.move_to_trash)) }, onClick = {
                                    menu = false
                                    scope.launch { model.runAction { model.canvas.trash(sessionId, menuItem.key) } }
                                })
                            }
                        }
                    }
                }
            }
        })
        if (shownFile != null) {
            CanvasFilesBar(
                canvas.tabs,
                shownFile.key,
                shelf,
                { model.canvas.shelf(sessionId, !shelf) },
                choose,
                remove = { file -> scope.launch { model.runAction { model.canvas.remove(sessionId, file.key) } } },
                actions = actions,
                add = addFile
            )
        }
        Unfolding(working) { ProgressCaption(stringResource(R.string.uploading)) }
        Unfolding(drawn.opening) { ProgressCaption(stringResource(R.string.loading)) }
        val canvasLinks = remember(links, session?.hostName) {
            LinkOpener { address, computer ->
                links.open(address, computer ?: session?.hostName)
            }
        }
        Box(Modifier.weight(1f).fillMaxWidth()) {
            CompositionLocalProvider(LocalLinkOpener provides canvasLinks) {
                when {
                    shelf -> CanvasShelf(
                        canvas.items,
                        model.canvas,
                        sessionId,
                        choose,
                        actions
                    )

                    item?.missing == true -> EmptyState(
                        item.name,
                        stringResource(R.string.file_unavailable),
                        AppSymbol.FILE
                    )

                    item != null && item.view != null && item.view !in preferences.disabledViewers ->
                        key(sessionId, item.key) {
                            DocumentView(model, sessionId, item, Modifier.fillMaxSize(), selection = {
                                selection =
                                    it
                            })
                        }

                    item != null -> key(sessionId, item.key) {
                        CanvasFile(model, sessionId, item, Modifier.fillMaxSize(), selection = {
                            selection = it
                        })
                    }

                    part == "browser" && canvas?.browser != null -> BrowserScreen(
                        model,
                        sessionId,
                        canvas.browser,
                        session.hostName ?: stringResource(R.string.remote_computer),
                        session.hostOffline,
                        ask = if (session.asks) {
                            { words -> askAbout(null) { words } }
                        } else {
                            null
                        }
                    )

                    part == "screen" && canvas?.screen != null -> ScreenView(
                        model,
                        sessionId,
                        session.hostName ?: stringResource(R.string.remote_computer),
                        canvas.screen.shared,
                        session.hostOffline
                    )

                    drawn.opening -> Unit

                    else -> Box(Modifier.fillMaxSize(), contentAlignment = Alignment.Center) {
                        EmptyState(
                            stringResource(if (drawn.emptyFiles) R.string.files_empty else R.string.canvas_empty),
                            symbol = if (drawn.emptyFiles) AppSymbol.STACK else AppSymbol.CANVAS
                        ) {
                            if (addFile != null) KodosiButton(stringResource(R.string.add_file), addFile)
                        }
                    }
                }
            }
        }
    }
}

@Composable
private fun CanvasFile(
    model: AppModel,
    session: String,
    item: CanvasItem,
    modifier: Modifier,
    selection: (suspend () -> String?) -> Unit
) {
    var content by remember { mutableStateOf<ByteArray?>(null) }
    var failure by remember { mutableStateOf<String?>(null) }
    var retry by remember { mutableIntStateOf(0) }
    LaunchedEffect(item.revision, retry) {
        try {
            content = model.canvas.content(session, item)
            failure = null
        } catch (cancelled: CancellationException) {
            throw cancelled
        } catch (error: Exception) {
            content = null
            failure = error.localizedMessage ?: model.words.didNotWork
        }
    }
    val bytes = content
    when {
        bytes != null && item.kind == "page" -> PreviewPage(bytes, modifier, selection)

        bytes != null && item.kind == "picture" -> Picture(bytes, item.name, modifier)

        bytes != null -> NativeFile(bytes, item.name, item.kind, modifier)

        failure != null -> Column(Modifier.padding(24.dp)) {
            ErrorNote(failure.orEmpty())
            KodosiTextButton(onClick = {
                failure = null
                retry++
            }) { Text(stringResource(R.string.try_again)) }
        }

        else -> Box(modifier, contentAlignment = Alignment.Center) { ProgressCaption(stringResource(R.string.loading)) }
    }
}

@Composable
private fun Picture(bytes: ByteArray, name: String, modifier: Modifier) {
    var decoded by remember { mutableStateOf<Result<Bitmap>?>(null) }
    var zoom by rememberSaveable { mutableFloatStateOf(1f) }
    var pan by remember { mutableStateOf(Offset.Zero) }
    LaunchedEffect(bytes) {
        decoded = withContext(Dispatchers.Default) {
            runCatching {
                ImageDecoder.decodeBitmap(ImageDecoder.createSource(ByteBuffer.wrap(bytes))) { decoder, info, _ ->
                    decoder.scale(info.size, 4096f / maxOf(info.size.width, info.size.height))
                }
            }
        }
    }
    Crossfade(decoded, modifier, fade(), label = "picture") { result ->
        val picture = result?.getOrNull()
        if (picture != null) {
            val imageBitmap = remember(picture) { picture.asImageBitmap() }
            Box(
                Modifier.fillMaxSize().pointerInput(Unit) {
                    detectTransformGestures { _, move, scale, _ ->
                        zoom =
                            (zoom * scale).coerceIn(1f, 6f)
                        pan = if (zoom == 1f) Offset.Zero else pan + move
                    }
                }
            ) {
                Image(
                    imageBitmap,
                    name,
                    Modifier.fillMaxSize().graphicsLayer {
                        scaleX = zoom
                        scaleY = zoom
                        translationX = pan.x
                        translationY = pan.y
                    }
                )
            }
        } else if (result != null) {
            EmptyState(name, stringResource(R.string.file_unavailable), AppSymbol.FILE)
        }
    }
}
