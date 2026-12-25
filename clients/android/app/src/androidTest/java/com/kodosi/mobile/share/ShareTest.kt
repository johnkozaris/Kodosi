package com.kodosi.mobile.share

import android.app.Application
import android.content.ClipData
import android.content.ContentValues
import android.content.Intent
import android.graphics.Bitmap
import android.net.Uri
import android.provider.MediaStore
import android.util.Base64
import androidx.core.net.toUri
import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.platform.app.InstrumentationRegistry
import com.kodosi.mobile.AppModel
import com.kodosi.mobile.BuildConfig.KODOSI_FFI_OK
import com.kodosi.mobile.account.AccountState
import com.kodosi.mobile.account.ComputerPower
import com.kodosi.mobile.account.Device
import com.kodosi.mobile.account.SignIn
import com.kodosi.mobile.chat.dock.DraftFile
import com.kodosi.mobile.chat.dock.DraftPicture
import com.kodosi.mobile.dosi.DosiComputer
import com.kodosi.mobile.dosi.DosiStore
import com.kodosi.mobile.notes.sendFromNotes
import com.kodosi.mobile.runtime.CommandSink
import com.kodosi.mobile.runtime.RuntimeEvent
import com.kodosi.mobile.runtime.RuntimeJson
import com.kodosi.mobile.runtime.Words
import com.kodosi.mobile.runtime.fields
import com.kodosi.mobile.runtime.string
import com.kodosi.mobile.runtime.strings
import java.io.ByteArrayOutputStream
import kotlin.time.Duration.Companion.milliseconds
import kotlin.time.Duration.Companion.seconds
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.CoroutineStart
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.cancel
import kotlinx.coroutines.coroutineScope
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.withContext
import kotlinx.coroutines.withTimeout
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.jsonObject
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertThrows
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith

@RunWith(AndroidJUnit4::class)
class ShareTest {
    private val context = InstrumentationRegistry.getInstrumentation().targetContext
    private val read = Intent.FLAG_GRANT_READ_URI_PERMISSION
    private val computer = DosiComputer("chosen", "Chosen")
    private val account = AccountState(
        userId = "owner",
        signIn = SignIn(SignIn.Step.READY, deviceId = "phone"),
        devices = listOf(Device("chosen", "Chosen"), Device("other", "Other")),
        power = computers("chosen", "other")
    )

    @Test
    fun aCaptionDoesNotAdmitAnUngrantedOrPrivateFile() {
        val own = "content://${context.packageName}.files/preview/private".toUri()
        val intent = Intent(Intent.ACTION_SEND).setType("*/*")
            .putExtra(Intent.EXTRA_TEXT, "Shared caption").addFlags(read)
        val content = "content://media/external/downloads/1".toUri()
        for ((uri, allowed) in listOf(content to false, own to true, Uri.fromFile(context.filesDir) to true)) {
            intent.putExtra(Intent.EXTRA_STREAM, uri)
            assertThrows(IllegalArgumentException::class.java) {
                IncomingShare.read(context, intent, "owner") { allowed }
            }
        }
        intent.putExtra(Intent.EXTRA_STREAM, content).removeFlags(read)
        assertThrows(IllegalArgumentException::class.java) { IncomingShare.read(context, intent, "owner") { true } }
    }

    @Test
    fun oversizedSharedTextIsRefusedRatherThanTruncated() {
        val caption = "界".repeat(8192)
        val intent = Intent(Intent.ACTION_SEND).putExtra(Intent.EXTRA_TEXT, caption)
        val share = IncomingShare.read(context, intent, "owner") { false }
        assertEquals(caption, share.message())
        share.words.edit { append("extra note") }
        assertThrows(IncomingShare.TextTooLong::class.java) { share.message() }
        intent.putExtra(Intent.EXTRA_TEXT, caption + "!")
        assertThrows(IncomingShare.TextTooLong::class.java) { IncomingShare.read(context, intent, "owner") { false } }
    }

