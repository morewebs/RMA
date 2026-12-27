package space.moreweb.openremote.phone

import android.app.NotificationManager
import android.app.Service
import android.content.Context
import android.content.Intent
import android.content.pm.ServiceInfo
import android.os.Build
import android.os.IBinder
import android.util.Log
import androidx.core.app.ServiceCompat
import androidx.core.content.ContextCompat

/**
 * Keeps RMA connected while a chat works and the person is in another app, so
 * they can follow it and hear when it ends or needs them. It runs only from
 * leaving RMA to coming back, or until the last of those chats stops.
 */
class WorkService : Service() {
  override fun onBind(intent: Intent?): IBinder? = null

  override fun onStartCommand(intent: Intent?, flags: Int, id: Int): Int {
    if (intent?.action == CLOSED) {
      end()
      return START_NOT_STICKY
    }
    // Android wants the notification even when the work ended on the way here.
    val work = Notices.work ?: Work("RMA", "", 0, 0, "")
    try {
      ServiceCompat.startForeground(
        this, Notices.WORK_ID, Notices.working(this, work),
        if (Build.VERSION.SDK_INT >= 29) ServiceInfo.FOREGROUND_SERVICE_TYPE_DATA_SYNC else 0,
      )
      running = true
    } catch (error: RuntimeException) {
      Log.w("RMA", "chats at work cannot be followed now", error)
      end()
    }
    starting = false
    if (Notices.work == null || !wanted) end()
    return START_NOT_STICKY
  }

  /** Android's limit for one day in the background. */
  override fun onTimeout(id: Int, type: Int) = end()

  override fun onDestroy() {
    running = false
    super.onDestroy()
  }

  private fun end() {
    running = false
    ServiceCompat.stopForeground(this, ServiceCompat.STOP_FOREGROUND_REMOVE)
    stopSelf()
  }

  companion object {
    const val CLOSED = "space.moreweb.openremote.WORK_CLOSED"
    private var running = false

    // Android closes an app whose service is stopped between being asked for
    // and showing its notification. A stop in between waits for that.
    private var starting = false
    private var wanted = false

    /** As RMA leaves the screen, the last moment Android lets it start this. */
    fun follow(context: Context) {
      if (Notices.work == null || !Notices.allowed(context)) return
      wanted = true
      starting = true
      try {
        ContextCompat.startForegroundService(context, Intent(context, WorkService::class.java))
      } catch (error: RuntimeException) {
        starting = false
        Log.w("RMA", "chats at work cannot be followed now", error)
      }
    }

    /** New words for what already shows. One the person closed stays closed. */
    fun changed(context: Context) {
      if (!running) return
      val work = Notices.work ?: return stop(context)
      context.getSystemService(NotificationManager::class.java).notify(Notices.WORK_ID, Notices.working(context, work))
    }

    fun stop(context: Context) {
      wanted = false
      if (starting) return
      context.stopService(Intent(context, WorkService::class.java))
    }
  }
}
