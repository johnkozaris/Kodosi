package com.kodosi.mobile.notes

import android.app.Application
import android.graphics.Bitmap
import android.util.Base64
import androidx.core.graphics.createBitmap
import com.kodosi.mobile.AppModel
import com.kodosi.mobile.SentFiles
import com.kodosi.mobile.chat.dock.DraftPicture
import com.kodosi.mobile.chat.draft.UnsentWords
import com.kodosi.mobile.runtime.event
import com.kodosi.mobile.runtime.pieces
import com.kodosi.mobile.runtime.testDraftRule
import java.io.ByteArrayOutputStream
import kotlinx.coroutines.CoroutineStart
import kotlinx.coroutines.async
import kotlinx.coroutines.test.runTest
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.RuntimeEnvironment
import org.robolectric.annotation.Config
import org.robolectric.annotation.GraphicsMode

/** The engine is not here. Instrumented, it leaves every picture as it is. */
@RunWith(RobolectricTestRunner::class)
@GraphicsMode(GraphicsMode.Mode.NATIVE)
@Config(application = Application::class, instrumentedPackages = ["com.kodosi.mobile.runtime"])
class NotesChatTest {
    private val context = RuntimeEnvironment.getApplication()
    private val opened = mutableListOf<String?>()
    private val ink = ByteArrayOutputStream().let { png ->
        createBitmap(48, 32).compress(Bitmap.CompressFormat.PNG, 100, png)
        Base64.encodeToString(png.toByteArray(), Base64.NO_WRAP)
    }
    private val model = AppModel(context).apply {
        UnsentWords.rule = ::testDraftRule
        canvas.viewStep = { _, _ -> null }
        commands.transport = { error("A draft must not send a command") }
    }

    @Test
    fun aDraftOnlyEntersTheChatOfItsSession() = runTest {
        signIn("owner")
        list(session("studio", """"face":"chat","shownFace":"chat""""), session("shell", """"shownFace":"terminal""""))
        val chat = model.chats.chat("studio")
        chat.write("Keep")
        assertFalse(open("shell"))
        assertFalse(open("gone"))
        assertTrue(opened.isEmpty() && chat.attachments.items.isEmpty())
        assertEquals("Keep", chat.draft.words.text.toString())
        assertTrue(SentFiles.keep(context).list().isNullOrEmpty())

        assertTrue(open("studio"))
        assertEquals(listOf<String?>("studio"), opened)
        assertEquals(pieces("Keep", "Sketch"), chat.draft.words.text.toString())
        val picture = chat.attachments.items.single() as DraftPicture
        assertTrue(picture.file.isFile)
        chat.attachments.remove(picture)
        assertFalse(picture.file.exists())
    }

    @Test
    fun aDraftDoesNotReachThePersonWhoSignsInMeanwhile() = runTest {
        signIn("owner")
        val opening = async(start = CoroutineStart.UNDISPATCHED) { open(null) }
        signIn("other")
        assertFalse(opening.await())
        assertTrue(opened.isEmpty() && model.dosi.draft.attachments.items.isEmpty())
        assertNull(model.dosi.state.value.asked)
        assertTrue(SentFiles.keep(context).list().isNullOrEmpty())
    }

    private suspend fun open(session: String?) =
        model.openChat(session, NotesDraft("Sketch", ink), context, 32) { opened += it }

    private fun signIn(person: String) {
        model.account.reset(person)
        model.account.receiveAccount(event("account.state", """"step":"ready","deviceId":"phone""""))
    }

    private fun list(vararg sessions: String) = model.sessions.receive(
        event("sessions.snapshot", """"sessions":[${sessions.joinToString()}],"computers":[],"complete":true""")
    )

    private fun session(id: String, face: String) =
        """{"id":"$id","incarnationId":"one","name":"Sketches","program":"codex","isOwner":true,"status":"running",
            "connectionState":"connected","working":false,"isConnected":true,"canOpen":true,"canControl":true,$face}"""
}