    @Test
    fun notesInkOnlyEntersTheChosenOwnersDraft() = runBlocking {
        val png = ByteArrayOutputStream()
        val bitmap = Bitmap.createBitmap(48, 32, Bitmap.Config.ARGB_8888)
        bitmap.compress(Bitmap.CompressFormat.PNG, 100, png)
        bitmap.recycle()
        val ink = Base64.encodeToString(png.toByteArray(), Base64.NO_WRAP)
        withContext(Dispatchers.Main) {
            val model = AppModel(context.applicationContext as Application)
            model.commands.transport = { error("A draft must not send a command") }
            model.account.reset("owner")
            model.account.receiveAccount(
                RuntimeEvent(
                    "account.state",
                    "owner",
                    1,
                    fields(
                        "step" to "ready",
                        "deviceId" to "phone"
                    )
                )
            )
            fun session(id: String, owner: Boolean) = fields(
                "id" to id, "incarnationId" to "one", "kind" to "remote", "name" to "Sketches",
                "program" to "codex", "isOwner" to owner, "status" to "running", "connectionState" to "connected",
                "working" to false, "face" to "chat", "shownFace" to "chat",
                "isConnected" to true, "canOpen" to true, "canControl" to true
            )
            val sessions = listOf(session("studio", true), session("shared", false))
            model.sessions.receive(RuntimeEvent("sessions.snapshot", "owner", 1, sessionList(*sessions.toTypedArray())))
            val chat = model.chats.chat("studio")
            val opened = mutableListOf<String?>()
            val target = "chat:studio:one:codex"
            chat.write("Keep")
            suspend fun share(to: String, now: Boolean) = sendFromNotes(
                model,
                context,
                32,
                to,
                fields("text" to "Sketch", "ink" to ink, "immediate" to now)
            ) { opened += it }
            try {
                assertFalse(share(target, true))
                assertFalse(share("chat:shared:one:codex", false))
                assertFalse(share("chat:studio:old:codex", false))
                assertFalse(share("chat:studio:one:claude", false))
                assertTrue(opened.isEmpty() && chat.attachments.items.isEmpty())
                assertEquals("Keep", chat.draft.words.text.toString())
                assertTrue(share(target, false))
                assertEquals(listOf("studio"), opened)
                assertEquals("Keep Sketch", chat.draft.words.text.toString())
                val picture = chat.attachments.items.single() as DraftPicture
                assertTrue(picture.file.isFile)
                chat.attachments.remove(picture)
                assertFalse(picture.file.exists())

                fun show(destination: String) {
                    val snapshot = """{"destination":"$destination","revision":1,
                        "state":"idle","facts":{},"items":[]}"""
                    chat.receive("""{"snapshot":$snapshot}""".encodeToByteArray())
                }
                show("first")
                assertTrue(share(target, false))
                val old = chat.attachments
                val prepared = old.items.single() as DraftPicture
                show("replacement")
                assertFalse(old.add(prepared))
                assertTrue(chat.attachments.items.isEmpty())
            } finally {
                model.chats.reset()
            }
        }
    }

    @Test
    fun aChatWithoutALiveConnectionOnlyTakesDraftsAndNeedsAKnownChatOrANewLaunch() = runBlocking {
        withContext(Dispatchers.Main) {
            val model = AppModel(context.applicationContext as Application)
            model.commands.transport = { error("Opening a draft cannot submit the note") }
            model.account.reset("owner")
            model.account.receiveAccount(
                RuntimeEvent(
                    "account.state",
                    "owner",
                    1,
                    fields(
                        "step" to "ready",
                        "deviceId" to "phone"
                    )
                )
            )
            val session = fields(
                "id" to "fresh", "incarnationId" to "one", "kind" to "remote", "name" to "New chat",
                "program" to "codex", "isOwner" to true, "status" to "running", "connectionState" to "offline",
                "working" to false, "canOpen" to true
            )
            model.sessions.receive(RuntimeEvent("sessions.snapshot", "owner", 1, sessionList(session)))
            val opened = mutableListOf<String?>()
            suspend fun choose(created: String?, now: Boolean) = sendFromNotes(
                model,
                context,
                32,
                "chat:fresh:one:codex",
                fields("text" to "My note", "immediate" to now),
                created
            ) { opened += it }
            try {
                assertFalse(choose(null, false))
                assertFalse(choose("other", false))
                assertFalse(choose("fresh", true))
                assertTrue(opened.isEmpty())
                assertTrue(choose("fresh", false))
                assertEquals(listOf("fresh"), opened)
                assertEquals("My note", model.chats.chat("fresh").draft.words.text.toString())
                val known = JsonObject(session + fields("face" to "chat", "shownFace" to "chat"))
                val updated = sessionList(known)
                model.sessions.receive(RuntimeEvent("sessions.snapshot", "owner", 1, updated))
                assertFalse(choose(null, true))
                assertTrue(choose(null, false))
                assertEquals(listOf("fresh", "fresh"), opened)
            } finally {
                model.chats.reset()
            }
        }
    }

