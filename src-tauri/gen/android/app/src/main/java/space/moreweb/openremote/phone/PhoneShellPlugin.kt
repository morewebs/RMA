package space.moreweb.openremote.phone

import android.Manifest
import android.annotation.SuppressLint
import android.app.Activity
import android.content.Intent
import android.graphics.Color
import android.os.Build
import android.provider.Settings
import android.util.Base64
import android.view.HapticFeedbackConstants
import android.view.View
import android.view.animation.LinearInterpolator
import android.webkit.WebView
import androidx.activity.BackEventCompat
import androidx.activity.OnBackPressedCallback
import androidx.appcompat.app.AppCompatActivity
import androidx.core.graphics.Insets
import androidx.core.view.ViewCompat
import androidx.core.view.WindowInsetsAnimationCompat
import androidx.core.view.WindowInsetsCompat
import androidx.core.view.WindowInsetsControllerCompat
import androidx.lifecycle.DefaultLifecycleObserver
import androidx.lifecycle.LifecycleOwner
import androidx.webkit.WebViewCompat
import androidx.webkit.WebViewFeature
import app.tauri.annotation.Command
import app.tauri.annotation.InvokeArg
import app.tauri.annotation.TauriPlugin
import app.tauri.plugin.Invoke
import app.tauri.plugin.JSArray
import app.tauri.plugin.JSObject
import app.tauri.plugin.Plugin
import app.tauri.plugin.PluginManager
import java.util.Locale
import java.util.concurrent.Executors

@InvokeArg
class HapticArgs {
  var kind: String = "tick"
}

@InvokeArg
class ThemeArgs {
  var dark: Boolean = true
}

@InvokeArg
class LockArgs {
  var on: Boolean = false
}

@InvokeArg
class NoticeArgs {
  var key: String = ""
  var title: String = ""
  var body: String = ""
  var chat: String = ""
  var urgent: Boolean = false
}

@InvokeArg
class WorkArgs {
  var title: String = ""
  var text: String = ""
  var count: Int = 0
  var since: Long = 0
  var chat: String = ""
}

@InvokeArg
class FileArgs {
  var share: Int = 0
  var index: Int = -1
}

/**
 * What a web page cannot do for itself on a phone. The console fills the whole
 * screen, and this tells it what the system covers, when the keyboard starts to
 * move and how, and how far a back gesture has come. It answers with taps for
 * the hand and the colour of the system bars.
 *
 * The page's half is src/phone/native.js.
 */
@TauriPlugin
class PhoneShellPlugin(first: Activity) : Plugin(first) {
  // Android may build the activity again while the process lives on, for
  // example after the font size changes. Tauri then keeps this plugin.
  @Volatile private var activity = first as AppCompatActivity
  private var page: WebView? = null
  private var keyboardMoving = false
  private var keyboardHeld = false
  private var keyboard = -1
  private var edges: Insets? = null

  // What Share brought. Both are touched only on `files`.
  private val files = Executors.newSingleThreadExecutor()
  private var waiting: Shared? = null
  private var taken: Shared? = null
  private var shares = 0

  // The chat of a notification that was pressed, until the page asks.
  private var pressed: String? = null

  private var lock = AppLock(activity)

  private val density get() = activity.resources.displayMetrics.density

  // Tauri's own callback goes back in the page's history. This one, asked
  // first, does the same and lets the page follow the finger meanwhile.
  private val back = object : OnBackPressedCallback(false) {
    override fun handleOnBackStarted(backEvent: BackEventCompat) = tell("backStart()")
    override fun handleOnBackProgressed(backEvent: BackEventCompat) =
      tell("backMove(${number(backEvent.progress)})")
    override fun handleOnBackCancelled() = tell("backCancel()")
    override fun handleOnBackPressed() {
      tell("backDone()")
      page?.goBack()
    }
  }

  override fun load(webView: WebView) {
    loaded = this
    attach(webView)
  }

  /** Another activity took over, with a page of its own. */
  private fun rebind(next: AppCompatActivity, webView: WebView) {
    if (next === activity) return
    lock.close()
    back.remove()
    back.isEnabled = false
    activity = next
    lock = AppLock(next)
    keyboardMoving = false
    keyboardHeld = false
    keyboard = -1
    edges = null
    attach(webView)
  }

