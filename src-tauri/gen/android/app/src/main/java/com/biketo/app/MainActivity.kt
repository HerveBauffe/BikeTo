package com.biketo.app

import android.os.Build
import android.os.Bundle
import android.os.SystemClock
import android.view.View
import android.view.ViewTreeObserver
import android.view.WindowManager
import android.webkit.JavascriptInterface
import android.webkit.WebView
import androidx.activity.OnBackPressedCallback
import androidx.activity.enableEdgeToEdge
import androidx.core.view.WindowCompat
import androidx.core.view.WindowInsetsCompat
import androidx.core.view.WindowInsetsControllerCompat

class MainActivity : TauriActivity() {
  private var web: WebView? = null
  private var riding = false
  /** The page has something to show (or two seconds have passed): the splash can go. */
  @Volatile private var ready = false

  /** What the page (`src/lib/shell.ts`) tells the phone. */
  inner class Page {
    @JavascriptInterface
    fun ready() {
      ready = true
    }

    /** The colour of the status bar's icons follows the app's theme, not the phone's. */
    @JavascriptInterface
    fun theme(light: Boolean) {
      runOnUiThread {
        val c = WindowCompat.getInsetsController(window, window.decorView)
        c.isAppearanceLightStatusBars = light
        c.isAppearanceLightNavigationBars = light
      }
    }
  }

  override fun onCreate(savedInstanceState: Bundle?) {
    enableEdgeToEdge()
    super.onCreate(savedInstanceState)
    if (Build.VERSION.SDK_INT >= 29) window.isNavigationBarContrastEnforced = false
    showBars()
    holdSplash()
    // After the web view's own callback, so asked first.
    onBackPressedDispatcher.addCallback(this, object : OnBackPressedCallback(true) {
      override fun handleOnBackPressed() = goBack()
    })
  }

  override fun onWebViewCreate(webView: WebView) {
    web = webView
    webView.setBackgroundColor(getColor(R.color.app_background))
    // The stretch at the ends of a page would move the fixed bars with it.
    webView.overScrollMode = View.OVER_SCROLL_NEVER
    webView.addJavascriptInterface(Page(), "BikeToPhone")
  }

  /** Nothing is drawn, so the splash stays, until the page is ready. */
  private fun holdSplash() {
    val from = SystemClock.uptimeMillis()
    val content = findViewById<View>(android.R.id.content)
    content.viewTreeObserver.addOnPreDrawListener(object : ViewTreeObserver.OnPreDrawListener {
      override fun onPreDraw(): Boolean {
        if (!ready && SystemClock.uptimeMillis() - from < 2000) {
          content.postInvalidateOnAnimation()
          return false
        }
        content.viewTreeObserver.removeOnPreDrawListener(this)
        return true
      }
    })
  }

  /** Back closes the page's sheet, then goes to its previous screen, then leaves the app open behind. */
  private fun goBack() {
    val w = web ?: return super.finish()
    w.evaluateJavascript("window.biketoBack ? window.biketoBack() : null") { r ->
      when {
        r == "true" -> Unit
        r == "null" && w.canGoBack() -> w.goBack() // Garmin's sign-in page
        else -> moveTaskToBack(true)
      }
    }
  }

  /**
   * A ride is loaded, or over. Riding: shown over the lock screen, so waking the phone shows the
   * ride, and the screen stays on if the rider wants it to. Called on the main thread.
   */
  fun setRiding(on: Boolean, keepScreenOn: Boolean) {
    riding = on
    overLock(on)
    if (on && keepScreenOn) window.addFlags(WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON)
    else window.clearFlags(WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON)
    showBars()
  }

  /** A long sync keeps the screen on; a ride decides for itself. Called on the main thread. */
  fun keepAwake(on: Boolean) {
    if (riding) return
    if (on) window.addFlags(WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON)
    else window.clearFlags(WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON)
  }

  /** Debug builds always show over the lock screen (build.gradle.kts). */
  private fun overLock(on: Boolean) {
    if (Build.VERSION.SDK_INT >= 27) setShowWhenLocked(on || BuildConfig.DEBUG)
  }

  // The page handles the controller's buttons, so it keeps running behind a dark screen.
  override fun onPause() {
    super.onPause()
    if (riding) web?.onResume()
  }

  // Dialogs (file pickers, permissions) and the keyboard can bring the bars back during a ride:
  // hide them again whenever the app regains focus.
  override fun onWindowFocusChanged(hasFocus: Boolean) {
    super.onWindowFocusChanged(hasFocus)
    if (hasFocus) showBars()
  }

  // The status and navigation bars show, except during a ride: a swipe from the edge then shows
  // them for a moment.
  private fun showBars() {
    val controller = WindowCompat.getInsetsController(window, window.decorView)
    controller.systemBarsBehavior = WindowInsetsControllerCompat.BEHAVIOR_SHOW_TRANSIENT_BARS_BY_SWIPE
    if (riding) controller.hide(WindowInsetsCompat.Type.systemBars())
    else controller.show(WindowInsetsCompat.Type.systemBars())
  }
}
