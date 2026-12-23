package com.kodosi.mobile.share

import android.content.Intent
import android.content.pm.PackageManager
import android.os.Bundle
import android.widget.Toast
import androidx.activity.ComponentActivity
import androidx.activity.compose.setContent
import androidx.activity.viewModels
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.lifecycle.ViewModel
import androidx.lifecycle.lifecycleScope
import androidx.lifecycle.viewModelScope
import androidx.lifecycle.withResumed
import com.kodosi.mobile.KodosiApplication
import com.kodosi.mobile.MainActivity
import com.kodosi.mobile.ui.KodosiSpinner
import com.kodosi.mobile.ui.KodosiTheme
import kotlinx.coroutines.Deferred
import kotlinx.coroutines.async
import kotlinx.coroutines.launch

class ShareActivity : ComponentActivity() {
    class Import : ViewModel() {
        var result: Deferred<String?>? = null
    }

    private val capture by viewModels<Import>()

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        setRecentsScreenshotEnabled(false)
        val fresh = savedInstanceState == null && (intent.flags and Intent.FLAG_ACTIVITY_LAUNCHED_FROM_HISTORY) == 0
        if (fresh && (intent.action == Intent.ACTION_SEND || intent.action == Intent.ACTION_SEND_MULTIPLE)) {
            val model = (application as KodosiApplication).model
            val caller = initialCaller
            val source = intent
            // The caller's grants end with this task. Android can trim it as soon as the main task opens.
            capture.result = capture.viewModelScope.async {
                model.shares.receive(source) { uri ->
                    caller.checkContentUriPermission(uri, Intent.FLAG_GRANT_READ_URI_PERMISSION) ==
                        PackageManager.PERMISSION_GRANTED
                }
            }
        }
        val result = capture.result ?: return finishAndRemoveTask()
        if (!result.isCompleted) {
            setContent {
                KodosiTheme {
                    Box(Modifier.fillMaxSize(), contentAlignment = Alignment.Center) { KodosiSpinner() }
                }
            }
        }
        lifecycleScope.launch {
            val error = result.await()
            lifecycle.withResumed {
                if (error != null) Toast.makeText(this@ShareActivity, error, Toast.LENGTH_LONG).show()
                val open = Intent(this@ShareActivity, MainActivity::class.java).setAction(Intent.ACTION_MAIN)
                    .addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
                startActivity(open)
                finishAndRemoveTask()
            }
        }
    }
}
