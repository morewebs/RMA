package space.moreweb.openremote.phone

import android.app.Activity
import android.content.ContentResolver
import android.content.Intent
import android.net.Uri
import android.provider.OpenableColumns
import androidx.core.content.IntentCompat
import java.io.ByteArrayOutputStream
import java.io.IOException

class SharedFile(val uri: Uri, val name: String, val type: String, val size: Long)

/** What another app handed to RMA with Share. It waits here until New chat takes it. */
class Shared(val text: String, val files: List<SharedFile>, val left: Int) {
  companion object {
    // What one message carries (src/composer-attachments.js).
    private const val MAX_FILES = 10
    private const val MAX_TEXT = 200_000
    private const val MAX_BYTES = 40 * 1024 * 1024

    fun carries(intent: Intent?) =
      (intent?.action == Intent.ACTION_SEND || intent?.action == Intent.ACTION_SEND_MULTIPLE) &&
        // Opened again from the recent apps, the same intent comes back.
        intent.flags and Intent.FLAG_ACTIVITY_LAUNCHED_FROM_HISTORY == 0

    /** Asks each file's own app for its name, so never on the main thread. */
    fun from(activity: Activity, intent: Intent): Shared? {
      val text = intent.getCharSequenceExtra(Intent.EXTRA_TEXT)?.toString()?.trim().orEmpty()
      val subject = intent.getCharSequenceExtra(Intent.EXTRA_SUBJECT)?.toString()?.trim().orEmpty()
      val words = if (subject.isEmpty() || text.isEmpty() || subject in text) text.ifEmpty { subject } else "$subject\n$text"
      val uris = streams(intent).filter { readable(activity, it) }
      val files = uris.take(MAX_FILES).map { describe(activity.contentResolver, it, intent.type) }
      if (words.isEmpty() && files.isEmpty()) return null
      return Shared(words.take(MAX_TEXT), files, uris.size - files.size)
    }

    private fun streams(intent: Intent): List<Uri> =
      if (intent.action == Intent.ACTION_SEND_MULTIPLE) {
        IntentCompat.getParcelableArrayListExtra(intent, Intent.EXTRA_STREAM, Uri::class.java).orEmpty()
      } else {
        listOfNotNull(IntentCompat.getParcelableExtra(intent, Intent.EXTRA_STREAM, Uri::class.java))
      }

    // RMA reads these as itself, so an address inside RMA's own storage would
    // let another app put RMA's private files in a message.
    private fun readable(activity: Activity, uri: Uri) =
      uri.scheme == ContentResolver.SCHEME_CONTENT && uri.host?.startsWith(activity.packageName) == false

    private fun describe(resolver: ContentResolver, uri: Uri, fallback: String?): SharedFile {
      var name = ""
      var size = -1L
      try {
        resolver.query(uri, arrayOf(OpenableColumns.DISPLAY_NAME, OpenableColumns.SIZE), null, null, null)?.use { row ->
          if (row.moveToFirst()) {
            name = row.getString(0).orEmpty()
            if (!row.isNull(1)) size = row.getLong(1)
          }
        }
      } catch (_: RuntimeException) {
        // An app may share a file without being able to describe it.
      }
      val type = try { resolver.getType(uri) } catch (_: RuntimeException) { null }
      return SharedFile(uri, name.ifEmpty { "Shared file" }, type ?: fallback.orEmpty(), size)
    }

    fun read(resolver: ContentResolver, file: SharedFile): ByteArray {
      val stream = resolver.openInputStream(file.uri) ?: throw IOException("The file is gone.")
      return stream.use { input ->
        val out = ByteArrayOutputStream()
        val buffer = ByteArray(64 * 1024)
        while (true) {
          val count = input.read(buffer)
          if (count < 0) break
          if (out.size() + count > MAX_BYTES) throw IOException("This file is over 40 MB. Share a smaller one.")
          out.write(buffer, 0, count)
        }
        out.toByteArray()
      }
    }
  }
}
