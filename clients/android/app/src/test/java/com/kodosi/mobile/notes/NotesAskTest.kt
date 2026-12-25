package com.kodosi.mobile.notes

import com.kodosi.mobile.canvas.isSvgPicture
import com.kodosi.mobile.chat.ChatBody
import com.kodosi.mobile.chat.ChatItem
import com.kodosi.mobile.chat.TurnEnd
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class NotesAskTest {
    @Test
    fun detectsValidInkSvgAndRejectsNonSvgPayloads() {
        val svg = """<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 100 100"><path d="M0 0L10 10"/></svg>"""
            .encodeToByteArray()
        assertTrue(isSvgPicture("Solutions.ink.svg", svg))
        assertTrue(isSvgPicture("sketch.SVG", svg))
        assertFalse(isSvgPicture("photo.png", svg))
        assertFalse(isSvgPicture("broken.svg", byteArrayOf(0x89.toByte(), 0x50, 0x4E, 0x47)))
    }

    @Test
    fun turnSlicingIsolatesOnlyTheOriginatingPromptAndExcludesOtherReplies() {
        val items = listOf(
            ChatItem("old-p", 1L, ChatBody.Person("Earlier question")),
            ChatItem("old-a", 2L, ChatBody.Text("Earlier answer")),
            ChatItem("old-end", 3L, ChatBody.Turn(TurnEnd.DONE, 100L)),
            ChatItem("req-1", 4L, ChatBody.Person("Read my handwritten note.")),
            ChatItem("ans-1", 5L, ChatBody.Text("The answer is 42.")),
            ChatItem("file-1", 6L, ChatBody.CanvasFile("solutions.ink.svg", "solutions.ink.svg")),
            ChatItem("end-1", 7L, ChatBody.Turn(TurnEnd.DONE, 200L)),
            ChatItem("other-p", 8L, ChatBody.Person("Another chat message")),
            ChatItem("other-a", 9L, ChatBody.Text("Do not mix this into req-1"))
        )
        val start = items.indexOfFirst { it.id == "req-1" }
        val slice = NotesAskRunner.turnSliceForTest(start, items)
        assertEquals(TurnEnd.DONE, slice.ended)
        assertFalse(slice.followedByNextPerson)
        val texts = slice.items.mapNotNull { (it.body as? ChatBody.Text)?.text }
        assertEquals(listOf("The answer is 42."), texts)
        val files = slice.items.mapNotNull { (it.body as? ChatBody.CanvasFile)?.key }
        assertEquals(listOf("solutions.ink.svg"), files)
    }
}
