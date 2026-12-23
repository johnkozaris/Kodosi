package com.kodosi.mobile.ui

import androidx.annotation.StringRes
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.defaultMinSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.layout.windowInsetsPadding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.input.rememberTextFieldState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.BottomSheetDefaults
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.LocalContentColor
import androidx.compose.material3.ModalBottomSheet
import androidx.compose.material3.ModalBottomSheetProperties
import androidx.compose.material3.ProvideTextStyle
import androidx.compose.material3.SheetValue
import androidx.compose.material3.SnackbarData
import androidx.compose.material3.Text
import androidx.compose.material3.rememberBottomSheetState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.SideEffect
import androidx.compose.runtime.Stable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.LocalView
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.dismiss
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import androidx.compose.ui.window.Dialog
import androidx.compose.ui.window.DialogProperties
import androidx.compose.ui.window.DialogWindowProvider
import androidx.compose.ui.window.PopupProperties
import androidx.compose.ui.window.SecureFlagPolicy
import com.kodosi.mobile.R
import com.kodosi.mobile.runtime.failureOf
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.CoroutineStart
import kotlinx.coroutines.launch

@Composable
fun KodosiNotice(data: SnackbarData) {
    val colors = KodosiTheme.colors
    Row(
        Modifier.padding(16.dp).widthIn(max = 560.dp).fillMaxWidth()
            .raised(colors, RoundedCornerShape(Radius.lg), elevation = Elevation.FLOATING)
            .semantics { liveRegion = LiveRegionMode.Polite }
            .padding(start = 16.dp, end = 8.dp, top = 10.dp, bottom = 10.dp),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(10.dp)
    ) {
        Text(data.visuals.message, Modifier.weight(1f), style = KodosiType.callout, color = colors.ink)
        data.visuals.actionLabel?.let { label ->
            KodosiTextButton(label, onClick = data::performAction)
        }
        ActionIcon(AppSymbol.CLOSE, R.string.close, data::dismiss)
    }
}

@Composable
fun KodosiDialog(
    title: String,
    close: () -> Unit,
    keys: @Composable () -> Unit,
    secure: Boolean = false,
    content: (@Composable ColumnScope.() -> Unit)? = null
) {
    val colors = KodosiTheme.colors
    val density = LocalDensity.current
    val policy = if (secure) SecureFlagPolicy.SecureOn else SecureFlagPolicy.Inherit
    Dialog(close, DialogProperties(securePolicy = policy)) {
        UndimmedOnPaper()
        CompositionLocalProvider(LocalDensity provides density, LocalContentColor provides colors.ink) {
            Column(
                Modifier.widthIn(min = 280.dp, max = 560.dp).fillMaxWidth()
                    .raised(colors, RoundedCornerShape(Radius.sheet), elevation = Elevation.FLOATING)
                    .padding(24.dp),
                verticalArrangement = Arrangement.spacedBy(16.dp)
            ) {
                Text(title, Modifier.semantics { heading() }, style = KodosiType.title)
                content?.let {
                    CompositionLocalProvider(LocalContentColor provides colors.inkMuted) {
                        ProvideTextStyle(KodosiType.body) {
                            Column(
                                Modifier.weight(1f, fill = false).fillMaxWidth().verticalScroll(rememberScrollState()),
                                verticalArrangement = Arrangement.spacedBy(12.dp),
                                content = it
                            )
                        }
                    }
                }
                FlowRow(
                    Modifier.fillMaxWidth(),
                    horizontalArrangement = Arrangement.spacedBy(8.dp, Alignment.End),
                    verticalArrangement = Arrangement.spacedBy(4.dp)
                ) { keys() }
            }
        }
    }
}

/** Asks before something happens. The dialog closes before anything follows from the answer. */
@Composable
fun ConfirmDialog(
    title: String,
    message: String,
    action: String,
    close: () -> Unit,
    destructive: Boolean = false,
    decline: () -> Unit = {},
    confirm: () -> Unit
) {
    val refuse = {
        close()
        decline()
    }
    KodosiDialog(title, refuse, keys = {
        KodosiTextButton(stringResource(R.string.cancel), onClick = refuse)
        KodosiButton(
            action,
            {
                close()
                confirm()
            },
            kind = if (destructive) ButtonKind.DANGER else ButtonKind.PRIMARY
        )
    }) { Text(message) }
}

