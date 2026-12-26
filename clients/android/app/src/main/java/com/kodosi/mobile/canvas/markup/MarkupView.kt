package com.kodosi.mobile.canvas.markup

import android.graphics.Bitmap
import androidx.activity.compose.BackHandler
import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.RowScope
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.aspectRatio
import androidx.compose.foundation.layout.defaultMinSize
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.statusBarsPadding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.selection.selectable
import androidx.compose.foundation.selection.selectableGroup
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.systemGestureExclusion
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.text.input.TextFieldLineLimits
import androidx.compose.foundation.text.input.TextFieldState
import androidx.compose.foundation.text.input.rememberTextFieldState
import androidx.compose.material3.LocalContentColor
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateListOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.setValue
import androidx.compose.runtime.snapshots.SnapshotStateList
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clipToBounds
import androidx.compose.ui.draw.drawWithContent
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.asImageBitmap
import androidx.compose.ui.graphics.drawscope.scale
import androidx.compose.ui.input.pointer.PointerId
import androidx.compose.ui.input.pointer.PointerInputScope
import androidx.compose.ui.input.pointer.PointerType
import androidx.compose.ui.input.pointer.changedToDown
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.input.pointer.positionChanged
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import com.kodosi.mobile.R
import com.kodosi.mobile.ui.ActionIcon
import com.kodosi.mobile.ui.AppIcon
import com.kodosi.mobile.ui.AppSymbol
import com.kodosi.mobile.ui.KodosiButton
import com.kodosi.mobile.ui.KodosiField
import com.kodosi.mobile.ui.KodosiSendKey
import com.kodosi.mobile.ui.KodosiSpinner
import com.kodosi.mobile.ui.KodosiTextButton
import com.kodosi.mobile.ui.KodosiTheme
import com.kodosi.mobile.ui.KodosiType
import com.kodosi.mobile.ui.OneLine
import com.kodosi.mobile.ui.SpacedRow
import com.kodosi.mobile.ui.compactIme
import com.kodosi.mobile.ui.compactWindow
import com.kodosi.mobile.ui.rememberTouch
import com.kodosi.mobile.ui.ring
import com.kodosi.mobile.ui.sinking

/** A picture that a person draws on and sends with a note. */
@Composable
internal fun MarkupView(
    picture: Bitmap,
    title: String,
    sending: Boolean,
    cancel: () -> Unit,
    send: (strokes: List<MarkupStroke>, note: String) -> Unit
) {
    val strokes = remember { mutableStateListOf<MarkupStroke>() }
    var pen by remember { mutableStateOf(MarkupPen.RED) }
    val note = rememberTextFieldState()
    val empty = strokes.isEmpty() && note.text.isBlank()
    // Going back leaves a drawing alone. Only "Cancel" throws it away.
    BackHandler { if (empty && !sending) cancel() }
    Column(Modifier.fillMaxSize().background(KodosiTheme.colors.sheet).statusBarsPadding()) {
        if (!compactIme()) MarkupTools(title, strokes, pen, { pen = it }, enabled = !sending, cancel)
        MarkupPad(picture, title, strokes, pen, enabled = !sending, Modifier.weight(1f))
        MarkupNote(note, ready = !empty && !sending, sending) {
            send(strokes.toList(), note.text.toString())
        }
    }
}

/** In a narrow window the pens have a row of their own. */
@Composable
private fun MarkupTools(
    title: String,
    strokes: SnapshotStateList<MarkupStroke>,
    chosen: MarkupPen,
    choose: (MarkupPen) -> Unit,
    enabled: Boolean,
    cancel: () -> Unit
) {
    val compact = compactWindow()
    val name: @Composable RowScope.() -> Unit = {
        KodosiTextButton(stringResource(R.string.cancel), enabled = enabled, onClick = cancel)
        OneLine(
            title,
            KodosiType.footnote.copy(fontWeight = FontWeight.SemiBold),
            KodosiTheme.colors.inkMuted,
            Modifier.weight(1f).semantics { heading() },
            cut = TextOverflow.MiddleEllipsis
        )
    }
    val tools: @Composable RowScope.() -> Unit = {
        Row(Modifier.selectableGroup()) {
            MarkupPen.entries.forEach { PenKey(it, it == chosen, enabled) { choose(it) } }
        }
        if (compact) Spacer(Modifier.weight(1f))
        val drawn = enabled && strokes.isNotEmpty()
        ActionIcon(AppSymbol.UNDO, R.string.undo, { strokes.removeAt(strokes.lastIndex) }, enabled = drawn)
        ActionIcon(AppSymbol.TRASH, R.string.clear, strokes::clear, enabled = drawn)
    }
    val row = Modifier.fillMaxWidth().padding(horizontal = 12.dp)
    if (compact) {
        SpacedRow(8.dp, row, name)
        SpacedRow(0.dp, row, tools)
    } else {
        SpacedRow(8.dp, row.defaultMinSize(minHeight = 56.dp)) {
            name()
            tools()
        }
    }
}

