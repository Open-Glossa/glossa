package io.github.perlsowisdom.glossa

import android.content.Context
import android.content.Intent
import android.net.Uri
import android.provider.OpenableColumns
import android.util.Log
import android.webkit.MimeTypeMap
import androidx.core.content.IntentCompat
import org.json.JSONArray
import org.json.JSONObject
import java.io.File
import java.util.UUID

private const val MAX_FILE = 200L shl 20
private const val MAX_TEXT = 200_000
private const val MAX_FILES = 20

/**
 * What other apps share with Glossa, waiting for the page to save it. Files are copied into the cache at once,
 * because permission to read them ends with the window that received them.
 */
class Inbox {
    private val waiting = mutableListOf<JSONObject>()
    private val copies = mutableListOf<File>()
    private val taken = mutableListOf<File>()

    fun add(context: Context, intent: Intent) {
        val streams = when (intent.action) {
            Intent.ACTION_VIEW -> listOfNotNull(intent.data)
            Intent.ACTION_SEND -> listOfNotNull(IntentCompat.getParcelableExtra(intent, Intent.EXTRA_STREAM, Uri::class.java))
            else -> IntentCompat.getParcelableArrayListExtra(intent, Intent.EXTRA_STREAM, Uri::class.java).orEmpty()
        }
        if (streams.isNotEmpty()) {
            streams.take(MAX_FILES).forEach { addFile(context, it) }
            return
        }
        val text = intent.getCharSequenceExtra(Intent.EXTRA_TEXT)?.toString()?.trim().orEmpty()
        if (text.isEmpty()) return
        val title = intent.getStringExtra(Intent.EXTRA_SUBJECT)?.trim().orEmpty()
        put(JSONObject().put("kind", "text").put("title", title.take(200)).put("text", text.take(MAX_TEXT)))
    }

    private fun addFile(context: Context, uri: Uri) {
        // Only what another app hands over: a file address, or one of Glossa's own, could point at private data.
        if (uri.scheme != "content" || uri.authority.orEmpty().startsWith(context.packageName)) return
        var name = "shared"
        try {
            name = fileName(context, uri)
            val to = copy(context, uri, name)
            synchronized(this) { copies.add(to) }
            put(JSONObject().put("kind", "file").put("name", name).put("path", to.absolutePath))
        } catch (e: Exception) {
            // The other app decides what reading does, so anything can come back.
            Log.w("Glossa", "a shared file could not be read", e)
            put(JSONObject().put("kind", "error").put("name", name))
        }
    }

    /** Copies a file the person chose, for the core to read. The copy goes in a later [cleanOld]. */
    fun copyChosen(context: Context, uri: Uri): File = copy(context, uri, fileName(context, uri))

    /** A place in the cache for a file with this name. */
    fun place(context: Context, name: String): File =
        File(File(context.cacheDir, "shared/${UUID.randomUUID()}").apply { mkdirs() }, name)

    private fun copy(context: Context, uri: Uri, name: String): File {
        val to = place(context, name)
        try {
            val input = context.contentResolver.openInputStream(uri) ?: error("nothing to read")
            input.use { from ->
                to.outputStream().use { out ->
                    val buffer = ByteArray(1 shl 16)
                    var total = 0L
                    while (true) {
                        val n = from.read(buffer)
                        if (n < 0) break
                        total += n
                        check(total <= MAX_FILE) { "too large" }
                        out.write(buffer, 0, n)
                    }
                }
            }
            return to
        } catch (e: Exception) {
            to.parentFile?.deleteRecursively()
            throw e
        }
    }

    private fun fileName(context: Context, uri: Uri): String {
        val shown = context.contentResolver.query(uri, arrayOf(OpenableColumns.DISPLAY_NAME), null, null, null)?.use {
            if (it.moveToFirst()) it.getString(0) else null
        }
        var name = (shown ?: uri.lastPathSegment ?: "shared").substringAfterLast('/').replace(Regex("[\\x00-\\x1f\\\\:]"), " ")
        name = name.trim().trimStart('.').takeLast(120).ifEmpty { "shared" }
        // The extension tells the core the format.
        if ('.' !in name) {
            MimeTypeMap.getSingleton().getExtensionFromMimeType(context.contentResolver.getType(uri))?.let { name = "$name.$it" }
        }
        return name
    }

    @Synchronized
    private fun put(item: JSONObject) {
        waiting.add(item)
    }

    @Synchronized
    fun take(): String {
        val list = JSONArray(waiting)
        waiting.clear()
        taken.addAll(copies)
        copies.clear()
        return list.toString()
    }

    /** Removes the copies the page has finished with, and any an earlier run left behind. */
    @Synchronized
    fun clean(context: Context) {
        taken.forEach { it.parentFile?.deleteRecursively() }
        taken.clear()
        cleanOld(context)
    }

    fun cleanOld(context: Context) {
        // Old ones only: a copy being made now, or still waiting, is newer.
        val old = System.currentTimeMillis() - 3_600_000
        File(context.cacheDir, "shared").listFiles()?.filter { it.lastModified() < old }?.forEach { it.deleteRecursively() }
    }

    companion object {
        fun isShare(intent: Intent) =
            intent.action == Intent.ACTION_SEND || intent.action == Intent.ACTION_SEND_MULTIPLE || intent.action == Intent.ACTION_VIEW
    }
}
