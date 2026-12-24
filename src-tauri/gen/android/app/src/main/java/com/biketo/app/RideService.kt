package com.biketo.app

import android.annotation.SuppressLint
import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.app.Service
import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.content.IntentFilter
import android.content.pm.ServiceInfo
import android.os.Bundle
import android.os.Handler
import android.os.IBinder
import android.os.Looper
import android.os.PowerManager
import android.util.Log
import androidx.core.app.NotificationCompat
import androidx.core.app.ServiceCompat
import androidx.core.content.ContextCompat
import app.tauri.plugin.Channel
import app.tauri.plugin.JSObject

private const val TAG = "RideService"
/** Of normal importance but without a sound: Android hides silent notifications on the lock screen. */
private const val CHANNEL = "ride-step"
private const val ID = 1
private const val TOGGLE = "com.biketo.app.TOGGLE_PAUSE"
/** Longer than any ride: the lock never outlives a forgotten one by much. */
private const val MAX_RIDE_MS = 12 * 3600 * 1000L
private const val MINUTE_MS = 60_000L

/** Keeps a ride, or the gateway, running with the screen off or another app in front, and shows its notification. */
class RideService : Service() {
  private var wake: PowerManager.WakeLock? = null
  /** The screen went on or off: the countdown changes form. */
  private val screen = object : BroadcastReceiver() {
    override fun onReceive(context: Context, intent: Intent) = post(context)
  }

  override fun onBind(intent: Intent?): IBinder? = null

  @SuppressLint("WakelockTimeout")
  override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int {
    if (intent?.action == TOGGLE) {
      toggle?.send(JSObject())
      return START_NOT_STICKY
    }
    try {
      ServiceCompat.startForeground(this, ID, build(this), ServiceInfo.FOREGROUND_SERVICE_TYPE_CONNECTED_DEVICE)
    } catch (e: Exception) {
      // Without the Bluetooth permission Android refuses this type: the ride then runs as it can.
      Log.w(TAG, "no foreground service: $e")
      stopSelf()
      return START_NOT_STICKY
    }
    if (wake == null) {
      wake = getSystemService(PowerManager::class.java)
        .newWakeLock(PowerManager.PARTIAL_WAKE_LOCK, "biketo:ride").apply { acquire(MAX_RIDE_MS) }
      registerReceiver(screen, IntentFilter(Intent.ACTION_SCREEN_ON).apply { addAction(Intent.ACTION_SCREEN_OFF) })
    }
    return START_NOT_STICKY
  }

  // Swiped away from the recent apps: the ride's engine goes with the app, so the service does too.
  override fun onTaskRemoved(rootIntent: Intent?) = stopSelf()

  override fun onDestroy() {
    if (wake != null) unregisterReceiver(screen)
    wake?.takeIf { it.isHeld }?.release()
    wake = null
    super.onDestroy()
  }

