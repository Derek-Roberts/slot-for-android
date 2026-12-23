package fyi.slot.konkr

import android.content.Context
import android.util.Log
import fyi.slot.konkr.HomeCartLabels.Media
import fyi.slot.konkr.HomeCartLabels.Rom
import java.text.Normalizer
import java.util.Locale
import org.json.JSONObject

/* Which shell a home console cart takes, and which regions' labels suit it: from the file's name, the dump's region and the art set's windows. */

/** The regions a No-Intro / GoodTools name lists: (Japan, USA, Europe). */
internal fun HomeCartLabels.nameRegions(filename: String): Triple<Boolean, Boolean, Boolean>? {
    var j = false; var u = false; var e = false
    Regex("""[(\[]([^)\]]*)[)\]]""").findAll(filename).forEach { m ->
        m.groupValues[1].split(',').map { it.trim().lowercase(Locale.ROOT) }.forEach {
            when (it) {
                "japan", "j", "jp", "jpn", "asia" -> j = true
                "usa", "u", "us", "canada", "world", "w" -> u = true
                "europe", "e", "eu", "pal", "france", "germany", "spain", "italy", "uk",
                "australia", "sweden", "netherlands", "f", "g", "scandinavia", "brazil" -> e = true
            }
        }
    }
    return if (j || u || e) Triple(j, u, e) else null
}

internal fun HomeCartLabels.readShells(tsv: String) {
    homeCarts = tsv.lineSequence().mapNotNull { line ->
        val cols = line.split('\t')
        val shell = LABEL_MOULDS[cols.getOrNull(1)]
        if (cols.size >= 4 && cols[0] in setOf("md", "sms", "gg") && shell != null)
            "${cols[0]}/${cols[2]}/${cols[3]}" to shell else null
    }.toMap()
}

internal fun HomeCartLabels.loadShells(context: Context) {
    if (homeCarts.isNotEmpty()) return
    try {
        readShells(context.assets.open("home_shells.tsv").bufferedReader().use { it.readText() })
    } catch (error: Exception) {
        Log.w(TAG, "home_shells.tsv unreadable", error)
    }
}

/** A game's title as slot-ui's tables key it (home_art::title_key), from
 *  its file name with or without the extension. */
internal fun HomeCartLabels.titleKey(name: String): String {
    val bare = StringBuilder()
    var depth = 0
    for (ch in name.replace(Regex("""\.[A-Za-z0-9]{1,4}$"""), "")) when (ch) {
        '(', '[' -> depth++
        ')', ']' -> depth = (depth - 1).coerceAtLeast(0)
        else -> if (depth == 0) bare.append(ch)
    }
    return Normalizer.normalize(bare, Normalizer.Form.NFKD)
        .filter { it in 'a'..'z' || it in 'A'..'Z' || it in '0'..'9' }
        .lowercase(Locale.ROOT)
}

/** The shell slot. draws for this cart (slot-ui's home_shell, without the
 *  Famicom table): its label must come from the same region. */
internal fun HomeCartLabels.shell(rom: Rom): String {
    val regions = nameRegions(rom.filename.ifBlank { rom.title })
    val japanOnly = regions?.let { it.first && !it.second && !it.third } ?: (rom.region == "J")
    val usa = regions?.second ?: (rom.region == "U")
    val maker = rom.maker.uppercase(Locale.ROOT)
    val key = titleKey(rom.filename.ifBlank { rom.title })
    val platform = rom.platform.lowercase(Locale.ROOT)
    val own = homeCarts["$platform/$key/${if (usa) "us" else "eu"}"]
        ?: homeCarts["$platform/$key/any"]
    return when (rom.platform) {
        Systems.NES -> if (japanOnly) "fc" else "nes"
        Systems.SNES -> if (usa) "snes_us" else "snes"
        Systems.MD -> when {
            japanOnly -> "md_jp"
            usa && ("T-50" in maker || "ELECTRONIC ARTS" in maker) -> "md_ea"
            else -> own ?: "md"
        }
        Systems.SMS -> when {
            own == "sms_card" -> "sms_card"
            japanOnly || own == "sms_jp" -> "sms_jp"
            else -> "sms"
        }
        Systems.GG -> own ?: "gg"
        Systems.NGP -> "ngp"
        // WS and WSC share the same outline and label window.
        Systems.WS -> "ws"
        Systems.LYNX -> "lynx"
        Systems.POKEMINI -> "pokemini"
        // HuCards, Neo Geo AES carts, and PlayStation 1 discs.
        Systems.PCE -> "pce"
        Systems.NEOGEO -> "neogeo"
        Systems.PSX -> "psx"
        else -> ""
    }
}

/**
 * A cart whose file name and header give no region takes the region of
 * the dump it is (by its CRC, else by its name), remembered for the
 * library (DumpRegions), so its shell and label agree: "Argus.nes" is
 * Argus (Japan), a Famicom cart with its Japanese label (Siham 2026-12-07).
 */
