package fyi.slot.konkr

import android.content.Context
import android.graphics.Bitmap
import android.graphics.BitmapFactory
import android.net.Uri
import android.util.AtomicFile
import android.util.Base64
import android.util.Log
import org.json.JSONObject
import java.io.ByteArrayOutputStream
import java.io.File
import java.io.InputStream
import java.net.HttpURLConnection
import java.net.URL
import java.net.URLEncoder
import java.text.Normalizer
import java.util.Locale
import java.util.zip.CRC32

/**
 * Automatic labels for the home systems' carts (NES / Famicom, Super
 * Nintendo, Mega Drive and the 3.0 systems),
 * from ScreenScraper (jeuInfos.php by CRC, then name and size), with slot.'s
 * own developer credentials: the label scan ("support-texture") of the
 * region the shell is drawn in, else the label cut out of the cart's
 * front render ("support-2D"). One request at a time, a batch of carts per pass,
 * nothing during gameplay; a cart ScreenScraper doesn't know is not asked
 * again until its file changes. Manual and Studio labels always win.
 */
internal object HomeCartLabels {
    internal const val TAG = "SlotHomeLabels"
    internal const val LIBRARY = "rom-library-cache-v1.json"
    internal const val STATE = "home-labels-v1.json"
    /** The scanned label kept for Cart Studio's "Real label", by checksum
     *  (the cart's own label file is the one a Studio choice replaces). */
    internal const val REAL_DIR = "home-real-labels"
    internal const val REAL_DONE = "home-real-labels/done.json"
    internal const val API = "https://api.screenscraper.fr/api2/jeuInfos.php"
    internal const val MAX_LIBRARY_BYTES = RomLibrary.CACHE_MAX_BYTES.toLong()
    internal const val MAX_JSON = 2 * 1024 * 1024
    internal const val MAX_IMAGE = 6 * 1024 * 1024
    // One request at a time, but enough carts per pass that a library fills
    // in minutes, not hours (each pass waits for the next shelf idle).
    /** Carts whose checksums and own labels are fetched side by side. */
    internal const val PREFETCH = 12
    /** Labels saved since the app started, for the shelf's counter. */
    @Volatile internal var savedTotal = 0
    internal const val MAX_ATTEMPTS = 40
    internal const val LABEL_MAX = 960

    internal val retry = AutoLabelRetryPolicy()
    internal val ownMisses = java.util.concurrent.ConcurrentHashMap.newKeySet<Rom>()
    fun resetForRefresh() { retry.resetAll(); ownMisses.clear() }
    fun clearOwnPass() { ownMisses.clear() }
    /** Set when ScreenScraper refuses slot.'s credentials or closes its API. */
    @Volatile internal var closedUntil = 0L

    internal data class Rom(
        val uri: String, val platform: String, val title: String, val filename: String,
        val size: Long, val modified: Long, val region: String, val maker: String,
    )

    internal data class Media(val type: String, val region: String, val url: String)

    /** The 3.0 systems. Most share label shapes across regions; Master
     *  System's western, Japanese and card moulds are selected separately. */
    internal val NEW_LABEL_PLATFORMS = setOf(
        Systems.SMS, Systems.GG, Systems.NGP, Systems.WS, Systems.LYNX, Systems.POKEMINI,
        Systems.PCE, Systems.NEOGEO, Systems.PSX)

    /** The home systems whose real labels slot. fetches. */
    internal val LABEL_PLATFORMS = setOf(Systems.NES, Systems.SNES, Systems.MD) + NEW_LABEL_PLATFORMS

    /** ScreenScraper's system ids. */
    internal fun systemId(platform: String): Int? =
        Systems.row(platform)?.takeIf { it.home }?.screenScraper

    internal fun credentials(): Triple<String, String, String>? {
        fun read(value: String) = try {
            String(Base64.decode(value, Base64.DEFAULT), Charsets.UTF_8)
        } catch (_: Exception) { "" }
        val id = read(BuildConfig.SCREENSCRAPER_DEV_ID)
        val password = read(BuildConfig.SCREENSCRAPER_DEV_PASSWORD)
        val soft = read(BuildConfig.SCREENSCRAPER_SOFTNAME).ifBlank { "slot" }
        return if (id.isBlank() || password.isBlank()) null else Triple(id, password, soft)
    }

