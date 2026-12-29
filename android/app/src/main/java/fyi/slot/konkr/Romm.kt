package fyi.slot.konkr

import android.content.Context
import android.net.Uri
import android.provider.DocumentsContract
import android.system.Os
import android.util.AtomicFile
import android.util.JsonReader
import android.util.JsonToken
import org.json.JSONArray
import org.json.JSONObject
import java.io.ByteArrayOutputStream
import java.io.File
import java.io.IOException
import java.io.InputStream
import java.io.OutputStream
import java.net.HttpURLConnection
import java.net.URL
import java.net.URLEncoder
import java.util.Locale

/**
 * RomM (rommapp/romm), a self-hosted game library: each player connects
 * slot. to their own server, browses its carts by system and downloads the
 * ones they pick into their ROM folder, each system in its own folder.
 *
 * Two ways in, both typed with Android's keyboard:
 *  - a pairing code made in RomM 5 (Profile > Client API Tokens > Pair):
 *    exchanged once for a client token that slot. keeps;
 *  - a username and password, for any version: exchanged for OAuth tokens.
 *    The password is never kept, only the refresh token.
 *
 * What slot. keeps (server, token) lives in the app's private files, never
 * backed up, owner-only, like the RetroAchievements session.
 */
internal object Romm {
    internal const val TAG = "SlotRomm"
    internal const val MAX_JSON = 32 * 1024 * 1024
    /** An in-game save: a few hundred KB at most (GBA 128 KB, N64 none). */
    internal const val MAX_SAVE = 4 * 1024 * 1024
    /** A resume state: SwanStation's PlayStation 1 states can reach several MiB. */
    internal const val MAX_STATE = 32 * 1024 * 1024
    /** A BIOS from the server: a full neogeo.zip (every Universe BIOS) is
     *  more than a save's 4 MB; BiosLibrary takes up to 16 MB. */
    internal const val MAX_FIRMWARE = 16 * 1024 * 1024
    internal const val PAGE = 500
    /** Asked first; a viewer account only holds the read ones. */
    // collections.read: the account's favourites, for the page's filter.
    internal const val FULL_SCOPES = "me.read roms.read platforms.read collections.read assets.read assets.write " +
        "devices.read devices.write"
    internal const val READ_SCOPES = "me.read roms.read platforms.read collections.read"

    class Account(val server: String, val kind: String, val token: String, val user: String)

    sealed interface Result {
        data class Connected(val user: String) : Result
        data class Failed(val message: String) : Result
    }

    /** A system of the server that slot. plays. [arcade]: RomM's Arcade
     *  platform, whose Neo Geo sets are slot.'s Neo Geo games (3.2.1). */
    class Console(val id: Int, val slug: String, val platform: String, val arcade: Boolean = false)

    class Game(val id: Long, val platform: String, val slug: String, val file: String,
               val title: String, val size: Long, val crc: String,
               val regions: String = "", val revision: String = "",
               val multi: Boolean = false, val platformId: Int = 0)

    /** RomM's platform slugs (IGDB's) for the six systems slot. plays. */
    internal fun platformOf(slug: String): String? = Systems.platformForRommSlug(slug)

    /** RomM's arcade platforms (its Arcade slug, or a server folder named as
     *  the arcade folders the scan knows): only their Neo Geo sets play here. */
    internal fun isArcade(slug: String): Boolean =
        slug.lowercase(Locale.ROOT) in RomLibrary.NEOGEO_ARCADE_DIRECTORIES

    /** An arcade platform's game that is a Neo Geo set FinalBurn Neo knows,
     *  as an arcade folder on the handheld takes it (RomLibrary). */
    internal fun isNeoGeoSet(file: String, known: (String) -> Boolean): Boolean {
        val extension = file.substringAfterLast('.', "").lowercase(Locale.ROOT)
        return extension in setOf("zip", "neo") && !Systems.isNeoGeoBios(file) && known(file)
    }

