package io.github.perlsowisdom.glossa

import android.content.ActivityNotFoundException
import android.content.Intent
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
import androidx.activity.ComponentActivity
import androidx.activity.OnBackPressedCallback
import androidx.core.view.ViewCompat
import androidx.core.view.WindowInsetsCompat
import androidx.webkit.WebViewAssetLoader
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

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        val assets = WebViewAssetLoader.Builder()
            .addPathHandler("/", WebViewAssetLoader.AssetsPathHandler(this))
            .build()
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
        val frame = FrameLayout(this)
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

    override fun onDestroy() {
        app.listener = null
        web.destroy()
        super.onDestroy()
    }

    private fun send(text: String) {
        val send = Intent(Intent.ACTION_SEND).setType("text/plain").putExtra(Intent.EXTRA_TEXT, text.take(MAX_SHARE))
        startActivity(Intent.createChooser(send, null))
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

        @JavascriptInterface
        fun openURL(url: String) = runOnUiThread { open(Uri.parse(url)) }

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