    // ---------------------------------------------------------- regions ---

    /** Per-game MD, SMS and GG moulds, keyed by platform/title/region,
     *  from the same home_shells.tsv table as the native renderer. */
    @Volatile internal var homeCarts: Map<String, String> = emptyMap()

    internal val LABEL_MOULDS = mapOf(
        "megadrive-ea" to "md_ea",
        "megadrive-accolade" to "md_accolade",
        "megadrive-codemasters" to "md_codemasters",
        "megadrive-vr" to "md_vr",
        "megadrive-sk" to "md_sk",
        "mastersystem-jp" to "sms_jp",
        "mastersystem-card" to "sms_card",
        "gamegear-codemasters" to "gg_codemasters",
    )

    /** The systems whose shell follows the cart's region. */
    internal val REGION_SHELLS = setOf(Systems.NES, Systems.SNES, Systems.MD, Systems.SMS)

    /** The label well inside a cart's front render, as fractions of its
     *  outline (slot-ui's mould table): x, y, w, h. */
    internal val WINDOWS = mapOf(
        "nes" to floatArrayOf(126f / 312, 0f / 352, 145f / 312, 239f / 352),
        "snes" to floatArrayOf(22f / 312, 11f / 215, 269f / 312, 92f / 215),
        "snes_us" to floatArrayOf(63f / 312, 0f / 200, 185f / 312, 84f / 200),
        "md" to floatArrayOf(48f / 312, 0f / 210, 216f / 312, 179f / 210),
        "md_jp" to floatArrayOf(39f / 312, 0f / 209, 232f / 312, 175f / 209),
        "md_ea" to floatArrayOf(62f / 312, 0f / 290, 218f / 312, 240f / 290),
        "md_accolade" to floatArrayOf(42f / 312, 0f / 285, 229f / 312, 221f / 285),
        "md_codemasters" to floatArrayOf(52f / 312, 0f / 246, 214f / 312, 211f / 246),
        "md_vr" to floatArrayOf(34f / 312, 48f / 306, 248f / 312, 118f / 306),
        "md_sk" to floatArrayOf(17f / 312, 52f / 216, 276f / 312, 29f / 216),
        "ngp" to floatArrayOf(31f / 312, 66f / 280, 252f / 312, 138f / 280),
        "ws" to floatArrayOf(10f / 312, 26f / 188, 293f / 312, 108f / 188),
        "gg" to floatArrayOf(28f / 312, 58f / 316, 256f / 312, 185f / 316),
        "gg_codemasters" to floatArrayOf(41f / 312, 17f / 367, 231f / 312, 295f / 367),
        "sms" to floatArrayOf(8f / 312, 4f / 200, 296f / 312, 42f / 200),
        "sms_jp" to floatArrayOf(29f / 312, 2f / 360, 254f / 312, 209f / 360),
        "sms_card" to floatArrayOf(18f / 312, 21f / 500, 279f / 312, 290f / 500),
        "lynx" to floatArrayOf(5f / 312, 69f / 326, 302f / 312, 211f / 326),
        "pokemini" to floatArrayOf(19f / 312, 107f / 300, 274f / 312, 149f / 300),
        "psx" to floatArrayOf(14f / 312, 14f / 312, 284f / 312, 284f / 312),
    )

    internal val ANY_REGION = listOf("us", "wor", "eu", "jp", "ss", "fr", "de", "uk", "sp", "it", "asi", "kr")

    internal fun games(context: Context): List<Rom> {
        val file = File(context.filesDir, LIBRARY)
        if (!file.isFile || file.length() !in 1..MAX_LIBRARY_BYTES) return emptyList()
        val root = try { JSONObject(file.readText(Charsets.UTF_8)) } catch (_: Exception) { return emptyList() }
        val rows = root.optJSONArray("games") ?: return emptyList()
        return (0 until rows.length().coerceAtMost(RomLibrary.MAX_ROMS)).mapNotNull { i ->
            val row = rows.optJSONObject(i) ?: return@mapNotNull null
            val platform = row.optString("platform")
            val uri = row.optString("uri")
            if (platform !in LABEL_PLATFORMS || !uri.startsWith("content://")) return@mapNotNull null
            Rom(uri, platform, row.optString("title"), row.optString("filename"),
                row.optLong("size", -1), row.optLong("modified", -1),
                row.optString("home_region"), row.optString("home_maker"))
        }
    }

