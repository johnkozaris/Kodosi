package com.kodosi.mobile.sessions

import java.nio.ByteBuffer
import java.nio.ByteOrder
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNotEquals
import org.junit.Assert.assertNull
import org.junit.Test

class TerminalFramesTest {
    @Test
    fun aFrameCarriesOnlyTheRowsThatChangedAndNeedsTheFrameBeforeIt() {
        val frames = TerminalFrames()
        assertNull(frames.read(frame(1 to listOf("only")), null, emptyList()))
        val glyphs = listOf("─", "界", "e\u0301")
        val first = requireNotNull(frames.read(frame(0 to glyphs, 1 to listOf("o", "l", "d")), null, emptyList()))
        val second = requireNotNull(frames.read(frame(1 to listOf("n", "e", "w")), first, emptyList()))
        assertEquals(listOf(glyphs.joinToString(""), "old"), first.lines())
        assertEquals(listOf(glyphs.joinToString(""), "new"), second.lines())
        assertEquals(first.version(0), second.version(0))
        assertNotEquals(first.version(1), second.version(1))
    }

    private fun TerminalFrame.lines() = (0 until rows).map { row ->
        (0 until cols).joinToString("") { text(it, row).orEmpty() }
    }

    private fun frame(vararg changed: Pair<Int, List<String>>): ByteBuffer {
        val buffer = ByteBuffer.allocate(4096).order(ByteOrder.LITTLE_ENDIAN)
        buffer.putShort(COLS.toShort()).putShort(ROWS.toShort())
        buffer.position(TerminalFrames.HEADER_BYTES)
        for (row in 0 until ROWS) {
            val glyphs = changed.firstOrNull { it.first == row }?.second
            if (glyphs == null) {
                buffer.put(0)
                continue
            }
            buffer.put(TerminalFrames.CHANGED.toByte())
            for (column in 0 until COLS) {
                val bytes = glyphs.getOrNull(column)?.encodeToByteArray() ?: ByteArray(0)
                buffer.putInt(-1).putInt(0).putShort(0).put(1).put(bytes.size.toByte()).put(bytes)
            }
        }
        return buffer.apply { flip() }
    }

    private companion object {
        const val COLS = 3
        const val ROWS = 2
    }
}
