package space.moreweb.openremote.phone

import android.app.KeyguardManager
import android.content.Context
import android.content.res.ColorStateList
import android.graphics.Color
import android.graphics.Typeface
import android.graphics.drawable.GradientDrawable
import android.graphics.drawable.RippleDrawable
import android.os.Build
import android.os.SystemClock
import android.view.Gravity
import android.view.View
import android.view.ViewGroup
import android.view.WindowManager
import android.view.inputmethod.InputMethodManager
import android.widget.Button
import android.widget.FrameLayout
import android.widget.TextView
import androidx.activity.OnBackPressedCallback
import androidx.appcompat.app.AppCompatActivity
import androidx.biometric.BiometricManager.Authenticators.BIOMETRIC_WEAK
import androidx.biometric.BiometricManager.Authenticators.DEVICE_CREDENTIAL
import androidx.biometric.BiometricPrompt
import androidx.core.content.ContextCompat
import androidx.lifecycle.DefaultLifecycleObserver
import androidx.lifecycle.LifecycleOwner

/**
 * Asks for the finger, the face or the phone's own code before RMA shows. Off
 * until it is turned on in Settings. It is native, and not part of the page,
 * so the cover is up before the page has anything to draw, and stands over the
 * browser's tabs too.
 */
class AppLock(private val activity: AppCompatActivity) : DefaultLifecycleObserver {
  private val kept = activity.getSharedPreferences(KEPT, Context.MODE_PRIVATE)
  private var cover: View? = null
  private var focused: View? = null
  private var leftAt = 0L
  private var asking = false
  // Asked since RMA was last opened. Someone who closed the question gets the
  // button, not the question again.
  private var asked = false

  val on get() = kept.getBoolean(ON, false)

  /** Whether the phone has a code of its own to ask for. */
  val available get() = activity.getSystemService(KeyguardManager::class.java)?.isDeviceSecure == true

  private val prompt by lazy { BiometricPrompt(activity, ContextCompat.getMainExecutor(activity), object : BiometricPrompt.AuthenticationCallback() {
    override fun onAuthenticationSucceeded(result: BiometricPrompt.AuthenticationResult) = answer(true)
    override fun onAuthenticationError(code: Int, words: CharSequence) = answer(false)
  }) }
  private var then: ((Boolean) -> Unit)? = null

  // Back leaves a locked RMA. It must not reach the page underneath.
  private val back = object : OnBackPressedCallback(false) {
    override fun handleOnBackPressed() {
      activity.moveTaskToBack(true)
    }
  }

  /** Call after every other Back callback: the newest is asked first. */
  fun start() {
    activity.onBackPressedDispatcher.addCallback(activity, back)
    hideFromRecents()
    if (on) lock()
    activity.lifecycle.addObserver(this)
  }

  /** The activity is gone, and nobody can answer its question any more. */
  fun close() {
    activity.lifecycle.removeObserver(this)
    back.remove()
    if (asking) answer(false)
  }

  override fun onStart(owner: LifecycleOwner) {
    asked = false
    if (on && leftAt > 0 && SystemClock.elapsedRealtime() - leftAt > AWAY_MS) lock()
  }

  override fun onResume(owner: LifecycleOwner) {
    if (cover == null) return
    back.remove()
    activity.onBackPressedDispatcher.addCallback(activity, back)
    if (!asking && !asked) unlock()
  }

  override fun onStop(owner: LifecycleOwner) {
    leftAt = SystemClock.elapsedRealtime()
  }

  /** Turns the lock on or off, which the owner of the phone has to confirm. */
  fun change(on: Boolean, done: (Boolean) -> Unit) {
    if (on == this.on) return done(true)
    if (cover != null || asking || !available) return done(false)
    ask(if (on) "Turn on app lock" else "Turn off app lock") { confirmed ->
      if (confirmed) {
        kept.edit().putBoolean(ON, on).apply()
        hideFromRecents()
      }
      done(confirmed)
    }
  }

  /** The cover has the page's own colours from the first frame. */
  fun theme(dark: Boolean) {
    if (dark != kept.getBoolean(DARK, true)) kept.edit().putBoolean(DARK, dark).apply()
  }

  private fun unlock() {
    // The phone's own lock was removed, which took its code. There is nothing
    // left to ask for, and RMA must still open.
    if (!available) return open()
    ask("Unlock RMA") { confirmed -> if (confirmed) open() }
  }