    /** CRC32 of the whole file and without a dump header (iNES's 16 bytes,
     *  a copier's 512), streamed once. */
    internal fun checksums(input: InputStream): Pair<String, String?> {
        val whole = CRC32()
        val after16 = CRC32()
        val after512 = CRC32()
        val head = ByteArray(16)
        var total = 0L
        val buffer = ByteArray(32768)
        input.use { stream ->
            while (true) {
                val n = stream.read(buffer)
                if (n < 0) break
                if (n == 0) continue
                whole.update(buffer, 0, n)
                if (total < 16) System.arraycopy(buffer, 0, head, total.toInt(), minOf(n.toLong(), 16 - total).toInt())
                fun skip(crc: CRC32, from: Long) {
                    val start = (from - total).coerceIn(0, n.toLong()).toInt()
                    if (start < n) crc.update(buffer, start, n - start)
                }
                skip(after16, 16)
                skip(after512, 512)
                total += n
            }
        }
        fun hex(c: CRC32) = java.lang.Long.toHexString(c.value).uppercase(Locale.ROOT).padStart(8, '0')
        val ines = head[0] == 'N'.code.toByte() && head[1] == 'E'.code.toByte() &&
            head[2] == 'S'.code.toByte() && head[3].toInt() == 0x1a
        val bare = when {
            ines -> hex(after16)
            total % 0x2000 == 512L -> hex(after512)
            else -> null
        }
        return hex(whole) to bare
    }

    // ------------------------------------------------------------- state ---

    internal fun state(context: Context): JSONObject =
        try { JSONObject(File(context.filesDir, STATE).readText(Charsets.UTF_8)) }
        catch (_: Exception) { JSONObject() }

    internal fun saveState(context: Context, state: JSONObject) {
        val atomic = AtomicFile(File(context.filesDir, STATE))
        val out = atomic.startWrite()
        try {
            out.write(state.toString().toByteArray(Charsets.UTF_8))
            atomic.finishWrite(out)
        } catch (error: Exception) {
            atomic.failWrite(out)
            throw error
        }
    }

    internal fun realDone(context: Context): JSONObject =
        try { JSONObject(File(context.filesDir, REAL_DONE).readText(Charsets.UTF_8)) }
        catch (_: Exception) { JSONObject() }

    internal fun writeAtomic(file: File, bytes: ByteArray) {
        file.parentFile?.mkdirs()
        val atomic = AtomicFile(file)
        val out = atomic.startWrite()
        try {
            out.write(bytes)
            atomic.finishWrite(out)
        } catch (error: Exception) {
            atomic.failWrite(out)
            throw error
        }
    }

    /** The shell a stored label was cut for. Labels saved before slot.
     *  remembered it (stored as true) were cut for the shell of that time:
     *  Sega's own Mega Drive cart unless Japanese or EA's in the US. */
    internal fun cutFor(real: JSONObject, rom: Rom): String? = when (val v = real.opt(rom.uri)) {
        is String -> v
        true -> if (rom.platform == Systems.MD) {
            val regions = nameRegions(rom.filename.ifBlank { rom.title })
            val japanOnly = regions?.let { it.first && !it.second && !it.third } ?: (rom.region == "J")
            val usa = regions?.second ?: (rom.region == "U")
            val maker = rom.maker.uppercase(Locale.ROOT)
            when {
                japanOnly -> "md_jp"
                usa && ("T-50" in maker || "ELECTRONIC ARTS" in maker) -> "md_ea"
                else -> "md"
            }
        } else shell(rom)
        else -> null
    }

    /** A label cut for another shell than the cart now has (a Mega Drive
     *  game slot. now draws in EA's, Accolade's... cart): fetched and cut
     *  again, so the label fills the new shell's well (Siham 2026-11-10). */
    internal fun recut(real: JSONObject, rom: Rom): Boolean =
        real.has(rom.uri) && cutFor(real, rom).let { it != null && it != shell(rom) }

