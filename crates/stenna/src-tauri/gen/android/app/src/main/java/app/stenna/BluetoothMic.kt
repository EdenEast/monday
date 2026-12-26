package app.stenna

import android.content.Context
import android.media.AudioDeviceInfo
import android.media.AudioManager
import android.os.Build
import android.util.Log
import java.util.concurrent.CountDownLatch
import java.util.concurrent.TimeUnit

/**
 * Turns on a Bluetooth headset's microphone.
 *
 * A headset's mic only works over its voice link (SCO, or LE Audio's
 * voice channel). Opening the mic does not start that link: an app must
 * make the headset the "communication device" first. Without it, Android
 * opens the mic but records nothing. While the link is on, the headset
 * plays sound in call quality, as it does during a phone call.
 *
 * Needs Android 12 (API 31). On older versions nothing changes.
 */
object BluetoothMic {
  private const val TAG = "BluetoothMic"
  private const val WAIT_SECONDS = 3L
  private val VOICE_TYPES = setOf(
    AudioDeviceInfo.TYPE_BLUETOOTH_SCO,
    AudioDeviceInfo.TYPE_BLE_HEADSET,
  )

  /** Whether this object set the communication device. */
  @Volatile private var routed = false

  /**
   * Starts the voice link of the input device with this `AudioDeviceInfo`
   * id, if it is a Bluetooth headset, and waits for it. Any other id
   * releases a link started before. Blocks for up to three seconds, so
   * never call it on the main thread.
   */
  fun use(context: Context, inputId: Int) {
    if (Build.VERSION.SDK_INT < Build.VERSION_CODES.S) return
    val audio = context.getSystemService(AudioManager::class.java)
    val input = audio.getDevices(AudioManager.GET_DEVICES_INPUTS)
      .firstOrNull { it.id == inputId }
    if (input == null || input.type !in VOICE_TYPES) {
      release(context)
      return
    }
    // The link is set through the headset's output side, which shares
    // the input's address (or at least its name) and type.
    val candidates = audio.availableCommunicationDevices.filter { it.type == input.type }
    val device = candidates.firstOrNull { it.address == input.address }
      ?: candidates.firstOrNull { it.productName == input.productName }
    if (device == null) {
      Log.w(TAG, "no communication device for ${input.productName}")
      return
    }
    if (audio.communicationDevice?.id == device.id) {
      routed = true
      return
    }
    val changed = CountDownLatch(1)
    val listener = AudioManager.OnCommunicationDeviceChangedListener {
      if (it?.id == device.id) changed.countDown()
    }
    audio.addOnCommunicationDeviceChangedListener(context.mainExecutor, listener)
    try {
      if (!audio.setCommunicationDevice(device)) {
        Log.w(TAG, "could not use ${device.productName} for its microphone")
        return
      }
      routed = true
      if (!changed.await(WAIT_SECONDS, TimeUnit.SECONDS)) {
        Log.w(TAG, "${device.productName} did not connect its microphone in time")
      }
    } finally {
      audio.removeOnCommunicationDeviceChangedListener(listener)
    }
  }

  /** Ends a voice link that [use] started. Does nothing otherwise. */
  fun release(context: Context) {
    if (!routed || Build.VERSION.SDK_INT < Build.VERSION_CODES.S) return
    routed = false
    context.getSystemService(AudioManager::class.java).clearCommunicationDevice()
  }
}
