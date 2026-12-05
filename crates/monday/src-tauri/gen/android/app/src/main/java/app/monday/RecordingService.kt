package app.monday

import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.app.Service
import android.content.Intent
import android.content.pm.ServiceInfo
import android.os.Build
import android.os.IBinder
import androidx.core.app.NotificationCompat
import androidx.core.app.ServiceCompat

/**
 * A foreground service, so Android neither stops Monday nor cuts off its
 * microphone while it records in the background. It does no work itself:
 * the Rust engine records. Its notification shows what Monday is doing.
 */
class RecordingService : Service() {
  companion object {
    const val TEXT = "text"
    const val MICROPHONE = "microphone"
    private const val CHANNEL = "recording"
    private const val ID = 1

    /** The running service, if any. Touched on the main thread only. */
    @Volatile private var running: RecordingService? = null

    /**
     * Shows new text in the running service's notification. Returns false
     * if the service must be started, or started again with another type.
     */
    fun update(text: String, microphone: Boolean): Boolean {
      val service = running ?: return false
      if (service.microphone != microphone) return false
      service.manager().notify(ID, service.notification(text))
      return true
    }
  }

  private var microphone = true

  override fun onBind(intent: Intent?): IBinder? = null

  override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int {
    microphone = intent?.getBooleanExtra(MICROPHONE, true) ?: true
    val text = intent?.getStringExtra(TEXT) ?: "Monday"
    manager().createNotificationChannel(
      NotificationChannel(CHANNEL, "Recording", NotificationManager.IMPORTANCE_LOW)
    )
    // Processing needs no microphone, and may run after it is turned off.
    val type = if (microphone) {
      ServiceInfo.FOREGROUND_SERVICE_TYPE_MICROPHONE
    } else {
      ServiceInfo.FOREGROUND_SERVICE_TYPE_DATA_SYNC
    }
    ServiceCompat.startForeground(this, ID, notification(text), type)
    running = this
    // If Android stops the process, the recording is gone with it.
    return START_NOT_STICKY
  }

  override fun onDestroy() {
    if (running === this) running = null
    super.onDestroy()
  }

  private fun manager() = getSystemService(NotificationManager::class.java)

  private fun notification(text: String): Notification {
    val open = PendingIntent.getActivity(
      this, 0,
      Intent(this, MainActivity::class.java).addFlags(Intent.FLAG_ACTIVITY_SINGLE_TOP),
      PendingIntent.FLAG_IMMUTABLE,
    )
    return NotificationCompat.Builder(this, CHANNEL)
      .setSmallIcon(android.R.drawable.ic_btn_speak_now)
      .setContentTitle(text)
      .setContentIntent(open)
      .setOngoing(true)
      .setOnlyAlertOnce(true)
      .setSilent(true)
      .build()
  }
}
