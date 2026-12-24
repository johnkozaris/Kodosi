package com.kodosi.mobile.dosi

import com.kodosi.mobile.Place
import com.kodosi.mobile.canvas.Canvas
import com.kodosi.mobile.canvas.CanvasItem
import com.kodosi.mobile.sessions.RuntimeSession
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test

class DosiCanvasTest {
    @Test
    fun aFileOpensOnlyOnThePersonsOwnDosiCanvasOfThatComputer() {
        val file = CanvasItem("/one/report.md", "Report", "text", revision = 1, bytes = 1, changed = 1)
        val owner = RuntimeSession(
            id = "private", incarnationId = "current", kind = RuntimeSession.Kind.REMOTE, name = "Dosi",
            hostDeviceId = "desktop", hostName = "Studio", isOwner = true, status = RuntimeSession.Status.RUNNING,
            connectionState = RuntimeSession.Connection.CONNECTED, isWorking = false, dosi = true,
            canvas = Canvas(listOf(file))
        )
        fun receipt(id: String, path: String, status: DosiBody.Status = DosiBody.Status.DONE): DosiItem {
            val target = DosiTarget(DosiTarget.Kind.FILE, "report.md", DosiTarget.Place(path, "desktop"))
            return DosiItem(id, "turn", DosiBody.Tool(DosiBody.Action.SHOW, status, target), "Studio")
        }
        val shown = receipt("first", file.key)
        val state = DosiState(canvases = listOf(owner))
        val target = DosiCanvasTarget("private", file.key, "Report")
        assertEquals(target, state.canvasShowing(shown))
        assertNull(state.canvasShowing(receipt("elsewhere", "/three/report.md")))
        assertNull(state.canvasShowing(receipt("failed", file.key, DosiBody.Status.FAILED)))
        assertEquals(target, state.canvasShowing(shown.copy(computer = "Renamed")))
        assertNull(state.copy(canvases = listOf(owner.copy(hostDeviceId = "other"))).canvasShowing(shown))
        assertNull(state.copy(canvases = listOf(owner.copy(isOwner = false))).canvasShowing(shown))
        assertNull(state.copy(canvases = listOf(owner.copy(dosi = false))).canvasShowing(shown))
        val missing = owner.copy(canvas = Canvas(listOf(file.copy(missing = true))))
        assertNull(state.copy(canvases = listOf(missing)).canvasShowing(shown))
    }
}
