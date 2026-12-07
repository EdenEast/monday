package app.monday

import android.Manifest
import android.content.pm.PackageManager
import android.os.Build
import android.os.Bundle
import android.webkit.WebView
import androidx.activity.OnBackPressedCallback
import androidx.activity.enableEdgeToEdge
import androidx.core.app.ActivityCompat
import androidx.core.content.ContextCompat
import androidx.core.view.ViewCompat
import androidx.core.view.WindowInsetsCompat

class MainActivity : TauriActivity() {
  private var webView: WebView? = null
  private lateinit var backCallback: OnBackPressedCallback

  override fun onCreate(savedInstanceState: Bundle?) {
    enableEdgeToEdge()
    super.onCreate(savedInstanceState)
    keepClearOfSystemBars()
    askForPermissions()
    registerBackHandler()
  }

  override fun onWebViewCreate(webView: WebView) {
    super.onWebViewCreate(webView)
    this.webView = webView
  }

  /**
   * Lets the page close an open dialog or return from a meeting to the list
   * (#52) before Android handles the back gesture and leaves the app.
   */
  private fun registerBackHandler() {
    backCallback = object : OnBackPressedCallback(true) {
      override fun handleOnBackPressed() {
        val view = webView
        if (view == null) {
          passBackToSystem()
          return
        }
        view.evaluateJavascript("window.__mondayBack ? window.__mondayBack() === true : false") { result ->
          if (result != "true") {
            passBackToSystem()
          }
        }
      }
    }
    onBackPressedDispatcher.addCallback(this, backCallback)
  }

  private fun passBackToSystem() {
    if (!moveTaskToBack(false)) {
      finish()
    }
  }

  /**
   * Android 15 draws every app under the status and navigation bars. The
   * page does not pad itself for them, so the window's content is inset
   * here, along with the keyboard.
   */
  private fun keepClearOfSystemBars() {
    val content = findViewById<android.view.View>(android.R.id.content)
    ViewCompat.setOnApplyWindowInsetsListener(content) { view, insets ->
      val bars = insets.getInsets(
        WindowInsetsCompat.Type.systemBars() or
          WindowInsetsCompat.Type.displayCutout() or
          WindowInsetsCompat.Type.ime()
      )
      view.setPadding(bars.left, bars.top, bars.right, bars.bottom)
      WindowInsetsCompat.CONSUMED
    }
  }

  /**
   * Monday records the microphone, and shows that it does in a notification
   * (RecordingService). Asked once at launch, so the first recording is not
   * silent while the question is open.
   */
  private fun askForPermissions() {
    val wanted = mutableListOf(Manifest.permission.RECORD_AUDIO)
    if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU) {
      wanted.add(Manifest.permission.POST_NOTIFICATIONS)
    }
    val missing = wanted.filter {
      ContextCompat.checkSelfPermission(this, it) != PackageManager.PERMISSION_GRANTED
    }
    if (missing.isNotEmpty()) {
      ActivityCompat.requestPermissions(this, missing.toTypedArray(), 0)
    }
  }
}
