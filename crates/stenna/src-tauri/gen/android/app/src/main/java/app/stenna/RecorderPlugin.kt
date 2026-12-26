package app.stenna

import android.app.Activity
import android.content.Intent
import androidx.core.content.ContextCompat
import kotlin.concurrent.thread
import app.tauri.annotation.Command
import app.tauri.annotation.InvokeArg
import app.tauri.annotation.TauriPlugin
import app.tauri.plugin.Invoke
import app.tauri.plugin.Plugin

@InvokeArg
class ShowArgs {
  var text: String = "Stenna"
  var microphone: Boolean = true
}

@InvokeArg
class MicArgs {
  /** The mic's `AudioDeviceInfo` id, or -1 for the default mic. */
  var id: Int = -1
}

/**
 * Starts, updates and stops RecordingService for the Rust side
 * (src/recorder.rs). Stenna calls `show` whenever its state changes while it
 * records or processes, and `hide` once it is idle. Before a recording
 * starts it calls `useMic`, which turns on a Bluetooth headset's mic (see
 * BluetoothMic). Once the mic is no longer in use, the link is released.
 */
@TauriPlugin
class RecorderPlugin(private val activity: Activity) : Plugin(activity) {
  @Command
  fun show(invoke: Invoke) {
    val args = invoke.parseArgs(ShowArgs::class.java)
    if (!args.microphone) BluetoothMic.release(activity)
    try {
      if (!RecordingService.update(args.text, args.microphone)) {
        val intent = Intent(activity, RecordingService::class.java)
          .putExtra(RecordingService.TEXT, args.text)
          .putExtra(RecordingService.MICROPHONE, args.microphone)
        ContextCompat.startForegroundService(activity, intent)
      }
      invoke.resolve()
    } catch (e: Exception) {
      invoke.reject(e.message ?: e.toString())
    }
  }

  @Command
  fun hide(invoke: Invoke) {
    BluetoothMic.release(activity)
    activity.stopService(Intent(activity, RecordingService::class.java))
    invoke.resolve()
  }

  /** Waits up to a few seconds for the link, so not on the main thread. */
  @Command
  fun useMic(invoke: Invoke) {
    val args = invoke.parseArgs(MicArgs::class.java)
    thread(name = "bluetooth-mic") {
      try {
        BluetoothMic.use(activity, args.id)
        invoke.resolve()
      } catch (e: Exception) {
        invoke.reject(e.message ?: e.toString())
      }
    }
  }

  @Command
  fun releaseMic(invoke: Invoke) {
    BluetoothMic.release(activity)
    invoke.resolve()
  }
}