    internal fun portableCut(context: Context, real: JSONObject, rom: Rom): String? =
        PortableArtwork.read(context, "home-cut", rom.uri) ?: cutFor(real, rom)

    internal fun needsRecut(context: Context, real: JSONObject, rom: Rom): Boolean =
        portableCut(context, real, rom)?.let { it != shell(rom) } == true

    internal fun known(context: Context, state: JSONObject, rom: Rom, now: Long, since: Long): Boolean {
        val portable = PortableArtwork.read(context, "home-miss", rom.uri)
        if (PortableArtwork.validHomeMiss(portable, rom.size, rom.modified, shell(rom), now, since)) return true
        val old = state.optJSONObject(rom.uri) ?: return false
        val at = old.optLong("at", 0L)
        return old.optLong("size") == rom.size && old.optLong("modified") == rom.modified &&
            old.optString("mould") == shell(rom) && at > 0 && at >= since && at <= now &&
            now - at < PortableArtwork.MISS_TTL_MS
    }

    // ------------------------------------------------------------- fetch ---

    internal class Http(val code: Int, val body: ByteArray)

    internal fun get(url: String, limit: Int, shouldContinue: () -> Boolean): Http {
        val connection = (URL(url).openConnection() as HttpURLConnection).apply {
            connectTimeout = 9_000
            readTimeout = 12_000
            instanceFollowRedirects = true
            setRequestProperty("User-Agent", "slot. for Android")
        }
        try {
            val code = connection.responseCode
            val stream = if (code in 200..299) connection.inputStream else connection.errorStream
            val out = ByteArrayOutputStream()
            stream?.use { input ->
                val buffer = ByteArray(16 * 1024)
                while (shouldContinue()) {
                    val n = input.read(buffer)
                    if (n < 0) break
                    if (out.size() + n > limit) throw IllegalStateException("response too large")
                    out.write(buffer, 0, n)
                }
            }
            return Http(code, out.toByteArray())
        } finally {
            connection.disconnect()
        }
    }

    internal fun lookup(rom: Rom, crc: String, creds: Triple<String, String, String>,
                       shouldContinue: () -> Boolean): Http {
        fun enc(value: String) = URLEncoder.encode(value, "UTF-8")
        val (id, password, soft) = creds
        val url = "$API?devid=${enc(id)}&devpassword=${enc(password)}&softname=${enc(soft)}" +
            "&output=json&romtype=rom&systemeid=${systemId(rom.platform)}" +
            (if (crc.isNotBlank()) "&crc=$crc" else "") +
            "&romnom=${enc(rom.filename.ifBlank { rom.title })}" +
            (if (rom.size > 0 && rom.platform != Systems.PSX) "&romtaille=${rom.size}" else "")
        return get(url, MAX_JSON, shouldContinue)
    }

    /** The label as stored for the shelf: the scan as it is (slot. covers it
     *  onto the label well), or the well cut out of the front render. */
    internal fun labelPng(bytes: ByteArray, media: Media, rom: Rom): ByteArray? {
        val bounds = BitmapFactory.Options().apply { inJustDecodeBounds = true }
        BitmapFactory.decodeByteArray(bytes, 0, bytes.size, bounds)
        if (bounds.outWidth !in 32..4096 || bounds.outHeight !in 32..4096) return null
        val source = BitmapFactory.decodeByteArray(bytes, 0, bytes.size) ?: return null
        var cut: Bitmap? = null
        var scaled: Bitmap? = null
        try {
            var image = source
            if (media.type == "support-2D") {
                val window = WINDOWS[shell(rom)] ?: return null
                // The render's outline: its opaque bounding box.
                var x0 = image.width; var y0 = image.height; var x1 = -1; var y1 = -1
                val row = IntArray(image.width)
                for (y in 0 until image.height) {
                    image.getPixels(row, 0, image.width, 0, y, image.width, 1)
                    for (x in row.indices) if ((row[x] ushr 24) > 128) {
                        if (x < x0) x0 = x; if (x > x1) x1 = x
                        if (y < y0) y0 = y; if (y > y1) y1 = y
                    }
                }
                if (x1 <= x0 || y1 <= y0) return null
                val w = x1 - x0 + 1; val h = y1 - y0 + 1
                val lx = x0 + (window[0] * w).toInt(); val ly = y0 + (window[1] * h).toInt()
                val lw = (window[2] * w).toInt().coerceAtMost(image.width - lx)
                val lh = (window[3] * h).toInt().coerceAtMost(image.height - ly)
                if (lw < 16 || lh < 16) return null
                cut = Bitmap.createBitmap(image, lx, ly, lw, lh)
                image = cut
            }
            val k = minOf(1f, LABEL_MAX.toFloat() / maxOf(image.width, image.height))
            if (k < 1f) {
                scaled = Bitmap.createScaledBitmap(image, (image.width * k).toInt().coerceAtLeast(1),
                    (image.height * k).toInt().coerceAtLeast(1), true)
                image = scaled
            }
            val out = ByteArrayOutputStream()
            return if (image.compress(Bitmap.CompressFormat.PNG, 100, out)) out.toByteArray() else null
        } finally {
            scaled?.recycle()
            cut?.recycle()
            source.recycle()
        }
    }