@Composable
private fun PenKey(pen: MarkupPen, chosen: Boolean, enabled: Boolean, choose: () -> Unit) {
    val colors = KodosiTheme.colors
    val touch = rememberTouch()
    val title = stringResource(pen.title)
    Box(
        Modifier.size(48.dp).selectable(chosen, touch.source, null, enabled, Role.RadioButton, choose)
            .semantics { contentDescription = title },
        contentAlignment = Alignment.Center
    ) {
        val ring = if (chosen) colors.ink else colors.accentStrong
        Box(Modifier.size(30.dp).ring(chosen || touch.focused, CircleShape, ring))
        // Ink is almost black, and the ground can be, too.
        val edge = colors.inkFaint.copy(alpha = 0.5f)
        Box(
            Modifier.size(20.dp).sinking(touch.pressed, to = 0.9f).background(pen.color, CircleShape)
                .border(1.dp, edge, CircleShape)
        )
    }
}

/** The picture, as large as it fits, with what is drawn on it. */
@Composable
private fun MarkupPad(
    picture: Bitmap,
    title: String,
    strokes: SnapshotStateList<MarkupStroke>,
    pen: MarkupPen,
    enabled: Boolean,
    modifier: Modifier
) {
    val image = remember(picture) { picture.asImageBitmap() }
    val chosen by rememberUpdatedState(pen)
    val whole = Size(picture.width.toFloat(), picture.height.toFloat())
    Box(
        modifier.fillMaxWidth().background(KodosiTheme.colors.well).padding(8.dp),
        contentAlignment = Alignment.Center
    ) {
        Image(
            image,
            title,
            // Without the exclusion a stroke from the edge of the screen goes back a page.
            Modifier.aspectRatio(whole.width / whole.height).clipToBounds().systemGestureExclusion()
                .pointerInput(enabled) { if (enabled) draw(whole, strokes) { chosen } }
                .drawWithContent {
                    drawContent()
                    scale(size.width / whole.width, Offset.Zero) { drawStrokes(strokes) }
                }
        )
    }
}

/**
 * One finger draws, or a pen. Once there is a pen, only that draws, because a hand rests beside it. What the system
 * takes back, such as the touch of a palm, goes again.
 */
private suspend fun PointerInputScope.draw(
    picture: Size,
    strokes: SnapshotStateList<MarkupStroke>,
    pen: () -> MarkupPen
) {
    fun place(at: Offset) = Offset(
        (at.x * picture.width / size.width).coerceIn(0f, picture.width),
        (at.y * picture.height / size.height).coerceIn(0f, picture.height)
    )
    awaitPointerEventScope {
        var penInUse = false
        var stroke: MarkupStroke? = null
        var pointer: PointerId? = null
        while (true) {
            for (change in awaitPointerEvent().changes) {
                val byPen = change.type == PointerType.Stylus
                penInUse = penInUse || byPen
                val drawn = stroke.takeIf { change.id == pointer }
                if (change.changedToDown() && (byPen || (!penInUse && stroke == null))) {
                    stroke?.let(strokes::remove)
                    stroke = MarkupStroke(pen(), place(change.position), picture).also(strokes::add)
                    pointer = change.id
                } else if (drawn != null && change.positionChanged()) {
                    change.historical.forEach { drawn.follow(place(it.position)) }
                    drawn.follow(place(change.position))
                }
                if (drawn != null && !change.pressed) {
                    if (change.isConsumed) strokes.remove(drawn) else drawn.end()
                    stroke = null
                }
                change.consume()
            }
        }
    }
}

@Composable
private fun MarkupNote(note: TextFieldState, ready: Boolean, sending: Boolean, send: () -> Unit) {
    val words = stringResource(R.string.send_to_chat)
    SpacedRow(8.dp, Modifier.fillMaxWidth().padding(horizontal = 12.dp, vertical = 8.dp)) {
        KodosiField(
            note,
            Modifier.weight(1f),
            placeholder = stringResource(R.string.markup_note_hint),
            enabled = !sending,
            lineLimits = TextFieldLineLimits.SingleLine,
            keyboardOptions = KeyboardOptions(imeAction = ImeAction.Send),
            onKeyboardAction = { if (ready) send() }
        )
        if (compactWindow()) {
            KodosiSendKey(ready, sending, words, send)
        } else {
            KodosiButton(send, enabled = ready) {
                if (sending) KodosiSpinner() else AppIcon(AppSymbol.SEND, tint = LocalContentColor.current)
                Spacer(Modifier.width(8.dp))
                Text(words)
            }
        }
    }
}
