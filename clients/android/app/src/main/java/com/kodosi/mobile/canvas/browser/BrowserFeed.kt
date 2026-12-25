package com.kodosi.mobile.canvas.browser

import android.content.Context
import android.graphics.Bitmap
import android.graphics.BitmapFactory
import android.util.Base64
import androidx.compose.ui.graphics.ImageBitmap
import androidx.compose.ui.graphics.asImageBitmap
import androidx.core.graphics.createBitmap
import com.kodosi.mobile.canvas.BrowserWindow
import com.kodosi.mobile.canvas.CanvasPart
import com.kodosi.mobile.canvas.video.VideoFeed
import com.kodosi.mobile.canvas.video.VideoPipes
import com.kodosi.mobile.runtime.decoded
import com.kodosi.mobile.runtime.fields
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.serialization.Serializable
import kotlinx.serialization.json.JsonObject

/** The parts of a message that the window does not keep. */
@Serializable
private class BrowserNews(
    val motion: List<BrowserWindow.Pointer>? = null,
    val pointers: List<BrowserWindow.Pointer> = emptyList(),
    val icons: Map<String, String> = emptyMap(),
    val chooser: BrowserWindow.Chooser? = null
)

class BrowserFeed(pipes: VideoPipes, session: String, scope: CoroutineScope, decoders: List<JsonObject>) :
    VideoFeed(pipes, session, CanvasPart.BROWSER.key, scope, decoders) {
    internal val files = BrowserFiles()
    internal val sound: StateFlow<BrowserSound?>
        field = MutableStateFlow<BrowserSound?>(null)
    private var nextListener = 0
    val window: StateFlow<BrowserWindow?>
        field = MutableStateFlow<BrowserWindow?>(null)
    private val remote = pointers(emptyMap<String, BrowserWindow.Pointer>())
    val pointers = remote.shown
    val icons: StateFlow<Map<String, ImageBitmap>>
        field = MutableStateFlow(emptyMap<String, ImageBitmap>())

    val still: StateFlow<Bitmap?>
        field = MutableStateFlow<Bitmap?>(null)
    val dismissedHighlight: StateFlow<Long?>
        field = MutableStateFlow<Long?>(null)

    fun dismissHighlight(at: Long) {
        dismissedHighlight.value = at
    }

    // Pause and surface destruction can request the same copy. PixelCopy
    // owns the destination until it calls back on the main thread.
    private var copying: Bitmap? = null
    private var visible = false

    override fun show(on: Boolean) {
        visible = on
        if (!on && still.value != null) pipes.keepPreview(this)
        super.show(on)
    }

    override fun close() {
        visible = false
        super.close()
    }

    internal fun beginStill(width: Int, height: Int): Bitmap? {
        if (copying != null || width < 2 || height < 2) return null
        return createBitmap(width / 2, height / 2).also { copying = it }
    }

    internal fun finishStill(picture: Bitmap, success: Boolean) {
        val current = copying === picture
        if (current) copying = null
        if (current && success) {
            still.value = picture
            if (!visible) pipes.keepPreview(this)
        } else {
            picture.recycle()
        }
    }

    override fun freeStill() {
        if (visible) return
        copying = null
        still.value = null
    }

    // The page has its field also while its picture is late.
    override val takesWords get() = watching

    override fun watchRequest(request: JsonObject) = files.watch(request)

    fun toggleSound(context: Context) = execute {
        if (sound.value != null) {
            mute()
            return@execute
        }
        val selection = window.value?.selection ?: return@execute
        if (!watching) return@execute
        val listener = ++nextListener
        sound.value = BrowserSound(context, listener, work) {
            execute { if (sound.value?.stream == listener) mute() }
        }
        post(fields("type" to "listen", "selection" to selection, "stream" to listener.toUInt().toLong()))
    }

    fun stopListening() = execute { mute() }

    private fun mute() {
        val listener = sound.value ?: return
        sound.value = null
        listener.close()
        if (watching) post(fields("type" to "listen", "selection" to window.value?.selection))
    }

    override fun disconnected() {
        mute()
        window.value = window.value?.copy(selection = null, menu = null, dialog = null)
        remote.replace(emptyMap())
        files.disconnected()
    }

    override fun take(message: JsonObject) {
        val news = message.decoded<BrowserNews>() ?: return
        news.motion?.let { moved -> return remote.move(remote.latest + moved.associateBy { it.viewer }) }
        val next = message.decoded<BrowserWindow>() ?: return
        val before = window.value
        remote.replace(news.pointers.associateBy { it.viewer })
        if (before?.selection != next.selection) mute()
        files.received(news.chooser)
        if (news.icons.isNotEmpty() || (icons.value.isNotEmpty() && next.tabs != before?.tabs)) {
            keepIcons(news.icons, next.tabs)
        }
        window.value = next
    }

    private fun keepIcons(changed: Map<String, String>, tabs: List<BrowserWindow.Tab>) {
        val kept = icons.value.toMutableMap()
        for ((tab, png) in changed) {
            val bytes = runCatching { Base64.decode(png, Base64.DEFAULT) }.getOrNull()
            val icon = bytes?.takeIf { it.isNotEmpty() }?.let { BitmapFactory.decodeByteArray(it, 0, it.size) }
            if (icon == null) kept.remove(tab) else kept[tab] = icon.asImageBitmap()
        }
        kept.keys.retainAll(tabs.map { it.id }.toSet())
        if (kept != icons.value) icons.value = kept
    }
}
