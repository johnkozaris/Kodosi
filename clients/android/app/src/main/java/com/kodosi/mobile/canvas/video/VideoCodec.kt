package com.kodosi.mobile.canvas.video

import android.media.MediaCodecList
import android.media.MediaFormat
import androidx.compose.ui.unit.IntSize
import com.kodosi.mobile.runtime.fields
import kotlinx.serialization.json.JsonObject

internal enum class VideoCodec(val wire: Int, val mime: String) {
    H264(0, MediaFormat.MIMETYPE_VIDEO_AVC),
    HEVC(1, MediaFormat.MIMETYPE_VIDEO_HEVC);

    companion object {
        fun of(wire: Int) = entries.firstOrNull { it.wire == wire }

        val decodable: List<JsonObject> by lazy {
            val decoders = MediaCodecList(MediaCodecList.REGULAR_CODECS).codecInfos.filter { !it.isEncoder }
            entries.mapNotNull { codec ->
                val able = decoders.filter { codec.mime in it.supportedTypes }
                if (able.isEmpty()) {
                    null
                } else {
                    fields(
                        "codec" to codec.name.lowercase(),
                        "hardware" to able.any { it.isHardwareAccelerated },
                        "detail" to true
                    )
                }
            }
        }
    }
}

/** What a decoder has to be set up for. */
internal data class VideoStream(val codec: VideoCodec, val size: IntSize)
