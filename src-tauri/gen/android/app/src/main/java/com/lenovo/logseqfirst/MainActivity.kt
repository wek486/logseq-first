package com.lenovo.logseqfirst

import android.Manifest
import android.content.Intent
import android.graphics.Bitmap
import android.graphics.ImageDecoder
import android.net.Uri
import android.os.Build
import android.os.Bundle
import android.provider.Settings
import android.view.View
import android.webkit.WebView
import androidx.activity.OnBackPressedCallback
import androidx.activity.SystemBarStyle
import androidx.activity.enableEdgeToEdge
import androidx.activity.result.PickVisualMediaRequest
import androidx.activity.result.contract.ActivityResultContracts
import androidx.core.content.FileProvider
import androidx.core.view.ViewCompat
import androidx.core.view.WindowInsetsCompat
import androidx.webkit.JavaScriptReplyProxy
import androidx.webkit.WebViewCompat
import androidx.webkit.WebViewFeature
import java.io.File
import kotlin.concurrent.thread

class MainActivity : TauriActivity() {
  private var pending: JavaScriptReplyProxy? = null
  private var web: WebView? = null
  /** "页面:块" of a tapped reminder, taken once by the web side. */
  private var target: String? = null
  private val askNotify = registerForActivityResult(
    ActivityResultContracts.RequestPermission()
  ) { granted ->
    if (granted) Reminders.run(this)
    finishTransfer(if (granted) "ok" else "denied")
  }
  private val saveNotes = registerForActivityResult(
    ActivityResultContracts.CreateDocument("application/json")
  ) { transfer(it, true) }
  private val loadNotes = registerForActivityResult(
    ActivityResultContracts.OpenDocument()
  ) { transfer(it, false) }
  private val pickImage = registerForActivityResult(
    ActivityResultContracts.PickVisualMedia()
  ) { image(it) }
  private val pickMedia = registerForActivityResult(
    ActivityResultContracts.PickVisualMedia()
  ) { uri ->
    if (uri != null && contentResolver.getType(uri)?.startsWith("video/") == true) video(uri) else image(uri)
  }
  private val takePhoto = registerForActivityResult(
    ActivityResultContracts.TakePicture()
  ) { taken -> image(if (taken) photoUri() else null) }
  private val recordVideo = registerForActivityResult(
    ActivityResultContracts.CaptureVideo()
  ) { taken -> video(if (taken) cameraUri("video.mp4") else null) }

  private fun cameraFile(name: String) = File(File(cacheDir, "camera").apply { mkdirs() }, name)
  private fun cameraUri(name: String): Uri =
    FileProvider.getUriForFile(this, "$packageName.fileprovider", cameraFile(name))
  private fun photoFile() = cameraFile("photo.jpg")
  private fun photoUri(): Uri = cameraUri("photo.jpg")

  // A recording is already in our cache and is only renamed. A gallery video is
  // copied once. Rust checks the type and moves the file into the asset store.
  private fun video(uri: Uri?) {
    if (pending == null) return
    val out = File(cacheDir, "video-in.bin")
    out.delete()
    if (uri == null) {
      cameraFile("video.mp4").delete()
      return finishTransfer("cancel")
    }
    thread(name = "note-video") {
      val recorded = cameraFile("video.mp4")
      val part = File(cacheDir, "video-in.part")
      val message = try {
        if (uri == cameraUri("video.mp4")) {
          check(recorded.length() > 0)
          check(recorded.renameTo(out))
        } else {
          checkNotNull(contentResolver.openInputStream(uri)).use { input ->
            part.outputStream().use { output ->
              val buffer = ByteArray(256 * 1024)
              var total = 0L
              while (true) {
                val count = input.read(buffer)
                if (count < 0) break
                total += count
                if (total > 2048L * 1024 * 1024) throw java.io.EOFException()
                output.write(buffer, 0, count)
              }
            }
          }
          check(part.renameTo(out))
        }
        "video"
      } catch (_: java.io.EOFException) {
        "视频超过 2 GiB，请选择较短的视频"
      } catch (_: Exception) {
        out.delete()
        "没有收到视频，请重试或检查存储空间"
      } finally {
        part.delete()
        recorded.delete()
      }
      runOnUiThread { finishTransfer(message) }
    }
  }

