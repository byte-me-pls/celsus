package app.celsus.keepalive

import android.content.Intent
import androidx.core.content.ContextCompat
import expo.modules.kotlin.modules.Module
import expo.modules.kotlin.modules.ModuleDefinition

class CelsusKeepAliveModule : Module() {
  override fun definition() = ModuleDefinition {
    Name("CelsusKeepAlive")

    Function("start") { title: String, text: String ->
      appContext.reactContext?.let { context ->
        val intent = Intent(context, TranslationService::class.java)
          .putExtra(TranslationService.TITLE, title)
          .putExtra(TranslationService.TEXT, text)
        ContextCompat.startForegroundService(context, intent)
      }
      Unit
    }

    Function("stop") {
      appContext.reactContext?.let { context ->
        context.stopService(Intent(context, TranslationService::class.java))
      }
      Unit
    }
  }
}