  private fun attach(webView: WebView) {
    page = webView
    val shown = activity
    shown.onBackPressedDispatcher.addCallback(shown, back)
    lock.start()
    shown.lifecycle.addObserver(object : DefaultLifecycleObserver {
      override fun onStart(owner: LifecycleOwner) = WorkService.stop(shown)
      override fun onStop(owner: LifecycleOwner) {
        // Built again, it is back at once.
        if (!shown.isChangingConfigurations) WorkService.follow(shown)
      }
    })
    firstEdges()?.let { insets ->
      edges = insets
      // The first frame already stands clear of the bars.
      if (WebViewFeature.isFeatureSupported(WebViewFeature.DOCUMENT_START_SCRIPT)) {
        WebViewCompat.addDocumentStartJavaScript(webView, "if (window === top) { ${edgeScript(insets)} }", setOf("*"))
      }
    }
    follow(activity.findViewById(android.R.id.content))
    receive(activity.intent)
  }

  override fun onNewIntent(intent: Intent) = receive(intent)

  private fun receive(intent: Intent?) {
    if (intent == null) return
    if (intent.action == Notices.OPEN && intent.flags and Intent.FLAG_ACTIVITY_LAUNCHED_FROM_HISTORY == 0) {
      pressed = intent.getStringExtra(Notices.CHAT)?.takeIf { it.isNotEmpty() }
      activity.intent = Intent(activity, activity.javaClass)
      return tell("pressed()")
    }
    if (!Shared.carries(intent)) return
    // Turned or rebuilt, the activity would hand the same share over again.
    activity.intent = Intent(activity, activity.javaClass)
    files.execute {
      waiting = Shared.from(activity, intent) ?: return@execute
      tell("shared()")
    }
  }

  /** What waits, once. Its files are read one by one with `file`. */
  @Command
  fun shared(invoke: Invoke) {
    files.execute {
      val share = waiting
      waiting = null
      if (share == null) return@execute invoke.resolve(JSObject())
      taken = share
      shares += 1
      val list = JSArray()
      for (file in share.files) {
        list.put(JSObject().apply {
          put("name", file.name)
          put("type", file.type)
          put("size", file.size)
        })
      }
      invoke.resolve(JSObject().apply {
        put("id", shares)
        put("text", share.text)
        put("files", list)
        put("left", share.left)
      })
    }
  }

  @Command
  fun file(invoke: Invoke) {
    val args = invoke.parseArgs(FileArgs::class.java)
    files.execute {
      val file = taken?.takeIf { args.share == shares }?.files?.getOrNull(args.index)
      if (file == null) return@execute invoke.reject("This file is gone. Share it again.")
      try {
        val bytes = Shared.read(activity.contentResolver, file)
        invoke.resolve(JSObject().apply { put("data", Base64.encodeToString(bytes, Base64.NO_WRAP)) })
      } catch (_: SecurityException) {
        invoke.reject("The other app did not let RMA read this file. Share it again.")
      } catch (_: OutOfMemoryError) {
        invoke.reject("This phone does not have enough free memory for this file. Share a smaller one.")
      } catch (error: Exception) {
        invoke.reject(error.message ?: "This file could not be read.")
      }
    }
  }

  override fun onWebViewHistoryChanged(webView: WebView) {
    activity.runOnUiThread { back.isEnabled = webView.canGoBack() }
  }

