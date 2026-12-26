package com.kodosi.mobile.notes

import android.content.Context
import android.graphics.Rect
import android.view.InputDevice
import com.kodosi.mobile.reachOnyx
import com.kodosi.mobile.runtime.RuntimeJson
import com.kodosi.mobile.runtime.string
import com.kodosi.mobile.ui.ViewHost
import kotlinx.coroutines.CoroutineScope
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive

/** A page that a person can write on with a pen: a notebook, or the marks on what a canvas shows. */
internal abstract class InkPage(context: Context, scope: CoroutineScope, name: String) :
    ViewHost(context, scope, name, bundle = "notes", zoom = 100) {
    var shown = false
        private set
    private var stroke = 0

    // A visual state callback can outlive the layer that requested it.
    fun nextStroke(): Int = ++stroke

    val stylus = InputDevice.getDeviceIds().any {
        InputDevice.getDevice(it)?.supportsSource(InputDevice.SOURCE_STYLUS) == true
    }
    val onyx = stylus && reachOnyx()
    var paper = false
        set(value) {
            if (field == value) return
            field = value
            layer?.updatePrediction()
        }
    var textScale = context.resources.configuration.fontScale
        set(value) {
            if (field == value) return
            field = value
            call("rescale($value)")
        }

    var ink: InkState? = null
        private set
    var layer: InkLayer? = null

    override fun options() = listOfNotNull(
        "scale: $textScale",
        """ink: { penFirst: $onyx, update: state => tell("ink", state) }""".takeIf { stylus }
    ).joinToString()

    override fun receive(message: JsonObject) {
        if (message.string("type") != "ink") return
        ink = if (shown) message.string("data")?.let(InkState::of) else null
        layer?.inked()
    }

    override fun unloaded() = clearInk()

    private fun clearInk() {
        ink = null
        layer?.inked()
    }

    override fun booted() {
        if (shown) call("show()")
    }

    fun deliver(message: String) = call("deliver(${JsonPrimitive(message)})")

    fun show() {
        if (shown) return
        shown = true
        layer?.inked()
        call("show()")
    }

    open fun hide() {
        if (!shown) return
        shown = false
        clearInk()
        call("hide()")
    }

    open fun dismiss() = call("dismiss()")

    fun penDown(x: Float, y: Float) = call("pen.down($x, $y)")

    fun penUp(number: Int, flat: String, straight: Boolean, erasing: Boolean, panel: Rect?) {
        val target = layer
        call("pen.up([$flat], $straight, $erasing)") { result ->
            if (target == null || layer !== target) return@call
            val erased = if (result?.startsWith("[") == true) {
                InkState.rect(RuntimeJson.parseToJsonElement(result))
            } else {
                null
            }
            target.applied(number, panel, result == "true", erased)
        }
    }

    fun penCancel() = call("pen.cancel()")
}
