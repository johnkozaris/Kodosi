package com.kodosi.mobile.ui

import androidx.compose.foundation.Canvas
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.BasicText
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.remember
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.shadow
import androidx.compose.ui.geometry.CornerRadius
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.SolidColor
import androidx.compose.ui.graphics.lerp
import androidx.compose.ui.layout.layout
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.font.Font
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.unit.Constraints
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import com.kodosi.mobile.R
import com.kodosi.mobile.people.Person

@Composable
fun PersonAvatar(name: String, id: String = name, size: Dp = 28.dp, own: Boolean = false) {
    val colors = KodosiTheme.colors
    val color = if (own) colors.accent else personTint(id)
    val initials = remember(name) {
        name.split(" ").filter {
            it.isNotBlank()
        }.take(2).mapNotNull { it.firstOrNull() }.joinToString("").uppercase().ifEmpty { "·" }
    }
    Box(
        Modifier.size(size).background(
            if (colors.paper) {
                SolidColor(color)
            } else {
                Brush.linearGradient(
                    listOf(
                        lerp(color, Color.White, 0.18f),
                        color,
                        lerp(color, Color.Black, 0.16f)
                    )
                )
            },
            CircleShape
        ),
        contentAlignment = Alignment.Center
    ) {
        BasicText(
            initials,
            Modifier.layout { measurable, constraints ->
                val letters = measurable.measure(Constraints())
                val fit = minOf(1f, constraints.maxWidth * INITIALS_WIDTH / letters.width)
                layout(constraints.maxWidth, constraints.maxHeight) {
                    letters.placeWithLayer(
                        (constraints.maxWidth - letters.width) / 2,
                        (constraints.maxHeight - letters.height) / 2
                    ) {
                        scaleX = fit
                        scaleY = fit
                    }
                }
            },
            style = TextStyle(
                color = if (own) colors.onAccent else Color.White,
                fontFamily = KodosiLetters,
                fontSize = with(LocalDensity.current) { (size * (INITIAL_HEIGHT / KODOSI_CAP_HEIGHT)).toSp() }
            ),
            softWrap = false,
            maxLines = 1
        )
    }
}

private val KodosiLetters = FontFamily(Font(R.font.kodosi_nf_heavy))

private const val KODOSI_CAP_HEIGHT = 0.7f

private const val INITIAL_HEIGHT = 0.31f

private const val INITIALS_WIDTH = 0.7f

@Composable
fun ProjectMark(id: String, size: Dp = 38.dp) {
    val colors = KodosiTheme.colors
    val tint = projectTint(id)
    val seed = identityHash(id)
    val shape = RoundedCornerShape(size * 0.3f)
    Canvas(
        Modifier.size(
            size
        ).shadow(size * 0.1f, shape, ambientColor = colors.shadow, spotColor = colors.shadow).background(
            if (colors.paper) {
                SolidColor(tint)
            } else {
                Brush.linearGradient(
                    listOf(
                        lerp(tint, Color.White, 0.16f),
                        lerp(tint, Color.Black, 0.08f),
                        lerp(tint, Color.Black, 0.34f)
                    )
                )
            },
            shape
        )
    ) {
        val gap = this.size.width * 0.07f
        val inset = this.size.width * 0.2f
        val tile = (this.size.width - inset * 2 - gap) / 2
        for (y in 0..1) {
            for (x in 0..1) {
                val lit = ((seed shr (y * 2 + x + 3)) and 1uL) == 1uL || y * 2 + x == (seed % 4uL).toInt()
                drawRoundRect(
                    Color.White.copy(alpha = if (lit) 0.92f else 0.28f),
                    Offset(inset + x * (tile + gap), inset + y * (tile + gap)),
                    Size(tile, tile),
                    CornerRadius(tile * 0.28f)
                )
            }
        }
    }
}

/** People beside each other, each a little over the one before. The rest is a number. */
@Composable
fun AvatarStack(
    people: List<Person>,
    size: Dp,
    ring: Color,
    limit: Int = 3,
    own: String? = null,
    words: String = people.joinToString { it.name }
) {
    val colors = KodosiTheme.colors
    val face = Modifier.background(ring, CircleShape).padding(2.dp)
    // One more face takes the room of its number.
    val shown = people.take(if (people.size == limit + 1) people.size else limit)
    val more = people.size - shown.size
    Row(
        Modifier.clearAndSetSemantics { contentDescription = words },
        horizontalArrangement = Arrangement.spacedBy(-(size * 0.1f + 4.dp))
    ) {
        shown.forEach { person ->
            Box(face) { PersonAvatar(person.name, person.userId, size, own = person.userId == own) }
        }
        if (more > 0) {
            Box(face.size(size).background(colors.well, CircleShape), contentAlignment = Alignment.Center) {
                Text("+$more", style = KodosiType.caption, color = colors.inkMuted)
            }
        }
    }
}

/** The sign at the picture of a session that others can use, in the colour of its project. */
@Composable
fun ShareBadge(project: String?, modifier: Modifier = Modifier) {
    val colors = KodosiTheme.colors
    Box(
        modifier
            .background(colors.raised, RoundedCornerShape(4.dp))
            .padding(2.dp)
            .size(8.dp)
            .background(project?.let(::projectTint) ?: colors.inkFaint, RoundedCornerShape(2.5.dp))
    )
}

internal fun identityHash(text: String): ULong {
    var hash = 0xCBF29CE484222325uL
    for (byte in text.encodeToByteArray()) {
        hash = (hash xor byte.toUByte().toULong()) * 0x100000001B3uL
    }
    return hash
}

private val personColors = listOf(
    Color(0xFF3C8DB5),
    Color(0xFF8573D1),
    Color(0xFF2F92A3),
    Color(0xFFC2659A),
    Color(0xFFB58428),
    Color(0xFFB362B6),
    Color(0xFF607FCC)
)

private val projectColors = listOf(
    Color(0xFFD98A5F),
    Color(0xFFD9A441),
    Color(0xFFC96F7E),
    Color(0xFF8C7BD1),
    Color(0xFF4F9BB0),
    Color(0xFFB8743C),
    Color(0xFFA86AAE)
)

internal fun personTint(id: String): Color = personColors[(identityHash(id) % personColors.size.toULong()).toInt()]

internal fun projectTint(id: String): Color = projectColors[(identityHash(id) % projectColors.size.toULong()).toInt()]
