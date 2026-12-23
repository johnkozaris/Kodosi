package com.kodosi.mobile.ui

import androidx.compose.animation.AnimatedVisibility
import androidx.compose.animation.AnimatedVisibilityScope
import androidx.compose.animation.SharedTransitionLayout
import androidx.compose.animation.SharedTransitionScope
import androidx.compose.animation.expandVertically
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.animation.shrinkVertically
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.IntrinsicSize
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.WindowInsetsSides
import androidx.compose.foundation.layout.add
import androidx.compose.foundation.layout.consumeWindowInsets
import androidx.compose.foundation.layout.defaultMinSize
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.layout.navigationBars
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.only
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.statusBarsPadding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.layout.wrapContentSize
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.selection.selectable
import androidx.compose.foundation.selection.selectableGroup
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Text
import androidx.compose.material3.adaptive.navigationsuite.NavigationSuiteScaffoldLayout
import androidx.compose.material3.adaptive.navigationsuite.NavigationSuiteType
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.Stable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.input.nestedscroll.NestedScrollConnection
import androidx.compose.ui.input.nestedscroll.NestedScrollSource
import androidx.compose.ui.input.nestedscroll.nestedScroll
import androidx.compose.ui.layout.onSizeChanged
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.stateDescription
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.IntSize
import androidx.compose.ui.unit.Velocity
import androidx.compose.ui.unit.dp
import com.kodosi.mobile.R

data class NavigationItem(val title: String, val symbol: AppSymbol, val count: Int = 0)

/** The bar shrinks to the place in view while a person reads on. It comes back when they scroll up or reach the end. */
@Stable
private class ShrinkingBar(private val reach: Float) : NestedScrollConnection {
    var shrunk by mutableStateOf(false)
    private var heldAtEnd = false
    private var run = 0f

    fun reset() {
        shrunk = false
        heldAtEnd = false
        run = 0f
    }

    private fun reachedEnd() {
        run = 0f
        heldAtEnd = true
        shrunk = false
    }

    override fun onPostScroll(consumed: Offset, available: Offset, source: NestedScrollSource): Offset {
        if (source != NestedScrollSource.UserInput) return Offset.Zero
        if (available.y < 0f) {
            reachedEnd()
        } else if (consumed.y != 0f) {
            if (consumed.y > 0f) heldAtEnd = false
            run = if (run * consumed.y < 0) consumed.y else run + consumed.y
            if (run < -reach && !heldAtEnd) shrunk = true
            if (run > reach) shrunk = false
        }
        return Offset.Zero
    }

    override suspend fun onPostFling(consumed: Velocity, available: Velocity): Velocity {
        if (available.y < 0f) reachedEnd()
        return Velocity.Zero
    }
}

private val ShrinkReach = 24.dp