  private fun follow(content: View) {
    ViewCompat.setOnApplyWindowInsetsListener(content) { _, insets ->
      val now = insets.getInsets(BARS)
      if (now != edges) {
        edges = now
        run(edgeScript(now))
      }
      // During a move the page has its own timing. This is for a keyboard
      // that changes without one: a rotation, or animations turned off.
      if (!keyboardMoving) keyboardAt(insets.getInsets(WindowInsetsCompat.Type.ime()).bottom)
      WindowInsetsCompat.CONSUMED
    }
    ViewCompat.setWindowInsetsAnimationCallback(content, object : WindowInsetsAnimationCompat.Callback(DISPATCH_MODE_STOP) {
      override fun onPrepare(animation: WindowInsetsAnimationCompat) {
        if (animation.typeMask and WindowInsetsCompat.Type.ime() != 0) keyboardMoving = true
      }

      override fun onStart(
        animation: WindowInsetsAnimationCompat,
        bounds: WindowInsetsAnimationCompat.BoundsCompat,
      ): WindowInsetsAnimationCompat.BoundsCompat {
        if (animation.typeMask and WindowInsetsCompat.Type.ime() != 0) {
          // A finger drives it, so there is no time or curve to send.
          keyboardHeld = animation.durationMillis <= 0
          if (keyboardHeld) return bounds
          // By now the window's insets are those of the end.
          val end = ViewCompat.getRootWindowInsets(content)?.getInsets(WindowInsetsCompat.Type.ime())?.bottom ?: 0
          if (end != keyboard) {
            keyboard = end
            val curve = animation.interpolator ?: LinearInterpolator()
            val steps = (0..STEPS).joinToString(",") { number(curve.getInterpolation(it / STEPS.toFloat())) }
            tell("keyboard(${css(end)},${animation.durationMillis},[$steps],${System.currentTimeMillis()})")
          }
        }
        return bounds
      }

      override fun onProgress(
        insets: WindowInsetsCompat,
        running: MutableList<WindowInsetsAnimationCompat>,
      ): WindowInsetsCompat {
        if (keyboardHeld) tell("keyboardMove(${css(insets.getInsets(WindowInsetsCompat.Type.ime()).bottom)})")
        return insets
      }

      override fun onEnd(animation: WindowInsetsAnimationCompat) {
        if (animation.typeMask and WindowInsetsCompat.Type.ime() == 0) return
        keyboardMoving = false
        // One that was held ends wherever it was let go to, and the page
        // drops its shift even when that is where it began.
        if (keyboardHeld) keyboard = -1
        keyboardHeld = false
        keyboardAt(ViewCompat.getRootWindowInsets(content)?.getInsets(WindowInsetsCompat.Type.ime())?.bottom ?: 0)
      }
    })
    ViewCompat.requestApplyInsets(content)
  }

  private fun keyboardAt(height: Int) {
    if (height == keyboard) return
    keyboard = height
    tell("keyboard(${css(height)},0,[])")
  }

  /** What the system covers before the first layout has said so. */
  private fun firstEdges(): Insets? {
    val shown = activity.window?.decorView?.let(ViewCompat::getRootWindowInsets)
    if (shown != null) return shown.getInsets(BARS)
    if (Build.VERSION.SDK_INT < 30) return null
    return WindowInsetsCompat.toWindowInsetsCompat(activity.windowManager.currentWindowMetrics.windowInsets).getInsets(BARS)
  }

  private fun edgeScript(insets: Insets) = "(function (s) { if (!s) return;" +
    "s.setProperty('--safe-top','${css(insets.top)}px');" +
    "s.setProperty('--safe-right','${css(insets.right)}px');" +
    "s.setProperty('--safe-bottom','${css(insets.bottom)}px');" +
    "s.setProperty('--safe-left','${css(insets.left)}px')" +
    "})(document.documentElement && document.documentElement.style)"

  private fun css(pixels: Int) = number(pixels / density)

  // A comma for the decimal point would end the argument.
  private fun number(value: Float) = String.format(Locale.ROOT, "%.3f", value)

  private fun tell(call: String) = run("window.__rmaPhone && window.__rmaPhone.$call")

  private fun run(script: String) {
    activity.runOnUiThread { page?.evaluateJavascript(script, null) }
  }

  /** Whose notification was pressed, once: `{ chat }`. */
  @Command
  fun pressed(invoke: Invoke) {
    activity.runOnUiThread {
      invoke.resolve(JSObject().apply { pressed?.let { put("chat", it) } })
      pressed = null
    }
  }

  @Command
  fun notice(invoke: Invoke) {
    Notices.show(activity, invoke.parseArgs(NoticeArgs::class.java))
    invoke.resolve()
  }

  @Command
  fun clearNotice(invoke: Invoke) {
    Notices.clear(activity, invoke.parseArgs(NoticeArgs::class.java).key)
    invoke.resolve()
  }