    /** ROM folder names for a RomM system, ES-DE's first: an existing one is
     *  used, else the first is created. */
    internal fun folderNames(slug: String, platform: String): List<String> = when (slug.lowercase(Locale.ROOT)) {
        "famicom" -> listOf("famicom", "nes")
        "sfam" -> listOf("sfc", "snes")
        // One shelf, two consoles: a Color game goes to the Color's folder.
        "neo-geo-pocket-color", "ngpc" -> listOf("ngpc", "ngp")
        "wonderswan-color" -> listOf("wonderswancolor", "wonderswan")
        // A SuperGrafx game goes to its own folder, where the scan knows it
        // as one (Beetle PCE), whatever its file's extension.
        "supergrafx" -> listOf("supergrafx")
        else -> (Systems.row(platform) ?: Systems.row(Systems.MD))!!.folders
    }

    /** Validates and normalizes a RomM relative resource path (e.g.
     *  `roms/405/2447/physical/physical.png`): strips leading `/`, rejects
     *  absolute URLs, `//`, `..`, NUL, and control characters, and encodes
     *  spaces as `%20` (RomM `?ts=` params can contain literal spaces). */
    internal fun safeResourcePath(raw: String): String? {
        if (raw.any { it == '\u0000' || it.code < 0x20 || it.code == 0x7f }) return null
        val trimmed = raw.trim()
        if (trimmed.isEmpty()) return null
        if (trimmed.contains("://") || trimmed.startsWith("//")) return null
        val hasQuery = trimmed.contains('?')
        val pathPart = trimmed.substringBefore('?')
        val queryPart = trimmed.substringAfter('?', "")
        if (pathPart.contains('\\') || pathPart.contains("//")) return null
        val stripped = pathPart.trimStart('/')
        if (stripped.isEmpty()) return null
        val segments = stripped.split('/')
        if (segments.any { it.isEmpty() || it == "." || it == ".." }) return null
        if (segments.first().contains(':')) return null
        val normalized = stripped.replace(" ", "%20")
        return if (hasQuery) normalized + "?" + queryPart.replace(" ", "%20") else normalized
    }

    /** "192.168.1.20:8080" → http://192.168.1.20:8080, "romm.example.com" →
     *  https://romm.example.com; a typed scheme is kept; no trailing / or /api. */
    internal fun normalizeServer(typed: String): String? {
        var text = typed.trim().trimEnd('/')
        if (text.isEmpty() || text.any { it.isWhitespace() }) return null
        if (text.endsWith("/api")) text = text.removeSuffix("/api")
        if (!text.contains("://")) {
            val host = text.substringBefore('/').substringBefore(':').lowercase(Locale.ROOT)
            val local = host == "localhost" || host.endsWith(".local") || host.endsWith(".lan") ||
                host.endsWith(".home") || host.matches(Regex("""\d{1,3}(\.\d{1,3}){3}""")) ||
                !host.contains('.')
            text = (if (local) "http://" else "https://") + text
        }
        val scheme = text.substringBefore("://").lowercase(Locale.ROOT)
        if (scheme != "http" && scheme != "https") return null
        return try {
            val url = URL(text)
            if (url.host.isNullOrBlank()) null else text
        } catch (_: Exception) { null }
    }

    // ---------------------------------------------------------------------
    // The account

    internal fun file(context: Context) = File(context.filesDir, "Config/romm.json")

    @Synchronized
    fun account(context: Context): Account? = try {
        val f = file(context)
        if (!f.isFile || f.length() > 16 * 1024) null else {
            val json = JSONObject(f.readText(Charsets.UTF_8))
            val server = json.optString("server")
            val token = json.optString("token")
            if (server.isBlank() || token.isBlank()) null
            else Account(server, json.optString("kind", "client"), token, json.optString("user"))
        }
    } catch (_: Exception) { null }

    @Synchronized
    internal fun save(context: Context, account: Account) {
        val f = file(context)
        f.parentFile?.mkdirs()
        val atomic = AtomicFile(f)
        val out = atomic.startWrite()
        try {
            out.write(JSONObject()
                .put("server", account.server)
                .put("kind", account.kind)
                .put("token", account.token)
                .put("user", account.user)
                .toString().toByteArray(Charsets.UTF_8))
            atomic.finishWrite(out)
        } catch (error: Exception) {
            atomic.failWrite(out)
            throw error
        }
        try { Os.chmod(f.path, 0b110_000_000) } catch (_: Exception) {}
    }

