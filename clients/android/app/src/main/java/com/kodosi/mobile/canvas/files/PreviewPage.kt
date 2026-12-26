package com.kodosi.mobile.canvas.files

import android.content.Intent
import android.graphics.Bitmap
import android.graphics.pdf.PdfRenderer
import android.os.ParcelFileDescriptor
import android.view.ViewGroup
import android.webkit.WebResourceRequest
import android.webkit.WebResourceResponse
import android.webkit.WebView
import android.webkit.WebViewClient
import androidx.compose.foundation.Image
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.padding
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.asImageBitmap
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.unit.dp
import androidx.compose.ui.viewinterop.AndroidView
import androidx.core.content.FileProvider
import androidx.core.graphics.createBitmap
import androidx.lifecycle.compose.LifecycleResumeEffect
import com.kodosi.mobile.R
import com.kodosi.mobile.canvas.CanvasItem
import com.kodosi.mobile.canvas.marks.PageCamera
import com.kodosi.mobile.ui.EmptyState
import com.kodosi.mobile.ui.KodosiTextButton
import com.kodosi.mobile.ui.LocalLinkOpener
import com.kodosi.mobile.ui.denied
import com.kodosi.mobile.ui.launchExternal
import com.kodosi.mobile.ui.rememberLoading
import com.kodosi.mobile.ui.sealedWeb
import com.kodosi.mobile.ui.words
import java.io.ByteArrayInputStream
import java.io.File
import java.io.IOException
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.NonCancellable
import kotlinx.coroutines.awaitCancellation
import kotlinx.coroutines.ensureActive
import kotlinx.coroutines.withContext

@Composable
internal fun PreviewPage(content: ByteArray, modifier: Modifier, shown: (FileView) -> Unit) {
    var failed by remember(content) { mutableStateOf(false) }
    var generation by remember { mutableIntStateOf(0) }
    if (failed) {
        EmptyState(stringResource(R.string.file_unavailable)) {
            KodosiTextButton(stringResource(R.string.try_again)) { failed = false }
        }
    } else {
        key(generation) {
            Page(content, modifier, shown) {
                failed = true
                generation++
            }
        }
    }
}

@Composable
private fun Page(content: ByteArray, modifier: Modifier, shown: (FileView) -> Unit, crashed: () -> Unit) {
    val context = LocalContext.current
    val links = LocalLinkOpener.current
    val lifetime = remember { Job() }
    val web = remember {
        sealedWeb(context).apply {
            // Two fingers make a page larger, as they do with a picture.
            settings.builtInZoomControls = true
            settings.displayZoomControls = false
        }
    }
    fun close() {
        if (lifetime.isActive) {
            lifetime.cancel()
            (web.parent as? ViewGroup)?.removeView(web)
            web.destroy()
        }
    }
    val camera = remember(web) { PageCamera(web, lifetime) }
    DisposableEffect(web) {
        shown(FileView({ web.words("getSelection().toString().slice(0,2000)", lifetime) }, camera))
        onDispose {
            shown(FileView())
            close()
        }
    }
    LifecycleResumeEffect(web) {
        if (lifetime.isActive) web.onResume()
        onPauseOrDispose { if (lifetime.isActive) web.onPause() }
    }
    LaunchedEffect(content, web) {
        lifetime.ensureActive()
        web.webViewClient = object : WebViewClient() {
            override fun shouldInterceptRequest(view: WebView, request: WebResourceRequest): WebResourceResponse {
                if (request.url.toString() != PREVIEW) return denied()
                return WebResourceResponse(
                    "text/html",
                    "UTF-8",
                    200,
                    "OK",
                    mapOf(
                        "Content-Security-Policy" to POLICY,
                        "Cache-Control" to "no-store"
                    ),
                    ByteArrayInputStream(content)
                )
            }

            override fun onPageFinished(view: WebView, url: String) {
                camera.loaded.complete(Unit)
            }

            override fun shouldOverrideUrlLoading(view: WebView, request: WebResourceRequest): Boolean {
                if (request.url.toString() == PREVIEW) return false
                if (request.isForMainFrame && request.hasGesture()) links.open(request.url.toString())
                return true
            }

            override fun onRenderProcessGone(view: WebView, detail: android.webkit.RenderProcessGoneDetail): Boolean {
                if (lifetime.isActive) {
                    close()
                    crashed()
                }
                return true
            }
        }
        if (web.url?.substringBefore('#') == PREVIEW) web.reload() else web.loadUrl(PREVIEW)
    }
    AndroidView(factory = { web }, modifier = modifier)
}