/** The places around a page. [selection] is negative for a place without a key, which [keyless] then names. */
@Composable
fun PlacesFrame(
    items: List<NavigationItem>,
    selection: Int,
    keyless: NavigationItem,
    layout: NavigationSuiteType,
    page: Any,
    edgeToEdge: Boolean,
    select: (Int) -> Unit,
    content: @Composable () -> Unit
) {
    val colors = KodosiTheme.colors
    val reach = with(LocalDensity.current) { ShrinkReach.toPx() }
    val bar = remember(reach) { ShrinkingBar(reach) }
    LaunchedEffect(page, layout) { bar.reset() }
    var barHeight by remember { mutableIntStateOf(0) }
    val fading = fade<Float>()
    val resizing = fade<IntSize>()
    val around = when (layout) {
        NavigationSuiteType.NavigationRail -> {
            val shape = RoundedCornerShape(18.dp)
            Modifier.statusBarsPadding().padding(top = 8.dp, end = 8.dp, bottom = 8.dp)
                .raised(colors, shape, fill = colors.surface).clip(shape).navigationBarsPadding().imePadding()
        }

        NavigationSuiteType.NavigationBar -> {
            val taken = WindowInsets.navigationBars.only(WindowInsetsSides.Bottom).add(WindowInsets(bottom = barHeight))
            Modifier.background(colors.surface).consumeWindowInsets(taken)
                .then(if (colors.paper) Modifier else Modifier.nestedScroll(bar))
        }

        else -> Modifier.background(colors.surface)
            .then(if (edgeToEdge) Modifier else Modifier.navigationBarsPadding().imePadding())
    }
    SharedTransitionLayout {
        Box(Modifier.fillMaxSize()) {
            NavigationSuiteScaffoldLayout(
                navigationSuiteType = layout,
                navigationSuite = {
                    if (layout == NavigationSuiteType.NavigationRail) PlacesRail(items, selection, select)
                    if (layout == NavigationSuiteType.NavigationBar) {
                        Column(Modifier.navigationBarsPadding().onSizeChanged { barHeight = it.height }) {
                            AnimatedVisibility(
                                !bar.shrunk,
                                enter = expandVertically(resizing) + fadeIn(fading),
                                exit = shrinkVertically(resizing) + fadeOut(fading),
                                label = "bar"
                            ) {
                                PlacesBar(items, selection, this, select)
                            }
                        }
                    }
                }
            ) {
                Box(Modifier.fillMaxSize().then(around)) { content() }
            }
            AnimatedVisibility(
                bar.shrunk && layout == NavigationSuiteType.NavigationBar,
                Modifier.align(Alignment.BottomStart).navigationBarsPadding().padding(start = 16.dp, bottom = 8.dp),
                enter = fadeIn(fading),
                exit = fadeOut(fading),
                label = "shrunk bar"
            ) {
                ShrunkBar(items.getOrNull(selection) ?: keyless, this) { bar.shrunk = false }
            }
        }
    }
}

@Composable
private fun PlacesRail(items: List<NavigationItem>, selection: Int, select: (Int) -> Unit) {
    Column(
        Modifier.widthIn(min = 88.dp, max = 160.dp).width(IntrinsicSize.Max)
            .fillMaxHeight().verticalScroll(rememberScrollState())
            .statusBarsPadding().navigationBarsPadding().padding(vertical = 20.dp)
            .selectableGroup(),
        verticalArrangement = Arrangement.spacedBy(8.dp),
        horizontalAlignment = Alignment.CenterHorizontally
    ) {
        items.forEachIndexed { index, item ->
            PlaceKey(item, index == selection, named = true, Modifier.fillMaxWidth().padding(horizontal = 6.dp)) {
                select(index)
            }
        }
    }
}

@Composable
private fun SharedTransitionScope.PlacesBar(
    items: List<NavigationItem>,
    selection: Int,
    visibility: AnimatedVisibilityScope,
    select: (Int) -> Unit
) {
    Row(
        Modifier.fillMaxWidth().selectableGroup().padding(horizontal = 8.dp, vertical = 4.dp),
        verticalAlignment = Alignment.CenterVertically
    ) {
        items.forEachIndexed { index, item ->
            // A place without a key lies behind the last one.
            val selected = index == selection || (selection < 0 && index == items.lastIndex)
            val mark = if (index == selection) {
                Modifier.sharedElement(rememberSharedContentState(PLACE_IN_VIEW), visibility)
            } else {
                Modifier
            }
            PlaceKey(item, selected, named = false, Modifier.weight(1f), mark) { select(index) }
        }
    }
}

@Composable
private fun SharedTransitionScope.ShrunkBar(
    item: NavigationItem,
    visibility: AnimatedVisibilityScope,
    open: () -> Unit
) {
    val colors = KodosiTheme.colors
    Box(
        Modifier.size(52.dp).raised(colors, CircleShape, elevation = Elevation.LIFTED).clip(CircleShape)
            .clickable(role = Role.Button, onClickLabel = stringResource(R.string.show_places), onClick = open)
            .semantics {
                contentDescription = item.title
                if (item.count > 0) stateDescription = item.count.toString()
            },
        contentAlignment = Alignment.Center
    ) {
        PlaceMark(item, selected = true, Modifier.sharedElement(rememberSharedContentState(PLACE_IN_VIEW), visibility))
    }
}