    @Synchronized
    fun signOut(context: Context) {
        access = null
        file(context).delete()
        libraryFile(context).delete()
    }

    // ---------------------------------------------------------------------
    // HTTP

    internal class Reply(val code: Int, val body: ByteArray) {
        fun json(): JSONObject? = try { JSONObject(String(body, Charsets.UTF_8)) } catch (_: Exception) { null }
        fun detail(): String = json()?.optString("detail").orEmpty()
    }

    /** When the requests of this thread must be done by (System.nanoTime),
     *  for a launch that never waits long on the server (beta37). */
    internal val deadline = ThreadLocal<Long?>()

    /** Runs [block] with its requests cut short after [millis]: a server
     *  that doesn't answer (RomM at home, the handheld elsewhere) costs the
     *  launch at most that, not 10 to 40 seconds. */
    internal fun <T> within(millis: Long, block: () -> T): T {
        val before = deadline.get()
        deadline.set(System.nanoTime() + millis * 1_000_000)
        try {
            return block()
        } finally {
            deadline.set(before)
        }
    }

    /** A timeout for the next step: [usual], or what's left of the time. */
    internal fun timeLeft(usual: Int): Int {
        val by = deadline.get() ?: return usual
        val left = (by - System.nanoTime()) / 1_000_000
        if (left <= 0) throw java.net.SocketTimeoutException("RomM didn't answer in time")
        return minOf(usual.toLong(), left).toInt()
    }

    internal fun open(url: String, method: String, auth: String?): HttpURLConnection =
        (URL(url).openConnection() as HttpURLConnection).apply {
            requestMethod = method
            connectTimeout = timeLeft(10_000)
            readTimeout = timeLeft(30_000)
            instanceFollowRedirects = true
            setRequestProperty("User-Agent", "slot. for Android")
            setRequestProperty("Accept", "application/json")
            if (auth != null) setRequestProperty("Authorization", auth)
        }

    internal fun read(input: InputStream?, limit: Int, hintBytes: Int = 0): ByteArray {
        if (input == null) return ByteArray(0)
        val initial = hintBytes.coerceIn(0, limit).takeIf { it > 0 } ?: 8192
        val out = ByteArrayOutputStream(initial)
        input.use {
            val buffer = ByteArray(32 * 1024)
            while (true) {
                val n = it.read(buffer)
                if (n < 0) break
                if (out.size() + n > limit) throw IOException("RomM reply too large")
                timeLeft(1)
                out.write(buffer, 0, n)
            }
        }
        return out.toByteArray()
    }

    internal fun call(url: String, method: String = "GET", auth: String? = null,
                     form: Map<String, String>? = null, json: JSONObject? = null): Reply {
        val connection = open(url, method, auth)
        try {
            val body = when {
                form != null -> {
                    connection.setRequestProperty("Content-Type", "application/x-www-form-urlencoded")
                    form.entries.joinToString("&") {
                        URLEncoder.encode(it.key, "UTF-8") + "=" + URLEncoder.encode(it.value, "UTF-8")
                    }.toByteArray(Charsets.UTF_8)
                }
                json != null -> {
                    connection.setRequestProperty("Content-Type", "application/json")
                    json.toString().toByteArray(Charsets.UTF_8)
                }
                else -> null
            }
            if (body != null) {
                connection.doOutput = true
                connection.setFixedLengthStreamingMode(body.size)
                connection.outputStream.use { it.write(body) }
            }
            val code = connection.responseCode
            val stream = if (code in 200..299) connection.inputStream else connection.errorStream
            return Reply(code, read(stream, MAX_JSON))
        } finally {
            connection.disconnect()
        }
    }

