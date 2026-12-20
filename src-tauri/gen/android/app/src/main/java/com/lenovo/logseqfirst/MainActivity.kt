package com.lenovo.logseqfirst

import android.net.Uri
import android.os.Bundle
import android.view.View
import android.webkit.WebView
import androidx.activity.OnBackPressedCallback
import androidx.activity.SystemBarStyle
import androidx.activity.enableEdgeToEdge
import androidx.activity.result.contract.ActivityResultContracts
import androidx.core.view.ViewCompat
import androidx.core.view.WindowInsetsCompat
import androidx.webkit.JavaScriptReplyProxy
import androidx.webkit.WebViewCompat
import androidx.webkit.WebViewFeature
import java.io.File
import kotlin.concurrent.thread

class MainActivity : TauriActivity() {
  private var pending: JavaScriptReplyProxy? = null
  private val saveNotes = registerForActivityResult(
    ActivityResultContracts.CreateDocument("application/json")
  ) { transfer(it, true) }
  private val loadNotes = registerForActivityResult(
    ActivityResultContracts.OpenDocument()
  ) { transfer(it, false) }

  private fun finishTransfer(message: String) {
    val reply = pending
    pending = null
    if (!isDestroyed) reply?.postMessage(message)
  }

  // Only the system picker provides a URI. No paths or note contents cross the JS bridge.
  private fun transfer(uri: Uri?, exporting: Boolean) {
    if (pending == null) return
    val file = File(cacheDir, if (exporting) "notes-out.json" else "notes-in.json")
    if (uri == null) {
      file.delete()
      return finishTransfer("cancel")
    }
    thread(name = "note-document") {
      val temp = File(cacheDir, "notes-in.part")
      val message = try {
        require(uri.scheme == "content")
        if (exporting) {
          file.inputStream().use { input ->
            checkNotNull(contentResolver.openOutputStream(uri, "wt")).use { input.copyTo(it) }
          }
        } else {
          checkNotNull(contentResolver.openInputStream(uri)).use { input ->
            temp.outputStream().use { output ->
              val buffer = ByteArray(32768)
              var total = 0
              while (true) {
                val count = input.read(buffer)
                if (count < 0) break
                total += count
                if (total > 64 * 1024 * 1024) throw java.io.EOFException()
                output.write(buffer, 0, count)
              }
            }
          }
          check(temp.renameTo(file))
        }
        "ok"
      } catch (_: java.io.EOFException) {
        "文件过大或不完整，请选择不超过 64 MiB 的笔记 JSON"
      } catch (_: Exception) {
        if (exporting) "无法保存备份，请检查存储空间和写入权限" else "无法读取备份，请重新选择文件"
      } finally {
        if (exporting) file.delete() else temp.delete()
      }
      runOnUiThread { finishTransfer(message) }
    }
  }

  private fun installDocuments(webView: WebView) {
    if (!WebViewFeature.isFeatureSupported(WebViewFeature.WEB_MESSAGE_LISTENER)) return
    val origins = mutableSetOf("http://tauri.localhost", "https://tauri.localhost")
    if (BuildConfig.DEBUG) origins.add("http://localhost:1420")
    WebViewCompat.addWebMessageListener(webView, "NoteDocuments", origins) {
        _, message, _, mainFrame, reply ->
      if (!mainFrame) return@addWebMessageListener
      if (pending != null) return@addWebMessageListener reply.postMessage("请先完成上一次操作")
      pending = reply
      try {
        when (message.data) {
          "export" -> saveNotes.launch("logseq-${System.currentTimeMillis()}.json")
          "import" -> {
            File(cacheDir, "notes-in.json").delete()
            loadNotes.launch(arrayOf("*/*"))
          }
          else -> finishTransfer("无效的文件操作")
        }
      } catch (_: Exception) {
        finishTransfer("无法打开系统文件选择器")
      }
    }
  }

  override fun onCreate(savedInstanceState: Bundle?) {
    enableEdgeToEdge(
      statusBarStyle = SystemBarStyle.light(0, 0x66000000),
      navigationBarStyle = SystemBarStyle.light(0, 0x66000000)
    )
    super.onCreate(savedInstanceState)
    // WebView versions differ in how they expose the IME and three-button bar to CSS.
    val content = findViewById<View>(android.R.id.content)
    ViewCompat.setOnApplyWindowInsetsListener(content) { view, insets ->
      val safe = insets.getInsets(
        WindowInsetsCompat.Type.systemBars() or WindowInsetsCompat.Type.displayCutout() or
          WindowInsetsCompat.Type.ime()
      )
      view.setPadding(safe.left, safe.top, safe.right, safe.bottom)
      WindowInsetsCompat.CONSUMED
    }
    ViewCompat.requestApplyInsets(content)
  }

  override fun onWebViewCreate(webView: WebView) {
    super.onWebViewCreate(webView)
    installDocuments(webView)
    onBackPressedDispatcher.addCallback(this, object : OnBackPressedCallback(true) {
      override fun handleOnBackPressed() {
        webView.evaluateJavascript(
          "window.dispatchEvent(new Event('mobile-back', {cancelable:true}))"
        ) { unhandled ->
          if (unhandled == "true" && !isFinishing && !isDestroyed) {
            isEnabled = false
            try {
              onBackPressedDispatcher.onBackPressed()
            } finally {
              isEnabled = true
            }
          }
        }
      }
    })
  }
}
