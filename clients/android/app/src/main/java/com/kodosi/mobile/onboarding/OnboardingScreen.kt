package com.kodosi.mobile.onboarding

import androidx.annotation.StringRes
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.safeDrawingPadding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.relocation.BringIntoViewRequester
import androidx.compose.foundation.relocation.bringIntoViewRequester
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.BasicSecureTextField
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.text.input.TextFieldState
import androidx.compose.foundation.text.input.TextObfuscationMode
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.SideEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.runtime.withFrameNanos
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.SolidColor
import androidx.compose.ui.hapticfeedback.HapticFeedbackType
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.LocalHapticFeedback
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.input.KeyboardCapitalization
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import com.kodosi.mobile.R
import com.kodosi.mobile.account.AccountStore
import com.kodosi.mobile.account.ScannedCode
import com.kodosi.mobile.account.SignIn
import com.kodosi.mobile.notes.NotesKey
import com.kodosi.mobile.sessions.AgentKind
import com.kodosi.mobile.ui.AgentMark
import com.kodosi.mobile.ui.AppIcon
import com.kodosi.mobile.ui.AppSymbol
import com.kodosi.mobile.ui.ButtonKind
import com.kodosi.mobile.ui.ButtonSize
import com.kodosi.mobile.ui.CodeScanDialog
import com.kodosi.mobile.ui.CodeScanWords
import com.kodosi.mobile.ui.ConfirmDialog
import com.kodosi.mobile.ui.ErrorNote
import com.kodosi.mobile.ui.Fading
import com.kodosi.mobile.ui.KodosiButton
import com.kodosi.mobile.ui.KodosiTheme
import com.kodosi.mobile.ui.KodosiType
import com.kodosi.mobile.ui.MarkActivity
import com.kodosi.mobile.ui.ProgressCaption
import com.kodosi.mobile.ui.ProjectMark
import com.kodosi.mobile.ui.Radius
import com.kodosi.mobile.ui.ScanCode
import com.kodosi.mobile.ui.ScanCodeCard
import com.kodosi.mobile.ui.Still
import com.kodosi.mobile.ui.Unfolding
import com.kodosi.mobile.ui.Wordmark
import com.kodosi.mobile.ui.canScanCodes
import com.kodosi.mobile.ui.fade
import com.kodosi.mobile.ui.raised
import com.kodosi.mobile.ui.well
import java.text.DateFormat
import java.util.Date

@Composable
fun OnboardingScreen(account: AccountStore, openSignIn: (String) -> Unit, notes: (() -> Unit)?) {
    val state by account.state.collectAsStateWithLifecycle()
    val haptics = LocalHapticFeedback.current
    // The last step stays while the page leaves.
    var last by remember { mutableStateOf(SignIn()) }
    SideEffect(state.signIn) { if (!state.isReady) last = state.signIn }
    val shownSignIn = if (state.isReady) last else state.signIn
    val page = state.signIn.address
    SideEffect(page) { if (page != null && account.opens(page)) openSignIn(page) }
    SideEffect(shownSignIn.message) {
        if (shownSignIn.message != null) haptics.performHapticFeedback(HapticFeedbackType.Reject)
    }
    Box(
        contentAlignment = Alignment.Center,
        modifier = Modifier.fillMaxSize().safeDrawingPadding().imePadding().verticalScroll(rememberScrollState())
    ) {
        Column(
            horizontalAlignment = Alignment.CenterHorizontally,
            verticalArrangement = Arrangement.spacedBy(32.dp),
            modifier = Modifier.widthIn(max = 440.dp).padding(horizontal = 24.dp, vertical = 32.dp)
        ) {
            Stacked(0.dp) {
                Wordmark(height = 30.dp)
                Unfolding(shownSignIn.underWay && shownSignIn.done > 0) {
                    SignInTrack(shownSignIn.done, Modifier.padding(top = 32.dp))
                }
            }
            Fading(shownSignIn, align = Alignment.Center, sizing = fade(), key = ::stageKey) { signIn ->
                when (stageKey(signIn)) {
                    "browser" -> Stacked(22.dp) {
                        ProgressCaption(stringResource(R.string.waiting_for_sign_in_page))
                        CancelKey(R.string.cancel, account::cancelSignIn)
                    }

                    "finishing" -> ProgressCaption(stringResource(R.string.signing_in))

                    "trust" -> key(state.userId) { TrustThisPhone(account, signIn) }

                    else -> Welcome(account, signIn.message, starting = signIn.step == SignIn.Step.OPENING, notes)
                }
            }
        }
    }
}

private fun stageKey(signIn: SignIn): String = when (signIn.step) {
    SignIn.Step.RESTORING, SignIn.Step.SIGNED_OUT, SignIn.Step.OPENING, SignIn.Step.READY -> "welcome"
    SignIn.Step.BROWSER -> "browser"
    SignIn.Step.FINISHING -> "finishing"
    else -> "trust"
}

/** One thing below the other, in the middle of the page. */
@Composable
private fun Stacked(gap: Dp, content: @Composable ColumnScope.() -> Unit) {
    Column(Modifier, Arrangement.spacedBy(gap), Alignment.CenterHorizontally, content)
}