/** Something that a person waits for: one at a time, with what went wrong. */
@Stable
class Work internal constructor(private val scope: CoroutineScope, private val didNotWork: String) {
    var busy by mutableStateOf(false)
        private set
    var failure by mutableStateOf<String?>(null)
        private set

    fun forgetFailure() {
        failure = null
    }

    /** The first step runs at once, so what it sends is what the person saw when they asked. */
    fun start(steps: suspend () -> Unit) {
        if (busy) return
        busy = true
        failure = null
        scope.launch(start = CoroutineStart.UNDISPATCHED) {
            try {
                failure = failureOf(didNotWork) { steps() }
            } finally {
                busy = false
            }
        }
    }
}

@Composable
fun rememberWork(): Work {
    val scope = rememberCoroutineScope()
    val didNotWork = stringResource(R.string.did_not_work)
    return remember { Work(scope, didNotWork) }
}

/** A dialog that does something. It stays until that worked, and says when it did not. */
@Composable
fun WorkDialog(
    title: String,
    action: String,
    work: Work,
    close: () -> Unit,
    start: () -> Unit,
    ready: Boolean = true,
    destructive: Boolean = false,
    content: @Composable ColumnScope.() -> Unit
) {
    KodosiDialog(title, { if (!work.busy) close() }, keys = {
        KodosiTextButton(stringResource(R.string.cancel), enabled = !work.busy, onClick = close)
        KodosiButton(
            action,
            start,
            kind = if (destructive) ButtonKind.DANGER else ButtonKind.PRIMARY,
            enabled = ready && !work.busy
        )
    }) {
        content()
        work.failure?.let { ErrorNote(it, Modifier.semantics { liveRegion = LiveRegionMode.Polite }) }
        if (work.busy) ProgressCaption(stringResource(R.string.working))
    }
}

@Composable
fun TextEntryDialog(
    title: String,
    label: String,
    initial: String = "",
    action: String = stringResource(R.string.save),
    allowBlank: Boolean = false,
    extra: (@Composable () -> Unit)? = null,
    close: () -> Unit,
    submit: suspend (String) -> Unit
) {
    val text = rememberTextFieldState(initial)
    val work = rememberWork()
    WorkDialog(
        title,
        action,
        work,
        close,
        start = {
            work.start {
                submit(text.text.toString())
                close()
            }
        },
        ready = allowBlank || text.text.isNotBlank()
    ) {
        KodosiField(text, label = label, enabled = !work.busy)
        extra?.invoke()
    }
}

/** What stands in a menu. Choosing an item closes the menu before anything follows from it. */
class MenuScope internal constructor(column: ColumnScope, val close: () -> Unit) : ColumnScope by column {
    @Composable
    fun Item(
        title: String,
        modifier: Modifier = Modifier,
        enabled: Boolean = true,
        danger: Boolean = false,
        detail: String? = null,
        leading: (@Composable () -> Unit)? = null,
        chosen: Boolean = false,
        choose: () -> Unit
    ) {
        val colors = KodosiTheme.colors
        val touch = rememberTouch()
        Row(
            modifier.fillMaxWidth().padding(horizontal = 6.dp)
                .background(
                    if (enabled && touch.lit) colors.ink.copy(alpha = 0.08f) else Color.Transparent,
                    RoundedCornerShape(Radius.sm)
                )
                .clickable(touch.source, null, enabled = enabled, role = Role.Button) {
                    close()
                    choose()
                }
                .defaultMinSize(minHeight = 48.dp)
                .padding(horizontal = 12.dp, vertical = 8.dp),
            horizontalArrangement = Arrangement.spacedBy(12.dp),
            verticalAlignment = Alignment.CenterVertically
        ) {
            leading?.invoke()
            Column(Modifier.weight(1f).widthIn(max = 320.dp), verticalArrangement = Arrangement.spacedBy(4.dp)) {
                Text(
                    title,
                    style = KodosiType.body,
                    color = when {
                        !enabled -> colors.inkFaint
                        danger -> colors.danger
                        else -> colors.ink
                    }
                )
                detail?.let { Text(it, style = KodosiType.footnote, color = colors.inkMuted) }
            }
            if (chosen) AppIcon(AppSymbol.CHECK, Modifier.size(13.dp), tint = colors.accentStrong)
        }
    }
}

