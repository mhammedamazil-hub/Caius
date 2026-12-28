package dev.caius.android

import android.Manifest.permission.POST_NOTIFICATIONS
import android.Manifest.permission.RECORD_AUDIO
import android.annotation.SuppressLint
import android.app.Activity
import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.content.ActivityNotFoundException
import android.content.Intent
import android.content.pm.PackageManager.PERMISSION_GRANTED
import android.net.Uri
import android.os.Build
import android.os.Bundle
import android.os.Handler
import android.os.Looper
import android.webkit.PermissionRequest
import android.webkit.ValueCallback
import android.webkit.WebChromeClient
import android.webkit.WebResourceRequest
import android.webkit.WebResourceResponse
import android.webkit.WebView
import android.webkit.WebViewClient
import android.widget.TextView
import android.widget.Toast
import androidx.webkit.WebViewCompat
import androidx.webkit.WebViewFeature
import org.json.JSONObject

/** Shows the interface and connects it to the paired computer. */
class MainActivity : Activity() {
    private val app get() = application as CaiusApplication
    private var web: WebView? = null
    private var visible = false
    private val main = Handler(Looper.getMainLooper())
    private val retry = Runnable { connect() }
    private var microphone: PermissionRequest? = null
    /** The page waits here for the files the user picks. */
    private var files: ValueCallback<Array<Uri>>? = null
    /** Page request waiting for the answer about notifications. */
    private var notices: String? = null

    override fun onCreate(state: Bundle?) {
        super.onCreate(state)
        if (!route(intent)) open()
    }

    override fun onNewIntent(intent: Intent) {
        super.onNewIntent(intent)
        setIntent(intent)
        if (!route(intent) && web == null) open()
    }

    /** True if another screen takes over. */
    private fun route(intent: Intent): Boolean {
        val link = intent.data?.takeIf { intent.action == Intent.ACTION_VIEW }
        val code = link?.takeIf { it.scheme == "caius-pair" }?.toString()
        if (app.computer == null || code != null) {
            startActivity(Intent(this, PairActivity::class.java).putExtra(PairActivity.CODE, code))
            finish()
            return true
        }
        // The browser came back from a sign-in. The page then asks Composio what really happened,
        // so a forged link can only make it look.
        if (link?.scheme == "caius") {
            send(
                JSONObject().put("kind", "composio_return")
                    .put("account", link.getQueryParameter("connected_account_id") ?: "")
                    .put("ok", link.getQueryParameter("status") == "success"),
            )
        }
        return false
    }

    @SuppressLint("SetJavaScriptEnabled")
    private fun open() {
        if (!WebViewFeature.isFeatureSupported(WebViewFeature.WEB_MESSAGE_LISTENER)) {
            setContentView(TextView(this).apply { text = "Update “Android System WebView” in the Play Store, then open Caius again."; setPadding(60, 160, 60, 60) })
            return
        }
        val view = WebView(this)
        view.setBackgroundColor(getColor(R.color.back))
        view.fitsSystemWindows = true
        view.settings.apply {
            javaScriptEnabled = true
            domStorageEnabled = true
            allowFileAccess = false
            allowContentAccess = false
            setSupportZoom(false)
        }
        view.webViewClient = Pages()
        view.webChromeClient = Chrome()
        // Only the app's own page gets this port. Previews of pages a model wrote run in frames
        // with another origin and never see it.
        WebViewCompat.addWebMessageListener(view, "CaiusAndroid", setOf(ORIGIN)) { _, message, _, isMainFrame, _ ->
            if (isMainFrame) message.data?.let { runCatching { heard(JSONObject(it)) } }
        }
        web = view
        setContentView(view)
        view.loadUrl("$ORIGIN/index.html#${Uri.encode(app.computer)}")
    }

    /** A message from the page. */
    private fun heard(m: JSONObject) {
        val id = m.optString("id")
        when (m.optString("do")) {
            "ask" -> app.ask(id, m.getString("raw"), m.optBoolean("local"))
            "ready" -> if (app.online) send(JSONObject().put("kind", "connect_result").put("ok", true))
            "open" -> browse(Uri.parse(m.getString("url")))
            "notify" -> notify(m.optString("title"), m.optString("body"))
            "notices" -> {
                if (Build.VERSION.SDK_INT < 33 || checkSelfPermission(POST_NOTIFICATIONS) == PERMISSION_GRANTED) {
                    answer(id, "granted")
                } else {
                    notices = id
                    requestPermissions(arrayOf(POST_NOTIFICATIONS), NOTICES)
                }
            }
            "unpair" -> {
                RemoteBridge.nativeDisconnect()
                app.computer = null
                startActivity(Intent(this, PairActivity::class.java))
                finish()
            }
        }
    }

    private fun send(e: JSONObject) {
        web?.evaluateJavascript("window.caiusEvent?.(${JSONObject.quote(e.toString())})", null)
    }

    private fun answer(id: String, word: String) =
        send(JSONObject().put("kind", "reply").put("request", id).put("ok", true).put("data", word))

    private fun browse(url: Uri) {
        if (url.scheme != "https") return
        try {
            startActivity(Intent(Intent.ACTION_VIEW, url).addCategory(Intent.CATEGORY_BROWSABLE))
        } catch (_: ActivityNotFoundException) {
            Toast.makeText(this, "No browser is installed.", Toast.LENGTH_LONG).show()
        }
    }

    private fun notify(title: String, body: String) {
        val manager = getSystemService(NotificationManager::class.java)
        manager.createNotificationChannel(NotificationChannel("tasks", "Tasks", NotificationManager.IMPORTANCE_DEFAULT))
        val back = PendingIntent.getActivity(this, 0, Intent(this, MainActivity::class.java), PendingIntent.FLAG_IMMUTABLE)
        manager.notify(
            1,
            Notification.Builder(this, "tasks").setSmallIcon(R.drawable.icon_front).setContentTitle(title)
                .setContentText(body).setContentIntent(back).setAutoCancel(true).build(),
        )
    }