@Composable
private fun Heading(@StringRes title: Int, @StringRes message: Int, style: TextStyle) {
    Stacked(12.dp) {
        Text(stringResource(title), style = style, color = KodosiTheme.colors.ink, textAlign = TextAlign.Center)
        Explanation(stringResource(message))
    }
}

@Composable
private fun Explanation(words: String) {
    Text(words, style = KodosiType.callout, color = KodosiTheme.colors.inkMuted, textAlign = TextAlign.Center)
}

@Composable
private fun CancelKey(@StringRes title: Int, cancel: () -> Unit) {
    KodosiButton(stringResource(title), cancel, kind = ButtonKind.GHOST)
}

@Composable
private fun WideKey(@StringRes title: Int, kind: ButtonKind = ButtonKind.PRIMARY, onClick: () -> Unit) {
    KodosiButton(
        stringResource(title),
        onClick,
        Modifier.fillMaxWidth(),
        kind = kind,
        size = ButtonSize.LARGE,
        maxLines = Int.MAX_VALUE
    )
}

@Composable
private fun Welcome(account: AccountStore, failure: String?, starting: Boolean, notes: (() -> Unit)?) {
    val colors = KodosiTheme.colors
    Stacked(28.dp) {
        Heading(R.string.welcome_title, R.string.welcome_message, KodosiType.large)
        Column(
            verticalArrangement = Arrangement.spacedBy(16.dp),
            modifier = Modifier.fillMaxWidth().raised(colors, RoundedCornerShape(Radius.xl)).padding(20.dp)
        ) {
            Feature(stringResource(R.string.feature_follow_title), stringResource(R.string.feature_follow_detail)) {
                Still { AgentMark(AgentKind.CLAUDE, 34.dp, activity = MarkActivity.WORKING) }
            }
            Feature(stringResource(R.string.feature_answer_title), stringResource(R.string.feature_answer_detail)) {
                AgentMark(AgentKind.CODEX, 34.dp)
            }
            Feature(stringResource(R.string.feature_projects_title), stringResource(R.string.feature_projects_detail)) {
                ProjectMark("kodosi-room", 34.dp)
            }
        }
        val retry = remember { BringIntoViewRequester() }
        Column(Modifier.bringIntoViewRequester(retry), horizontalAlignment = Alignment.CenterHorizontally) {
            KodosiButton(
                stringResource(if (starting) R.string.opening_sign_in else R.string.sign_in),
                onClick = account::signIn,
                size = ButtonSize.LARGE,
                enabled = !starting,
                modifier = Modifier.fillMaxWidth()
            )
            val twoLines = with(LocalDensity.current) { KodosiType.footnote.lineHeight.toDp() * 2 }
            Box(Modifier.padding(top = 12.dp).heightIn(min = twoLines + 20.dp), Alignment.TopCenter) {
                if (failure != null) {
                    ErrorNote(failure, Modifier.fillMaxWidth().semantics { liveRegion = LiveRegionMode.Polite })
                    LaunchedEffect(failure) {
                        withFrameNanos {}
                        retry.bringIntoView()
                    }
                } else {
                    Row(verticalAlignment = Alignment.CenterVertically) {
                        AppIcon(AppSymbol.LOCK, Modifier.size(12.dp), tint = colors.inkFaint, solid = true)
                        Spacer(Modifier.width(5.dp))
                        Text(
                            stringResource(R.string.encrypted_end_to_end),
                            style = KodosiType.caption,
                            color = colors.inkFaint
                        )
                    }
                }
            }
        }
        notes?.let { NotesKey(it) }
    }
}

@Composable
private fun Feature(title: String, detail: String, mark: @Composable () -> Unit) {
    val colors = KodosiTheme.colors
    Row(verticalAlignment = Alignment.CenterVertically) {
        Box(Modifier.size(40.dp), contentAlignment = Alignment.CenterStart) { mark() }
        Spacer(Modifier.width(14.dp))
        Column(verticalArrangement = Arrangement.spacedBy(2.dp)) {
            Text(title, style = KodosiType.headline, color = colors.ink)
            Text(detail, style = KodosiType.footnote, color = colors.inkMuted)
        }
    }
}

