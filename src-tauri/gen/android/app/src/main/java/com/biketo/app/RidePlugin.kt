package com.biketo.app

import android.Manifest
import android.app.Activity
import android.content.pm.PackageManager
import android.os.Build
import androidx.core.app.ActivityCompat
import app.tauri.annotation.Command
import app.tauri.annotation.InvokeArg
import app.tauri.annotation.TauriPlugin
import app.tauri.plugin.Channel
import app.tauri.plugin.Invoke
import app.tauri.plugin.Plugin

@InvokeArg
class StartArgs {
  lateinit var name: String
  var keepScreenOn: Boolean = true
  /** Told when the notification's button is pressed. */
  lateinit var toggle: Channel
}

@InvokeArg
class NoticeArgs {
  lateinit var title: String
  lateinit var text: String
  var endsInMs: Long? = null
  var paused: Boolean? = null
}

@InvokeArg
class SoundArgs {
  lateinit var sound: String
}

/**
 * The phone's side of a ride (`src-tauri/src/phone.rs`): the foreground service with its
 * notification, the sounds, and how the screen behaves. Rust decides, this only performs.
 */
@TauriPlugin
class RidePlugin(private val activity: Activity) : Plugin(activity) {
  private var sounds: RideSounds? = null

  @Command
  fun start(invoke: Invoke) {
    val args = invoke.parseArgs(StartArgs::class.java)
    // Made before the first one is due: it takes half a second.
    if (sounds == null) sounds = RideSounds(activity.applicationContext)
    // A first ride asks for notifications; the ride doesn't wait for the answer.
    if (Build.VERSION.SDK_INT >= 33 &&
      activity.checkSelfPermission(Manifest.permission.POST_NOTIFICATIONS) != PackageManager.PERMISSION_GRANTED
    ) {
      ActivityCompat.requestPermissions(activity, arrayOf(Manifest.permission.POST_NOTIFICATIONS), 0)
    }
    RideService.start(activity.applicationContext, args.name, args.toggle)
    (activity as MainActivity).setRiding(true, args.keepScreenOn)
    invoke.resolve()
  }

  @Command
  fun update(invoke: Invoke) {
    RideService.update(activity.applicationContext, invoke.parseArgs(NoticeArgs::class.java))
    invoke.resolve()
  }

  @Command
  fun sound(invoke: Invoke) {
    sounds?.play(invoke.parseArgs(SoundArgs::class.java).sound)
    invoke.resolve()
  }

  @Command
  fun stop(invoke: Invoke) {
    RideService.stop(activity.applicationContext)
    (activity as MainActivity).setRiding(false, false)
    invoke.resolve()
  }
}
