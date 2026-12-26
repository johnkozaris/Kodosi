package com.kodosi.mobile.canvas

import com.kodosi.mobile.runtime.NativeRuntime
import com.kodosi.mobile.runtime.fields
import kotlinx.serialization.SerialName
import kotlinx.serialization.Serializable
import kotlinx.serialization.json.JsonObject

/** What stands side by side on a canvas. The browser and the screen have these keys, a file has its path. */
enum class CanvasPart(val key: String) {
    FILES("files"),
    BROWSER("browser"),
    SCREEN("screen");

    companion object {
        /** Where the thing with this key is. */
        fun of(key: String): CanvasPart = when (key) {
            BROWSER.key -> BROWSER
            SCREEN.key -> SCREEN
            else -> FILES
        }
    }
}

@Serializable
data class Canvas(
    val items: List<CanvasItem> = emptyList(),
    val browser: CanvasBrowser? = null,
    val screen: CanvasScreen? = null,
    val open: CanvasOpen? = null,
    val change: CanvasOpen? = null,
    val marks: List<Marks> = emptyList(),
    val restored: Long? = null,
    val home: String = ""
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
            "marks" to marks.map { fields("key" to it.key, "at" to it.at, "open" to it.open) },
            "restored" to restored
        )

    fun holds(key: String): Boolean = when (val part = CanvasPart.of(key)) {
        CanvasPart.FILES -> items.any { it.key == key }
        else -> has(part)
    }

    fun has(part: CanvasPart): Boolean = when (part) {
        CanvasPart.FILES -> items.isNotEmpty()
        CanvasPart.BROWSER -> browser != null
        CanvasPart.SCREEN -> screen != null
    }

    fun shownAt(link: String): String? = NativeRuntime.canvasLink(
        link.encodeToByteArray(),
        home.encodeToByteArray(),
        items.joinToString("\n") { it.key }.encodeToByteArray(),
        browser?.tabs.orEmpty().joinToString("\n") { it.url }.encodeToByteArray()
    )?.decodeToString()?.ifEmpty { null }

    fun availableFile(key: String): CanvasItem? = items.firstOrNull { it.key == key && it.available }

    /** Somebody drew on a thing. It is [open] while anybody still has the marks there open. */
    @Serializable
    data class Marks(val key: String, val at: Long, val open: Boolean)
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

@Serializable
data class CanvasOpen(val key: String, val at: Long)

@Serializable
data class CanvasItem(
    val key: String,
    val name: String,
    val kind: Kind,
    /** The live editor that opens it, if one does. */
    val view: View? = null,
    val revision: Long,
    val bytes: Long,
    val changed: Long,
    val hasPreview: Boolean = false,
    val missing: Boolean = false
) {
    @Serializable
    enum class Kind { PAGE, PICTURE, PDF, DOCUMENT, SHEET, PRESENTATION }

    @Serializable
    enum class View { DOCX, XLSX, PPTX, PDF, TEXT }

    val available: Boolean get() = !missing && key.isNotEmpty() && CanvasPart.of(key) == CanvasPart.FILES

    /** An app shows it as a page: its own, or the one that its computer writes for it. */
    val isPage: Boolean get() = kind == Kind.PAGE || hasPreview

    /** A person can draw on what it shows, and send that to the agent. A [disabled] viewer shows nothing. */
    fun takesMarks(disabled: Set<View>): Boolean =
        !missing && (isPage || kind == Kind.PICTURE || (view != null && view !in disabled))
}

@Serializable
data class CanvasBrowser(
    val state: State,
    val changed: Long,
    val tabs: List<BrowserTab> = emptyList(),
    val getting: Int? = null,
    val doing: Doing? = null,
    val highlight: Highlight? = null,
    val problem: String? = null,
    val ownSignIns: Boolean = false
) {
    /** What the page in front calls itself. */
    val title: String? get() = tabs.firstOrNull { it.active }?.title?.takeIf { it.isNotBlank() }

    val address: String? get() = tabs.firstOrNull { it.active }?.url?.takeIf { it.isNotBlank() }

    /** It gives a picture of its page to draw on. One that starts, sleeps or failed has none. */
    val takesMarks: Boolean get() = state == State.AWAKE

    @Serializable
    enum class State { STARTING, AWAKE, ASLEEP }

    @Serializable
    data class Doing(val agent: String, val kind: Kind, val point: Point? = null) {
        @Serializable
        enum class Kind { OPEN, CLICK, TYPE, SCROLL, READ, WAIT, OTHER }
    }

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
    data class Dialog(val id: String, val origin: String, val kind: Kind, val message: String, val text: String) {
        @Serializable
        enum class Kind { ALERT, CONFIRM, PROMPT, BEFOREUNLOAD }
    }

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
data class VisitedPage(val profile: String, val title: String, val address: String)
