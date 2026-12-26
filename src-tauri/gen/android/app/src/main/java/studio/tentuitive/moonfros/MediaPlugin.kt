package studio.tentuitive.moonfros

import android.Manifest
import android.app.Activity
import android.content.ClipData
import android.content.ContentUris
import android.content.Context
import android.content.Intent
import android.content.pm.ActivityInfo
import android.content.pm.PackageManager
import android.content.res.Configuration
import android.graphics.Color
import android.graphics.Typeface
import android.net.Uri
import android.os.Build
import android.os.Environment
import android.provider.DocumentsContract
import android.provider.MediaStore
import android.util.AttributeSet
import android.view.LayoutInflater
import android.view.MotionEvent
import android.view.TextureView
import android.view.View
import android.view.ViewGroup
import android.view.WindowManager
import android.webkit.MimeTypeMap
import android.widget.FrameLayout
import androidx.activity.result.ActivityResult
import androidx.annotation.OptIn
import androidx.annotation.RequiresApi
import androidx.appcompat.app.AppCompatActivity
import androidx.core.app.ActivityCompat
import androidx.core.content.FileProvider
import androidx.core.view.WindowCompat
import androidx.core.view.WindowInsetsCompat
import androidx.core.view.WindowInsetsControllerCompat
import java.io.File
import java.io.FileOutputStream
import java.util.Locale
import androidx.media3.common.C
import androidx.media3.common.Format
import androidx.media3.common.MediaItem
import androidx.media3.common.PlaybackParameters
import androidx.media3.common.Player
import androidx.media3.common.TrackSelectionOverride
import androidx.media3.common.Tracks
import androidx.media3.common.VideoSize
import androidx.media3.common.util.UnstableApi
import androidx.media3.exoplayer.DecoderReuseEvaluation
import androidx.media3.exoplayer.ExoPlayer
import androidx.media3.exoplayer.analytics.AnalyticsListener
import androidx.media3.ui.AspectRatioFrameLayout
import androidx.media3.ui.CaptionStyleCompat
import androidx.media3.ui.PlayerView
import app.tauri.annotation.ActivityCallback
import app.tauri.annotation.Command
import app.tauri.annotation.Permission
import app.tauri.annotation.PermissionCallback
import app.tauri.annotation.TauriPlugin
import app.tauri.plugin.Invoke
import app.tauri.plugin.JSArray
import app.tauri.plugin.JSObject
import app.tauri.plugin.Plugin

/**
 * The phone side of the app: folder picker, folder scan and Media3 playback.
 *
 * Rust talks to this class through one command, `control`, with an `action`
 * string. Folder picking and playback use the main thread; the folder scan
 * runs on its own thread.
 */
/** A Media3 PlayerView that lets touches fall through to the page under it. */
@OptIn(UnstableApi::class)
class PassThroughPlayerView @JvmOverloads constructor(
  context: Context,
  attrs: AttributeSet? = null
) : PlayerView(context, attrs) {
  override fun dispatchTouchEvent(ev: MotionEvent): Boolean = false
  override fun onTouchEvent(ev: MotionEvent): Boolean = false
}

@OptIn(UnstableApi::class)
@TauriPlugin(
  permissions = [
    Permission(strings = [Manifest.permission.READ_MEDIA_VIDEO], alias = "videoLibrary"),
    Permission(strings = [Manifest.permission.READ_EXTERNAL_STORAGE], alias = "externalStorage")
  ]
)
class MediaPlugin(private val host: Activity) : Plugin(host) {

  private var player: ExoPlayer? = null
  private var playerView: PlayerView? = null
  private var currentPath: String = ""
  private var currentName: String = ""
  private var savedVolume: Double = 100.0
  private var muted: Boolean = false
  private var subSize: Double = 55.0
  private var subPos: Double = 90.0
  private var subColor: Int = Color.WHITE
  private var subOutline: Int = Color.BLACK
  private var subBackground: Int = Color.TRANSPARENT
  private var subBold: Boolean = false
  private var fullscreen: Boolean = false
  private var aspectMode: String = "fit"
  private var screenBrightness: Double = 100.0
  private var videoWidth: Int = 0
  private var videoHeight: Int = 0
  // Last player rectangle in dp, so aspect changes and rebuilds can re-lay out.
  private var rectX: Double = 0.0
  private var rectY: Double = 0.0
  private var rectW: Double = 0.0
  private var rectH: Double = 0.0
  // Live playback telemetry for the info panel (Media3 analytics).
  private var currentUri: Uri? = null
  private var externalSubs: MutableList<MediaItem.SubtitleConfiguration> = mutableListOf()
  private var orientationMode: String = "auto"
  private var keepAwake: Boolean = true
  private var screenLocked: Boolean = false
  private var videoDecoder: String = ""
  private var audioDecoder: String = ""
  private var droppedFrames: Int = 0
  private var bufferedSec: Double = 0.0
  private var fpsValue: Double = 0.0
  private var videoBitrate: Long = 0L
  private var audioBitrate: Long = 0L
  private var channelsValue: Int = 0
  private var aspectZoom: Double = 1.0
  private var previousOrientation: Int = ActivityInfo.SCREEN_ORIENTATION_UNSPECIFIED

  init {
    current = this
  }

  private data class TrackRef(val group: Tracks.Group, val index: Int)

