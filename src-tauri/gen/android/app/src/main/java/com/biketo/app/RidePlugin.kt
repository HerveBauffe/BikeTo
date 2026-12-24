package com.biketo.app

import android.Manifest
import android.app.Activity
import android.content.pm.PackageManager
import android.net.nsd.NsdManager
import android.net.nsd.NsdServiceInfo
import android.os.Build
import android.util.Log
import androidx.core.app.ActivityCompat
import app.tauri.annotation.Command
import app.tauri.annotation.InvokeArg
import app.tauri.annotation.Permission
import app.tauri.annotation.PermissionCallback
import app.tauri.annotation.TauriPlugin
import app.tauri.plugin.Channel
import app.tauri.plugin.Invoke
import app.tauri.plugin.JSObject
import app.tauri.plugin.Plugin

@InvokeArg
class StartArgs {
  lateinit var name: String
  var keepScreenOn: Boolean = true
  /** Told when the notification's button is pressed. */
  lateinit var toggle: Channel
}

@InvokeArg
class ServiceArgs {
  lateinit var name: String
  lateinit var type: String
  var port: Int = 0
  var txt: Map<String, String> = emptyMap()
}

@InvokeArg
class ShareArgs {
  lateinit var name: String
  var services: List<ServiceArgs> = emptyList()
  /** Told when the notification's Stop is pressed. */
  lateinit var stop: Channel
}

@InvokeArg
class NoticeArgs {
  lateinit var title: String
  lateinit var text: String
  var endsInMs: Long? = null
  var paused: Boolean? = null
}

@InvokeArg
class AwakeArgs {
  var on: Boolean = false
}

@InvokeArg
class SoundArgs {
  lateinit var sound: String
}

private const val LOCAL_NETWORK = "localNetwork"

/**
 * The phone's side of the app (`src-tauri/src/phone.rs`): during a ride, the foreground
 * service with its notification, the sounds, and how the screen behaves; the same service for
 * the gateway, and its announcement; and the permission to reach the local network. Rust decides, this only performs.
 */
@TauriPlugin(permissions = [Permission(strings = ["android.permission.ACCESS_LOCAL_NETWORK"], alias = LOCAL_NETWORK)])
class RidePlugin(private val activity: Activity) : Plugin(activity) {
  private var sounds: RideSounds? = null
  /** What the gateway announces on the network. */
  private val announced = mutableListOf<NsdManager.RegistrationListener>()

  @Command
  fun start(invoke: Invoke) {
    val args = invoke.parseArgs(StartArgs::class.java)
    // Made before the first one is due: it takes half a second.
    if (sounds == null) sounds = RideSounds(activity.applicationContext)
    askForNotifications()
    RideService.start(activity.applicationContext, args.name, args.toggle)
    (activity as MainActivity).setRiding(true, args.keepScreenOn)
    invoke.resolve()
  }

  /** The first time asks for notifications; nothing waits for the answer. */
  private fun askForNotifications() {
    if (Build.VERSION.SDK_INT >= 33 &&
      activity.checkSelfPermission(Manifest.permission.POST_NOTIFICATIONS) != PackageManager.PERMISSION_GRANTED
    ) {
      ActivityCompat.requestPermissions(activity, arrayOf(Manifest.permission.POST_NOTIFICATIONS), 0)
    }
  }

  /** The gateway: the ride's service keeps the app alive behind the other one, and the network hears of it. */
  @Command
  fun shareStart(invoke: Invoke) {
    val args = invoke.parseArgs(ShareArgs::class.java)
    askForNotifications()
    RideService.share(activity.applicationContext, args.name, args.stop)
    unannounce()
    val nsd = activity.getSystemService(NsdManager::class.java)
    for (s in args.services) {
      val info = NsdServiceInfo().apply {
        serviceName = s.name
        serviceType = s.type
        port = s.port
        s.txt.forEach { (k, v) -> setAttribute(k, v) }
      }
      val listener = Announced()
      try {
        nsd.registerService(info, NsdManager.PROTOCOL_DNS_SD, listener)
        announced += listener
      } catch (e: Exception) {
        Log.w("RidePlugin", "cannot announce ${s.type}: $e")
      }
    }
    invoke.resolve()
  }

  @Command
  fun shareStop(invoke: Invoke) {
    unannounce()
    RideService.stop(activity.applicationContext)
    invoke.resolve()
  }

  private fun unannounce() {
    val nsd = activity.getSystemService(NsdManager::class.java)
    for (l in announced) {
      // Refused when its registration had failed.
      try { nsd.unregisterService(l) } catch (e: IllegalArgumentException) { Log.i("RidePlugin", "not announced: $e") }
    }
    announced.clear()
  }

  private class Announced : NsdManager.RegistrationListener {
    override fun onServiceRegistered(info: NsdServiceInfo) { Log.i("RidePlugin", "announced as ${info.serviceName}") }
    override fun onRegistrationFailed(info: NsdServiceInfo, code: Int) { Log.w("RidePlugin", "not announced: error $code") }
    override fun onServiceUnregistered(info: NsdServiceInfo) {}
    override fun onUnregistrationFailed(info: NsdServiceInfo, code: Int) {}
  }

  /** Whether the app may reach the local network; asks the rider when it may not yet. */
  @Command
  fun localNetwork(invoke: Invoke) {
    if (mayReachLocalNetwork()) invoke.resolve(JSObject().put("granted", true))
    else requestPermissionForAlias(LOCAL_NETWORK, invoke, "localNetworkAnswer")
  }

  @PermissionCallback
  fun localNetworkAnswer(invoke: Invoke) {
    invoke.resolve(JSObject().put("granted", mayReachLocalNetwork()))
  }

  /** Before Android 17 every app may. */
  private fun mayReachLocalNetwork() = Build.VERSION.SDK_INT < 37 ||
    activity.checkSelfPermission("android.permission.ACCESS_LOCAL_NETWORK") == PackageManager.PERMISSION_GRANTED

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

  /** A long sync keeps the screen on. */
  @Command
  fun keepAwake(invoke: Invoke) {
    val on = invoke.parseArgs(AwakeArgs::class.java).on
    activity.runOnUiThread { (activity as MainActivity).keepAwake(on) }
    invoke.resolve()
  }

  @Command
  fun stop(invoke: Invoke) {
    RideService.stop(activity.applicationContext)
    (activity as MainActivity).setRiding(false, false)
    invoke.resolve()
  }
}