private const val PLACE_IN_VIEW = "place in view"

@Composable
private fun PlaceKey(
    item: NavigationItem,
    selected: Boolean,
    named: Boolean,
    modifier: Modifier,
    mark: Modifier = Modifier,
    onClick: () -> Unit
) {
    val colors = KodosiTheme.colors
    val touch = rememberTouch()
    Column(
        modifier.defaultMinSize(minHeight = if (named) 56.dp else 48.dp)
            .background(
                if (touch.lit) colors.ink.copy(alpha = 0.07f) else Color.Transparent,
                RoundedCornerShape(Radius.md)
            )
            .selectable(selected, touch.source, null, role = Role.Tab, onClick = onClick)
            .semantics {
                if (!named) contentDescription = item.title
                if (item.count > 0) stateDescription = item.count.toString()
            }
            .padding(horizontal = 4.dp, vertical = 6.dp),
        horizontalAlignment = Alignment.CenterHorizontally,
        verticalArrangement = Arrangement.spacedBy(3.dp, Alignment.CenterVertically)
    ) {
        PlaceMark(item, selected, mark)
        if (named) {
            Text(
                item.title,
                style = KodosiType.caption,
                color = if (selected) colors.accentStrong else colors.inkMuted,
                textAlign = TextAlign.Center,
                maxLines = 1,
                softWrap = false,
                overflow = TextOverflow.Ellipsis
            )
        }
    }
}

@Composable
private fun PlaceMark(item: NavigationItem, selected: Boolean, modifier: Modifier = Modifier) {
    val colors = KodosiTheme.colors
    Box(modifier.size(22.dp)) {
        AppIcon(
            item.symbol,
            Modifier.matchParentSize(),
            tint = if (selected) colors.accentStrong else colors.inkMuted
        )
        if (item.count > 0) {
            Box(
                Modifier.matchParentSize().wrapContentSize(Alignment.TopStart, unbounded = true)
                    .offset(x = 16.dp, y = (-5).dp).clearAndSetSemantics {}
            ) { CountBadge(item.count) }
        }
    }
}

@Composable
fun CountBadge(count: Int, modifier: Modifier = Modifier) {
    val colors = KodosiTheme.colors
    Text(
        if (count > 99) "99+" else count.toString(),
        modifier.background(colors.accent, RoundedCornerShape(50)).defaultMinSize(17.dp, 17.dp)
            .padding(horizontal = 5.dp),
        style = KodosiType.caption,
        color = colors.onAccent,
        textAlign = TextAlign.Center
    )
}

@Composable
fun PageHeader(
    title: String,
    back: (() -> Unit)? = null,
    titleContent: (@Composable () -> Unit)? = null,
    actions: @Composable () -> Unit = {}
) {
    val colors = KodosiTheme.colors
    if (back == null) {
        Row(
            Modifier.fillMaxWidth().statusBarsPadding().padding(start = 16.dp, end = 12.dp),
            verticalAlignment = Alignment.CenterVertically
        ) {
            OneLine(
                title,
                KodosiType.large,
                colors.ink,
                Modifier.weight(1f).padding(top = 24.dp, bottom = 14.dp).semantics { heading() }
            )
            actions()
        }
        return
    }
    Row(
        Modifier.fillMaxWidth().statusBarsPadding().defaultMinSize(minHeight = 56.dp).padding(horizontal = 12.dp),
        verticalAlignment = Alignment.CenterVertically
    ) {
        ActionIcon(AppSymbol.BACK, R.string.back, back)
        Box(Modifier.weight(1f).padding(start = 12.dp)) {
            if (titleContent != null) {
                titleContent()
            } else {
                OneLine(title, KodosiType.headline, colors.ink, Modifier.semantics { heading() })
            }
        }
        actions()
    }
}
