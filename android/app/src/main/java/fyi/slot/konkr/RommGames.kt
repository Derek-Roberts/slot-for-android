package fyi.slot.konkr

import android.content.Context
import android.util.AtomicFile
import android.util.JsonReader
import android.util.JsonToken
import fyi.slot.konkr.Romm.Console
import fyi.slot.konkr.Romm.Game
import fyi.slot.konkr.Romm.GamesPage
import java.io.File
import java.io.IOException
import java.util.Locale
import org.json.JSONArray
import org.json.JSONObject

/* The server's consoles and games, read page by page, and the library kept between launches. */

internal fun Romm.consoles(context: Context): List<Console> {
    val reply = authorized(context, "/api/platforms")
    if (reply.code != 200) throw IOException("RomM platforms HTTP ${reply.code}")
    val list = JSONArray(String(reply.body, Charsets.UTF_8))
    return (0 until list.length()).mapNotNull { i ->
        val p = list.optJSONObject(i) ?: return@mapNotNull null
        val slug = p.optString("slug")
        val fsSlug = p.optString("fs_slug")
        val known = platformOf(slug) ?: platformOf(fsSlug)
        val arcade = known == null && (isArcade(slug) || isArcade(fsSlug))
        val platform = known ?: Systems.NEOGEO.takeIf { arcade } ?: return@mapNotNull null
        if (p.optInt("rom_count", 1) == 0) return@mapNotNull null
        Console(p.optInt("id"), slug.ifBlank { fsSlug }, platform, arcade)
    }
}

/** Every game of one system, page by page; [counted] hears how many so
 *  far after each page. Each page is read as it arrives, keeping only
 *  what slot. uses: a page held whole (up to 15 MB of JSON, three
 *  systems at once) ran the RG Rotate out of memory (beta42, 2026-11-19). */
internal fun Romm.games(context: Context, system: Console, counted: (Int) -> Unit = {}): List<Game> {
    val games = ArrayList<Game>()
    val read = ArrayList<Game>()
    var offset = 0
    while (true) {
        // platform_ids for RomM 4.4 and later, platform_id before: an
        // unknown parameter is ignored either way.
        val page = authorizedJson(context, "/api/roms?platform_ids=${system.id}&platform_id=${system.id}" +
            "&limit=$PAGE&offset=$offset&order_by=name&order_dir=asc" +
            "&with_char_index=false&with_filter_values=false&with_rom_id_index=false" +
            "&with_provider_metadata=false") { reader -> readGamesPage(reader, system, read) }
        // An arcade platform: only its Neo Geo sets. A Neo Geo set is
        // named as on the shelf, by the dat's title.
        if (system.platform == Systems.NEOGEO) {
            for (game in read) {
                if (system.arcade && !isNeoGeoSet(game.file) { NeoGeoSets.isSet(context, it) }) continue
                val title = NeoGeoSets.title(context, game.file).ifEmpty { game.title }
                games += Game(game.id, game.platform, game.slug, game.file, title, game.size, game.crc,
                    game.regions, game.revision, game.multi, game.platformId)
            }
        } else games += read
        read.clear()
        offset += page.items
        counted(games.size)
        if (page.plainList || page.items < PAGE || (page.total in 0..offset)) break
    }
    return games
}

/** One page of /api/roms: {items, total} since RomM 3.x, a plain list
 *  before. Games go into [into]. */
internal fun Romm.readGamesPage(reader: JsonReader, system: Console, into: MutableList<Game>): GamesPage {
    var items = 0
    var total = -1
    fun list() {
        reader.beginArray()
        while (reader.hasNext()) {
            items++
            readGame(reader, system)?.let { into.add(it) }
        }
        reader.endArray()
    }
    if (reader.peek() == JsonToken.BEGIN_ARRAY) {
        list()
        return GamesPage(items, -1, true)
    }
    reader.beginObject()
    while (reader.hasNext()) {
        when (reader.nextName()) {
            "items" -> if (reader.peek() == JsonToken.BEGIN_ARRAY) list() else reader.skipValue()
            "total" -> total = if (reader.peek() == JsonToken.NUMBER) reader.nextInt() else { reader.skipValue(); -1 }
            else -> reader.skipValue()
        }
    }
    reader.endObject()
    return GamesPage(items, total, false)
}

/** True when a `/api/roms` item represents a multi-file game (RomM 4's
 *  `multi`, RomM 5's `has_multiple_files`, or more than one `files` entry). */
internal fun Romm.isMultiGame(multi: Boolean, hasMultipleFiles: Boolean, fileCount: Int): Boolean =
    multi || hasMultipleFiles || fileCount > 1

/** One game of a page, with only the fields slot. keeps; null when it
 *  is missing from the server's disk or has no plain file name. */