@Composable
fun KodosiMenu(
    open: Boolean,
    close: () -> Unit,
    modifier: Modifier = Modifier,
    properties: PopupProperties = PopupProperties(focusable = true),
    content: @Composable MenuScope.() -> Unit
) {
    val colors = KodosiTheme.colors
    val shape = RoundedCornerShape(12.dp)
    val density = LocalDensity.current
    DropdownMenu(
        open,
        close,
        modifier = modifier.raised(colors, shape, fill = colors.lifted, elevation = Elevation.FLOATING),
        properties = properties,
        shape = shape,
        containerColor = colors.lifted,
        tonalElevation = 0.dp,
        shadowElevation = if (colors.paper) 0.dp else 8.dp
    ) {
        CompositionLocalProvider(LocalDensity provides density) { MenuScope(this, close).content() }
    }
}

/** A key that opens a menu. */
@Composable
fun MenuKey(
    symbol: AppSymbol,
    @StringRes label: Int,
    enabled: Boolean = true,
    face: Dp = 32.dp,
    content: @Composable MenuScope.() -> Unit
) {
    var open by remember { mutableStateOf(false) }
    Box {
        ActionIcon(symbol, label, { open = true }, enabled = enabled, open = open, face = face)
        KodosiMenu(open, { open = false }, content = content)
    }
}

private val SheetShape = RoundedCornerShape(topStart = Radius.sheet, topEnd = Radius.sheet)

/** A sheet from the bottom. While it is [busy], only its own keys close it. [content] gets what slides it away. */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun KodosiSheet(
    dismiss: () -> Unit,
    busy: Boolean = false,
    stopsHalfway: Boolean = false,
    content: @Composable ColumnScope.(close: () -> Unit) -> Unit
) {
    val colors = KodosiTheme.colors
    val scope = rememberCoroutineScope()
    val density = LocalDensity.current
    val stops = setOf(SheetValue.Hidden, SheetValue.Expanded)
    val sheet = rememberBottomSheetState(
        initialValue = SheetValue.Hidden,
        enabledValues = if (stopsHalfway) stops + SheetValue.PartiallyExpanded else stops
    )
    val close: () -> Unit = {
        scope.launch { sheet.hide() }.invokeOnCompletion { if (!sheet.isVisible) dismiss() }
    }
    val handle: @Composable () -> Unit = { BottomSheetDefaults.DragHandle() }
    ModalBottomSheet(
        onDismissRequest = { if (!busy) dismiss() },
        sheetState = sheet,
        sheetMaxWidth = 600.dp,
        sheetGesturesEnabled = !busy,
        properties = ModalBottomSheetProperties(shouldDismissOnBackPress = !busy, shouldDismissOnClickOutside = !busy),
        shape = SheetShape,
        containerColor = colors.surface,
        tonalElevation = 0.dp,
        scrimColor = if (colors.paper) Color.Transparent else BottomSheetDefaults.ScrimColor,
        dragHandle = handle.takeUnless { colors.paper },
        contentWindowInsets = { if (colors.paper) WindowInsets(0) else BottomSheetDefaults.modalWindowInsets }
    ) {
        if (!colors.paper) return@ModalBottomSheet content(close)
        Column(
            Modifier.fillMaxWidth().paperOutline(colors, SheetShape)
                .windowInsetsPadding(BottomSheetDefaults.modalWindowInsets)
        ) {
            BottomSheetDefaults.DragHandle(
                Modifier.align(Alignment.CenterHorizontally).semantics(mergeDescendants = true) {
                    if (!busy) {
                        dismiss {
                            close()
                            true
                        }
                    }
                }
            )
            CompositionLocalProvider(LocalDensity provides density) { content(close) }
        }
    }
}

@Composable
fun UndimmedOnPaper() {
    val window = (LocalView.current.parent as? DialogWindowProvider)?.window
    val paper = KodosiTheme.colors.paper
    SideEffect { if (paper) window?.setDimAmount(0f) }
}
