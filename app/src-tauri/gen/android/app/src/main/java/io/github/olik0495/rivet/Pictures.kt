package io.github.olik0495.rivet

import android.os.Build
import android.util.Base64
import android.view.inputmethod.EditorInfo
import android.view.inputmethod.InputConnection
import android.webkit.WebView
import androidx.core.view.inputmethod.EditorInfoCompat
import androidx.core.view.inputmethod.InputConnectionCompat
import androidx.core.view.inputmethod.InputContentInfoCompat
import java.io.ByteArrayOutputStream
import kotlin.concurrent.thread

/**
 * Pictures from the keyboard, such as Samsung's and Gboard's stickers. A
 * WebView doesn't take them by itself. RustWebView calls `accept`: see
 * .cargo/config.toml. The page gets them through `rivetPicture` in main.ts.
 */
object Pictures {
  private val TYPES = arrayOf("image/webp", "image/png", "image/gif", "image/jpeg")
  private const val MAX_BYTES = 8_000_000

  fun accept(web: WebView, connection: InputConnection?, info: EditorInfo): InputConnection? {
    if (connection == null) return null
    EditorInfoCompat.setContentMimeTypes(info, TYPES)
    return InputConnectionCompat.createWrapper(connection, info) { content, flags, _ -> take(web, content, flags) }
  }

  private fun take(web: WebView, content: InputContentInfoCompat, flags: Int): Boolean {
    val type = TYPES.firstOrNull { content.description.hasMimeType(it) } ?: return false
    val ask = Build.VERSION.SDK_INT >= 25 && flags and InputConnectionCompat.INPUT_CONTENT_GRANT_READ_URI_PERMISSION != 0
    try {
      if (ask) content.requestPermission()
    } catch (e: Exception) {
      return false
    }
    thread {
      try {
        val data = read(web, content) ?: return@thread
        web.post { web.evaluateJavascript("window.rivetPicture && window.rivetPicture('$type', '$data')", null) }
      } catch (e: Exception) {
        Logger.error("The keyboard's picture couldn't be read: ${e.message}")
      } finally {
        if (ask) content.releasePermission()
      }
    }
    return true
  }

  private fun read(web: WebView, content: InputContentInfoCompat): String? {
    val out = ByteArrayOutputStream()
    val from = web.context.contentResolver.openInputStream(content.contentUri) ?: return null
    from.use {
      val piece = ByteArray(64 * 1024)
      while (true) {
        val count = it.read(piece)
        if (count < 0) break
        out.write(piece, 0, count)
        if (out.size() > MAX_BYTES) return null
      }
    }
    return Base64.encodeToString(out.toByteArray(), Base64.NO_WRAP)
  }
}