    /** A cart's label from slot. for Android's own art set: the media
     *  pick() chooses among the dump's stored scans and renders, and its
     *  bytes. Null when the set doesn't hold the dump or has no fitting label. */
    internal fun ownLabel(context: Context, rom: Rom, crcs: List<String>): Pair<Media, ByteArray>? {
        loadShells(context)
        fun label(crc: String): Pair<Media, ByteArray>? {
            val entries = SlotArtSet.entries(context, rom.platform, crc) ?: return null
            val medias = entries.map { Media(it.type, it.region, it.url) }
            val media = pick(medias, rom) ?: return null
            val entry = entries.first { it.url == media.url }
            val bytes = SlotArtSet.file(context, entry) ?: return null
            return media to bytes
        }
        for (crc in crcs) label(crc)?.let { return it }
        // Not by its checksum: by its name, as the carousel and RomM match
        // names (a hack, a translation, another region's dump).
        val named = ArtNames.crcFor(context, rom.platform, rom.filename.ifBlank { rom.title })
        return named?.takeIf { it !in crcs }?.let(::label)
    }

    /** Games Cart Studio asked for that ScreenScraper doesn't know, this run. */
    internal val studioMisses = java.util.Collections.synchronizedSet(HashSet<String>())

    /** Returns true while carts are left for a later pass. */
    /** A cart's checksums and its label from our own set, worked out ahead. */
    internal class Prefetched(val whole: String, val bare: String?, val own: Pair<Media, ByteArray>?,
                             val region: String)

    /** Four low-priority threads: our own set has no quota, and the carousel
     *  keeps the device's attention. */
    internal val workers = java.util.concurrent.Executors.newFixedThreadPool(4) { task ->
        Thread({
            android.os.Process.setThreadPriority(android.os.Process.THREAD_PRIORITY_BACKGROUND)
            task.run()
        }, "slot-home-labels").apply { isDaemon = true }
    }

    internal fun fingerprints(context: Context, rom: Rom): Pair<String, String?> =
        // A Neo Geo game is a set of chips: the art set knows it by its name
        // (or its parent's, for a clone), never by a checksum.
        if (rom.platform == Systems.NEOGEO) neoGeoKey(context, rom) to null
        // PlayStation discs are hundreds of MiB: never stream them for CRC32
        // on-device; look up by title/filename on ScreenScraper instead.
        else if (rom.platform == Systems.PSX) "" to null
        else HomeFingerprintCache.get(context, rom.uri, rom.size, rom.modified) {
            RomReads.read(rom.uri) {
                val stream = context.contentResolver.openInputStream(Uri.parse(rom.uri))
                    ?: throw IllegalStateException("ROM unreadable")
                RomSource.useRom(stream, rom.filename.ifBlank { rom.title }) { input, _ -> checksums(input) }
            }
        }