  // Large photos are re-encoded to at most 2560 px JPEG. ImageDecoder applies the
  // EXIF rotation, so the stored pixels are upright on every device. Small JPEG,
  // PNG, GIF and WebP files are kept byte for byte. Rust re-checks the format.
  private fun image(uri: Uri?) {
    if (pending == null) return
    val out = File(cacheDir, "image-in.bin")
    out.delete()
    if (uri == null) return finishTransfer("cancel")
    thread(name = "note-image") {
      val message = try {
        val raw = File(cacheDir, "image-in.part")
        checkNotNull(contentResolver.openInputStream(uri)).use { input ->
          raw.outputStream().use { output ->
            val buffer = ByteArray(32768)
            var total = 0L
            while (true) {
              val count = input.read(buffer)
              if (count < 0) break
              total += count
              if (total > 40L * 1024 * 1024) throw java.io.EOFException()
              output.write(buffer, 0, count)
            }
          }
        }
        val type = contentResolver.getType(uri) ?: ""
        val keep = raw.length() <= 4L * 1024 * 1024 &&
          type in setOf("image/jpeg", "image/png", "image/gif", "image/webp")
        if (keep || Build.VERSION.SDK_INT < Build.VERSION_CODES.P) {
          check(raw.renameTo(out))
        } else {
          val bitmap = ImageDecoder.decodeBitmap(ImageDecoder.createSource(raw)) { decoder, info, _ ->
            val longest = maxOf(info.size.width, info.size.height)
            if (longest > 2560) {
              val scale = 2560.0 / longest
              decoder.setTargetSize(
                (info.size.width * scale).toInt().coerceAtLeast(1),
                (info.size.height * scale).toInt().coerceAtLeast(1)
              )
            }
            decoder.allocator = ImageDecoder.ALLOCATOR_SOFTWARE
          }
          out.outputStream().use { check(bitmap.compress(Bitmap.CompressFormat.JPEG, 85, it)) }
          bitmap.recycle()
          raw.delete()
        }
        "image"
      } catch (_: java.io.EOFException) {
        "图片超过 40 MiB，请选择较小的图片"
      } catch (_: Exception) {
        out.delete()
        "无法读取这张图片，请换一张或检查存储空间"
      } finally {
        File(cacheDir, "image-in.part").delete()
        photoFile().delete()
      }
      runOnUiThread { finishTransfer(message) }
    }
  }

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
      val data = message.data ?: ""
      try {
        if (data.startsWith("widget:")) {
          Widget.save(this, data.removePrefix("widget:"))
          return@addWebMessageListener finishTransfer("ok")
        }
        if (data.startsWith("remind:")) {
          Reminders.replace(this, data.removePrefix("remind:"))
          return@addWebMessageListener finishTransfer("ok")
        }
        if (data.startsWith("open:")) {
          // Links in notes open in the user's browser or mail app; only web and mail addresses.
          val uri = Uri.parse(data.removePrefix("open:"))
          if (uri.scheme !in setOf("http", "https", "mailto")) return@addWebMessageListener finishTransfer("只能打开网页和邮件链接")
          startActivity(Intent(Intent.ACTION_VIEW, uri).addCategory(Intent.CATEGORY_BROWSABLE))
          return@addWebMessageListener finishTransfer("ok")
        }
        when (data) {
          "export" -> saveNotes.launch("logseq-${System.currentTimeMillis()}.json")
          "import" -> {
            File(cacheDir, "notes-in.json").delete()
            loadNotes.launch(arrayOf("*/*"))
          }
          "pick-image" -> pickImage.launch(
            PickVisualMediaRequest(ActivityResultContracts.PickVisualMedia.ImageOnly)
          )
          "pick-media" -> pickMedia.launch(
            PickVisualMediaRequest(ActivityResultContracts.PickVisualMedia.ImageAndVideo)
          )
          "take-photo" -> {
            photoFile().delete()
            takePhoto.launch(photoUri())
          }
          "record-video" -> {
            cameraFile("video.mp4").delete()
            recordVideo.launch(cameraUri("video.mp4"))
          }
          "remind-status" -> finishTransfer(
            "notify=${if (Reminders.notificationsOn(this)) 1 else 0};exact=${if (Reminders.exactAllowed(this)) 1 else 0}"
          )
          "take-target" -> {
            val taken = target ?: "none"
            target = null
            finishTransfer(taken)
          }
          "notify-permission" -> when {
            Reminders.notificationsOn(this) -> finishTransfer("ok")
            Build.VERSION.SDK_INT >= 33 && shouldAsk() -> askNotify.launch(Manifest.permission.POST_NOTIFICATIONS)
            else -> {
              startActivity(Intent(Settings.ACTION_APP_NOTIFICATION_SETTINGS).putExtra(Settings.EXTRA_APP_PACKAGE, packageName))
              finishTransfer("settings")
            }
          }
          "exact-settings" -> {
            if (Build.VERSION.SDK_INT >= 31) {
              startActivity(Intent(Settings.ACTION_REQUEST_SCHEDULE_EXACT_ALARM, Uri.parse("package:$packageName")))
            }
            finishTransfer("ok")
          }
          else -> finishTransfer("无效的文件操作")
        }
      } catch (_: android.content.ActivityNotFoundException) {
        finishTransfer(if (data.startsWith("open:")) "这台手机没有可以打开这个链接的应用" else "这台手机没有可用的相机或相册应用")
      } catch (_: Exception) {
        finishTransfer("无法打开系统文件选择器")
      }
    }
  }

  // The system dialog can be shown until the user has declined twice; after that only settings help.
  private fun shouldAsk(): Boolean {
    val prefs = getSharedPreferences("task-reminders", MODE_PRIVATE)
    val asked = prefs.getBoolean("asked", false)
    if (asked && !shouldShowRequestPermissionRationale(Manifest.permission.POST_NOTIFICATIONS)) return false
    prefs.edit().putBoolean("asked", true).apply()
    return true
  }

  private fun takeTarget(intent: Intent?) {
    if (intent?.getBooleanExtra(Widget.EXTRA_CAPTURE, false) == true) {
      intent.removeExtra(Widget.EXTRA_CAPTURE)
      target = "capture"
      web?.evaluateJavascript("window.dispatchEvent(new Event('task-target'))", null)
      return
    }
    val page = intent?.getLongExtra(Reminders.EXTRA_PAGE, 0) ?: 0
    val block = intent?.getLongExtra(Reminders.EXTRA_BLOCK, 0) ?: 0
    if (page <= 0 || block <= 0) return
    target = "$page:$block"
    intent?.removeExtra(Reminders.EXTRA_PAGE)
    web?.evaluateJavascript("window.dispatchEvent(new Event('task-target'))", null)
  }

  override fun onNewIntent(intent: Intent) {
    super.onNewIntent(intent)
    takeTarget(intent)
  }

  override fun onCreate(savedInstanceState: Bundle?) {
    enableEdgeToEdge(
      statusBarStyle = SystemBarStyle.light(0, 0x66000000),
      navigationBarStyle = SystemBarStyle.light(0, 0x66000000)
    )
    super.onCreate(savedInstanceState)
    if (savedInstanceState == null) takeTarget(intent)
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
    web = webView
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