  @Command
  fun control(invoke: Invoke) {
    try {
      val args = invoke.getArgs()
      val action = args.getString("action")
      when (action) {
        "pickFolder" -> pickFolder(invoke)
        "scanFolder" -> scanFolderWithPermission(invoke, args)
        "open" -> ui(invoke) {
          openInternal(
            args.getString("path"),
            args.optDouble("x", 0.0),
            args.optDouble("y", 0.0),
            args.optDouble("w", 0.0),
            args.optDouble("h", 0.0)
          )
          statusObject()
        }
        "status" -> ui(invoke) { statusObject() }
        "playPause" -> ui(invoke) {
          player?.let { p ->
            if (p.isPlaying) {
              p.pause()
            } else {
              if (p.playbackState == Player.STATE_ENDED) p.seekTo(0)
              p.play()
            }
          }
          statusObject()
        }
        "seek" -> ui(invoke) {
          player?.seekTo(secondsToMs(args.optDouble("position", 0.0)))
          statusObject()
        }
        "seekBy" -> ui(invoke) {
          player?.let { p ->
            val target = p.currentPosition + secondsToMs(args.optDouble("delta", 0.0))
            val end = if (p.duration == C.TIME_UNSET) Long.MAX_VALUE else p.duration
            p.seekTo(target.coerceIn(0L, end.coerceAtLeast(0L)))
          }
          statusObject()
        }
        "volume" -> ui(invoke) {
          savedVolume = args.optDouble("volume", savedVolume).coerceIn(0.0, 100.0)
          applyVolume()
          statusObject()
        }
        "mute" -> ui(invoke) {
          muted = args.getBoolean("mute")
          applyVolume()
          statusObject()
        }
        "speed" -> ui(invoke) {
          val speed = args.optDouble("speed", 1.0).coerceIn(0.25, 4.0).toFloat()
          player?.playbackParameters = PlaybackParameters(speed)
          statusObject()
        }
        "rect" -> ui(invoke) {
          updateRect(
            args.optDouble("x", 0.0),
            args.optDouble("y", 0.0),
            args.optDouble("w", 0.0),
            args.optDouble("h", 0.0)
          )
          statusObject()
        }
        "close" -> ui(invoke) {
          releasePlayer()
          statusObject()
        }
        "setAspect" -> ui(invoke) {
          val mode = args.getString("mode").lowercase()
          if (mode == "fit" || mode == "fill" || mode == "original" || mode == "stretch" ||
            mode == "auto" || mode == "zoom"
          ) {
            aspectMode = mode
            layoutForAspect()
          }
          statusObject()
        }
        "setAspectZoom" -> ui(invoke) {
          val zoom = args.optDouble("zoom", 1.0).coerceIn(1.0, 4.0)
          aspectZoom = zoom
          layoutForAspect()
          statusObject()
        }
        // Vertical swipe on the left side of the video adjusts screen brightness.
        "brightness" -> ui(invoke) {
          screenBrightness = args.optDouble("value", screenBrightness).coerceIn(5.0, 100.0)
          applyScreenBrightness()
          statusObject()
        }
        // Rebuild the pipeline at the same position, for black-screen recovery.
        "fixVideo" -> ui(invoke) {
          val p = player
          if (p != null) {
            val at = p.currentPosition
            val path = currentPath
            val wasPlaying = p.playWhenReady
            val width = rectW
            val height = rectH
            val left = rectX
            val top = rectY
            // openInternal releases the old pipeline itself and keeps the
            // external subtitle list because the file is the same.
            openInternal(path, left, top, width, height)
            player?.let { fresh ->
              if (at > 0) fresh.seekTo(at)
              fresh.playWhenReady = wasPlaying
            }
          }
          statusObject()
        }
        "cycleTrack" -> ui(invoke) {
          cycleTrack(args.getString("kind"))
          statusObject()
        }
        "toggleSubs" -> ui(invoke) {
          toggleSubtitles()
          statusObject()
        }
        "trackSelect" -> ui(invoke) {
          player?.let { setTrackSelection(it, trackType(args.getString("kind")), args.optInt("id", 0)) }
          statusObject()
        }
        "subtitleStyle" -> ui(invoke) {
          if (!args.isNull("size")) subSize = args.optDouble("size", subSize).coerceIn(20.0, 120.0)
          if (!args.isNull("position")) subPos = args.optDouble("position", subPos).coerceIn(0.0, 100.0)
          if (!args.isNull("color")) parseColor(args.getString("color"))?.let { subColor = it }
          if (!args.isNull("outline")) parseColor(args.getString("outline"))?.let { subOutline = it }
          if (!args.isNull("background")) parseColor(args.getString("background"))?.let { subBackground = it }
          if (!args.isNull("bold")) subBold = args.getBoolean("bold")
          applySubtitleStyle()
          statusObject()
        }
        "addSubtitle" -> ui(invoke) {
          val subPath = args.getString("path")
          if (subPath.isNotEmpty()) addExternalSubtitle(subPath)
          statusObject()
        }
        "pickSubtitle" -> pickSubtitle(invoke)
        "screenshot" -> host.runOnUiThread {
          try {
            val out = JSObject()
            out.put("path", takeScreenshot())
            invoke.resolve(out)
          } catch (e: Throwable) {
            invoke.reject(e.message ?: "Could not save a screenshot.")
          }
        }
        "orientation" -> ui(invoke) {
          val mode = args.getString("mode")
          if (mode.isNotEmpty()) setOrientation(mode)
          orientationObject()
        }
        "keepAwake" -> ui(invoke) {
          keepAwake = args.getBoolean("on")
          applyKeepAwake()
          JSObject()
        }
        "screenLock" -> ui(invoke) {
          screenLocked = args.getBoolean("on")
          JSObject()
        }
        "reload" -> ui(invoke) {
          player?.let { p ->
            val at = p.currentPosition
            p.prepare()
            p.seekTo(at)
            p.playWhenReady = true
          }
          statusObject()
        }
        "skip" -> ui(invoke) { statusObject() }
        "fullscreen" -> ui(invoke) {
          fullscreen = args.getBoolean("on")
          applyFullscreen(fullscreen)
          statusObject()
        }
        "browseFolder" -> browseFolder(invoke, args)
        "mediaInfo" -> uiText(invoke) { mediaInfoText() }
        // Open an https link (release page / APK download) in the browser.
        "openUrl" -> {
          val url = args.getString("url")
          if (!url.startsWith("https://")) {
            invoke.reject("Only https links can be opened")
          } else {
            host.runOnUiThread {
              try {
                host.startActivity(Intent(Intent.ACTION_VIEW, Uri.parse(url)))
                invoke.resolve(JSObject())
              } catch (e: Exception) {
                invoke.reject("Could not open the link: ${e.message}")
              }
            }
          }
        }
        // The user pressed Back on the first screen: close the app the normal way.
        "exit" -> {
          host.runOnUiThread { host.finish() }
          invoke.resolve(JSObject())
        }
        // A video URI handed over by Open With or Share. Taking it clears it,
        // so the same file is never opened twice.
        "takeExternal" -> {
          val out = JSObject()
          val pending = MainActivity.takePendingExternal()
          if (!pending.isNullOrEmpty()) out.put("uri", pending)
          invoke.resolve(out)
        }
        // Open the Android share sheet for a library file.
        "share" -> shareFile(invoke, args.getString("path"))
        else -> invoke.reject("Unknown media action: $action")
      }
    } catch (e: Throwable) {
      invoke.reject(e.message ?: "The media action failed.")
    }
  }

  private fun ui(invoke: Invoke, block: () -> JSObject) {
    host.runOnUiThread {
      try {
        invoke.resolve(block())
      } catch (e: Throwable) {
        invoke.reject(e.message ?: "The media action failed.")
      }
    }
  }

  private fun uiText(invoke: Invoke, block: () -> String) {
    host.runOnUiThread {
      try {
        invoke.resolveObject(block())
      } catch (e: Throwable) {
        invoke.reject(e.message ?: "The media action failed.")
      }
    }
  }

  // -------------------------------------------------------------------------
  // Folder picker
  // -------------------------------------------------------------------------

