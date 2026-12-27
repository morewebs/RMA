package space.moreweb.openremote

import android.graphics.Color
import android.os.Bundle
import android.webkit.WebView
import androidx.activity.SystemBarStyle
import androidx.activity.enableEdgeToEdge
import space.moreweb.openremote.phone.PhoneShellPlugin

class MainActivity : TauriActivity() {
  override fun onCreate(savedInstanceState: Bundle?) {
    // The console fills the whole screen. phone/PhoneShellPlugin.kt tells it
    // what the system bars and the keyboard cover, and sets the bars' icons
    // to its theme; until then they are light, for the dark start.
    enableEdgeToEdge(
      statusBarStyle = SystemBarStyle.dark(Color.TRANSPARENT),
      navigationBarStyle = SystemBarStyle.dark(Color.TRANSPARENT),
    )
    super.onCreate(savedInstanceState)
  }

  override fun onWebViewCreate(webView: WebView) {
    super.onWebViewCreate(webView)
    PhoneShellPlugin.pageCreated(this, webView)
  }
}