internal fun HomeCartLabels.withDumpRegion(context: Context, rom: Rom, crcs: List<String>): Rom {
    if (rom.platform !in REGION_SHELLS || rom.region.isNotEmpty() ||
        nameRegions(rom.filename.ifBlank { rom.title }) != null) return rom
    val dump = crcs.firstNotNullOfOrNull { ArtNames.nameOf(context, rom.platform, it) }
        ?: ArtNames.crcFor(context, rom.platform, rom.filename.ifBlank { rom.title })
            ?.let { ArtNames.nameOf(context, rom.platform, it) }
        ?: return rom
    val region = dumpRegion(dump) ?: return rom
    DumpRegions.remember(context, rom.uri, rom.size, rom.modified, region)
    return rom.copy(region = region)
}

/** The region letter a dump's No-Intro name gives its cart (the
 *  library's home_region): USA first, as the shells read it. */
internal fun HomeCartLabels.dumpRegion(name: String): String? {
    val (j, u, e) = nameRegions(name) ?: return null
    return when { u -> "U"; e -> "E"; j -> "J"; else -> null }
}

/** ScreenScraper media regions whose labels fit the shell, best first. */
internal fun HomeCartLabels.labelRegions(rom: Rom): List<String> {
    val europe = listOf("eu", "fr", "de", "uk", "sp", "it", "nl", "se", "au")
    val regions = nameRegions(rom.filename.ifBlank { rom.title })
    if (rom.platform == Systems.SMS) {
        when (shell(rom)) {
            "sms_jp" -> return listOf("jp", "kr", "asi")
            "sms" -> return if (regions?.second == true && regions.third != true)
                listOf("us", "wor") + europe + listOf("ss")
            else europe + listOf("us", "wor", "ss")
        }
    }
    if (rom.platform in NEW_LABEL_PLATFORMS) {
        val japanOnly = regions?.let { it.first && !it.second && !it.third } ?: (rom.region == "J")
        val west = if (regions?.second == true && regions.third != true)
            listOf("us", "wor") + europe else europe + listOf("us", "wor")
        return if (japanOnly) listOf("jp") + west + listOf("asi", "kr", "ss")
        else west + listOf("ss", "jp", "asi", "kr")
    }
    return when (shell(rom)) {
        "fc", "md_jp" -> listOf("jp")
        "snes_us", "md_ea" -> listOf("us")
        // Sonic & Knuckles' "World" scan is the box's logo, not its label.
        "md_sk" -> (if (regions?.second == true && regions.third != true)
            listOf("us") + europe else europe + listOf("us")) + listOf("jp", "kr", "asi")
        // Super Famicom labels have the PAL shape.
        "snes" -> if (regions?.first == true && regions.third != true)
            listOf("jp") + europe + listOf("wor") else europe + listOf("jp", "wor")
        else -> if (regions?.second == true && regions.third != true)
            listOf("us", "wor") + europe + listOf("ss") else europe + listOf("us", "wor", "ss")
    }
}

/** The label to fetch: the region's scan, else its front render when
 *  slot. knows where that shell's label sits. Virtua Racing's scans are
 *  cut taller than its label (the US one lost its top and bottom in the
 *  well), so its label is the one its front render shows, which fills
 *  the well exactly; Sonic & Knuckles' renders are mostly Sega's own
 *  cart, so only its scans fit (Siham 2026-11-10). */
internal fun HomeCartLabels.pick(medias: List<Media>, rom: Rom): Media? {
    val regions = labelRegions(rom)
    fun best(type: String) = regions.firstNotNullOfOrNull { region ->
        medias.firstOrNull { it.type == type && it.region == region }
    }
    return when (val shell = shell(rom)) {
        // Codemasters' GG scans can be the standard horizontal label
        // (Micro Machines in our set), not this mould's tall sticker.
        "md_vr", "gg_codemasters" -> best("support-2D")
        "md_sk" -> best("support-texture")
        else -> best("support-texture") ?: best("support-2D")?.takeIf { shell in WINDOWS }
            // Last, another region's scan rather than no label at all
            // (Siham 2026-12-07: never leave a cart bare when we have one).
            ?: ANY_REGION.firstNotNullOfOrNull { region ->
                medias.firstOrNull { it.type == "support-texture" && it.region == region }
            } ?: medias.firstOrNull { it.type == "support-texture" }
    }
}

internal fun HomeCartLabels.medias(json: JSONObject): List<Media> {
    val list = json.optJSONObject("response")?.optJSONObject("jeu")
        ?.optJSONArray("medias") ?: return emptyList()
    return (0 until list.length()).mapNotNull { i ->
        val m = list.optJSONObject(i) ?: return@mapNotNull null
        val url = m.optString("url")
        if (!url.startsWith("https://")) return@mapNotNull null
        Media(m.optString("type"), m.optString("region"), url)
    }
}

// ------------------------------------------------------------ games ---