@Composable
internal fun NativeFile(content: ByteArray, name: String, kind: CanvasItem.Kind, modifier: Modifier) {
    val context = LocalContext.current
    var file by remember(content, name) { mutableStateOf<File?>(null) }
    var failed by remember(content, name) { mutableStateOf(false) }
    LaunchedEffect(content, name) {
        var created: File? = null
        try {
            file = withContext(Dispatchers.IO) {
                val ext = name.substringAfterLast('.', "bin").filter { it.isLetterOrDigit() }.take(16).ifEmpty { "bin" }
                val directory = File(context.cacheDir, "canvas").apply { mkdirs() }
                File.createTempFile("canvas-", ".$ext", directory).also {
                    created = it
                    it.writeBytes(content)
                }
            }
            awaitCancellation()
        } catch (_: IOException) {
            failed = true
        } finally {
            withContext(NonCancellable + Dispatchers.IO) { created?.delete() }
        }
    }
    if (failed) {
        EmptyState(stringResource(R.string.file_unavailable))
        return
    }
    val current = file ?: return
    if (kind == CanvasItem.Kind.PDF) {
        PdfPages(current, modifier)
    } else {
        var refused by remember(current) { mutableStateOf(false) }
        EmptyState(
            if (refused) stringResource(R.string.file_unavailable) else name,
            symbol = com.kodosi.mobile.ui.AppSymbol.FILE
        ) {
            KodosiTextButton(stringResource(R.string.open_in_app)) {
                val uri = FileProvider.getUriForFile(context, "${context.packageName}.files", current)
                val type = android.webkit.MimeTypeMap.getSingleton()
                    .getMimeTypeFromExtension(current.extension.lowercase()) ?: "application/octet-stream"
                val intent = Intent(Intent.ACTION_VIEW)
                    .setDataAndType(uri, type)
                    .addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION)
                refused = !context.launchExternal(Intent.createChooser(intent, null))
            }
        }
    }
}

@Composable
private fun PdfPages(file: File, modifier: Modifier) {
    var page by remember(file) { mutableIntStateOf(0) }
    val drawn = rememberLoading(file, page) {
        withContext(Dispatchers.IO) { checkNotNull(pdfPage(file, page, side = 3000f)) }
    }
    val count = drawn.value?.second ?: 0
    Column(modifier) {
        Box(Modifier.weight(1f), contentAlignment = Alignment.Center) {
            drawn.value?.let { (picture) -> Image(picture.asImageBitmap(), null, Modifier.fillMaxSize()) }
            if (drawn.failure != null) EmptyState(stringResource(R.string.file_unavailable))
        }
        Row(Modifier.padding(horizontal = 12.dp), verticalAlignment = Alignment.CenterVertically) {
            KodosiTextButton(stringResource(R.string.previous_page), enabled = page > 0) { page-- }
            Text("${if (count == 0) 0 else page + 1} / $count", Modifier.weight(1f))
            KodosiTextButton(stringResource(R.string.next_page), enabled = page + 1 < count) { page++ }
        }
    }
}

/** One page of a PDF as a picture, and how many it has. Null when the file cannot be read. */
internal fun pdfPage(file: File, index: Int, side: Float): Pair<Bitmap, Int>? = runCatching {
    ParcelFileDescriptor.open(file, ParcelFileDescriptor.MODE_READ_ONLY).use { descriptor ->
        PdfRenderer(descriptor).use { pdf ->
            pdf.openPage(index).use { page ->
                val scale = minOf(2f, side / maxOf(page.width, page.height))
                val picture = createBitmap(
                    (page.width * scale).toInt().coerceAtLeast(1),
                    (page.height * scale).toInt().coerceAtLeast(1)
                )
                picture.eraseColor(android.graphics.Color.WHITE)
                page.render(picture, null, null, PdfRenderer.Page.RENDER_MODE_FOR_DISPLAY)
                picture to pdf.pageCount
            }
        }
    }
}.getOrNull()

private const val PREVIEW = "https://canvas.kodosi.invalid/item"
private const val POLICY =
    "default-src 'none'; script-src 'unsafe-inline'; style-src 'unsafe-inline'; img-src data: blob:; " +
        "font-src data:; media-src data: blob:; form-action 'none'; base-uri 'none'; frame-src 'none'"
