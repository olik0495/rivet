package io.github.olik0495.rivet

import android.Manifest
import android.app.Activity
import android.os.Build
import app.tauri.annotation.Command
import app.tauri.annotation.InvokeArg
import app.tauri.annotation.Permission
import app.tauri.annotation.PermissionCallback
import app.tauri.annotation.TauriPlugin
import app.tauri.plugin.Invoke
import app.tauri.plugin.JSObject
import app.tauri.plugin.Plugin

@InvokeArg
class WatchArgs {
  lateinit var url: String
  lateinit var token: String
  lateinit var owner: String
}

/** What notify.rs needs from the phone. The page itself can't call this. */
@TauriPlugin(permissions = [Permission(strings = [Manifest.permission.POST_NOTIFICATIONS], alias = "notify")])
class PhonePlugin(private val activity: Activity) : Plugin(activity) {
  @Command
  fun status(invoke: Invoke) {
    News.keepLooking(activity)
    answer(invoke)
  }

  @Command
  fun ask(invoke: Invoke) {
    if (Build.VERSION.SDK_INT < 33 || News.allowed(activity)) answer(invoke)
    else requestPermissionForAlias("notify", invoke, "asked")
  }

  @PermissionCallback
  fun asked(invoke: Invoke) = answer(invoke)

  @Command
  fun watch(invoke: Invoke) {
    val args = invoke.parseArgs(WatchArgs::class.java)
    News.start(activity, args.url, args.token, args.owner)
    answer(invoke)
  }

  /** Answers with the code that was in use, so the server can forget it. */
  @Command
  fun stop(invoke: Invoke) {
    val token = News.settings(activity).getString("token", null)
    News.stop(activity)
    answer(invoke, token)
  }

  private fun answer(invoke: Invoke, token: String? = null) {
    val about = JSObject()
    about.put("allowed", News.allowed(activity))
    News.settings(activity).getString("owner", null)?.let { about.put("owner", it) }
    token?.let { about.put("token", it) }
    invoke.resolve(about)
  }
}