  /** The chats at work. A count of 0 is none. It shows only while RMA is away. */
  @Command
  fun work(invoke: Invoke) {
    val args = invoke.parseArgs(WorkArgs::class.java)
    activity.runOnUiThread {
      Notices.work = if (args.count > 0) Work(args.title, args.text, args.count, args.since, args.chat) else null
      WorkService.changed(activity)
      invoke.resolve()
    }
  }

  /** Whether Android lets RMA notify, after asking the person where it may still ask. */
  @Command
  fun askNotices(invoke: Invoke) {
    fun answer() = invoke.resolve(JSObject().apply { put("allowed", Notices.allowed(activity)) })
    activity.runOnUiThread {
      if (!Notices.mayAsk(activity)) return@runOnUiThread answer()
      PluginManager.requestPermissions(arrayOf(Manifest.permission.POST_NOTIFICATIONS)) { answer() }
    }
  }

  /** Android's own page for RMA's notifications, once it no longer asks. */
  @Command
  fun noticeSettings(invoke: Invoke) {
    activity.runOnUiThread {
      activity.startActivity(
        Intent(Settings.ACTION_APP_NOTIFICATION_SETTINGS).putExtra(Settings.EXTRA_APP_PACKAGE, activity.packageName),
      )
      invoke.resolve()
    }
  }

  /** The app lock as it is: whether this phone can have one, and whether it is on. */
  @Command
  fun lock(invoke: Invoke) {
    activity.runOnUiThread { invoke.resolve(lockNow()) }
  }

  /** Asks for the finger, face or code first, and answers with what is true after that. */
  @Command
  fun setLock(invoke: Invoke) {
    val on = invoke.parseArgs(LockArgs::class.java).on
    activity.runOnUiThread { lock.change(on) { invoke.resolve(lockNow()) } }
  }

  private fun lockNow() = JSObject().apply {
    put("available", lock.available)
    put("on", lock.on)
  }

  @Command
  fun haptic(invoke: Invoke) {
    val kind = invoke.parseArgs(HapticArgs::class.java).kind
    activity.runOnUiThread {
      page?.performHapticFeedback(
        when (kind) {
          "confirm" -> if (Build.VERSION.SDK_INT >= 30) HapticFeedbackConstants.CONFIRM else HapticFeedbackConstants.VIRTUAL_KEY
          "success" -> if (Build.VERSION.SDK_INT >= 30) HapticFeedbackConstants.GESTURE_END else HapticFeedbackConstants.VIRTUAL_KEY
          "warning" -> if (Build.VERSION.SDK_INT >= 30) HapticFeedbackConstants.REJECT else HapticFeedbackConstants.LONG_PRESS
          else -> HapticFeedbackConstants.CLOCK_TICK
        },
      )
      invoke.resolve()
    }
  }

  /** Icons in the system bars that show on the page's theme. */
  @Command
  fun theme(invoke: Invoke) {
    val dark = invoke.parseArgs(ThemeArgs::class.java).dark
    activity.runOnUiThread {
      lock.theme(dark)
      activity.window?.let { window ->
        WindowInsetsControllerCompat(window, window.decorView).apply {
          isAppearanceLightStatusBars = !dark
          isAppearanceLightNavigationBars = !dark
        }
        // Shows for a moment when the window changes size before the page does.
        activity.findViewById<View>(android.R.id.content)?.setBackgroundColor(Color.parseColor(if (dark) "#0e0e0e" else "#F7F8FA"))
      }
      // A page that was loaded again starts without what it was told.
      edges?.let { run(edgeScript(it)) }
      if (keyboard > 0) tell("keyboard(${css(keyboard)},0,[])")
      invoke.resolve()
    }
  }

  companion object {
    private val BARS = WindowInsetsCompat.Type.systemBars() or WindowInsetsCompat.Type.displayCutout()
    private const val STEPS = 16

    @SuppressLint("StaticFieldLeak") // It lives as long as the process, and lets go of an old activity.
    private var loaded: PhoneShellPlugin? = null

    /** The activity has its page. The first one's plugin is not there yet, and hears of it in `load`. */
    fun pageCreated(activity: AppCompatActivity, webView: WebView) {
      loaded?.rebind(activity, webView)
    }
  }
}
