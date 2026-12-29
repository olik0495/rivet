package io.github.olik0495.rivet

import android.annotation.SuppressLint
import android.app.PendingIntent
import android.app.job.JobInfo
import android.app.job.JobParameters
import android.app.job.JobScheduler
import android.app.job.JobService
import android.content.ComponentName
import android.content.Context
import android.content.Intent
import android.content.SharedPreferences
import androidx.core.app.NotificationChannelCompat
import androidx.core.app.NotificationCompat
import androidx.core.app.NotificationManagerCompat
import java.net.HttpURLConnection
import java.net.URL
import kotlin.concurrent.thread
import org.json.JSONObject

/**
 * Looks for new messages while Rivet is closed. It only has a code that tells who sent unread
 * messages: the account's key never leaves the app, and the messages themselves stay encrypted.
 */
object News {
  private const val JOB = 1
  private const val NOTE = 1
  private const val CHANNEL = "messages"
  private const val EVERY = 15 * 60 * 1000L // the shortest time Android allows

  /** Whether Rivet is on screen. It shows messages itself then. */
  @Volatile var onScreen = false

  fun settings(context: Context): SharedPreferences = context.getSharedPreferences("news", Context.MODE_PRIVATE)

  fun allowed(context: Context) = NotificationManagerCompat.from(context).areNotificationsEnabled()

  fun start(context: Context, url: String, token: String, owner: String) {
    settings(context).edit().clear().putString("url", url).putString("token", token).putString("owner", owner).apply()
    keepLooking(context)
  }

  fun stop(context: Context) {
    settings(context).edit().clear().apply()
    scheduler(context).cancel(JOB)
    clear(context)
  }

  fun clear(context: Context) = NotificationManagerCompat.from(context).cancel(NOTE)

  private fun scheduler(context: Context) = context.getSystemService(Context.JOB_SCHEDULER_SERVICE) as JobScheduler

  fun keepLooking(context: Context) {
    if (!settings(context).contains("token") || scheduler(context).getPendingJob(JOB) != null) return
    scheduler(context).schedule(
      JobInfo.Builder(JOB, ComponentName(context, NewsJob::class.java))
        .setPeriodic(EVERY)
        .setRequiredNetworkType(JobInfo.NETWORK_TYPE_ANY)
        .setPersisted(true)
        .build()
    )
  }

  fun look(context: Context) {
    val saved = settings(context)
    val token = saved.getString("token", null)
    val url = saved.getString("url", null)
    if (token == null || url == null) return scheduler(context).cancel(JOB)
    if (onScreen || !allowed(context)) return
    val connection = URL(url).openConnection() as HttpURLConnection
    try {
      connection.requestMethod = "POST"
      connection.connectTimeout = 15000
      connection.readTimeout = 15000
      connection.instanceFollowRedirects = false
      connection.doOutput = true
      connection.setRequestProperty("Content-Type", "application/json")
      connection.outputStream.use { it.write(JSONObject().put("token", token).toString().toByteArray()) }
      // The server forgot this phone. Opening Rivet signs it up again.
      if (connection.responseCode == 401) return stop(context)
      if (connection.responseCode != 200) return
      val news = JSONObject(connection.inputStream.bufferedReader().use { it.readText() })
      val newest = news.getLong("newest")
      val from = news.getJSONArray("from")
      // Logged out, or opened, while the answer was on its way.
      if (onScreen || saved.getString("token", null) != token) return
      if (newest == 0L || from.length() == 0) return clear(context) // read on another device
      if (newest <= saved.getLong("told", 0)) return
      saved.edit().putLong("told", newest).apply()
      show(context, List(from.length()) { from.getString(it) })
    } finally {
      connection.disconnect()
    }
  }

  @SuppressLint("MissingPermission") // look() checked it
  private fun show(context: Context, from: List<String>) {
    val names = when (from.size) {
      1 -> from[0]
      2 -> "${from[0]} and ${from[1]}"
      else -> "${from[0]}, ${from[1]} and others"
    }
    val notes = NotificationManagerCompat.from(context)
    notes.createNotificationChannel(
      NotificationChannelCompat.Builder(CHANNEL, NotificationManagerCompat.IMPORTANCE_HIGH).setName("New messages").build()
    )
    val open = Intent(context, MainActivity::class.java).setAction(Intent.ACTION_MAIN).addCategory(Intent.CATEGORY_LAUNCHER)
    notes.notify(
      NOTE,
      NotificationCompat.Builder(context, CHANNEL)
        .setSmallIcon(R.drawable.ic_message)
        .setColor(0xFFFF4F38.toInt())
        .setContentTitle(names)
        .setContentText("Sent you a message.")
        .setCategory(NotificationCompat.CATEGORY_MESSAGE)
        .setContentIntent(PendingIntent.getActivity(context, 0, open, PendingIntent.FLAG_IMMUTABLE))
        .setAutoCancel(true)
        .build(),
    )
  }
}

class NewsJob : JobService() {
  override fun onStartJob(params: JobParameters): Boolean {
    thread {
      try {
        News.look(applicationContext)
      } catch (_: Exception) {
        // No connection, or an odd answer. The next round tries again.
      }
      jobFinished(params, false)
    }
    return true
  }

  override fun onStopJob(params: JobParameters) = false
}