    /** The set the art knows: the file's set ("Title (set).neo" too), else
     *  its parent in FinalBurn Neo's dat, else a parent by name. */
    internal fun neoGeoKey(context: Context, rom: Rom): String {
        val set = NeoGeoSets.setOf(context, rom.filename.ifBlank { rom.title })
        if (SlotArtSet.neoGeoSet(context, set) == set) return set
        NeoGeoSets.parentOf(context, set)?.let { parent ->
            SlotArtSet.neoGeoSet(context, parent)?.let { return it }
        }
        SlotArtSet.neoGeoSet(context, set)?.let { return it }
        // An original the art set only has as a clone or hack (libretro's
        // savagereb for savagere, 3.2.0).
        for (clone in NeoGeoSets.clonesOf(context, set)) {
            if (SlotArtSet.neoGeoSet(context, clone) == clone) return clone
        }
        return set
    }

    internal fun prefetch(context: Context, roms: List<Rom>,
                         shouldContinue: () -> Boolean, ownOnly: Boolean): Map<String, java.util.concurrent.Future<Prefetched?>> {
        return roms.associate { listed ->
            listed.uri to workers.submit<Prefetched?> {
                if (!shouldContinue()) return@submit null
                try {
                    val (whole, bare) = fingerprints(context, listed)
                    val crcs = listOfNotNull(whole, bare).filter { it.isNotBlank() }.distinct()
                    val rom = try { withDumpRegion(context, listed, crcs) }
                        catch (error: Exception) { Log.w(TAG, "Dump region unknown", error); listed }
                    val own = try {
                        if (!ownOnly && listed in ownMisses && SlotArtSet.hasFreshIndexes(context, listOf(rom.platform))) null
                        else ownLabel(context, rom, crcs).also {
                            if (ownOnly && it == null && shouldContinue() && SlotArtSet.hasFreshIndexes(context, listOf(rom.platform))) ownMisses.add(listed)
                        }
                    }
                        catch (error: Exception) { Log.w(TAG, "Own art set lookup failed", error); null }
                    Prefetched(whole, bare, own, rom.region)
                } catch (error: Exception) {
                    null // The pass itself tries again and reports it.
                }
            }
        }
    }

    /** The home carts still to label, out of all of them. */
    internal fun missingOf(context: Context, state: JSONObject, real: JSONObject): Pair<List<Rom>, List<Rom>> {
        val all = ArtworkPriority.order(games(context), ArtworkPriority.focus(context),
            { it.uri }, { it.platform }, { it.title })
        val now = System.currentTimeMillis()
        val since = PortableArtwork.refreshEpoch(context)
        retry.expireMisses(now, PortableArtwork.MISS_TTL_MS)
        // Convert only records whose old URI belongs to this library. A
        // transferred shelf label does not need a Studio cache backfill.
        for (rom in all) {
            if (PortableArtwork.read(context, "home-cut", rom.uri) == null) {
                cutFor(real, rom)?.let { PortableArtwork.write(context, "home-cut", rom.uri, it) }
            }
            if (PortableArtwork.read(context, "home-miss", rom.uri) == null &&
                known(context, state, rom, now, since)) {
                val at = state.optJSONObject(rom.uri)?.optLong("at", 0L) ?: 0L
                if (at > 0) PortableArtwork.write(context, "home-miss", rom.uri,
                    PortableArtwork.homeMiss(rom.size, rom.modified, shell(rom), at))
            }
        }
        val missing = all.filter {
            val exists = CartLabelPaths.file(context.filesDir, it.uri).exists()
            PortableArtwork.needsLookup(exists, portableCut(context, real, it), shell(it)) &&
                !known(context, state, it, now, since) && retry.pending(it.uri)
        }
        return all to missing
    }

    /**
     * Counts the home carts into "LABELS n/total" before the handheld pass
     * runs, so the total is right from the start instead of growing when
     * this pass begins (Siham 2026-11-09).
     */
    fun announce(context: Context) {
        loadShells(context)
        try {
            credentials() ?: return
            if (android.os.SystemClock.elapsedRealtime() < closedUntil) return
            val (all, missing) = missingOf(context, state(context), realDone(context))
            if (missing.isEmpty()) return
            AutoCartLabelDiagnostics.start(all.size - missing.size, all.size, savedTotal,
                AutoCartLabelDiagnostics.HOME)
        } catch (error: Exception) {
            Log.w(TAG, "Home carts not counted ahead", error)
        }
    }

