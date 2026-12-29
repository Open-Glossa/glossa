package io.github.perlsowisdom.glossa

import android.content.ActivityNotFoundException
import android.content.Intent
import android.content.pm.ApplicationInfo
import android.graphics.Color
import android.net.Uri
import android.os.Bundle
import android.util.Log
import android.webkit.ConsoleMessage
import android.webkit.JavascriptInterface
import android.webkit.RenderProcessGoneDetail
import android.webkit.WebChromeClient
import android.webkit.WebResourceRequest
import android.webkit.WebResourceResponse
import android.webkit.WebView
import android.webkit.WebViewClient
import android.widget.FrameLayout
import android.widget.Toast
import androidx.activity.ComponentActivity
import androidx.activity.OnBackPressedCallback
import androidx.activity.result.contract.ActivityResultContracts
import androidx.core.content.ContextCompat
import androidx.core.util.Consumer
import androidx.core.view.ViewCompat
import androidx.core.view.WindowCompat
import androidx.core.view.WindowInsetsCompat
import androidx.webkit.WebViewAssetLoader
import androidx.window.java.layout.WindowInfoTrackerCallbackAdapter
import androidx.window.layout.FoldingFeature
import androidx.window.layout.WindowInfoTracker
import androidx.window.layout.WindowLayoutInfo
import org.json.JSONArray
import org.json.JSONObject
import java.io.File
import java.util.concurrent.atomic.AtomicBoolean

private const val HOST = "appassets.androidplatform.net"
private val ready = AtomicBoolean()

// Android refuses to pass much more than this between apps as text.
private const val MAX_SHARE = 100_000

/** The window: the desktop's interface in a web view, with its calls passed to the Go core (ADR 0008). */
class MainActivity : ComponentActivity() {
    private lateinit var web: WebView
    private val app get() = application as GlossaApp

    // The page's call that waits for the file chooser, and the file that waits for a place to be saved.
    private var picking = 0
    private lateinit var frame: FrameLayout
    private var saving: File? = null