  private fun ask(title: String, answered: (Boolean) -> Unit) {
    asking = true
    asked = true
    then = answered
    prompt.authenticate(
      BiometricPrompt.PromptInfo.Builder()
        .setTitle(title)
        .setAllowedAuthenticators(BIOMETRIC_WEAK or DEVICE_CREDENTIAL)
        .setConfirmationRequired(false)
        .build(),
    )
  }

  private fun answer(confirmed: Boolean) {
    asking = false
    asked = true
    val answered = then
    then = null
    answered?.invoke(confirmed)
  }

  private fun lock() {
    if (cover != null) return
    val content = activity.findViewById<ViewGroup>(android.R.id.content)
    activity.getSystemService(InputMethodManager::class.java)?.hideSoftInputFromWindow(content.windowToken, 0)
    focused = content.findFocus()
    content.clearFocus()
    // Neither a keyboard nor a screen reader reaches what is covered.
    content.descendantFocusability = ViewGroup.FOCUS_BLOCK_DESCENDANTS
    content.importantForAccessibility = View.IMPORTANT_FOR_ACCESSIBILITY_NO_HIDE_DESCENDANTS
    cover = draw().also { (activity.window.decorView as ViewGroup).addView(it) }
    // The browser adds its own again later, and the newest is asked first.
    back.remove()
    activity.onBackPressedDispatcher.addCallback(activity, back)
    back.isEnabled = true
  }

  private fun open() {
    val gone = cover ?: return
    cover = null
    back.isEnabled = false
    activity.findViewById<ViewGroup>(android.R.id.content).apply {
      descendantFocusability = ViewGroup.FOCUS_BEFORE_DESCENDANTS
      importantForAccessibility = View.IMPORTANT_FOR_ACCESSIBILITY_AUTO
      // The page counts as looked at only while it has the focus.
      (focused ?: this).requestFocus()
    }
    focused = null
    gone.isClickable = false
    gone.animate().alpha(0f).setDuration(120).withEndAction { (gone.parent as? ViewGroup)?.removeView(gone) }
  }

  private fun draw(): View {
    val dark = kept.getBoolean(DARK, true)
    val page = Color.parseColor(if (dark) "#0e0e0e" else "#F7F8FA")
    val ink = Color.parseColor(if (dark) "#F2F2F2" else "#172333")
    val dp = activity.resources.displayMetrics.density
    fun px(value: Int) = (value * dp).toInt()
    return FrameLayout(activity).apply {
      setBackgroundColor(page)
      // What is under it gets no touches.
      isClickable = true
      elevation = 100 * dp
      addView(TextView(activity).apply {
        text = "RMA is locked"
        textSize = 20f
        setTextColor(ink)
        typeface = Typeface.create("sans-serif-medium", Typeface.NORMAL)
      }, FrameLayout.LayoutParams(ViewGroup.LayoutParams.WRAP_CONTENT, ViewGroup.LayoutParams.WRAP_CONTENT, Gravity.CENTER))
      addView(Button(activity, null, 0).apply {
        text = "Unlock"
        textSize = 16f
        isAllCaps = false
        gravity = Gravity.CENTER
        setTextColor(page)
        typeface = Typeface.create("sans-serif-medium", Typeface.NORMAL)
        val shape = GradientDrawable().apply {
          setColor(ink)
          cornerRadius = 26 * dp
        }
        background = RippleDrawable(ColorStateList.valueOf(page and 0x33FFFFFF), shape, null)
        setOnClickListener { if (!asking) unlock() }
      }, FrameLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, px(52), Gravity.BOTTOM).apply {
        setMargins(px(24), 0, px(24), px(72))
      })
      layoutParams = ViewGroup.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.MATCH_PARENT)
    }
  }

  private fun hideFromRecents() {
    if (Build.VERSION.SDK_INT >= 33) {
      activity.setRecentsScreenshotEnabled(!on)
    } else if (on) {
      activity.window.addFlags(WindowManager.LayoutParams.FLAG_SECURE)
    } else {
      activity.window.clearFlags(WindowManager.LayoutParams.FLAG_SECURE)
    }
  }

  companion object {
    fun isOn(context: Context) = context.getSharedPreferences(KEPT, Context.MODE_PRIVATE).getBoolean(ON, false)

    private const val KEPT = "phone-shell"
    private const val ON = "lock"
    private const val DARK = "dark"
    // Long enough to copy something from another app and come back.
    private const val AWAY_MS = 60_000L
  }
}