  private fun pickFolder(invoke: Invoke) {
    host.runOnUiThread {
      try {
        val intent = Intent(Intent.ACTION_OPEN_DOCUMENT_TREE).apply {
          addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION or Intent.FLAG_GRANT_PERSISTABLE_URI_PERMISSION)
        }
        startActivityForResult(invoke, intent, "pickFolderResult")
      } catch (e: Throwable) {
        invoke.reject(e.message ?: "Could not open the folder picker.")
      }
    }
  }

  @ActivityCallback
  fun pickFolderResult(invoke: Invoke, result: ActivityResult) {
    try {
      if (result.resultCode != Activity.RESULT_OK) {
        // Closed without picking: an empty answer, not an error.
        invoke.resolve(JSObject())
        return
      }
      val uri = result.data?.data
      if (uri == null) {
        invoke.reject("The folder picker returned no folder.")
        return
      }
      try {
        host.contentResolver.takePersistableUriPermission(uri, Intent.FLAG_GRANT_READ_URI_PERMISSION)
      } catch (_: SecurityException) {
        // Some providers do not offer a lasting grant; the scan still works now.
      }
      val out = JSObject()
      out.put("uri", uri.toString())
      invoke.resolve(out)
    } catch (e: Throwable) {
      invoke.reject(e.message ?: "Could not use the picked folder.")
    }
  }

  // -------------------------------------------------------------------------
  // Folder scan
  // -------------------------------------------------------------------------

  private fun parseColor(raw: String): Int? {
    val text = raw.trim()
    if (text.isEmpty()) return null
    return try {
      if (text.startsWith("#")) Color.parseColor(text) else Color.parseColor("#$text")
    } catch (_: Throwable) {
      null
    }
  }

  // -------------------------------------------------------------------------
  // External subtitles (Storage Access Framework picker)
  // -------------------------------------------------------------------------

  private fun pickSubtitle(invoke: Invoke) {
    host.runOnUiThread {
      try {
        val intent = Intent(Intent.ACTION_OPEN_DOCUMENT).apply {
          addCategory(Intent.CATEGORY_OPENABLE)
          type = "*/*"
          putExtra(
            Intent.EXTRA_MIME_TYPES,
            arrayOf(
              "application/x-subrip", "text/plain", "text/vtt", "application/ttml+xml",
              "application/octet-stream", "application/x-subtitle", "text/*", "application/*"
            )
          )
          addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION or Intent.FLAG_GRANT_PERSISTABLE_URI_PERMISSION)
        }
        startActivityForResult(invoke, intent, "pickSubtitleResult")
      } catch (e: Throwable) {
        invoke.reject(e.message ?: "Could not open the subtitle picker.")
      }
    }
  }

  @ActivityCallback
  fun pickSubtitleResult(invoke: Invoke, result: ActivityResult) {
    try {
      if (result.resultCode != Activity.RESULT_OK) {
        invoke.resolve(JSObject())
        return
      }
      val uri = result.data?.data
      if (uri == null) {
        invoke.reject("The subtitle picker returned no file.")
        return
      }
      try {
        host.contentResolver.takePersistableUriPermission(uri, Intent.FLAG_GRANT_READ_URI_PERMISSION)
      } catch (_: Throwable) {
      }
      val out = JSObject()
      out.put("uri", uri.toString())
      invoke.resolve(out)
    } catch (e: Throwable) {
      invoke.reject(e.message ?: "Could not use the picked subtitle.")
    }
  }

  // -------------------------------------------------------------------------
  // VLC-style device folder browser inside a granted folder (SAF tree)
  // -------------------------------------------------------------------------

  private fun browseFolder(invoke: Invoke, args: JSObject) {
    val tree = args.getString("uri")
    val docId = args.getString("docId")
    if (tree.isEmpty()) {
      invoke.reject("No folder was given.")
      return
    }
    Thread {
      try {
        val treeUri = Uri.parse(tree)
        val resolver = host.contentResolver
        val rootId = DocumentsContract.getTreeDocumentId(treeUri)
        val currentId = docId.ifEmpty { rootId }
        val isRoot = currentId == rootId
        var folderName = ""
        // Query the folder itself for its display name (best effort).
        try {
          val docUri = DocumentsContract.buildDocumentUriUsingTree(treeUri, currentId)
          resolver.query(
            docUri,
            arrayOf(
              DocumentsContract.Document.COLUMN_DISPLAY_NAME,
              DocumentsContract.Document.COLUMN_MIME_TYPE
            ),
            null, null, null
          )?.use { c ->
            if (c.moveToFirst()) {
              folderName = c.getString(0) ?: ""
              val mime = c.getString(1) ?: ""
              if (mime.isNotEmpty() && mime != DocumentsContract.Document.MIME_TYPE_DIR) {
                throw IllegalArgumentException("This item is not a folder.")
              }
            }
          }
        } catch (e: SecurityException) {
          throw e
        } catch (_: Throwable) {
        }
        val childrenUri = DocumentsContract.buildChildDocumentsUriUsingTree(treeUri, currentId)
        val projection = arrayOf(
          DocumentsContract.Document.COLUMN_DOCUMENT_ID,
          DocumentsContract.Document.COLUMN_DISPLAY_NAME,
          DocumentsContract.Document.COLUMN_MIME_TYPE,
          DocumentsContract.Document.COLUMN_SIZE,
          DocumentsContract.Document.COLUMN_LAST_MODIFIED
        )
        val folders = ArrayList<Pair<String, JSObject>>()
        val videos = ArrayList<Pair<String, JSObject>>()
        val c = resolver.query(childrenUri, projection, null, null, null)
          ?: throw IllegalStateException("The folder provider returned no listing.")
        c.use { cursor ->
          while (cursor.moveToNext()) {
            val id = cursor.getString(0) ?: continue
            val name = cursor.getString(1) ?: continue
            val mime = cursor.getString(2) ?: ""
            if (mime == DocumentsContract.Document.MIME_TYPE_DIR) {
              val f = JSObject()
              f.put("docId", id)
              f.put("name", name)
              folders.add(name.lowercase(Locale.ROOT) to f)
            } else if (mime.startsWith("video/") || isVideoName(name)) {
              val docUri = DocumentsContract.buildDocumentUriUsingTree(treeUri, id)
              val v = JSObject()
              v.put("uri", docUri.toString())
              v.put("name", name)
              v.put("docId", id)
              v.put("size", if (cursor.isNull(3)) 0L else cursor.getLong(3))
              v.put("mtime", if (cursor.isNull(4)) 0L else cursor.getLong(4) / 1000L)
              videos.add(name.lowercase(Locale.ROOT) to v)
            }
          }
        }
        folders.sortBy { it.first }
        videos.sortBy { it.first }
        val out = JSObject()
        out.put("uri", tree)
        out.put("docId", currentId)
        out.put("rootId", rootId)
        out.put("isRoot", isRoot)
        if (folderName.isNotEmpty()) out.put("name", folderName)
        val folderArr = JSArray()
        for ((_, f) in folders) folderArr.put(f)
        val videoArr = JSArray()
        for ((_, v) in videos) videoArr.put(v)
        out.put("folders", folderArr)
        out.put("videos", videoArr)
        invoke.resolve(out)
      } catch (e: SecurityException) {
        invoke.reject(
          "Folder access was revoked or is restricted. Pick the folder again to restore access."
        )
      } catch (e: Throwable) {
        invoke.reject(e.message ?: "Could not open this folder.")
      }
    }.start()
  }

  private data class TreeScan(val files: List<JSObject>, val denied: Boolean, val error: String?)

  /** True when the app may read the shared video library, or the OS is old
   *  enough that MediaStore needs no runtime permission. */
  private fun hasVideoLibraryPermission(): Boolean {
    if (Build.VERSION.SDK_INT < Build.VERSION_CODES.Q) return true
    val permission =
      if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU) Manifest.permission.READ_MEDIA_VIDEO
      else Manifest.permission.READ_EXTERNAL_STORAGE
    return ActivityCompat.checkSelfPermission(host, permission) == PackageManager.PERMISSION_GRANTED
  }

  private var pendingScanArgs: JSObject? = null

  /** Asks for the video library permission once on Android 10+, then scans.
   *  A refused prompt is not an error: the picked-folder walk still runs. */
  private fun scanFolderWithPermission(invoke: Invoke, args: JSObject) {
    if (hasVideoLibraryPermission()) {
      scanFolder(invoke, args, true)
      return
    }
    host.runOnUiThread {
      try {
        if (pendingScanArgs != null) {
          invoke.reject("A folder scan is already waiting for the video permission.")
          return@runOnUiThread
        }
        pendingScanArgs = args
        val alias =
          if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU) "videoLibrary" else "externalStorage"
        requestPermissionForAlias(alias, invoke, "videoPermissionResult")
      } catch (e: Throwable) {
        pendingScanArgs = null
        scanFolder(invoke, args, false)
      }
    }
  }

  @PermissionCallback
  private fun videoPermissionResult(invoke: Invoke) {
    val args = pendingScanArgs ?: JSObject()
    pendingScanArgs = null
    scanFolder(invoke, args, hasVideoLibraryPermission())
  }

  private fun scanFolder(invoke: Invoke, args: JSObject, mediaStoreAllowed: Boolean) {
    val tree = args.getString("uri")
    if (tree.isEmpty()) {
      invoke.reject("No folder was given.")
      return
    }
    Thread {
      try {
        val treeUri = Uri.parse(tree)
        // SAF document URIs and shared-storage (MediaStore) results are
        // merged, keeping the SAF URI when both know the same file.
        val merged = LinkedHashMap<String, JSObject>()
        var denied = false
        var failure: String? = null
        try {
          val treeScan = scanTree(treeUri)
          denied = treeScan.denied
          failure = treeScan.error
          for (f in treeScan.files) merged.putIfAbsent(dedupeKey(f), f)
        } catch (e: SecurityException) {
          denied = true
          failure = e.message ?: "permission denied"
        } catch (e: Throwable) {
          failure = e.message ?: e.javaClass.simpleName
        }
        // Shared storage is a second source: on Android 10+ MediaStore can
        // still list videos inside a folder whose SAF grant is restricted or
        // was revoked. Errors here never hide a successful SAF scan.
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.Q && mediaStoreAllowed) {
          try {
            for (f in scanMediaStore(treeUri)) {
              val key = dedupeKey(f)
              if (key.isNotEmpty()) merged.putIfAbsent(key, f)
            }
          } catch (_: Throwable) {
            // No MediaStore access: the SAF result stands.
          }
        }
        val files = ArrayList<JSObject>(merged.values)
        // An accessible but empty folder is not an error. Only a denied or
        // failed folder walk with nothing found through MediaStore is.
        if (files.isEmpty() && failure != null) {
          val detail = if (!failure.isNullOrEmpty()) " ($failure)" else ""
          if (denied) {
            invoke.reject(
              "Folder access was revoked or is restricted$detail. " +
                "Pick the folder again to restore access, or add a different folder."
            )
          } else {
            invoke.reject(
              "Could not scan this folder$detail. Pick the folder again, or add a different folder."
            )
          }
          return@Thread
        }
        val out = JSObject()
        out.put("folder", tree)
        val arr = JSArray()
        for (f in files) arr.put(f)
        out.put("files", arr)
        out.put("denied", denied)
        if (denied) {
          out.put(
            "warning",
            "Folder access was revoked or restricted; showing videos found through shared storage instead. " +
              "Pick the folder again to restore full access."
          )
        }
        invoke.resolve(out)
      } catch (e: Throwable) {
        invoke.reject(e.message ?: "Could not scan this folder.")
      }
    }.start()
  }

  /** Case-insensitive display path, used to merge SAF and MediaStore results. */
  private fun dedupeKey(f: JSObject): String =
    f.getString("relative").replace('\\', '/').trimStart('/').lowercase(Locale.ROOT)

  private fun scanTree(treeUri: Uri): TreeScan {
    val out = ArrayList<JSObject>()
    val resolver = host.contentResolver
    val rootId = try {
      DocumentsContract.getTreeDocumentId(treeUri)
    } catch (e: Throwable) {
      return TreeScan(out, false, e.message ?: "not a folder URI")
    }
    val projection = arrayOf(
      DocumentsContract.Document.COLUMN_DOCUMENT_ID,
      DocumentsContract.Document.COLUMN_DISPLAY_NAME,
      DocumentsContract.Document.COLUMN_MIME_TYPE,
      DocumentsContract.Document.COLUMN_SIZE,
      DocumentsContract.Document.COLUMN_LAST_MODIFIED
    )
    val stack = ArrayDeque<Pair<String, String>>()
    stack.addLast(rootId to "")
    var visited = 0
    var first = true
    var denied = false
    var error: String? = null
    while (stack.isNotEmpty() && visited < 50000 && out.size < 50000) {
      val (docId, prefix) = stack.removeLast()
      visited += 1
      val childrenUri = DocumentsContract.buildChildDocumentsUriUsingTree(treeUri, docId)
      try {
        val c = resolver.query(childrenUri, projection, null, null, null)
        if (c == null) {
          if (error == null) error = "the folder provider returned no listing"
          if (first) return TreeScan(out, true, error)
        } else {
          c.use { cursor ->
            while (cursor.moveToNext()) {
              val id = cursor.getString(0) ?: continue
              val name = cursor.getString(1) ?: continue
              val mime = cursor.getString(2) ?: ""
              if (mime == DocumentsContract.Document.MIME_TYPE_DIR) {
                val next = if (prefix.isEmpty()) name else "$prefix/$name"
                stack.addLast(id to next)
              } else if (isVideoName(name)) {
                val docUri = DocumentsContract.buildDocumentUriUsingTree(treeUri, id)
                val rel = if (prefix.isEmpty()) name else "$prefix/$name"
                val f = JSObject()
                f.put("uri", docUri.toString())
                f.put("relative", rel)
                f.put("size", if (cursor.isNull(3)) 0L else cursor.getLong(3))
                f.put("mtime", if (cursor.isNull(4)) 0L else cursor.getLong(4) / 1000L)
                out.add(f)
              }
            }
          }
        }
      } catch (e: SecurityException) {
        denied = true
        if (error == null) error = e.message ?: "permission denied"
        if (first) return TreeScan(out, true, error)
      } catch (e: Throwable) {
        if (error == null) error = e.message ?: e.javaClass.simpleName
        if (first) return TreeScan(out, denied, error)
      }
      first = false
    }
    return TreeScan(out, denied, error)
  }

  @RequiresApi(Build.VERSION_CODES.Q)
  private fun scanMediaStore(treeUri: Uri): List<JSObject> {
    val out = ArrayList<JSObject>()
    val docId = try {
      DocumentsContract.getTreeDocumentId(treeUri)
    } catch (_: Throwable) {
      return out
    }
    val colon = docId.indexOf(':')
    if (colon < 0) return out
    val volume = docId.substring(0, colon)
    val sub = docId.substring(colon + 1).trim('/')
    val collection = when {
      volume.equals("primary", ignoreCase = true) ->
        MediaStore.Video.Media.getContentUri(MediaStore.VOLUME_EXTERNAL_PRIMARY)
      Regex("^[0-9A-Fa-f]{4}-[0-9A-Fa-f]{4}$").matches(volume) ->
        MediaStore.Video.Media.getContentUri(volume)
      else -> return out
    }
    val projection = arrayOf(
      MediaStore.Video.Media._ID,
      MediaStore.Video.Media.DISPLAY_NAME,
      MediaStore.Video.Media.RELATIVE_PATH,
      MediaStore.Video.Media.SIZE,
      MediaStore.Video.Media.DATE_MODIFIED
    )
    val escaped = sub.replace("\\", "\\\\").replace("%", "\\%").replace("_", "\\_")
    val selection = if (sub.isEmpty()) null else "${MediaStore.Video.Media.RELATIVE_PATH} LIKE ? ESCAPE '\\'"
    val selectionArgs = if (sub.isEmpty()) null else arrayOf("$escaped/%")
    try {
      host.contentResolver.query(
        collection,
        projection,
        selection,
        selectionArgs,
        "${MediaStore.Video.Media.DISPLAY_NAME} COLLATE NOCASE ASC"
      )?.use { c ->
        while (c.moveToNext() && out.size < 50000) {
          val id = c.getLong(0)
          val name = c.getString(1) ?: continue
          if (!isVideoName(name)) continue
          val relPath = c.getString(2) ?: ""
          // RELATIVE_PATH is from the storage root, the tree URI from the
          // folder the user picked. Report paths inside the picked folder so
          // both sources share one relative path.
          val full = (relPath.trimEnd('/') + "/" + name).trimStart('/')
          val rel = relativeUnder(full, sub) ?: continue
          val f = JSObject()
          f.put("uri", ContentUris.withAppendedId(collection, id).toString())
          f.put("relative", rel)
          f.put("size", if (c.isNull(3)) 0L else c.getLong(3))
          f.put("mtime", if (c.isNull(4)) 0L else c.getLong(4))
          out.add(f)
        }
      }
    } catch (e: SecurityException) {
      // Let the caller offer guidance instead of silently returning nothing.
      throw e
    } catch (_: Throwable) {
      // No MediaStore access: the tree result (possibly empty) stands.
    }
    return out
  }

  /** Strips the picked folder prefix (`sub`) from a MediaStore path. */
  private fun relativeUnder(full: String, sub: String): String? {
    val clean = full.trimStart('/')
    if (sub.isEmpty()) return clean
    if (clean.length <= sub.length + 1) return null
    if (!clean.substring(0, sub.length).equals(sub, ignoreCase = true)) return null
    if (clean[sub.length] != '/') return null
    return clean.substring(sub.length + 1)
  }

  private fun isVideoName(name: String): Boolean {
    val dot = name.lastIndexOf('.')
    if (dot < 0) return false
    return VIDEO_EXTENSIONS.contains(name.substring(dot + 1).lowercase())
  }

  // -------------------------------------------------------------------------
  // Sharing
  // -------------------------------------------------------------------------

  private data class ShareTarget(val uri: Uri, val name: String, val mime: String)

  /** Opens the Android share sheet for a library file. */
  private fun shareFile(invoke: Invoke, path: String) {
    val raw = path.trim()
    if (raw.isEmpty()) {
      invoke.reject("No file was given to share.")
      return
    }
    Thread {
      try {
        val target = shareableUri(raw)
        val send = Intent(Intent.ACTION_SEND).apply {
          type = target.mime
          putExtra(Intent.EXTRA_STREAM, target.uri)
          putExtra(Intent.EXTRA_TITLE, target.name)
          clipData = ClipData.newUri(host.contentResolver, target.name, target.uri)
          addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION)
        }
        host.runOnUiThread {
          try {
            val chooser = Intent.createChooser(send, "Share ${target.name}").apply {
              addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION)
            }
            host.startActivity(chooser)
            invoke.resolve(JSObject())
          } catch (e: Throwable) {
            invoke.reject(e.message ?: "Could not open the share sheet.")
          }
        }
      } catch (e: Throwable) {
        invoke.reject(e.message ?: "Could not prepare this file for sharing.")
      }
    }.start()
  }

  private fun shareableUri(raw: String): ShareTarget {
    val parsed = Uri.parse(raw)
    val scheme = parsed.scheme?.lowercase(Locale.ROOT) ?: ""
    val name = displayNameFor(parsed).ifEmpty { "video" }
    val mime = mimeFor(parsed, name)
    if (scheme == "content") {
      // Content URIs the app can already read are shared as-is with a
      // temporary read grant (SAF documents, MediaStore videos).
      return ShareTarget(parsed, name, mime)
    }
    val file = if (scheme == "file") File(parsed.path ?: raw) else File(raw)
    if (!file.isFile) throw IllegalArgumentException("The file is not available to share.")
    return try {
      val uri = FileProvider.getUriForFile(host, "${host.packageName}.fileprovider", file)
      ShareTarget(uri, name, mime)
    } catch (_: IllegalArgumentException) {
      // Outside the FileProvider roots (for example a removable drive):
      // stage a copy in the app cache, which is always shareable.
      val dir = File(host.cacheDir, "shared").apply { mkdirs() }
      val safe = name.replace(Regex("[^A-Za-z0-9._ -]"), "_").ifEmpty { "video" }
      val copy = File(dir, safe)
      file.inputStream().use { input ->
        copy.outputStream().use { output -> input.copyTo(output) }
      }
      val uri = FileProvider.getUriForFile(host, "${host.packageName}.fileprovider", copy)
      ShareTarget(uri, safe, mime)
    }
  }

  private fun mimeFor(uri: Uri, name: String): String {
    try {
      val resolved = host.contentResolver.getType(uri)
      if (!resolved.isNullOrEmpty() && resolved != "application/octet-stream") return resolved
    } catch (_: Throwable) {
    }
    val ext = name.substringAfterLast('.', "").lowercase(Locale.ROOT)
    val fromMap = MimeTypeMap.getSingleton().getMimeTypeFromExtension(ext)
    if (!fromMap.isNullOrEmpty()) return fromMap
    return when (ext) {
      "mkv" -> "video/x-matroska"
      "avi" -> "video/x-msvideo"
      "mov" -> "video/quicktime"
      "ts", "m2ts" -> "video/mp2t"
      "flv" -> "video/x-flv"
      "wmv" -> "video/x-ms-wmv"
      "webm" -> "video/webm"
      else -> "video/*"
    }
  }

  // -------------------------------------------------------------------------
  // Media3 / ExoPlayer playback
  // -------------------------------------------------------------------------

  private fun secondsToMs(seconds: Double): Long = (seconds * 1000.0).toLong()

  private fun openInternal(path: String, x: Double, y: Double, w: Double, h: Double) {
    val sameFile = path.isNotEmpty() && path == currentPath
    // Remember how the app was oriented before playback so closing the player
    // restores the previous policy instead of a hard-coded one.
    if (player == null) {
      previousOrientation = try {
        host.requestedOrientation
      } catch (_: Throwable) {
        ActivityInfo.SCREEN_ORIENTATION_UNSPECIFIED
      }
    }
    releasePlayer(false)
    if (path.isEmpty()) return
    val uri = Uri.parse(path)
    currentUri = uri
    currentPath = path
    currentName = displayNameFor(uri)
    if (!sameFile) externalSubs = mutableListOf()
    rectX = x
    rectY = y
    rectW = w
    rectH = h
    videoWidth = 0
    videoHeight = 0
    droppedFrames = 0
    videoDecoder = ""
    audioDecoder = ""
    bufferedSec = 0.0
    fpsValue = 0.0
    videoBitrate = 0L
    audioBitrate = 0L
    channelsValue = 0
    // Orientation is chosen by the in-app preference through `orientation`;
    // the activity handles configuration changes itself, so rotating never
    // restarts playback or resets the position.

    val exo = ExoPlayer.Builder(host).build()
    try {
      exo.setHandleAudioBecomingNoisy(true)
    } catch (_: Throwable) {
    }
    // mf_player_view.xml: no built-in controller, TextureView surface.
    val view = LayoutInflater.from(host).inflate(R.layout.mf_player_view, null) as PlayerView
    view.keepScreenOn = keepAwake
    view.setFocusable(false)
    view.player = exo
    exo.volume = if (muted) 0f else (savedVolume / 100.0).toFloat()
    exo.setMediaItem(
      MediaItem.Builder()
        .setUri(uri)
        .setSubtitleConfigurations(externalSubs)
        .build()
    )
    exo.playWhenReady = true
    exo.addListener(object : Player.Listener {
      override fun onVideoSizeChanged(videoSize: VideoSize) {
        videoWidth = videoSize.width
        videoHeight = videoSize.height
        layoutForAspect()
      }
    })
    exo.addAnalyticsListener(object : AnalyticsListener {
      override fun onDroppedVideoFrames(
        eventTime: AnalyticsListener.EventTime,
        droppedFramesCount: Int,
        elapsedMs: Long
      ) {
        droppedFrames = droppedFramesCount
      }

      override fun onVideoDecoderInitialized(
        eventTime: AnalyticsListener.EventTime,
        decoderName: String,
        initializedTimestampMs: Long,
        initializationDurationMs: Long
      ) {
        videoDecoder = decoderName
      }

      override fun onAudioDecoderInitialized(
        eventTime: AnalyticsListener.EventTime,
        decoderName: String,
        initializedTimestampMs: Long,
        initializationDurationMs: Long
      ) {
        audioDecoder = decoderName
      }

      override fun onVideoInputFormatChanged(
        eventTime: AnalyticsListener.EventTime,
        format: Format,
        decoderReuseEvaluation: DecoderReuseEvaluation?
      ) {
        fpsValue = if (format.frameRate > 0f) format.frameRate.toDouble() else fpsValue
        if (format.bitrate > 0) videoBitrate = format.bitrate.toLong()
        if (format.channelCount > 0) channelsValue = format.channelCount
      }

      override fun onAudioInputFormatChanged(
        eventTime: AnalyticsListener.EventTime,
        format: Format,
        decoderReuseEvaluation: DecoderReuseEvaluation?
      ) {
        if (format.channelCount > 0) channelsValue = format.channelCount
        if (format.bitrate > 0) audioBitrate = format.bitrate.toLong()
      }
    })
    exo.prepare()

    val content = host.findViewById<ViewGroup>(android.R.id.content)
    val lp = FrameLayout.LayoutParams(1, 1)
    // Index 0 puts the native video surface BEHIND the WebView. While the
    // player is open MainActivity makes the WebView transparent and the page
    // paints no background, so the React player draws its controls on top of
    // the video (and touches always reach the page).
    content.addView(view, 0, lp)

    player = exo
    playerView = view
    (host as? MainActivity)?.setPlayerUnderlay(true)
    fullscreen = true
    applyFullscreen(true)
    applyKeepAwake()
    applySubtitleStyle()
    layoutForAspect()
  }

  /** Saves the current video frame as a PNG in the app's Pictures folder. */
  private fun takeScreenshot(): String {
    val view = playerView ?: throw IllegalStateException("No video is open.")
    val surface = view.videoSurfaceView as? TextureView
      ?: throw IllegalStateException("The video surface is not ready for a screenshot yet.")
    val bitmap = surface.bitmap
      ?: throw IllegalStateException("The video frame is not ready yet. Try again in a moment.")
    val dir = host.getExternalFilesDir(Environment.DIRECTORY_PICTURES)
      ?: File(host.cacheDir, "screenshots").apply { mkdirs() }
    val safeName = currentName
      .substringBeforeLast('.')
      .replace(Regex("[^A-Za-z0-9._ -]"), "_")
      .ifEmpty { "video" }
    val file = File(dir, "${safeName}_${System.currentTimeMillis()}.png")
    try {
      FileOutputStream(file).use { out ->
        bitmap.compress(android.graphics.Bitmap.CompressFormat.PNG, 100, out)
      }
    } finally {
      bitmap.recycle()
    }
    return file.absolutePath
  }

  /** Applies an orientation policy: auto, portrait, landscape or locked. */
  private fun setOrientation(rawMode: String) {
    val mode = rawMode.lowercase(Locale.ROOT)
    val requested = when (mode) {
      "portrait" -> {
        orientationMode = "portrait"
        ActivityInfo.SCREEN_ORIENTATION_PORTRAIT
      }
      "landscape" -> {
        orientationMode = "landscape"
        ActivityInfo.SCREEN_ORIENTATION_LANDSCAPE
      }
      "locked", "lock" -> {
        orientationMode = "locked"
        ActivityInfo.SCREEN_ORIENTATION_LOCKED
      }
      "auto", "sensor" -> {
        orientationMode = "auto"
        ActivityInfo.SCREEN_ORIENTATION_SENSOR
      }
      "unspecified" -> {
        orientationMode = "auto"
        ActivityInfo.SCREEN_ORIENTATION_UNSPECIFIED
      }
      else -> return
    }
    try {
      if (host.requestedOrientation != requested) host.requestedOrientation = requested
    } catch (_: Throwable) {
    }
  }

  @Suppress("DEPRECATION")
  private fun orientationObject(): JSObject {
    val out = JSObject()
    val landscape = host.resources.configuration.orientation == Configuration.ORIENTATION_LANDSCAPE
    var rotation = 0
    try {
      rotation = when (host.windowManager.defaultDisplay.rotation) {
        android.view.Surface.ROTATION_90 -> 90
        android.view.Surface.ROTATION_180 -> 180
        android.view.Surface.ROTATION_270 -> 270
        else -> 0
      }
    } catch (_: Throwable) {
    }
    out.put("orientation", if (landscape) "landscape" else "portrait")
    out.put("rotation", rotation)
    out.put("mode", orientationMode)
    out.put("locked", screenLocked)
    out.put("locked_orientation", screenLocked)
    return out
  }

  private fun applyKeepAwake() {
    try {
      if (keepAwake) {
        host.window.addFlags(WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON)
      } else {
        host.window.clearFlags(WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON)
      }
    } catch (_: Throwable) {
    }
    try {
      playerView?.keepScreenOn = keepAwake
    } catch (_: Throwable) {
    }
  }

  private fun subtitleMime(name: String): String {
    val ext = name.substringAfterLast('.', "").lowercase(Locale.ROOT)
    return when (ext) {
      "vtt" -> "text/vtt"
      "ass", "ssa" -> "text/x-ssa"
      "ttml", "xml", "dfxp" -> "application/ttml+xml"
      else -> "application/x-subrip"
    }
  }

  private fun subtitleLanguage(name: String): String {
    val base = name.substringBeforeLast('.').lowercase(Locale.ROOT)
    val known = mapOf(
      "en" to "en", "eng" to "en", "english" to "en",
      "es" to "es", "spa" to "es", "spanish" to "es",
      "fr" to "fr", "fre" to "fr", "fra" to "fr", "french" to "fr",
      "de" to "de", "ger" to "de", "deu" to "de", "german" to "de",
      "it" to "it", "ita" to "it", "italian" to "it",
      "pt" to "pt", "por" to "pt", "portuguese" to "pt",
      "ru" to "ru", "rus" to "ru", "russian" to "ru",
      "ja" to "ja", "jpn" to "ja", "japanese" to "ja",
      "ko" to "ko", "kor" to "ko", "korean" to "ko",
      "zh" to "zh", "chi" to "zh", "zho" to "zh", "chinese" to "zh",
      "ar" to "ar", "ara" to "ar", "arabic" to "ar",
      "hi" to "hi", "hin" to "hi", "hindi" to "hi",
      "nl" to "nl", "dut" to "nl", "nld" to "nl", "dutch" to "nl",
      "pl" to "pl", "pol" to "pl", "polish" to "pl",
      "tr" to "tr", "tur" to "tr", "turkish" to "tr",
      "sv" to "sv", "swe" to "sv", "swedish" to "sv",
      "id" to "id", "ind" to "id", "indonesian" to "id",
      "vi" to "vi", "vie" to "vi", "vietnamese" to "vi",
      "th" to "th", "tha" to "th", "thai" to "th"
    )
    val tokens = base.split(Regex("[^a-z]+")).filter { it.isNotEmpty() }
    for (token in tokens.reversed()) {
      known[token]?.let { return it }
    }
    return ""
  }

  /**
   * Loads an outside subtitle (SAF content URI or file path) next to the
   * current video. The same file keeps playing at the same position; the new
   * track is selected automatically.
   */
  private fun addExternalSubtitle(path: String) {
    val exo = player ?: throw IllegalStateException("No video is open.")
    val base = currentUri ?: throw IllegalStateException("No video is open.")
    val uri = if (path.contains("://")) Uri.parse(path) else Uri.fromFile(File(path))
    val name = displayNameFor(uri).substringAfterLast('/').substringAfterLast('\\')
    val label = if (name.isNotEmpty()) name else "External subtitle"
    val sub = MediaItem.SubtitleConfiguration.Builder(uri)
      .setMimeType(subtitleMime(label))
      .setLanguage(subtitleLanguage(label))
      .setLabel(label)
      .setSelectionFlags(C.SELECTION_FLAG_DEFAULT)
      .build()
    externalSubs.add(sub)
    val at = exo.currentPosition.coerceAtLeast(0L)
    val wasPlaying = exo.playWhenReady
    exo.setMediaItem(
      MediaItem.Builder().setUri(base).setSubtitleConfigurations(externalSubs).build(),
      at
    )
    exo.playWhenReady = wasPlaying
    exo.prepare()
  }

  private fun updateRect(x: Double, y: Double, w: Double, h: Double) {
    if (playerView == null) return
    rectX = x
    rectY = y
    rectW = w
    rectH = h
    layoutForAspect()
  }

  /**
   * Places the native video view inside the player rectangle for the chosen
   * aspect mode: fit, fill (crop to cover), original (native pixel size,
   * never enlarged) or stretch.
   */
  private fun layoutForAspect() {
    val view = playerView ?: return
    val density = host.resources.displayMetrics.density
    val baseW = (rectW * density).toInt().coerceAtLeast(1)
    val baseH = (rectH * density).toInt().coerceAtLeast(1)
    var width = baseW
    var height = baseH
    var left = (rectX * density).toInt()
    var top = (rectY * density).toInt()
    val mode = when (aspectMode) {
      "fill", "zoom" -> AspectRatioFrameLayout.RESIZE_MODE_ZOOM
      "stretch" -> AspectRatioFrameLayout.RESIZE_MODE_FILL
      "original" -> AspectRatioFrameLayout.RESIZE_MODE_FIT
      else -> AspectRatioFrameLayout.RESIZE_MODE_FIT
    }
    if (aspectMode == "original" && videoWidth > 0 && videoHeight > 0) {
      var w = videoWidth.toDouble()
      var h = videoHeight.toDouble()
      val scale = minOf(1.0, baseW / w, baseH / h)
      w *= scale
      h *= scale
      width = w.toInt().coerceAtLeast(1)
      height = h.toInt().coerceAtLeast(1)
      left += ((baseW - width) / 2)
      top += ((baseH - height) / 2)
    }
    try {
      view.resizeMode = mode
    } catch (_: Throwable) {
    }
    val lp = view.layoutParams as? FrameLayout.LayoutParams ?: FrameLayout.LayoutParams(width, height)
    lp.width = width
    lp.height = height
    lp.leftMargin = left
    lp.topMargin = top
    view.layoutParams = lp
  }

  private fun releasePlayer(restoreOrientation: Boolean = true) {
    val view = playerView
    playerView = null
    if (view != null) {
      try {
        view.player = null
        (view.parent as? ViewGroup)?.removeView(view)
      } catch (_: Throwable) {
      }
    }
    val exo = player
    player = null
    if (exo != null) {
      try {
        exo.release()
      } catch (_: Throwable) {
      }
    }
    currentPath = ""
    currentName = ""
    currentUri = null
    screenLocked = false
    (host as? MainActivity)?.setPlayerUnderlay(false)
    if (restoreOrientation) {
      fullscreen = false
      applyFullscreen(false)
      try {
        host.requestedOrientation = previousOrientation
      } catch (_: Throwable) {
      }
      previousOrientation = ActivityInfo.SCREEN_ORIENTATION_UNSPECIFIED
      screenBrightness = 100.0
      try {
        val attrs = host.window.attributes
        attrs.screenBrightness = android.view.WindowManager.LayoutParams.BRIGHTNESS_OVERRIDE_NONE
        host.window.attributes = attrs
      } catch (_: Throwable) {
      }
    }
  }

  private fun applyScreenBrightness() {
    try {
      val attrs = host.window.attributes
      attrs.screenBrightness = (screenBrightness / 100.0).toFloat().coerceIn(0.05f, 1.0f)
      host.window.attributes = attrs
    } catch (_: Throwable) {
    }
  }

  private fun applyVolume() {
    val exo = player ?: return
    exo.volume = if (muted) 0f else (savedVolume / 100.0).toFloat()
  }

  private fun applySubtitleStyle() {
    val view = playerView ?: return
    try {
      val subtitles = view.subtitleView ?: return
      // Size follows the desktop slider (55 is the default look).
      subtitles.setFractionalTextSize((0.00097f * subSize).toFloat())
      // Position: higher value in the slider means lower on the screen.
      subtitles.setBottomPaddingFraction(((100.0 - subPos) / 100.0 * 0.45).toFloat())
      subtitles.setStyle(
        CaptionStyleCompat(
          subColor,
          subBackground,
          Color.TRANSPARENT,
          CaptionStyleCompat.EDGE_TYPE_OUTLINE,
          subOutline,
          if (subBold) Typeface.DEFAULT_BOLD else Typeface.DEFAULT
        )
      )
      subtitles.setApplyEmbeddedStyles(subBackground == Color.TRANSPARENT && subColor == Color.WHITE)
    } catch (_: Throwable) {
    }
  }

  private fun applyFullscreen(on: Boolean) {
    try {
      val window = host.window
      val controller = WindowCompat.getInsetsController(window, window.decorView)
      controller.systemBarsBehavior =
        WindowInsetsControllerCompat.BEHAVIOR_SHOW_TRANSIENT_BARS_BY_SWIPE
      if (on) {
        controller.hide(WindowInsetsCompat.Type.systemBars())
      } else {
        controller.show(WindowInsetsCompat.Type.systemBars())
      }
    } catch (_: Throwable) {
    }
  }

  private fun trackType(kind: String): Int =
    if (kind == "sub") C.TRACK_TYPE_TEXT else C.TRACK_TYPE_AUDIO

  private fun trackRefs(p: ExoPlayer, type: Int): List<TrackRef> {
    val out = ArrayList<TrackRef>()
    for (group in p.currentTracks.groups) {
      if (group.type != type) continue
      for (i in 0 until group.length) {
        out.add(TrackRef(group, i))
      }
    }
    return out
  }

  private fun setTrackSelection(p: ExoPlayer, type: Int, id: Int) {
    val base = p.trackSelectionParameters.buildUpon()
    if (type == C.TRACK_TYPE_TEXT) {
      if (id <= 0) {
        p.trackSelectionParameters = base.setTrackTypeDisabled(C.TRACK_TYPE_TEXT, true).build()
        return
      }
      base.setTrackTypeDisabled(C.TRACK_TYPE_TEXT, false)
    }
    val refs = trackRefs(p, type)
    val ref = refs.getOrNull(id - 1)
    if (ref == null) {
      if (type == C.TRACK_TYPE_AUDIO) {
        p.trackSelectionParameters = base.clearOverridesOfType(C.TRACK_TYPE_AUDIO).build()
      }
      return
    }
    p.trackSelectionParameters = base
      .setOverrideForType(TrackSelectionOverride(ref.group.mediaTrackGroup, ref.index))
      .build()
  }

  private fun cycleTrack(kind: String) {
    val p = player ?: return
    val type = trackType(kind)
    val refs = trackRefs(p, type)
    var currentId = 0
    for (i in refs.indices) {
      val r = refs[i]
      if (r.group.isSelected && r.group.isTrackSelected(r.index)) {
        currentId = i + 1
        break
      }
    }
    if (type == C.TRACK_TYPE_TEXT) {
      val next = if (refs.isEmpty()) 0 else (currentId + 1) % (refs.size + 1)
      setTrackSelection(p, type, next)
    } else {
      if (refs.isEmpty()) return
      setTrackSelection(p, type, currentId % refs.size + 1)
    }
  }

  private fun toggleSubtitles() {
    val p = player ?: return
    val params = p.trackSelectionParameters
    val disabled = params.disabledTrackTypes.contains(C.TRACK_TYPE_TEXT)
    p.trackSelectionParameters = params.buildUpon()
      .setTrackTypeDisabled(C.TRACK_TYPE_TEXT, !disabled)
      .build()
  }

  private fun statusObject(): JSObject {
    val out = JSObject()
    val p = player
    if (p == null) {
      out.put("open", false)
      out.put("path", "")
      return out
    }
    val state = p.playbackState
    val paused = !p.playWhenReady || state == Player.STATE_IDLE || state == Player.STATE_ENDED
    val duration = p.duration
    out.put("open", true)
    out.put("path", currentPath)
    out.put("name", currentName)
    out.put("paused", paused)
    out.put("ended", state == Player.STATE_ENDED)
    out.put("position", p.currentPosition.coerceAtLeast(0L) / 1000.0)
    out.put("duration", if (duration == C.TIME_UNSET || duration < 0) 0.0 else duration / 1000.0)
    out.put("volume", savedVolume)
    out.put("muted", muted)
    out.put("speed", p.playbackParameters.speed.toDouble())

    var videoFormat: Format? = null
    var audioFormat: Format? = null
    val audio = JSArray()
    val subtitle = JSArray()
    var audioId = 0
    var subtitleId = 0
    for (group in p.currentTracks.groups) {
      when (group.type) {
        C.TRACK_TYPE_VIDEO -> {
          if (group.isSelected) {
            for (i in 0 until group.length) {
              if (group.isTrackSelected(i)) videoFormat = group.getTrackFormat(i)
            }
          }
        }
        C.TRACK_TYPE_AUDIO -> {
          for (i in 0 until group.length) {
            val f = group.getTrackFormat(i)
            audioId += 1
            val t = JSObject()
            t.put("id", audioId)
            t.put("lang", f.language ?: "")
            t.put("title", f.label ?: "")
            t.put("selected", group.isSelected && group.isTrackSelected(i))
            audio.put(t)
            if (group.isSelected && group.isTrackSelected(i)) audioFormat = f
          }
        }
        C.TRACK_TYPE_TEXT -> {
          for (i in 0 until group.length) {
            val f = group.getTrackFormat(i)
            subtitleId += 1
            val t = JSObject()
            t.put("id", subtitleId)
            t.put("lang", f.language ?: "")
            t.put("title", f.label ?: "")
            t.put("selected", group.isSelected && group.isTrackSelected(i))
            subtitle.put(t)
          }
        }
      }
    }
    out.put("width", videoFormat?.width?.takeIf { it > 0 } ?: 0)
    out.put("height", videoFormat?.height?.takeIf { it > 0 } ?: 0)
    out.put("video_codec", videoFormat?.codecs ?: videoFormat?.sampleMimeType ?: "")
    out.put("audio_codec", audioFormat?.codecs ?: audioFormat?.sampleMimeType ?: "")
    val decoder = videoDecoder
    val software = decoder.lowercase(Locale.ROOT).let {
      it.contains("c2.android") || it.contains("omx.google") || it.contains("ffmpeg") ||
        it.contains("sw.")
    }
    out.put("renderer", "exoplayer")
    out.put("output_label", "ExoPlayer")
    out.put("hwdec", decoder.ifEmpty { "hardware (automatic)" })
    out.put("software_video", software)
    out.put("dropped", droppedFrames)
    out.put("fps", fpsValue)
    out.put("channels", channelsValue)
    out.put("bitrate", videoBitrate + audioBitrate)
    val bufferedEnd = if (p.bufferedPosition == C.TIME_UNSET) 0.0 else p.bufferedPosition / 1000.0
    val position = p.currentPosition.coerceAtLeast(0L) / 1000.0
    out.put("buffered", bufferedEnd.coerceAtLeast(position))
    out.put("aspect", aspectMode)
    val orientation =
      if (host.resources.configuration.orientation == Configuration.ORIENTATION_LANDSCAPE) {
        "landscape"
      } else {
        "portrait"
      }
    out.put("orientation", orientation)
    out.put("screen_locked", screenLocked)
    // A picture is live once the player is ready and reports a video track
    // with real dimensions.
    val live = state == Player.STATE_READY && videoFormat != null &&
      p.videoSize.width > 0 && p.videoSize.height > 0
    out.put("video_live", live)
    out.put("audio", audio)
    out.put("subtitle", subtitle)
    return out
  }

  private fun mediaInfoText(): String {
    val s = statusObject()
    if (!s.optBoolean("open", false)) return "No video is open."
    val width = s.optInt("width")
    val height = s.optInt("height")
    val duration = s.optDouble("duration", 0.0)
    val minutes = (duration / 60.0).toInt()
    val seconds = (duration - minutes * 60).toInt()
    val state = when {
      s.optBoolean("ended", false) -> "ended"
      s.optBoolean("paused", false) -> "paused"
      else -> "playing"
    }
    return buildString {
      appendLine("File: ${currentName.ifEmpty { currentPath }}")
      appendLine("URI: $currentPath")
      appendLine("Resolution: ${if (width > 0) "${width}x$height" else "unknown"}")
      appendLine("Video: ${s.optString("video_codec").ifEmpty { "unknown" }}")
      appendLine("Audio: ${s.optString("audio_codec").ifEmpty { "unknown" }}")
      appendLine("Duration: %d:%02d".format(minutes, seconds))
      appendLine("State: $state")
      appendLine("Renderer: ExoPlayer (Media3), hardware decoding first")
    }.trim()
  }

  /** The display path inside the picked folder, used for the title parser. */
  private fun displayNameFor(uri: Uri): String {
    if (uri.scheme == "content") {
      val text = uri.toString()
      val marker = "/document/"
      val at = text.lastIndexOf(marker)
      if (at >= 0) {
        val decoded = Uri.decode(text.substring(at + marker.length))
        val path = decoded.substringAfter(':', decoded).trimStart('/')
        if (path.isNotEmpty()) return path
      }
      try {
        host.contentResolver.query(
          uri,
          arrayOf(MediaStore.MediaColumns.DISPLAY_NAME),
          null,
          null,
          null
        )?.use { c ->
          if (c.moveToFirst()) {
            val name = c.getString(0)
            if (!name.isNullOrEmpty()) return name
          }
        }
      } catch (_: Throwable) {
      }
    }
    return uri.lastPathSegment ?: "Video"
  }

  // -------------------------------------------------------------------------
  // Lifecycle
  // -------------------------------------------------------------------------

  override fun onStop(activity: AppCompatActivity) {
    // Do not keep a video running while the app is in the background.
    try {
      player?.pause()
    } catch (_: Throwable) {
    }
  }

  override fun onDestroy(activity: AppCompatActivity) {
    try {
      releasePlayer()
    } catch (_: Throwable) {
    }
    if (current === this) current = null
  }

  /** True while a video is open, so the back button closes the player first. */
  fun hasPlayer(): Boolean = player != null

  companion object {
    /** The running plugin, so the activity can check for an open player. */
    @Volatile
    var current: MediaPlugin? = null

    private val VIDEO_EXTENSIONS = setOf(
      "mkv", "mp4", "m4v", "avi", "mov", "webm", "wmv", "flv", "mpg", "mpeg",
      "ts", "m2ts", "ogv", "3gp"
    )
  }
}
