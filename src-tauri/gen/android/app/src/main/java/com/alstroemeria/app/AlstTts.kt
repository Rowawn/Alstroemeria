package com.alstroemeria.app

import android.content.Context
import android.speech.tts.TextToSpeech
import android.speech.tts.UtteranceProgressListener
import android.webkit.JavascriptInterface
import org.json.JSONArray
import org.json.JSONObject
import java.util.Locale

/**
 * Text to speech for extensions (`alst.tts.*`, SPEC §18.7). The Android WebView has no `speechSynthesis`, so the UI reaches
 * `android.speech.tts.TextToSpeech` through this bridge, registered as `AlstTts`.
 */
class AlstTts(context: Context) {
  @Volatile private var ready = false
  @Volatile private var busy = false
  private val tts: TextToSpeech = TextToSpeech(context.applicationContext) { status -> ready = status == TextToSpeech.SUCCESS }

  init {
    tts.setOnUtteranceProgressListener(object : UtteranceProgressListener() {
      override fun onStart(utteranceId: String?) { busy = true }
      override fun onDone(utteranceId: String?) { busy = false }
      @Deprecated("Deprecated in Java") override fun onError(utteranceId: String?) { busy = false }
      override fun onStop(utteranceId: String?, interrupted: Boolean) { busy = false }
    })
  }

  private fun localeOf(language: String): Locale = Locale.forLanguageTag(language.replace('_', '-'))

  /** `[{name, language, local}]` for voices that speak `language` (any region of it). */
  @JavascriptInterface
  fun voices(language: String): String {
    val out = JSONArray()
    if (!ready) return out.toString()
    val want = localeOf(language).language
    for (v in tts.voices ?: emptySet()) {
      if (v.locale.language == want) {
        out.put(JSONObject().put("name", v.name).put("language", v.locale.toLanguageTag()).put("local", !v.isNetworkConnectionRequired))
      }
    }
    return out.toString()
  }

  /** Starts speaking; false when this device has no voice for the language. */
  @JavascriptInterface
  fun speak(text: String, language: String, rate: Double): Boolean {
    if (!ready) return false
    val r = tts.setLanguage(localeOf(language))
    if (r == TextToSpeech.LANG_MISSING_DATA || r == TextToSpeech.LANG_NOT_SUPPORTED) return false
    tts.setSpeechRate(rate.toFloat())
    busy = true
    return tts.speak(text, TextToSpeech.QUEUE_FLUSH, null, "alst-${System.nanoTime()}") == TextToSpeech.SUCCESS
  }

  @JavascriptInterface
  fun speaking(): Boolean = busy

  @JavascriptInterface
  fun stop() {
    tts.stop()
    busy = false
  }
}
