package app.stenna

import android.app.Activity
import android.content.ClipData
import android.content.Intent
import android.net.Uri
import androidx.core.content.FileProvider
import java.io.File
import app.tauri.annotation.Command
import app.tauri.annotation.InvokeArg
import app.tauri.annotation.TauriPlugin
import app.tauri.plugin.Invoke
import app.tauri.plugin.Plugin

@InvokeArg
class ShareArgs {
  /** Files in the app's cache, which the FileProvider serves. */
  var paths: Array<String> = arrayOf()
  var title: String = "Stenna"
  var mime: String = "*/*"
}

/**
 * Opens the share sheet with a meeting's files, for the Rust side
 * (src/share.rs). Exporting a meeting on a phone goes through it: to mail,
 * chat, a cloud drive or another app.
 */
@TauriPlugin
class SharePlugin(private val activity: Activity) : Plugin(activity) {
  @Command
  fun share(invoke: Invoke) {
    val args = invoke.parseArgs(ShareArgs::class.java)
    try {
      val authority = "${activity.packageName}.fileprovider"
      val uris = ArrayList<Uri>(args.paths.map { FileProvider.getUriForFile(activity, authority, File(it)) })
      if (uris.isEmpty()) {
        invoke.reject("nothing to share")
        return
      }
      val intent = if (uris.size == 1) {
        Intent(Intent.ACTION_SEND).putExtra(Intent.EXTRA_STREAM, uris[0])
      } else {
        Intent(Intent.ACTION_SEND_MULTIPLE).putParcelableArrayListExtra(Intent.EXTRA_STREAM, uris)
      }
      intent.type = args.mime
      intent.putExtra(Intent.EXTRA_SUBJECT, args.title)
      // The chooser passes read access on only for URIs in the clip data.
      intent.clipData = ClipData.newRawUri(args.title, uris[0]).apply {
        uris.drop(1).forEach { addItem(ClipData.Item(it)) }
      }
      intent.addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION)
      activity.startActivity(Intent.createChooser(intent, args.title))
      invoke.resolve()
    } catch (e: Exception) {
      invoke.reject(e.message ?: e.toString())
    }
  }
}
