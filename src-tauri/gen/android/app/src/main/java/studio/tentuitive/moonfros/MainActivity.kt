package studio.tentuitive.moonfros

import android.content.Intent
import android.content.res.Configuration
import android.graphics.Color
import android.net.Uri
import android.os.Bundle
import android.view.View
import android.webkit.WebView
import androidx.activity.enableEdgeToEdge
import androidx.core.splashscreen.SplashScreen.Companion.installSplashScreen
import java.util.concurrent.atomic.AtomicReference

class MainActivity : TauriActivity() {
  private var appWebView: WebView? = null
  private var playerUnderlay: Boolean = false

  override fun onCreate(savedInstanceState: Bundle?) {
    // Show the native splash at once, then hand over to the themed activity.
    installSplashScreen()
    enableEdgeToEdge()
    // Cold start from Open With or Share: keep the video URI until the page
    // asks for it through `media_take_external`.
    captureExternal(intent, notifyPage = false)
    super.onCreate(savedInstanceState)
  }

  override fun onNewIntent(intent: Intent) {
    super.onNewIntent(intent)
    setIntent(intent)
    // The app is already running (singleTask): store the URI and nudge the
    // page, which takes it with `media_take_external`.
    captureExternal(intent, notifyPage = true)
  }

  override fun onWebViewCreate(webView: WebView) {
    super.onWebViewCreate(webView)
    appWebView = webView
    // This is an app, not a web page: lock zoom and text scale so it looks
    // the same on every launch, and remove the browser rubber-band scroll.
    webView.settings.apply {
      setSupportZoom(false)
      builtInZoomControls = false
      displayZoomControls = false
      textZoom = 100
      useWideViewPort = false
      loadWithOverviewMode = false
    }
    webView.overScrollMode = View.OVER_SCROLL_NEVER
    webView.isLongClickable = false
    if (playerUnderlay) webView.setBackgroundColor(Color.TRANSPARENT)
  }

  /**
   * While the native player is open it sits at the bottom of the content view,
   * behind this WebView. Making the WebView transparent lets the video show
   * through and lets the React player paint every control directly on top of
   * the video. Called from the MediaPlugin on the UI thread.
   */
  fun setPlayerUnderlay(on: Boolean) {
    runOnUiThread {
      playerUnderlay = on
      val web = appWebView ?: return@runOnUiThread
      web.setBackgroundColor(if (on) Color.TRANSPARENT else Color.BLACK)
    }
  }

  override fun onConfigurationChanged(newConfig: Configuration) {
    super.onConfigurationChanged(newConfig)
    val web = appWebView ?: return
    val orientation =
      if (newConfig.orientation == Configuration.ORIENTATION_LANDSCAPE) "landscape" else "portrait"
    web.post {
      try {
        web.evaluateJavascript(
          "window.dispatchEvent(new CustomEvent('mf-orientation',{detail:{orientation:'$orientation'}}))",
          null
        )
      } catch (_: Throwable) {
      }
    }
  }

  /** Reads a video handed over by another app (Open With / Share). */
  @Suppress("DEPRECATION")
  private fun externalUriFrom(intent: Intent?): Uri? {
    if (intent == null) return null
    return when (intent.action) {
      Intent.ACTION_VIEW -> {
        val data = intent.data ?: return null
        val scheme = data.scheme?.lowercase() ?: return null
        if (scheme == "content" || scheme == "file") data else null
      }
      Intent.ACTION_SEND -> {
        val direct = intent.getParcelableExtra(Intent.EXTRA_STREAM) as? Uri
        if (direct != null) {
          direct
        } else {
          val clip = intent.clipData
          if (clip != null && clip.itemCount > 0) clip.getItemAt(0).uri else null
        }
      }
      else -> null
    }
  }

  private fun captureExternal(intent: Intent?, notifyPage: Boolean) {
    val uri = externalUriFrom(intent) ?: return
    try {
      // Keep read access across restarts when the sender allows it. A one-off
      // grant from Open With still lets the player read the video right away.
      contentResolver.takePersistableUriPermission(uri, Intent.FLAG_GRANT_READ_URI_PERMISSION)
    } catch (_: Throwable) {
    }
    pendingExternal.set(uri.toString())
    if (!notifyPage) return
    val web = appWebView ?: return
    web.post {
      try {
        web.evaluateJavascript("window.dispatchEvent(new Event('mf-external-open'))", null)
      } catch (_: Throwable) {
      }
    }
  }

  @Suppress("DEPRECATION")
  override fun onBackPressed() {
    // Back always goes to the React shell first: it walks the page history,
    // closes the player or a dialog, and only asks the app to finish when
    // there is nowhere left to go back to.
    val web = appWebView
    if (web != null) {
      web.evaluateJavascript("window.dispatchEvent(new Event('mf-back'))", null)
      return
    }
    super.onBackPressed()
  }

  companion object {
    /** The last video URI sent to the app, waiting for the page to take it. */
    private val pendingExternal = AtomicReference<String?>(null)

    /** Returns the waiting external video URI once, then clears it. */
    @JvmStatic
    fun takePendingExternal(): String? = pendingExternal.getAndSet(null)
  }
}
