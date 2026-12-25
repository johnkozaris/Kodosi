package com.kodosi.mobile.canvas

import com.kodosi.mobile.runtime.NativeRuntime
import com.kodosi.mobile.runtime.fields
import kotlinx.serialization.SerialName
import kotlinx.serialization.Serializable
import kotlinx.serialization.json.JsonObject

@Serializable
data class Canvas(
    val items: List<CanvasItem> = emptyList(),
    val browser: CanvasBrowser? = null,
    val screen: CanvasScreen? = null,
    val open: CanvasOpen? = null,
    val change: CanvasOpen? = null,
    val restored: Long? = null,
    val home: String = "",
    val desktopRevision: Long? = null
) {
    val isEmpty: Boolean get() = items.isEmpty() && browser == null && screen == null

    /** File tabs run from the last file to the first. */
    val tabs: List<CanvasItem> get() = items.asReversed()

    /** What the runtime's canvas view reads of a canvas. */
    val held: JsonObject
        get() = fields(
            "files" to items.map { fields("key" to it.key, "changed" to it.changed) },
            "browser" to browser?.changed,
            "screen" to (screen != null),
            "open" to open?.let { fields("key" to it.key, "at" to it.at) },
            "change" to change?.let { fields("key" to it.key, "at" to it.at) },
            "restored" to restored
        )

    fun holds(key: String): Boolean = when (key) {
        "browser" -> browser != null
        "screen" -> screen != null
        else -> items.any { it.key == key }
    }

    /** Whether the canvas has something of a kind: files, the browser, the screen. */
    fun has(kind: String): Boolean = if (kind == "files") items.isNotEmpty() else holds(kind)

    fun shownAt(link: String): String? = NativeRuntime.canvasLink(
        link.encodeToByteArray(),
        home.encodeToByteArray(),
        items.joinToString("\n") { it.key }.encodeToByteArray(),
        browser?.tabs.orEmpty().joinToString("\n") { it.url }.encodeToByteArray()
    )?.decodeToString()?.ifEmpty { null }

    fun availableFile(key: String): CanvasItem? = items.firstOrNull { it.key == key && it.available }
}

/** What the runtime's canvas view says to draw for one session. */
@Serializable
data class CanvasDrawn(
    val current: String? = null,
    /** The keys of what changed since the person last looked. */
    @SerialName("new") val fresh: List<String> = emptyList(),
    val shelf: Boolean = false,
    val emptyFiles: Boolean = false,
    val opening: Boolean = false
)

@Serializable
data class CanvasScreen(val shared: Boolean = false)

fun canvasPart(key: String): String = if (key == "browser" || key == "screen") key else "files"

@Serializable
data class CanvasOpen(val key: String, val at: Long)

@Serializable
data class CanvasItem(
    val key: String,
    val name: String,
    val kind: String,
    val view: String? = null,
    val revision: Long,
    val bytes: Long,
    val changed: Long,
    val hasPreview: Boolean = false,
    val missing: Boolean = false
) {
    val available: Boolean get() = !missing && key.isNotEmpty() && key != "browser" && key != "screen"
}

@Serializable
data class CanvasBrowser(
    val state: String,
    val changed: Long,
    val tabs: List<BrowserTab> = emptyList(),
    val getting: Int? = null,
    val doing: Doing? = null,
    val highlight: Highlight? = null,
    val problem: String? = null,
    val ownSignIns: Boolean = false
) {
    @Serializable
    data class Doing(val agent: String, val kind: String, val point: Point? = null)

    @Serializable
    data class Point(val x: Long, val y: Long)

    @Serializable
    data class Highlight(val agent: String, val x: Long, val y: Long, val width: Long, val height: Long, val at: Long)
}

/** What the browser tells the people who watch it. */
@Serializable
data class BrowserWindow(
    val tabs: List<Tab> = emptyList(),
    val selection: Long? = null,
    val width: Int = 0,
    val height: Int = 0,
    val menu: Menu? = null,
    val dialog: Dialog? = null,
    val downloads: List<Download> = emptyList(),
    val adblock: Adblock = Adblock()
) {
    @Serializable
    data class Tab(
        val id: String,
        val title: String,
        val address: String,
        val active: Boolean,
        val loading: Boolean,
        val blocked: Int
    )

    @Serializable
    data class Pointer(val viewer: String, val person: String, val name: String, val x: Double, val y: Double)

    @Serializable
    data class Menu(val id: Long, val items: List<MenuItem>, val context: MenuContext? = null)

    @Serializable
    data class MenuItem(val label: String, val enabled: Boolean)

    @Serializable
    data class MenuContext(val selection: String, val link: String? = null)

    @Serializable
    data class Dialog(val id: String, val origin: String, val kind: String, val message: String, val text: String)

    @Serializable
    data class Chooser(val id: String, val several: Boolean)

    @Serializable
    data class Download(val name: String, val done: Boolean)

    @Serializable
    data class Adblock(val enabled: Boolean = true, val paused: Boolean = false)
}

@Serializable
data class BrowserTab(val id: String, val title: String, val url: String, val active: Boolean = false)

/** A page that the person visited in the browser of [profile]. */
@Serializable
data class BrowserPage(val profile: String, val title: String, val address: String)
