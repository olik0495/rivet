package io.github.olik0495.rivet

import android.graphics.Color
import android.os.Bundle
import android.view.View
import android.webkit.WebView
import androidx.activity.OnBackPressedCallback
import androidx.activity.SystemBarStyle
import androidx.activity.enableEdgeToEdge
import androidx.core.view.ViewCompat
import androidx.core.view.WindowInsetsCompat

class MainActivity : TauriActivity() {
  // Handled below, so that back closes an open menu or dialog first.
  override val handleBackNavigation = false

  override fun onCreate(savedInstanceState: Bundle?) {
    // The app is always dark, so the clock and icons above it are always light.
    val bars = SystemBarStyle.dark(Color.TRANSPARENT)
    enableEdgeToEdge(bars, bars)
    super.onCreate(savedInstanceState)

    // Keep the page clear of the system bars, the camera cutout and the
    // keyboard. CSS can't do this alone: env(safe-area-inset-*) doesn't cover
    // all of these in every WebView version.
    ViewCompat.setOnApplyWindowInsetsListener(findViewById<View>(android.R.id.content)) { view, insets ->
      val edges = insets.getInsets(
        WindowInsetsCompat.Type.systemBars() or WindowInsetsCompat.Type.displayCutout() or WindowInsetsCompat.Type.ime()
      )
      view.setPadding(edges.left, edges.top, edges.right, edges.bottom)
      WindowInsetsCompat.CONSUMED
    }
  }

  override fun onStart() {
    super.onStart()
    News.onScreen = true
    News.clear(this)
  }

  override fun onStop() {
    News.onScreen = false
    super.onStop()
  }

  override fun onWebViewCreate(webView: WebView) {
    onBackPressedDispatcher.addCallback(this, object : OnBackPressedCallback(true) {
      override fun handleOnBackPressed() {
        // rivetBack is in app/src/main.ts.
        webView.evaluateJavascript("window.rivetBack ? window.rivetBack() : false") { closed ->
          when {
            closed == "true" -> {}
            webView.canGoBack() -> webView.goBack()
            else -> moveTaskToBack(true)
          }
        }
      }
    })
  }
}
