package com.biketo.app

import android.content.Context
import android.media.AudioAttributes
import android.media.AudioFocusRequest
import android.media.AudioFormat
import android.media.AudioManager
import android.media.AudioTrack
import android.os.Handler
import android.os.Looper
import kotlin.math.PI
import kotlin.math.min
import kotlin.math.sin

private const val RATE = 44_100
/** Music stays quiet this long after a sound, so a 3-2-1 countdown lowers it once. */
private const val HOLD_MS = 1_500L

/** One note: pitch (0 = silence) and length. */
private class Note(val hz: Double, val ms: Int)

/** The ride's sounds (`Sound` in velo-core's alerts.rs), synthesized once and kept in memory. */
class RideSounds(context: Context) {
  private val audio = context.getSystemService(AudioManager::class.java)
  private val main = Handler(Looper.getMainLooper())
  private val attributes = AudioAttributes.Builder()
    .setUsage(AudioAttributes.USAGE_MEDIA)
    .setContentType(AudioAttributes.CONTENT_TYPE_SONIFICATION)
    .build()
  private val focus = AudioFocusRequest.Builder(AudioManager.AUDIOFOCUS_GAIN_TRANSIENT_MAY_DUCK)
    .setAudioAttributes(attributes)
    .build()
  private val release = Runnable { audio.abandonAudioFocusRequest(focus) }

  private val tracks: Map<String, Pair<AudioTrack, Int>> = mapOf(
    "count" to listOf(Note(880.0, 90)),
    "stepHarder" to listOf(Note(1174.7, 160), Note(1568.0, 340)),
    "stepEasier" to listOf(Note(784.0, 160), Note(523.3, 340)),
    "stepSame" to listOf(Note(1046.5, 420)),
    "trainerLost" to listOf(Note(311.1, 280), Note(0.0, 90), Note(233.1, 420)),
    "trainerBack" to listOf(Note(523.3, 140), Note(784.0, 260)),
    "workoutDone" to listOf(Note(784.0, 160), Note(987.8, 160), Note(1174.7, 160), Note(1568.0, 520)),
  ).mapValues { (_, notes) -> track(notes) }

  fun play(sound: String) {
    val (track, ms) = tracks[sound] ?: return
    main.removeCallbacks(release)
    audio.requestAudioFocus(focus)
    track.stop()
    track.reloadStaticData()
    track.play()
    main.postDelayed(release, ms + HOLD_MS)
  }

  private fun track(notes: List<Note>): Pair<AudioTrack, Int> {
    val pcm = notes.flatMap { n ->
      val count = RATE * n.ms / 1000
      val fade = RATE * 8 / 1000 // soft edges, or each note would click
      (0 until count).map { i ->
        val edge = min(1.0, min(i, count - i) / fade.toDouble())
        (sin(2 * PI * n.hz * i / RATE) * edge * 0.6 * Short.MAX_VALUE).toInt().toShort()
      }
    }.toShortArray()
    val track = AudioTrack.Builder()
      .setAudioAttributes(attributes)
      .setAudioFormat(
        AudioFormat.Builder().setSampleRate(RATE).setEncoding(AudioFormat.ENCODING_PCM_16BIT).setChannelMask(AudioFormat.CHANNEL_OUT_MONO).build(),
      )
      .setTransferMode(AudioTrack.MODE_STATIC)
      .setBufferSizeInBytes(pcm.size * 2)
      .build()
    track.write(pcm, 0, pcm.size)
    return track to notes.sumOf { it.ms }
  }
}