internal fun Romm.readGame(reader: JsonReader, system: Console): Game? {
    if (reader.peek() != JsonToken.BEGIN_OBJECT) { reader.skipValue(); return null }
    var id = 0L
    var missing = false
    var multi = false
    var hasMultipleFiles = false
    var file = ""
    var stem = ""
    var size = -1L
    var crc = ""
    val fileCrcs = ArrayList<String>()
    var fileCount = 0
    val regions = ArrayList<String>()
    var revision = ""
    fun string(): String = when (reader.peek()) {
        JsonToken.STRING, JsonToken.NUMBER -> reader.nextString()
        JsonToken.BOOLEAN -> reader.nextBoolean().toString()
        JsonToken.NULL -> { reader.nextNull(); "null" }
        else -> { reader.skipValue(); "" }
    }
    reader.beginObject()
    while (reader.hasNext()) {
        when (reader.nextName()) {
            "id" -> id = string().toLongOrNull() ?: 0L
            "missing_from_fs" -> missing = if (reader.peek() == JsonToken.BOOLEAN) reader.nextBoolean() else { reader.skipValue(); false }
            "multi" -> multi = if (reader.peek() == JsonToken.BOOLEAN) reader.nextBoolean() else { reader.skipValue(); false }
            "has_multiple_files" -> hasMultipleFiles = if (reader.peek() == JsonToken.BOOLEAN) reader.nextBoolean() else { reader.skipValue(); false }
            "fs_name" -> file = string()
            "fs_name_no_ext" -> stem = string()
            "fs_size_bytes" -> size = string().toLongOrNull() ?: -1L
            "crc_hash" -> crc = string()
            "revision" -> revision = string()
            "regions" -> if (reader.peek() == JsonToken.BEGIN_ARRAY) {
                reader.beginArray()
                while (reader.hasNext()) string().takeIf { it.isNotBlank() && it != "null" }?.let { regions.add(it) }
                reader.endArray()
            } else reader.skipValue()
            "files" -> if (reader.peek() == JsonToken.BEGIN_ARRAY) {
                reader.beginArray()
                while (reader.hasNext()) {
                    fileCount++
                    if (reader.peek() != JsonToken.BEGIN_OBJECT) { reader.skipValue(); continue }
                    reader.beginObject()
                    while (reader.hasNext()) {
                        if (reader.nextName() == "crc_hash") fileCrcs.add(string()) else reader.skipValue()
                    }
                    reader.endObject()
                }
                reader.endArray()
            } else reader.skipValue()
            else -> reader.skipValue()
        }
    }
    reader.endObject()
    if (missing) return null
    if (file.isBlank() || file == "null" || file.contains('/')) return null
    val title = stem.takeIf { it.isNotBlank() && it != "null" } ?: file.substringBeforeLast('.')
    val crcHash = crc.takeIf { it.length == 8 }
        ?: fileCrcs.singleOrNull()?.takeIf { fileCount == 1 && it.length == 8 }
    return Game(id, system.platform, system.slug, file, title.trim(), size,
        crcHash?.uppercase(Locale.ROOT).orEmpty(), regions.joinToString(", "),
        revision.takeIf { it != "null" }.orEmpty().trim(),
        isMultiGame(multi, hasMultipleFiles, fileCount),
        system.id)
}

internal fun Romm.libraryFile(context: Context) = File(context.cacheDir, "romm-library.json")

internal fun Romm.encodeLibrary(server: String, user: String, games: List<Game>,
                                favorites: Set<Long>?): JSONObject {
    val list = JSONArray()
    for (g in games) list.put(JSONArray().put(g.id).put(g.platform).put(g.slug).put(g.file)
        .put(g.title).put(g.size).put(g.crc).put(g.regions).put(g.revision).put(g.multi)
        .put(g.platformId))
    val json = JSONObject().put("server", server).put("user", user).put("games", list)
    if (favorites != null) json.put("favorites", JSONArray(favorites.toList()))
    return json
}

internal fun Romm.decodeLibrary(json: JSONObject): Pair<List<Game>, Set<Long>?> {
    val list = json.getJSONArray("games")
    val games = (0 until list.length()).map { i ->
        val g = list.getJSONArray(i)
        Game(g.getLong(0), g.getString(1), g.getString(2), g.getString(3), g.getString(4),
            g.getLong(5), g.getString(6), g.optString(7), g.optString(8), g.optBoolean(9, false),
            g.optInt(10, 0))
    }
    val favorites = json.optJSONArray("favorites")?.let { a ->
        (0 until a.length()).mapTo(HashSet()) { a.getLong(it) }
    }
    return games to favorites
}

/** Kept for this account only (its server and user). */
internal fun Romm.storeLibrary(context: Context, games: List<Game>, favorites: Set<Long>?) {
    val account = account(context) ?: return
    val json = encodeLibrary(account.server, account.user, games, favorites)
    val atomic = AtomicFile(libraryFile(context))
    val out = atomic.startWrite()
    try {
        out.write(json.toString().toByteArray(Charsets.UTF_8))
        atomic.finishWrite(out)
    } catch (error: Exception) {
        atomic.failWrite(out)
        SlotLog.w(TAG, "RomM library not kept", error)
    }
}

/** The library kept for this account, or null. */
internal fun Romm.cachedLibrary(context: Context): Pair<List<Game>, Set<Long>?>? = try {
    val account = account(context)
    val f = libraryFile(context)
    if (account == null || !f.isFile || f.length() > MAX_JSON) null else {
        val json = JSONObject(f.readText(Charsets.UTF_8))
        if (json.optString("server") != account.server || json.optString("user") != account.user) null
        else decodeLibrary(json)
    }
} catch (error: Exception) {
    SlotLog.w(TAG, "RomM library kept unreadable", error)
    null
}

/**
 * The games in the account's RomM favourites (its "Favourites"
 * collection), or null when the server won't say (an older RomM, or a
 * pairing token without collections.read).
 */
internal fun Romm.favorites(context: Context): Set<Long>? {
    val reply = try { authorized(context, "/api/collections") } catch (error: IOException) { return null }
    if (reply.code != 200) return null
    val list = try { JSONArray(String(reply.body, Charsets.UTF_8)) } catch (_: Exception) { return null }
    val ids = HashSet<Long>()
    for (i in 0 until list.length()) {
        val collection = list.optJSONObject(i) ?: continue
        if (!collection.optBoolean("is_favorite", false)) continue
        val roms = collection.optJSONArray("rom_ids") ?: continue
        for (k in 0 until roms.length()) ids.add(roms.optLong(k))
    }
    return ids
}

// ---------------------------------------------------------------------
// Labels