    /** What went wrong reaching a server, in a few plain words. */
    internal fun unreachable(error: Exception): String = when (error) {
        is java.net.UnknownHostException -> "Server not found. Check the address."
        is java.net.SocketTimeoutException -> "The server didn't answer. Check the address and your Wi-Fi."
        is java.net.ConnectException -> "Couldn't reach the server. Check the address and your Wi-Fi."
        is javax.net.ssl.SSLException -> "Secure connection failed. Try http:// for a server at home."
        else -> "Couldn't reach the server."
    }

    /** The server's RomM version, or null when it isn't a RomM server. */
    internal fun version(server: String): String? {
        val reply = call("$server/api/heartbeat")
        if (reply.code != 200) return null
        return reply.json()?.optJSONObject("SYSTEM")?.optString("VERSION")?.takeIf { it.isNotBlank() } ?: "?"
    }

    // ---------------------------------------------------------------------
    // Connecting

    fun pair(context: Context, typedServer: String, code: String): Result {
        val server = normalizeServer(typedServer) ?: return Result.Failed("Enter your RomM server's address.")
        val pasted = code.trim()
        if (pasted.startsWith("rmm_")) return useToken(context, server, pasted)
        val clean = code.replace(" ", "").replace("-", "").uppercase(Locale.ROOT)
        if (clean.isEmpty()) return Result.Failed("Enter the pairing code.")
        return try {
            if (version(server) == null) return Result.Failed("No RomM server at this address.")
            val reply = call("$server/api/client-tokens/exchange", "POST", json = JSONObject().put("code", clean))
            when {
                reply.code == 200 || reply.code == 201 -> {
                    val token = reply.json()?.optString("raw_token").orEmpty()
                    if (!token.startsWith("rmm_")) return Result.Failed("The server's answer wasn't understood.")
                    val user = me(server, "Bearer $token")
                    save(context, Account(server, "client", token, user))
                    access = null
                    Result.Connected(user)
                }
                // Before RomM 5 there is no such route: 404, or 405 behind
                // the token routes.
                reply.code == 405 || (reply.code == 404 && reply.detail() == "Not Found") ->
                    Result.Failed("This RomM has no pairing codes (RomM 5 needed). Use your username and password.")
                reply.code == 404 -> Result.Failed("Wrong or expired code: a code lasts one minute. Make a new one in RomM.")
                reply.code == 403 -> Result.Failed("This RomM account is disabled.")
                else -> Result.Failed("RomM refused the code (HTTP ${reply.code}).")
            }
        } catch (error: Exception) {
            SlotLog.w(TAG, "Pairing failed", error)
            Result.Failed(unreachable(error))
        }
    }

    /** A client API token pasted whole (rmm_…, RomM 5): it doesn't expire
     *  in a minute as a pairing code does. Kept once the server takes it. */
    internal fun useToken(context: Context, server: String, token: String): Result {
        if (token.any { it.isWhitespace() } || token.length > 200) return Result.Failed("This token wasn't understood.")
        return try {
            if (version(server) == null) return Result.Failed("No RomM server at this address.")
            val reply = call("$server/api/platforms", auth = "Bearer $token")
            when (reply.code) {
                200 -> {
                    val user = me(server, "Bearer $token")
                    save(context, Account(server, "client", token, user))
                    access = null
                    Result.Connected(user)
                }
                401 -> Result.Failed("RomM refused this token. Copy it again, or make a new one.")
                403 -> Result.Failed("This token can't browse ROMs. Give it the roms.read and platforms.read scopes.")
                else -> Result.Failed("RomM refused the token (HTTP ${reply.code}).")
            }
        } catch (error: Exception) {
            SlotLog.w(TAG, "Token check failed", error)
            Result.Failed(unreachable(error))
        }
    }