@Composable
private fun TrustThisPhone(account: AccountStore, signIn: SignIn) {
    var confirmingReset by remember { mutableStateOf(false) }
    // The key stays while it is checked, so a person who mistyped one character corrects only that one.
    var recovers by remember { mutableStateOf(false) }
    val key = remember { TextFieldState() }
    Stacked(24.dp) {
        Heading(R.string.trust_title, R.string.trust_message, KodosiType.title)
        when (signIn.step) {
            SignIn.Step.ASKING -> ProgressCaption(stringResource(R.string.asking_other_devices))

            SignIn.Step.SHOWING_CODE -> Stacked(18.dp) {
                Explanation(stringResource(R.string.approval_instructions))
                if (signIn.qr.isNotEmpty()) {
                    val description = stringResource(R.string.device_code_description)
                    ScanCodeCard(Modifier.widthIn(max = 200.dp).fillMaxWidth()) { ScanCode(signIn.qr, description) }
                }
                VerificationCode(signIn.code.orEmpty())
                ProgressCaption(stringResource(R.string.waiting_for_approval))
                CancelKey(R.string.cancel_request, account::cancelDeviceApproval)
            }

            SignIn.Step.JOINING -> Stacked(14.dp) {
                ProgressCaption(stringResource(R.string.waiting_for_computer))
                CancelKey(R.string.cancel_request, account::cancelDeviceApproval)
            }

            SignIn.Step.RECOVERING -> ProgressCaption(stringResource(R.string.checking_recovery_key))

            SignIn.Step.STARTING_FRESH -> ProgressCaption(stringResource(R.string.starting_fresh))

            SignIn.Step.WAITING -> signIn.reset?.let { reset ->
                Stacked(14.dp) {
                    Problem(signIn.message)
                    val ready = DateFormat.getDateTimeInstance().format(Date(reset.readyAtMs))
                    Explanation(stringResource(R.string.start_fresh_wait, ready))
                    KodosiButton(stringResource(R.string.start_fresh), account::startFresh, enabled = reset.ready)
                    CancelKey(R.string.do_not_start_fresh, account::stopReset)
                }
            }

            else -> Stacked(12.dp) {
                Problem(signIn.message)
                TrustChoices(account, key.takeIf { recovers }, recover = { recovers = true }) { confirmingReset = true }
            }
        }
    }
    if (confirmingReset) {
        ConfirmDialog(
            stringResource(R.string.start_fresh_title),
            stringResource(R.string.start_fresh_message),
            stringResource(R.string.start_fresh),
            { confirmingReset = false },
            destructive = true,
            confirm = account::startFresh
        )
    }
}

@Composable
private fun Problem(message: String?) {
    if (message != null) ErrorNote(message, Modifier.fillMaxWidth().semantics { liveRegion = LiveRegionMode.Polite })
}

@Composable
private fun TrustChoices(account: AccountStore, key: TextFieldState?, recover: () -> Unit, reset: () -> Unit) {
    val context = LocalContext.current
    val camera = remember(context) { canScanCodes(context) }
    var scanning by remember { mutableStateOf(false) }
    Stacked(12.dp) {
        if (camera) WideKey(R.string.scan_computer_code) { scanning = true }
        WideKey(
            R.string.approve_from_another_device,
            if (camera) ButtonKind.SECONDARY else ButtonKind.PRIMARY,
            account::requestDeviceApproval
        )
        if (key != null) {
            RecoveryKeyField(key, account::useRecoveryKey)
        } else {
            WideKey(R.string.use_recovery_key, ButtonKind.SECONDARY, recover)
        }
        KodosiButton(
            stringResource(R.string.no_other_device),
            onClick = reset,
            kind = ButtonKind.GHOST,
            maxLines = Int.MAX_VALUE
        )
        KodosiButton(stringResource(R.string.sign_in_again), account::restartSignIn, kind = ButtonKind.GHOST)
    }
    if (scanning) {
        CodeScanDialog(
            CodeScanWords(
                title = stringResource(R.string.scan_code),
                hint = stringResource(R.string.point_at_computer_code),
                other = stringResource(R.string.not_an_add_device_code),
                unavailable = stringResource(R.string.code_scanner_unavailable)
            ),
            accepts = ScannedCode.JOIN,
            found = { code ->
                scanning = false
                account.joinDevice(code)
            },
            dismiss = { scanning = false }
        )
    }
}

@Composable
private fun RecoveryKeyField(key: TextFieldState, recover: (String) -> Unit) {
    val colors = KodosiTheme.colors
    val label = stringResource(R.string.recovery_key)
    Column(verticalArrangement = Arrangement.spacedBy(12.dp)) {
        BasicSecureTextField(
            state = key,
            textObfuscationMode = TextObfuscationMode.Visible,
            textStyle = KodosiType.callout.copy(fontFamily = FontFamily.Monospace, color = colors.ink),
            cursorBrush = SolidColor(colors.accent),
            keyboardOptions = KeyboardOptions(
                capitalization = KeyboardCapitalization.Characters,
                autoCorrectEnabled = false,
                keyboardType = KeyboardType.Password,
                imeAction = ImeAction.Go
            ),
            onKeyboardAction = { if (key.text.isNotBlank()) recover(key.text.toString()) },
            modifier = Modifier.fillMaxWidth().well(colors).padding(14.dp).semantics { contentDescription = label },
            decorator = { input ->
                Box {
                    if (key.text.isEmpty()) Text(label, style = KodosiType.callout, color = colors.inkMuted)
                    input()
                }
            }
        )
        KodosiButton(
            stringResource(R.string.approve),
            onClick = { recover(key.text.toString()) },
            enabled = key.text.isNotBlank()
        )
    }
}

@Composable
private fun VerificationCode(code: String) {
    val colors = KodosiTheme.colors
    Text(
        code,
        style = KodosiType.title.copy(fontFamily = FontFamily.Monospace),
        color = colors.ink,
        modifier = Modifier.raised(colors, RoundedCornerShape(Radius.lg)).padding(horizontal = 22.dp, vertical = 14.dp)
    )
}
