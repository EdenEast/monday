package app.monday

import android.app.Activity
import android.content.Intent
import androidx.core.content.ContextCompat
import app.tauri.annotation.Command
import app.tauri.annotation.InvokeArg
import app.tauri.annotation.TauriPlugin
import app.tauri.plugin.Invoke
import app.tauri.plugin.Plugin

@InvokeArg
class ShowArgs {
  var text: String = "Monday"
  var microphone: Boolean = true
}

/**
 * Starts, updates and stops RecordingService for the Rust side
 * (src/recorder.rs). Monday calls `show` whenever its state changes while it
 * records or processes, and `hide` once it is idle.
 */
@TauriPlugin
class RecorderPlugin(private val activity: Activity) : Plugin(activity) {
  @Command
  fun show(invoke: Invoke) {
    val args = invoke.parseArgs(ShowArgs::class.java)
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
    activity.stopService(Intent(activity, RecordingService::class.java))
    invoke.resolve()
  }
}
