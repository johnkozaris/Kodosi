package com.kodosi.mobile.ui

import android.Manifest
import android.content.Context
import android.content.pm.PackageManager
import android.util.Size
import androidx.camera.compose.CameraXViewfinder
import androidx.camera.core.CameraSelector
import androidx.camera.core.ImageAnalysis
import androidx.camera.core.ImageProxy
import androidx.camera.core.SurfaceRequest
import androidx.camera.core.imageAnalysis
import androidx.camera.core.preview
import androidx.camera.core.resolutionselector.ResolutionSelector
import androidx.camera.core.resolutionselector.ResolutionStrategy
import androidx.camera.lifecycle.ProcessCameraProvider
import androidx.camera.lifecycle.awaitInstance
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.systemBarsPadding
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.dp
import androidx.compose.ui.window.Dialog
import androidx.compose.ui.window.DialogProperties
import androidx.lifecycle.compose.LocalLifecycleOwner
import com.google.zxing.BinaryBitmap
import com.google.zxing.GrayscaleLuminanceSource
import com.google.zxing.ReaderException
import com.google.zxing.common.HybridBinarizer
import com.google.zxing.qrcode.QRCodeReader
import com.kodosi.mobile.R
import com.kodosi.mobile.account.ScannedCode
import java.util.concurrent.Executors
import kotlinx.coroutines.awaitCancellation

fun canScanCodes(context: Context): Boolean = context.packageManager.hasSystemFeature(PackageManager.FEATURE_CAMERA_ANY)

data class CodeScanWords(val title: String, val hint: String, val other: String, val unavailable: String)

@Composable
fun CodeScanDialog(words: CodeScanWords, accepts: ScannedCode, found: (String) -> Unit, dismiss: () -> Unit) {
    val context = LocalContext.current
    val colors = KodosiTheme.colors
    val preferences = remember(context) { appPreferences(context) }
    var asked by remember { mutableStateOf(false) }
    val camera = rememberRuntimePermission(Manifest.permission.CAMERA, preferences)
    var failed by remember { mutableStateOf(false) }
    var otherCode by remember { mutableStateOf(false) }
    var done by remember { mutableStateOf(false) }
    LaunchedEffect(Unit) {
        if (!camera.permanentlyDenied) camera.request { asked = true }
    }

    fun read(code: String) {
        if (done) return
        if (ScannedCode.of(code) == accepts) {
            done = true
            found(code)
        } else {
            otherCode = true
        }
    }

    Dialog(dismiss, DialogProperties(usePlatformDefaultWidth = false, decorFitsSystemWindows = false)) {
        Column(
            Modifier.fillMaxSize().background(colors.surface).systemBarsPadding().padding(16.dp),
            verticalArrangement = Arrangement.spacedBy(16.dp)
        ) {
            Row(verticalAlignment = Alignment.CenterVertically) {
                Text(
                    words.title,
                    style = KodosiType.headline,
                    color = colors.ink,
                    modifier = Modifier.weight(1f).semantics { heading() }
                )
                ActionIcon(AppSymbol.CLOSE, R.string.close, dismiss)
            }
            when {
                !camera.granted && (asked || camera.permanentlyDenied) ->
                    CameraOff(camera, Modifier.fillMaxWidth().weight(1f))

                failed -> ErrorNote(words.unavailable, Modifier.fillMaxWidth())

                else -> {
                    val frame = Modifier.clip(RoundedCornerShape(Radius.xl)).background(DarkColors.terminal)
                    Box(Modifier.fillMaxWidth().weight(1f).then(frame)) {
                        if (camera.granted) CameraReader(::read, { failed = true }, Modifier.fillMaxSize())
                    }
                    if (otherCode) {
                        ErrorNote(words.other, Modifier.fillMaxWidth())
                    } else {
                        Text(
                            words.hint,
                            style = KodosiType.callout,
                            color = colors.inkMuted,
                            textAlign = TextAlign.Center,
                            modifier = Modifier.fillMaxWidth()
                        )
                    }
                }
            }
        }
    }
}