    @Test
    fun onlyAnAcknowledgedSendConsumesThePrivateCopies() = runBlocking {
        val resolver = context.contentResolver
        val uris = mutableListOf<Uri>()
        fun document(name: String, mime: String): Uri {
            val metadata = ContentValues().apply {
                put(MediaStore.MediaColumns.DISPLAY_NAME, name)
                put(MediaStore.MediaColumns.MIME_TYPE, mime)
            }
            val uri = requireNotNull(resolver.insert(MediaStore.Downloads.EXTERNAL_CONTENT_URI, metadata))
            uris += uri
            context.grantUriPermission(context.packageName, uri, read)
            return uri
        }
        try {
            val pdf = document("share-contract.pdf", "application/pdf")
            resolver.openOutputStream(pdf)!!.use { it.write("%PDF-1.7\nfixture".encodeToByteArray()) }
            val photo = document("share-contract.png", "image/png")
            val bitmap = Bitmap.createBitmap(2, 2, Bitmap.Config.ARGB_8888)
            resolver.openOutputStream(photo)!!.use { bitmap.compress(Bitmap.CompressFormat.PNG, 100, it) }
            bitmap.recycle()
            val intent = Intent(Intent.ACTION_SEND_MULTIPLE).setType("*/*").addFlags(read)
                .putParcelableArrayListExtra(Intent.EXTRA_STREAM, ArrayList(uris))
                .putExtra(Intent.EXTRA_TEXT, "Shared caption").apply {
                    clipData = ClipData("shared", arrayOf("*/*"), ClipData.Item("Shared caption", null, pdf)).apply {
                        addItem(ClipData.Item(photo))
                    }
                }
            assertThrows(IllegalArgumentException::class.java) {
                IncomingShare.read(context, intent, "owner") { it != pdf }
            }
            val share = IncomingShare.read(context, intent, "owner", uris::contains)
            assertEquals("Shared caption", share.message())
            assertEquals(uris, share.streams)
            withContext(Dispatchers.Main) { submit(share) }
        } finally {
            uris.forEach {
                context.revokeUriPermission(it, read)
                resolver.delete(it, null, null)
            }
        }
    }

    private suspend fun submit(share: IncomingShare) = coroutineScope {
        val seen = mutableListOf<JsonObject>()
        val commands = CommandSink(Words(context::getString))
        commands.transport = { bytes ->
            val command = RuntimeJson.parseToJsonElement(bytes.decodeToString()).jsonObject
            if (command.string("type") == "dosi.send") seen += command
            KODOSI_FFI_OK
        }
        commands.setAccount("owner", 1)
        fun reply(refused: Boolean = false) {
            val id = seen.last().string("requestId")
            val cause = if (refused) "notSent" else null
            val body = fields("operation" to "dosi.send", "requestId" to id, "cause" to cause)
            commands.receive(RuntimeEvent(if (refused) "command.error" else "command.done", "owner", 1, body))
        }
        val scope = CoroutineScope(coroutineContext + Job())
        val store = DosiStore(commands, scope)
        val draft = store.draft
        suspend fun settled() = withTimeout(5.seconds) { while (draft.sending) delay(1.milliseconds) }
        try {
            val last = fields("device" to "other", "name" to "Other")
            store.receive(
                RuntimeEvent("dosi.snapshot", "owner", 1, fields("dosi" to fields("shared" to true, "last" to last)))
            )
            val status = fields("state" to "idle", "takesMessages" to true)
            store.receive(RuntimeEvent("dosi.status", "owner", 1, fields("dosi" to status)))
            store.pick(computer.device)
            draft.attachments.add(context, share.streams, 32)
            draft.words.edit { append(share.message()) }
            assertEquals(share.message(), draft.words.text.toString())
            val file = draft.attachments.items.filterIsInstance<DraftFile>().single().file
            val picture = draft.attachments.items.filterIsInstance<DraftPicture>().single().file
            store.submit(account)
            assertTrue(seen.isEmpty())
            val canvas = fields(
                "id" to "canvas", "incarnationId" to "one", "kind" to "remote", "name" to "Dosi", "dosi" to true,
                "hostDeviceId" to "chosen", "isOwner" to true, "ownerUserId" to "owner", "status" to "running",
                "connectionState" to "connected", "working" to false,
                "isConnected" to true, "canOpen" to true, "canControl" to true
            )
            store.receive(RuntimeEvent("dosi.canvases", "owner", 1, fields("canvases" to listOf(canvas))))
            store.submit(account.copy(power = computers("other")))
            assertTrue(seen.isEmpty())
            val standalone = launch(start = CoroutineStart.UNDISPATCHED) { store.send(share.message(), computer) }
            reply()
            standalone.join()
            assertFalse("files" in seen.single() || "pictures" in seen.single())
            draft.words.edit { replace(0, length, "") }
            store.submit(account)
            assertEquals("", seen.last().string("text"))
            assertEquals("chosen", seen.last().string("device"))
            assertEquals(listOf(file.absolutePath), seen.last().strings("files"))
            assertEquals(listOf(picture.absolutePath), seen.last().strings("pictures"))
            reply(refused = true)
            settled()
            assertEquals(listOf(file, picture), draft.attachments.items.map { it.file })
            assertTrue(file.exists() && picture.exists())
            assertEquals(2, seen.size)
            store.submit(account)
            reply()
            settled()
            assertTrue(draft.attachments.items.isEmpty())
            assertFalse(file.exists() || picture.exists())
        } finally {
            store.reset()
            scope.cancel()
        }
    }

    /** These computers are online. */
    private fun computers(vararg online: String) =
        online.associateWith { ComputerPower(deviceId = it, label = it, online = true, canStart = true) }

    private fun sessionList(vararg sessions: JsonObject) =
        fields("sessions" to sessions.toList(), "computers" to emptyList<JsonObject>(), "complete" to true)
}
