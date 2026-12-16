package app.celsus.keepalive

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

/** Runs while a translation does, so that the system does not stop the app when it is out of sight. */
class TranslationService : Service() {
  companion object {
    const val TITLE = "title"
    const val TEXT = "text"
    private const val CHANNEL = "translations"
    private const val ID = 1
  }

  override fun onBind(intent: Intent?): IBinder? = null

  override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int {
    val manager = getSystemService(NotificationManager::class.java)
    if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.O && manager.getNotificationChannel(CHANNEL) == null) {
      manager.createNotificationChannel(
        NotificationChannel(CHANNEL, "Translations", NotificationManager.IMPORTANCE_LOW).apply {
          description = "Shown while a book is being translated"
        }
      )
    }
    val open = packageManager.getLaunchIntentForPackage(packageName)?.let {
      PendingIntent.getActivity(this, 0, it, PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT)
    }
    val notification = NotificationCompat.Builder(this, CHANNEL)
      .setContentTitle(intent?.getStringExtra(TITLE) ?: "Translating")
      .setContentText(intent?.getStringExtra(TEXT) ?: "")
      .setSmallIcon(applicationInfo.icon)
      .setOngoing(true)
      .setOnlyAlertOnce(true)
      .setSilent(true)
      .setContentIntent(open)
      .build()
    val type = if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.Q) ServiceInfo.FOREGROUND_SERVICE_TYPE_DATA_SYNC else 0
    ServiceCompat.startForeground(this, ID, notification, type)
    return START_NOT_STICKY
  }

  // Android 15 allows a data sync service six hours a day; past that it is stopped, and so is the translation.
  override fun onTimeout(startId: Int, fgsType: Int) {
    stopSelf()
  }
}