  companion object {
    private var name = ""
    private var toggle: Channel? = null
    /** The gateway runs, not a ride: the notification's button stops it. */
    private var sharing = false
    private var notice = NoticeArgs().apply { title = ""; text = "" }
    /** Wall-clock end of the step, for the notification's own countdown. */
    private var endsAt: Long? = null
    private val handler = Handler(Looper.getMainLooper())

    fun start(context: Context, name: String, toggle: Channel) =
      begin(context, name, toggle, false, NoticeArgs().apply { title = name; text = "" })

    /** For the gateway (D-67): the controller's buttons go to another app. */
    fun share(context: Context, name: String, stop: Channel) =
      begin(context, name, stop, true, NoticeArgs().apply { title = "Controller shared"; text = "Its buttons go to another app" })

    private fun begin(context: Context, name: String, toggle: Channel, sharing: Boolean, first: NoticeArgs) {
      this.name = name
      this.toggle = toggle
      this.sharing = sharing
      notice = first
      endsAt = null
      context.getSystemService(NotificationManager::class.java).createNotificationChannel(
        NotificationChannel(CHANNEL, "Ride", NotificationManager.IMPORTANCE_DEFAULT).apply {
          description = "The current step while you ride"
          setSound(null, null)
          enableVibration(false)
          lockscreenVisibility = Notification.VISIBILITY_PUBLIC
        },
      )
      try {
        ContextCompat.startForegroundService(context, Intent(context, RideService::class.java))
      } catch (e: Exception) {
        Log.w(TAG, "could not start: $e")
      }
    }

    fun update(context: Context, n: NoticeArgs) {
      if (toggle == null) return
      notice = n
      endsAt = n.endsInMs?.let { System.currentTimeMillis() + it }
      post(context)
    }

    /** Shows the notice; with the screen off, again at each whole minute left, then every 10 s in the last one. */
    private fun post(context: Context) {
      handler.removeCallbacksAndMessages(null)
      if (toggle == null) return
      context.getSystemService(NotificationManager::class.java).notify(ID, build(context))
      val left = endsAt?.minus(System.currentTimeMillis()) ?: return
      if (!screenOn(context) && left > 10_000) {
        val app = context.applicationContext
        handler.postDelayed({ post(app) }, (left - 1) % dimEvery(left) + 1)
      }
    }

    private fun screenOn(context: Context) = context.getSystemService(PowerManager::class.java).isInteractive

    /**
     * The always-on display freezes a countdown at "00:--", so the time left is written out
     * there, and changed seldom to spare the battery.
     */
    private fun dimEvery(left: Long) = if (left > MINUTE_MS) MINUTE_MS else 10_000L

    /** "5 min left", "50 s left": rounded up. */
    private fun leftText(left: Long): String {
      val every = dimEvery(left)
      val n = maxOf(1, (left + every - 1) / every)
      return if (every == MINUTE_MS) "$n min left" else "${n * 10} s left"
    }

    fun stop(context: Context) {
      toggle = null
      handler.removeCallbacksAndMessages(null)
      context.stopService(Intent(context, RideService::class.java))
      context.getSystemService(NotificationManager::class.java).cancel(ID)
    }

    private fun build(context: Context): Notification {
      val open = PendingIntent.getActivity(
        context, 0, Intent(context, MainActivity::class.java).addFlags(Intent.FLAG_ACTIVITY_SINGLE_TOP), PendingIntent.FLAG_IMMUTABLE,
      )
      val b = NotificationCompat.Builder(context, CHANNEL)
        .setSmallIcon(R.drawable.ic_ride)
        .setContentTitle(notice.title)
        .setContentText(notice.text)
        .setSubText(name)
        .setContentIntent(open)
        .setOngoing(true)
        .setOnlyAlertOnce(true)
        .setVisibility(NotificationCompat.VISIBILITY_PUBLIC)
        .setCategory(NotificationCompat.CATEGORY_WORKOUT)
        .setForegroundServiceBehavior(NotificationCompat.FOREGROUND_SERVICE_IMMEDIATE)
        // Android 16's live updates: first on the lock screen, with the countdown in the status bar.
        .addExtras(Bundle().apply { putBoolean("android.requestPromotedOngoing", true) })
      val end = endsAt
      if (end == null) b.setShowWhen(false)
      else if (screenOn(context)) b.setWhen(end).setShowWhen(true).setUsesChronometer(true).setChronometerCountDown(true)
      else b.setShowWhen(false).setContentTitle("${notice.title}, ${leftText(end - System.currentTimeMillis())}")
      val button = if (sharing) "Stop" else notice.paused?.let { if (it) "Resume" else "Pause" }
      button?.let { label ->
        val press = PendingIntent.getService(
          context, 1, Intent(context, RideService::class.java).setAction(TOGGLE), PendingIntent.FLAG_IMMUTABLE,
        )
        b.addAction(0, label, press)
      }
      return b.build()
    }
  }
}