    fun signIn(context: Context, typedServer: String, user: String, password: String): Result {
        val server = normalizeServer(typedServer) ?: return Result.Failed("Enter your RomM server's address.")
        if (user.isBlank() || password.isEmpty()) return Result.Failed("Enter your username and password.")
        return try {
            if (version(server) == null) return Result.Failed("No RomM server at this address.")
            var reply = token(server, mapOf("grant_type" to "password", "username" to user,
                "password" to password, "scope" to FULL_SCOPES))
            if (reply.code == 403) {
                // A viewer can't upload saves: browse and download still work.
                reply = token(server, mapOf("grant_type" to "password", "username" to user,
                    "password" to password, "scope" to READ_SCOPES))
            }
            when (reply.code) {
                200 -> {
                    val json = reply.json() ?: return Result.Failed("The server's answer wasn't understood.")
                    val refresh = json.optString("refresh_token")
                    if (refresh.isBlank()) return Result.Failed("The server's answer wasn't understood.")
                    keepAccess(json)
                    save(context, Account(server, "oauth", refresh, user.trim()))
                    Result.Connected(user.trim())
                }
                400, 401 -> Result.Failed("Wrong username or password.")
                403 -> Result.Failed("This RomM account can't browse ROMs.")
                else -> Result.Failed("RomM refused the sign in (HTTP ${reply.code}).")
            }
        } catch (error: Exception) {
            SlotLog.w(TAG, "Sign in failed", error)
            Result.Failed(unreachable(error))
        }
    }

    internal fun token(server: String, form: Map<String, String>) =
        call("$server/api/token", "POST", form = form)

    internal fun me(server: String, auth: String): String = try {
        val reply = call("$server/api/users/me", auth = auth)
        if (reply.code == 200) reply.json()?.optString("username").orEmpty() else ""
    } catch (_: Exception) { "" }

    /** A password account's access token, held in memory until it expires. */
    internal var access: Pair<String, Long>? = null

    internal fun keepAccess(json: JSONObject) {
        val token = json.optString("access_token")
        val life = json.optLong("expires", 900L).coerceIn(60L, 86_400L)
        if (token.isNotBlank()) access = token to (System.currentTimeMillis() + (life - 30) * 1000)
    }

    class SignedOut : IOException("Signed out of RomM")

    /** The Authorization header for the kept account; refreshes a password
     *  account's access token when it ran out. SignedOut when the server no
     *  longer takes what slot. kept. */
    @Synchronized
    internal fun authorization(context: Context, account: Account): String {
        if (account.kind == "client") return "Bearer " + account.token
        access?.takeIf { it.second > System.currentTimeMillis() }?.let { return "Bearer " + it.first }
        // The refresh token kept now: another call may have used the one
        // read before this one waited (they are used once).
        val kept = account(context) ?: throw SignedOut()
        val reply = token(kept.server, mapOf("grant_type" to "refresh_token", "refresh_token" to kept.token))
        if (reply.code == 400 || reply.code == 401) {
            signOut(context)
            throw SignedOut()
        }
        if (reply.code != 200) throw IOException("RomM token refresh HTTP ${reply.code}")
        val json = reply.json() ?: throw IOException("RomM token refresh unreadable")
        keepAccess(json)
        // Refresh tokens are used once: keep the new one.
        json.optString("refresh_token").takeIf { it.isNotBlank() }?.let {
            save(context, Account(account.server, account.kind, it, account.user))
        }
        return "Bearer " + (access?.first ?: throw IOException("RomM gave no access token"))
    }

    internal fun authorized(context: Context, path: String): Reply {
        val account = account(context) ?: throw SignedOut()
        val reply = call(account.server + path, auth = authorization(context, account))
        if (reply.code == 401) {
            if (account.kind == "client") { signOut(context); throw SignedOut() }
            synchronized(this) { access = null }
            val again = call(account.server + path, auth = authorization(context, account))
            if (again.code == 401) { signOut(context); throw SignedOut() }
            return again
        }
        return reply
    }

    // ---------------------------------------------------------------------
    // The library