@Composable
private fun CameraOff(camera: RuntimePermission, modifier: Modifier) {
    val explain = camera.shouldExplain
    Column(
        modifier,
        verticalArrangement = Arrangement.spacedBy(16.dp, Alignment.CenterVertically),
        horizontalAlignment = Alignment.CenterHorizontally
    ) {
        Text(
            stringResource(if (explain) R.string.camera_rationale else R.string.camera_off),
            style = KodosiType.body,
            color = KodosiTheme.colors.ink,
            textAlign = TextAlign.Center
        )
        KodosiButton(
            stringResource(if (explain) R.string.allow_camera else R.string.open_settings),
            { camera.request(opensSettings = true) }
        )
    }
}

@Composable
private fun CameraReader(read: (String) -> Unit, failed: () -> Unit, modifier: Modifier) {
    val context = LocalContext.current
    val owner = LocalLifecycleOwner.current
    val reading by rememberUpdatedState(read)
    val failing by rememberUpdatedState(failed)
    var request by remember { mutableStateOf<SurfaceRequest?>(null) }
    LaunchedEffect(owner) {
        val provider = runCatching { ProcessCameraProvider.awaitInstance(context) }.getOrNull()
        val selector = listOf(CameraSelector.DEFAULT_BACK_CAMERA, CameraSelector.DEFAULT_FRONT_CAMERA)
            .firstOrNull { provider?.hasCamera(it) == true }
        if (provider == null || selector == null) {
            failing()
            return@LaunchedEffect
        }
        val main = context.mainExecutor
        val decoding = Executors.newSingleThreadExecutor()
        val reader = QrReader()
        val preview = preview {}.apply { setSurfaceProvider { request = it } }
        val analysis = imageAnalysis {
            backpressureStrategy = ImageAnalysis.STRATEGY_KEEP_ONLY_LATEST
            resolutionSelector = ResolutionSelector.Builder()
                .setResolutionStrategy(
                    ResolutionStrategy(Size(1280, 720), ResolutionStrategy.FALLBACK_RULE_CLOSEST_HIGHER_THEN_LOWER)
                )
                .build()
        }.apply {
            setAnalyzer(decoding) { image ->
                image.use(reader::read)?.let { code -> main.execute { reading(code) } }
            }
        }
        try {
            provider.bindToLifecycle(owner, selector, preview, analysis)
            awaitCancellation()
        } catch (failure: IllegalArgumentException) {
            failing()
        } catch (failure: IllegalStateException) {
            failing()
        } finally {
            provider.unbind(preview, analysis)
            analysis.clearAnalyzer()
            decoding.shutdown()
        }
    }
    request?.let { CameraXViewfinder(surfaceRequest = it, modifier = modifier) }
}

/** Only the camera's single decoding thread uses this buffer. ZXing reads it in place. */
private class QrReader {
    private val reader = QRCodeReader()
    private var pixels = ByteArray(0)

    fun read(image: ImageProxy): String? {
        val plane = image.planes.firstOrNull() ?: return null
        val width = image.width
        val height = image.height
        val stride = plane.rowStride
        val buffer = plane.buffer
        if (width <= 0 || height <= 0 || plane.pixelStride != 1 || stride < width) return null
        // CameraX may omit the padding after the last row.
        if ((height - 1L) * stride + width > buffer.remaining()) return null
        if (pixels.size != width * height) pixels = ByteArray(width * height)
        val start = buffer.position()
        if (stride == width) {
            buffer.get(start, pixels)
        } else {
            repeat(height) { row ->
                buffer.get(start + row * stride, pixels, row * width, width)
            }
        }
        val source = GrayscaleLuminanceSource(width, height, pixels)
        return try {
            reader.decode(BinaryBitmap(HybridBinarizer(source))).text
        } catch (_: ReaderException) {
            null
        }
    }
}