    fun fill(context: Context, shouldContinue: () -> Boolean, onSaved: (String) -> Unit,
             ownOnly: Boolean = false): Boolean {
        loadShells(context)
        val creds = credentials()
        val now = android.os.SystemClock.elapsedRealtime()
        if ((!ownOnly && (creds == null || now < closedUntil)) || !shouldContinue()) return false
        val state = state(context)
        val real = realDone(context)
        val (all, missing) = missingOf(context, state, real)
        if (missing.isEmpty()) return false
        // The shelf's "LABELS n/total" counter, for the home carts' own pass.
        var checked = all.size - missing.size
        AutoCartLabelDiagnostics.start(checked, all.size, savedTotal, AutoCartLabelDiagnostics.HOME)
        var saved = 0
        // Only ScreenScraper's lookups are bounded and paced: our own set has
        // no quota, so the carts it holds all come in one pass.
        var asks = 0
        var dirty = false
        val ready = missing.filter { retry.ready(it.uri, now) }
        val pre = HashMap<String, java.util.concurrent.Future<Prefetched?>>()
        var prefetchedUntil = 0
        try {
        for ((i, listed) in ready.withIndex()) {
            var rom = listed
            if (!shouldContinue() || (!ownOnly && asks >= MAX_ATTEMPTS)) break
            val end = minOf(ready.size, i + 8)
            if (end > prefetchedUntil) {
                pre.putAll(prefetch(context, ready.subList(prefetchedUntil, end), shouldContinue, ownOnly))
                prefetchedUntil = end
            }
            val early = try { pre.remove(rom.uri)?.get() } catch (_: Exception) { null }
            if (!shouldContinue()) break
            var asked = false
            var outcome = "NOT_FOUND"
            try {
                val (whole, bare) = early?.let { it.whole to it.bare } ?: fingerprints(context, rom)
                val lookupCrcs = listOfNotNull(whole, bare).filter { it.isNotBlank() }.distinct()
                // A cart whose name and header give no region is drawn as
                // the dump it is (a Japanese game in a Famicom cart).
                rom = if (early != null) rom.copy(region = early.region)
                    else try { withDumpRegion(context, rom, lookupCrcs) }
                    catch (error: Exception) { Log.w(TAG, "Dump region unknown", error); rom }
                // slot. for Android's own art set first (art.slot-android.app),
                // then ScreenScraper for the dumps it doesn't hold.
                val own = if (early != null) early.own
                    else try { ownLabel(context, rom, lookupCrcs) }
                    catch (error: Exception) { Log.w(TAG, "Own art set lookup failed", error); null }
                var media: Media? = own?.first
                var imageBytes: ByteArray? = own?.second
                if (own == null) {
                    if (ownOnly) { outcome = "DEFERRED"; continue }
                    // ScreenScraper knows a Neo Geo game by its chips' checksums,
                    // not by its set: the art set holds every set it lists.
                    if (rom.platform == Systems.NEOGEO) { outcome = "NOT_FOUND"; continue }
                    val auth = creds ?: continue
                    asks++
                    asked = true
                    var reply: Http? = null
                    // For PS1 discs (no on-device CRC32), query ScreenScraper by
                    // cleaned title/filename with an empty crc parameter.
                    val queries = lookupCrcs.ifEmpty { listOf("") }
                    for (crc in queries) {
                        if (!shouldContinue()) break
                        reply = lookup(rom, crc, auth, shouldContinue)
                        if (reply.code != 404) break
                        Thread.sleep(150L)
                    }
                    if (!shouldContinue()) { outcome = "INTERRUPTED"; break }
                    val answer = reply ?: continue
                    when (answer.code) {
                        200 -> {}
                        404 -> { outcome = "NOT_FOUND"; continue }
                        400, 401, 403, 423, 426 -> {
                            // Refused credentials or a closed API: stop for an hour.
                            closedUntil = android.os.SystemClock.elapsedRealtime() + 3_600_000L
                            Log.w(TAG, "ScreenScraper refused the request: HTTP ${answer.code}")
                            outcome = "INTERRUPTED"
                            break
                        }
                        else -> { outcome = "NETWORK_ERROR"; continue }
                    }
                    val json = JSONObject(String(answer.body, Charsets.UTF_8))
                    val picked = pick(medias(json), rom) ?: continue
                    Thread.sleep(100L)
                    val image = get(picked.url, MAX_IMAGE, shouldContinue)
                    if (image.code != 200) { outcome = "NETWORK_ERROR"; continue }
                    media = picked
                    imageBytes = image.body
                }
                val chosen = media ?: continue
                val png = labelPng(imageBytes ?: continue, chosen, rom) ?: continue
                if (!shouldContinue()) { outcome = "INTERRUPTED"; break }
                val stale = needsRecut(context, real, rom)
                val cacheKeys = lookupCrcs.ifEmpty {
                    listOf("psx-" + GameKeys.fnv(rom.filename.ifBlank { rom.title }))
                }
                val crcFiles = cacheKeys.map { File(File(context.filesDir, REAL_DIR), "$it.png") }
                val before = if (stale) crcFiles.firstOrNull { it.isFile }?.readBytes() else null
                for (file in crcFiles) writeAtomic(file, png)
                real.put(rom.uri, shell(rom))
                dirty = true
                val target = CartLabelPaths.file(context.filesDir, rom.uri)
                // A label cut for the cart's old shell is replaced, unless it
                // is no longer the automatic one (a Cart Studio choice).
                val replace = stale && before != null && target.isFile && target.readBytes().contentEquals(before)
                if (target.exists() && !replace) {
                    PortableArtwork.write(context, "home-cut", rom.uri, shell(rom))
                    outcome = "EXISTS"; saved++; continue
                }
                target.parentFile?.mkdirs()
                val atomic = AtomicFile(target)
                val out = atomic.startWrite()
                try {
                    out.write(png)
                    atomic.finishWrite(out)
                } catch (error: Exception) {
                    atomic.failWrite(out)
                    throw error
                }
                saved++
                savedTotal++
                outcome = "SAVED"
                PortableArtwork.write(context, "home-cut", rom.uri, shell(rom))
                onSaved(rom.uri)
            } catch (error: Exception) {
                outcome = "NETWORK_ERROR"
                Log.w(TAG, "Label deferred for ${rom.title.take(80)}", error)
            } finally {
                if (ownOnly && outcome != "SAVED" && outcome != "EXISTS") outcome = "DEFERRED"
                when (outcome) {
                    "SAVED", "EXISTS" -> retry.finished(rom.uri)
                    "NOT_FOUND" -> {
                        // Only a current catalogue may establish a negative.
                        // An offline or stale own index is not a verified miss.
                        if (shouldContinue() && SlotArtSet.hasFreshIndexes(context, listOf(rom.platform))) {
                            val at = System.currentTimeMillis()
                            retry.missed(rom.uri, at)
                            state.put(rom.uri, JSONObject().put("size", rom.size)
                                .put("modified", rom.modified).put("mould", shell(rom)).put("at", at))
                            PortableArtwork.write(context, "home-miss", rom.uri,
                                PortableArtwork.homeMiss(rom.size, rom.modified, shell(rom), at))
                            dirty = true
                        } else if (shouldContinue()) retry.transient(rom.uri, android.os.SystemClock.elapsedRealtime())
                    }
                    "NETWORK_ERROR" -> retry.transient(rom.uri, android.os.SystemClock.elapsedRealtime())
                }
                if (!retry.pending(rom.uri)) checked++
                AutoCartLabelDiagnostics.result(checked, savedTotal, outcome,
                    AutoCartLabelDiagnostics.HOME)
                Log.i(TAG, "HOME_ART_RESULT $outcome [${rom.platform}] ${rom.title.take(96)}")
            }
            if (asked) Thread.sleep(250L)
        }
        } finally { pre.values.forEach { it.cancel(true) } }
        if (dirty) try {
            saveState(context, state)
            writeAtomic(File(context.filesDir, REAL_DONE), real.toString().toByteArray(Charsets.UTF_8))
        } catch (error: Exception) {
            Log.w(TAG, "Could not remember label misses", error)
        }
        try { HomeFingerprintCache.flush(context) }
        catch (error: Exception) { Log.w(TAG, "Could not persist cartridge checksums", error) }
        val left = missing.any { retry.pending(it.uri) }
        return !ownOnly && left && shouldContinue() && android.os.SystemClock.elapsedRealtime() >= closedUntil
    }
}