    /** The pairing code field as typed: capitals, the dash after the first
     *  four (ABCD-EFGH). Null leaves the text alone: a token (rmm_…) or the
     *  start of one. A dash is only added while typing, never on erasing. */
    internal fun formatPairingCode(text: String, grew: Boolean): String? {
        if (text.startsWith("rmm_", ignoreCase = true)) return null
        if (text.isNotEmpty() && "rmm_".startsWith(text.lowercase(Locale.ROOT))) return null
        val chars = text.filter { it.isLetterOrDigit() }.uppercase(Locale.ROOT).take(8)
        return when {
            chars.length > 4 -> chars.take(4) + "-" + chars.drop(4)
            chars.length == 4 && grew -> "$chars-"
            else -> chars
        }
    }

    internal class GamesPage(val items: Int, val total: Int, val plainList: Boolean)

    /** An authorized GET whose JSON reply is read as it arrives by [parse]
     *  (no copy of it held whole). */
    internal fun <T> authorizedJson(context: Context, path: String, parse: (JsonReader) -> T): T {
        val account = account(context) ?: throw SignedOut()
        fun attempt(): Pair<Int, T?> {
            val connection = open(account.server + path, "GET", authorization(context, account))
            try {
                val code = connection.responseCode
                if (code != 200) {
                    runCatching { connection.errorStream?.close() }
                    return code to null
                }
                return code to JsonReader(connection.inputStream.bufferedReader(Charsets.UTF_8)).use { reader ->
                    try { parse(reader) } catch (error: IllegalStateException) { throw IOException("RomM reply unreadable", error) }
                }
            } finally {
                connection.disconnect()
            }
        }
        var (code, result) = attempt()
        if (code == 401) {
            if (account.kind == "client") { signOut(context); throw SignedOut() }
            synchronized(this) { access = null }
            val again = attempt()
            code = again.first
            result = again.second
            if (code == 401) { signOut(context); throw SignedOut() }
        }
        if (code != 200 || result == null) throw IOException("RomM roms HTTP $code")
        return result
    }

    // ---------------------------------------------------------------------
    // Saves (slot. 2.5, Sync Saves with RomM): a game's in-game save kept on
    // the server under its RomM game, with the core's name as "emulator",
    // as other RetroArch-core clients do. Plain /api/saves calls, which RomM
    // has had since 3.x: no device registration needed.

    /** One save or state the server holds for a game. [nameNoTags]: its
     *  name without the date tags RomM adds to a slot's versions. */
    class ServerSave(val id: Long, val fileName: String, val updatedAt: String,
                     val emulator: String, val downloadPath: String, val nameNoTags: String = fileName)

    /** The account can be asked about saves: signed in. */
    fun signedIn(context: Context): Boolean = account(context) != null

    /** As `authorized`, for a file rather than JSON. */
    internal fun authorizedRaw(context: Context, path: String, limit: Int = MAX_SAVE): Reply {
        val account = account(context) ?: throw SignedOut()
        fun get(auth: String): Reply {
            val connection = open(account.server + path, "GET", auth)
            connection.setRequestProperty("Accept", "*/*")
            try {
                val code = connection.responseCode
                val stream = if (code in 200..299) connection.inputStream else connection.errorStream
                return Reply(code, read(stream, limit))
            } finally {
                connection.disconnect()
            }
        }
        var reply = get(authorization(context, account))
        if (reply.code == 401 && account.kind != "client") {
            synchronized(this) { access = null }
            reply = get(authorization(context, account))
        }
        if (reply.code == 401) { signOut(context); throw SignedOut() }
        return reply
    }

    // The library as last loaded, shown at once when the page opens again
    // after a restart while the server is asked again.

    internal val labelMisses = java.util.Collections.synchronizedSet(HashSet<String>())

    /** A Game Boy family game's header, as RomLibrary reads a local ROM's. */
    class Header(val code: String, val gbTitle: String, val gbCode: String,
                 val gbJapan: Boolean, val gbCgbFlag: Int?)

    internal const val HEADER_BYTES = 0x150
    /** A zip's first file is read from its start: enough for the header,
     *  even deflated. Other archives keep the plain shell. */
    internal const val ZIP_BYTES = 16 * 1024
    internal val packed = setOf("7z", "rar", "gz")
    internal val romExtensions = setOf("gb", "gbc", "cgb", "sgb", "dmg", "gba", "agb", "bin")

}