    // ---- connection ----

    private fun connect() {
        val computer = app.computer ?: return
        if (visible && !app.online) RemoteBridge.nativeConnect(computer)
    }

    private fun event(e: JSONObject) {
        send(e)
        val lost = e.optString("kind") == "disconnected" || e.optString("kind") == "connect_result" && !e.optBoolean("ok")
        if (lost && visible) {
            main.removeCallbacks(retry)
            main.postDelayed(retry, 3000)
        }
    }

    override fun onStart() {
        super.onStart()
        if (isFinishing) return
        visible = true
        app.onEvent = ::event
        connect()
    }

    override fun onStop() {
        visible = false
        main.removeCallbacks(retry)
        super.onStop()
    }

    override fun onDestroy() {
        web?.destroy()
        web = null
        super.onDestroy()
    }

    @Deprecated("Needed below Android 13")
    override fun onBackPressed() {
        val view = web ?: return super.onBackPressed()
        // The page closes a sheet, a menu or a page first. When nothing is left, the app steps aside.
        view.evaluateJavascript("window.caiusBack?.() ?? false") { if (it != "true") moveTaskToBack(true) }
    }

    @Deprecated("Simple enough for one picker")
    override fun onActivityResult(request: Int, result: Int, data: Intent?) {
        if (request != FILES) return super.onActivityResult(request, result, data)
        val several = data?.clipData
        val picked = when {
            result != RESULT_OK -> null
            several != null -> Array(several.itemCount) { several.getItemAt(it).uri }
            else -> data?.data?.let { arrayOf(it) }
        }
        // The page must always hear back, or its file button stays dead.
        files?.onReceiveValue(picked)
        files = null
    }

    override fun onRequestPermissionsResult(request: Int, names: Array<out String>, results: IntArray) {
        val yes = results.firstOrNull() == PERMISSION_GRANTED
        when (request) {
            NOTICES -> notices?.let { answer(it, if (yes) "granted" else "denied") }.also { notices = null }
            MICROPHONE -> microphone?.let { if (yes) it.grant(arrayOf(PermissionRequest.RESOURCE_AUDIO_CAPTURE)) else it.deny() }.also { microphone = null }
        }
    }

    private inner class Chrome : WebChromeClient() {
        /** Android's own picker, for "Upload". Caius sees only what is picked in it. */
        override fun onShowFileChooser(view: WebView, done: ValueCallback<Array<Uri>>, wish: FileChooserParams): Boolean {
            files?.onReceiveValue(null)
            files = done
            val pick = wish.createIntent()
            if (wish.mode == FileChooserParams.MODE_OPEN_MULTIPLE) pick.putExtra(Intent.EXTRA_ALLOW_MULTIPLE, true)
            return try {
                @Suppress("DEPRECATION")
                startActivityForResult(pick, FILES)
                true
            } catch (_: ActivityNotFoundException) {
                files = null
                false
            }
        }

        /** The microphone, for dictation. The page turns speech into text itself. */
        override fun onPermissionRequest(request: PermissionRequest) = runOnUiThread {
            val ours = request.origin.toString().trimEnd('/') == ORIGIN
            val sound = request.resources.contentEquals(arrayOf(PermissionRequest.RESOURCE_AUDIO_CAPTURE))
            when {
                !ours || !sound -> request.deny()
                checkSelfPermission(RECORD_AUDIO) == PERMISSION_GRANTED -> request.grant(request.resources)
                else -> {
                    microphone = request
                    requestPermissions(arrayOf(RECORD_AUDIO), MICROPHONE)
                }
            }
        }
    }

    /** Serves the interface from inside the app and sends every other address to the browser. */
    private inner class Pages : WebViewClient() {
        override fun shouldOverrideUrlLoading(view: WebView, request: WebResourceRequest): Boolean {
            if (request.isForMainFrame) browse(request.url)
            return true
        }

        override fun shouldInterceptRequest(view: WebView, request: WebResourceRequest): WebResourceResponse? {
            if (request.url.host != Uri.parse(ORIGIN).host) return null
            val path = request.url.path.orEmpty().trimStart('/')
            val type = TYPES[path.substringAfterLast('.')]
            val file = if (type == null || ".." in path) null else runCatching { assets.open("ui/$path") }.getOrNull()
            file ?: return WebResourceResponse("text/plain", "utf-8", 404, "Not found", emptyMap(), "".byteInputStream())
            return WebResourceResponse(type, "utf-8", 200, "OK", mapOf("Content-Security-Policy" to POLICY, "X-Content-Type-Options" to "nosniff"), file)
        }
    }

    companion object {
        /** A name Google keeps for apps; it never reaches the network. */
        private const val ORIGIN = "https://appassets.androidplatform.net"
        private const val NOTICES = 1
        private const val MICROPHONE = 2
        private const val FILES = 3
        private val TYPES = mapOf(
            "html" to "text/html", "css" to "text/css", "js" to "text/javascript", "mjs" to "text/javascript",
            "wasm" to "application/wasm", "woff2" to "font/woff2", "txt" to "text/plain",
        )
        /** Besides itself, the page reaches Hugging Face for the speech model and Composio for icons. */
        private const val POLICY = "default-src 'self'; script-src 'self' 'wasm-unsafe-eval'; style-src 'self' 'unsafe-inline'; " +
            "img-src 'self' data: https://logos.composio.dev; connect-src 'self' https://huggingface.co https://*.hf.co; " +
            "frame-src data:; object-src 'none'; base-uri 'none'"
    }
}