    // Where a hinge splits the screen, for the page (frontend/src/fold.ts); empty when nothing does.
    @Volatile private var fold = ""
    private lateinit var windowInfo: WindowInfoTrackerCallbackAdapter
    private val folding = Consumer<WindowLayoutInfo> { folded(it) }
    private val pickOne = registerForActivityResult(ActivityResultContracts.OpenDocument()) { picked(listOfNotNull(it)) }
    private val pickMany = registerForActivityResult(ActivityResultContracts.OpenMultipleDocuments()) { picked(it) }
    private val saveAs = registerForActivityResult(ActivityResultContracts.CreateDocument("application/octet-stream")) { save(it) }

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        val assets = WebViewAssetLoader.Builder()
            .addPathHandler("/", WebViewAssetLoader.AssetsPathHandler(this))
            .build()
        // The emulator check in CI drives the page this way. Only in a debug build.
        if (applicationInfo.flags and ApplicationInfo.FLAG_DEBUGGABLE != 0) WebView.setWebContentsDebuggingEnabled(true)
        web = WebView(this).apply {
            setBackgroundColor(getColor(R.color.page))
            settings.javaScriptEnabled = true
            settings.domStorageEnabled = true
            settings.allowFileAccess = false
            settings.allowContentAccess = false
            // The page's own messages go to the system log, where problems on a phone can be read.
            webChromeClient = object : WebChromeClient() {
                override fun onConsoleMessage(m: ConsoleMessage): Boolean {
                    Log.i("Glossa", "page: ${m.message()} (${m.sourceId()}:${m.lineNumber()})")
                    return true
                }
            }
            webViewClient = object : WebViewClient() {
                override fun onPageFinished(view: WebView, url: String) {
                    Log.i("Glossa", "page loaded")
                }

                override fun shouldInterceptRequest(view: WebView, request: WebResourceRequest): WebResourceResponse? =
                    assets.shouldInterceptRequest(request.url)

                // Only Glossa's own pages may load here, because the page can reach the core.
                override fun shouldOverrideUrlLoading(view: WebView, request: WebResourceRequest): Boolean {
                    if (request.url.host == HOST) return false
                    open(request.url)
                    return true
                }

                // Android may end the web view's process to free memory; start the window again.
                override fun onRenderProcessGone(view: WebView, detail: RenderProcessGoneDetail): Boolean {
                    recreate()
                    return true
                }
            }
            addJavascriptInterface(Bridge(), "GlossaAndroid")
        }
        frame = FrameLayout(this)
        frame.setBackgroundColor(getColor(R.color.page))
        frame.addView(web)
        // Keep the page clear of the status bar, the gesture bar, cut-outs and the keyboard.
        ViewCompat.setOnApplyWindowInsetsListener(frame) { v, insets ->
            val i = insets.getInsets(
                WindowInsetsCompat.Type.systemBars() or WindowInsetsCompat.Type.displayCutout() or WindowInsetsCompat.Type.ime(),
            )
            v.setPadding(i.left, i.top, i.right, i.bottom)
            WindowInsetsCompat.CONSUMED
        }
        setContentView(frame)
        windowInfo = WindowInfoTrackerCallbackAdapter(WindowInfoTracker.getOrCreate(this))
        app.listener = { name, data -> script("window.glossaMobile&&window.glossaMobile.emit(${quote(name)},${quote(data)})") }
        onBackPressedDispatcher.addCallback(this, object : OnBackPressedCallback(true) {
            // Close what is open in the page first; with nothing left, leave the app as Home would.
            override fun handleOnBackPressed() {
                web.evaluateJavascript("!!(window.glossaMobile&&window.glossaMobile.back())") {
                    if (it != "true") moveTaskToBack(true)
                }
            }
        })
        web.loadUrl("https://$HOST/index.html")
        // A recreated window, or one opened again from the recent apps list, carries an intent already taken.
        if (savedInstanceState == null && intent.flags and Intent.FLAG_ACTIVITY_LAUNCHED_FROM_HISTORY == 0) receive(intent)
    }

    override fun onNewIntent(intent: Intent) {
        super.onNewIntent(intent)
        setIntent(intent)
        receive(intent)
    }

    // Copies what another app shared, then tells the page it is waiting. A page still loading asks by itself.
    private fun receive(intent: Intent) {
        if (!Inbox.isShare(intent)) return
        app.work.execute {
            app.inbox.add(applicationContext, intent)
            script("window.glossaMobile&&window.glossaMobile.shared&&window.glossaMobile.shared()")
        }
    }

    override fun onStart() {
        super.onStart()
        windowInfo.addWindowLayoutInfoListener(this, ContextCompat.getMainExecutor(this), folding)
        sync() // the phone stops the core's timers while the app is out of sight
    }

    override fun onStop() {
        windowInfo.removeWindowLayoutInfoListener(folding)
        sync() // send what was just done before the app is put to sleep
        super.onStop()
    }

    // Does nothing unless the person set sync up and left it automatic.
    private fun sync() {
        app.work.execute { runCatching { app.core().sync() }.onFailure { Log.w("Glossa", "sync could not run", it) } }
    }

    // A hinge counts when it parts the screen: a gap between two screens, or a fold held half open. A folding screen lying
    // flat is one screen. The page is told in its own pixels, from the web view's corner.
    private fun folded(layout: WindowLayoutInfo) {
        val hinge = layout.displayFeatures.filterIsInstance<FoldingFeature>().firstOrNull { it.isSeparating }
        // After the next layout, so the web view's place is the new one.
        web.post {
            fold = if (hinge == null) {
                ""
            } else {
                val at = IntArray(2)
                web.getLocationInWindow(at)
                val dp = resources.displayMetrics.density
                val down = hinge.orientation == FoldingFeature.Orientation.VERTICAL
                val start = if (down) hinge.bounds.left - at[0] else hinge.bounds.top - at[1]
                val end = if (down) hinge.bounds.right - at[0] else hinge.bounds.bottom - at[1]
                JSONObject().put("dir", if (down) "v" else "h").put("start", start / dp).put("end", end / dp).toString()
            }
            script("window.glossaMobile&&window.glossaMobile.fold(${quote(fold)})")
        }
    }

    override fun onDestroy() {
        app.listener = null
        web.destroy()
        super.onDestroy()
    }

    private fun send(text: String) {
        val send = Intent(Intent.ACTION_SEND).setType("text/plain").putExtra(Intent.EXTRA_TEXT, text.take(MAX_SHARE))
        startActivity(Intent.createChooser(send, null))
    }

    // The core reads paths, and permission to read a chosen file is only this window's, so it gets copies.
    private fun picked(uris: List<Uri>) {
        val n = picking
        picking = 0
        if (n == 0) return // chosen for a page that is gone
        app.work.execute {
            app.inbox.cleanOld(applicationContext)
            val (ok, text) = try {
                true to JSONArray(uris.map { app.inbox.copyChosen(applicationContext, it).absolutePath }).toString()
            } catch (e: Exception) {
                Log.w("Glossa", "a chosen file could not be read", e)
                false to "failed: That file could not be read. It may be larger than 200 MB."
            }
            script("window.glossaMobile.done($n,$ok,${quote(text)})")
        }
    }

    private fun save(to: Uri?) {
        val from = saving ?: return
        saving = null
        app.work.execute {
            try {
                if (to != null) {
                    val out = contentResolver.openOutputStream(to, "wt") ?: error("nothing to write to")
                    out.use { o -> from.inputStream().use { it.copyTo(o) } }
                    Log.i("Glossa", "file saved")
                }
            } catch (e: Exception) {
                Log.w("Glossa", "a file could not be saved", e)
                runOnUiThread { Toast.makeText(this, "The file could not be saved.", Toast.LENGTH_LONG).show() }
            } finally {
                from.parentFile?.deleteRecursively()
            }
        }
    }

    private fun quote(s: String) = JSONObject.quote(s)

    private fun script(js: String) = runOnUiThread {
        if (!isDestroyed) web.evaluateJavascript(js, null)
    }

    private fun open(url: Uri) {
        if (url.scheme !in setOf("http", "https", "mailto")) return
        try {
            startActivity(Intent(Intent.ACTION_VIEW, url))
        } catch (e: ActivityNotFoundException) {
            Log.w("Glossa", "nothing can open this address", e)
        }
    }

    /** What the page sees as GlossaAndroid (frontend/src/mobile.ts). */
    private inner class Bridge {
        @JavascriptInterface
        fun call(n: Int, id: String, params: String) {
            Log.d("Glossa", "call ${id.ifEmpty { "(list)" }}")
            app.work.execute {
                val (ok, text) = try {
                    val core = app.core()
                    true to if (id.isEmpty()) core.commands() else core.run(id, params)
                } catch (e: Exception) {
                    false to (e.message ?: e.toString())
                }
                // The emulator check in CI waits for this line: the page reached the core and got an answer.
                if (ok && ready.compareAndSet(false, true)) Log.i("Glossa", "core ready")
                if (!ok) Log.w("Glossa", "command $id failed")
                script("window.glossaMobile.done($n,$ok,${quote(text)})")
            }
        }

        // Colours the strips around the page to match it, with status icons that show on that colour.
        @JavascriptInterface
        fun pageColour(r: Int, g: Int, b: Int) = runOnUiThread {
            frame.setBackgroundColor(Color.rgb(r, g, b))
            val light = r * 299 + g * 587 + b * 114 > 128_000
            WindowCompat.getInsetsController(window, frame).apply {
                isAppearanceLightStatusBars = light
                isAppearanceLightNavigationBars = light
            }
        }

        @JavascriptInterface
        fun fold(): String = this@MainActivity.fold

        @JavascriptInterface
        fun openURL(url: String) = runOnUiThread { open(Uri.parse(url)) }

        /** Opens the file chooser. The answer is a JSON list of paths, empty when the person changes their mind. */
        @JavascriptInterface
        fun pick(n: Int, many: Boolean) = runOnUiThread {
            if (picking != 0) script("window.glossaMobile.done($picking,true,'[]')")
            picking = n
            try {
                (if (many) pickMany else pickOne).launch(arrayOf("*/*"))
            } catch (e: ActivityNotFoundException) {
                picking = 0
                Log.w("Glossa", "nothing can choose files", e)
                script("window.glossaMobile.done($n,false,'failed: This phone has no app for choosing files.')")
            }
        }

        /** Where the core writes a file that saveOut then hands over. */
        @JavascriptInterface
        fun savePath(name: String): String =
            app.inbox.place(applicationContext, name.replace(Regex("[\\x00-\\x1f/\\\\:]"), " ").trim().trimStart('.').ifEmpty { "OpenGlossa" }).absolutePath

        /** Asks where to save a file from savePath. False when it is not written yet. */
        @JavascriptInterface
        fun saveOut(path: String): Boolean {
            val file = File(path).canonicalFile
            if (!file.path.startsWith(File(cacheDir, "shared").canonicalPath + "/") || !file.isFile) return false
            runOnUiThread {
                saving = file
                try {
                    saveAs.launch(file.name)
                } catch (e: ActivityNotFoundException) {
                    saving = null
                    Log.w("Glossa", "nothing can save files", e)
                    Toast.makeText(this@MainActivity, "This phone has no app for saving files.", Toast.LENGTH_LONG).show()
                }
            }
            return true
        }

        /** What other apps have shared since the last call, as a JSON list (frontend/src/share.ts). */
        @JavascriptInterface
        fun shared(): String = app.inbox.take()

        /** The page has saved what was shared, so the copies can go. */
        @JavascriptInterface
        fun sharedDone(saved: Int) {
            app.inbox.clean(applicationContext)
            Log.i("Glossa", "shared saved $saved")
        }

        @JavascriptInterface
        fun share(text: String) = runOnUiThread { send(text) }

        /** Shares the text of a Markdown file Glossa has just written. False when it cannot. */
        @JavascriptInterface
        fun shareFile(path: String): Boolean {
            val file = File(path).canonicalFile
            if (!file.path.startsWith(filesDir.canonicalPath + "/") || file.extension != "md" ||
                !file.isFile || file.length() > MAX_SHARE
            ) return false
            val text = file.readText()
            runOnUiThread { send(text) }
            return true
        }
    }
}
