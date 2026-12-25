package com.kodosi.mobile.sessions

import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.platform.app.InstrumentationRegistry
import com.kodosi.mobile.terminal.TerminalKernel
import java.nio.ByteBuffer
import org.junit.Assert.assertArrayEquals
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNotEquals
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith

@RunWith(AndroidJUnit4::class)
class TerminalKernelTest {
    @Test
    fun aCheckpointRendersAndTakesOutputAndANewSize() {
        TerminalKernel().use { kernel ->
            install(kernel)
            assertNotNull(kernel.frame(reader))
            assertTrue(kernel.write(direct("\u001b[2J\u001b[H\u001b[31mhello".encodeToByteArray())))
            assertTrue(kernel.resize(3, 12, 8, 16))
            assertTrue(kernel.write(direct("!".encodeToByteArray())))
            val frame = requireNotNull(kernel.frame(reader))
            assertEquals("hello!", (0..5).joinToString("") { frame.text(it, 0).orEmpty() })
            assertEquals(12, frame.cols)
            assertEquals(3, frame.rows)
            assertNotEquals(frame.foreground(0, 1), frame.foreground(0, 0))
        }
    }

    @Test
    fun aFrameReadsOnlyTheRowsThatChangedAndKeepsTheOthers() {
        TerminalKernel().use { kernel ->
            install(kernel)
            assertTrue(kernel.write(direct("\u001b[2J\u001b[Htop\r\nbottom".encodeToByteArray())))
            val before = requireNotNull(kernel.frame(reader))
            assertTrue(kernel.write(direct("!".encodeToByteArray())))
            val after = requireNotNull(kernel.frame(reader))
            assertEquals(before.version(0), after.version(0))
            assertNotEquals(before.version(1), after.version(1))
            assertEquals("top", (0..2).joinToString("") { after.text(it, 0).orEmpty() })
            assertEquals("bottom!", (0..6).joinToString("") { after.text(it, 1).orEmpty() })
        }
    }

    @Test
    fun pasteUsesTheProgramsBracketedPasteMode() {
        TerminalKernel().use { kernel ->
            install(kernel)
            assertTrue(kernel.write(direct("\u001b[?2004h".encodeToByteArray())))
            assertArrayEquals("\u001b[200~hello\u001b[201~".encodeToByteArray(), kernel.encodePaste("hello"))
        }
    }

    private val reader = Any()

    private fun install(kernel: TerminalKernel) {
        val assets = InstrumentationRegistry.getInstrumentation().context.assets
        val checkpoint = assets.open("visual-checkpoint.snapshot").use { it.readBytes() }
        assertTrue(kernel.install(direct(checkpoint), 2, 8, false))
        kernel.claim(reader)
    }

    private fun direct(bytes: ByteArray): ByteBuffer = ByteBuffer.allocateDirect(bytes.size).put(bytes).apply { flip() }
}
