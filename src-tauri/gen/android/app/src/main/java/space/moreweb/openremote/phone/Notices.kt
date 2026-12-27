package space.moreweb.openremote.phone

import android.Manifest
import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.content.Context
import android.content.Intent
import android.content.pm.PackageManager
import android.os.Build
import android.os.Bundle
import androidx.core.app.NotificationCompat
import androidx.core.app.NotificationManagerCompat
import androidx.core.content.ContextCompat
import space.moreweb.openremote.MainActivity
import space.moreweb.openremote.R

/** The chats at work that the person opened on this phone, in the page's words. */
class Work(val title: String, val text: String, val count: Int, val since: Long, val chat: String)

/** What RMA shows outside itself: news of a chat, and the chats at work. */
object Notices {
  const val WORK_ID = 1
  const val CHAT = "chat"
  const val OPEN = "space.moreweb.openremote.OPEN_CHAT"

  /** Null when nothing runs. */
  @Volatile var work: Work? = null

  fun allowed(context: Context) = NotificationManagerCompat.from(context).areNotificationsEnabled()

  fun mayAsk(context: Context) = Build.VERSION.SDK_INT >= 33 &&
    ContextCompat.checkSelfPermission(context, Manifest.permission.POST_NOTIFICATIONS) != PackageManager.PERMISSION_GRANTED

  fun show(context: Context, args: NoticeArgs) {
    if (!allowed(context)) return
    val notice = builder(context, if (args.urgent) NEEDS else NEWS, args.title, args.body, args.chat)
      .setAutoCancel(true)
      .setCategory(if (args.urgent) NotificationCompat.CATEGORY_REMINDER else NotificationCompat.CATEGORY_STATUS)
      .build()
    context.getSystemService(NotificationManager::class.java).notify(args.key, 0, notice)
  }

  fun clear(context: Context, key: String) =
    context.getSystemService(NotificationManager::class.java).cancel(key, 0)

  /** The one that stays while chats work, with a clock that runs by itself. */
  fun working(context: Context, work: Work): Notification =
    builder(context, WORK, work.title, work.text, work.chat)
      .setOngoing(true)
      .setOnlyAlertOnce(true)
      .setCategory(NotificationCompat.CATEGORY_PROGRESS)
      .apply {
        if (work.since > 0) setWhen(work.since).setShowWhen(true).setUsesChronometer(true) else setShowWhen(false)
      }
      .setForegroundServiceBehavior(NotificationCompat.FOREGROUND_SERVICE_IMMEDIATE)
      .setDeleteIntent(
        PendingIntent.getService(context, 0, Intent(context, WorkService::class.java).setAction(WorkService.CLOSED), FLAGS),
      )
      // Android 16 shows it large on the lock screen and as a chip above.
      .addExtras(Bundle().apply { putBoolean("android.requestPromotedOngoing", true) })
      .build()

  private fun builder(context: Context, channel: String, title: String, text: String, chat: String): NotificationCompat.Builder {
    channels(context)
    // With the app lock on, what is behind it is not told in front of it.
    val hidden = AppLock.isOn(context)
    val generic = when (channel) {
      WORK -> "A chat is working"
      NEEDS -> "A chat needs you"
      else -> "News from a chat"
    }
    fun base(title: String, text: String) = NotificationCompat.Builder(context, channel)
      .setSmallIcon(R.drawable.ic_notice)
      .setContentTitle(title)
      .setContentText(text)
    val open = Intent(context, MainActivity::class.java).setAction(OPEN).putExtra(CHAT, chat)
      .addFlags(Intent.FLAG_ACTIVITY_NEW_TASK or Intent.FLAG_ACTIVITY_SINGLE_TOP)
    return (if (hidden) base("RMA", generic) else base(title, text))
      .setContentIntent(PendingIntent.getActivity(context, chat.hashCode(), open, FLAGS))
      // The phone's own setting says whether a locked screen shows the rest.
      .setVisibility(NotificationCompat.VISIBILITY_PRIVATE)
      .setPublicVersion(base("RMA", generic).build())
  }

  private fun channels(context: Context) {
    val manager = context.getSystemService(NotificationManager::class.java)
    manager.createNotificationChannels(listOf(
      NotificationChannel(NEEDS, "Needs you", NotificationManager.IMPORTANCE_HIGH),
      NotificationChannel(NEWS, "Finished and failed chats", NotificationManager.IMPORTANCE_DEFAULT),
      NotificationChannel(WORK, "Chats at work", NotificationManager.IMPORTANCE_DEFAULT).apply {
        setSound(null, null)
        enableVibration(false)
        setShowBadge(false)
      },
    ))
  }

  private const val NEEDS = "needs"
  private const val NEWS = "news"
  private const val WORK = "work"
  private const val FLAGS = PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE
}
