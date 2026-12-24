package fyi.slot.konkr

import org.json.JSONArray
import org.json.JSONObject
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Assert.assertNull
import org.junit.Test

class RommTest {
    @Test
    fun serverAddressesGetTheirScheme() {
        assertEquals("http://192.168.1.20:8080", Romm.normalizeServer(" 192.168.1.20:8080/ "))
        assertEquals("http://nas:8080", Romm.normalizeServer("nas:8080"))
        assertEquals("http://romm.local", Romm.normalizeServer("romm.local"))
        assertEquals("https://romm.example.com", Romm.normalizeServer("romm.example.com"))
        assertEquals("https://romm.example.com/sub", Romm.normalizeServer("romm.example.com/sub/api/"))
        assertEquals("http://romm.example.com", Romm.normalizeServer("http://romm.example.com"))
        assertNull(Romm.normalizeServer(""))
        assertNull(Romm.normalizeServer("ftp://romm.example.com"))
        assertNull(Romm.normalizeServer("my server"))
    }

    @Test
    fun rommSlugsAreSlotsSystems() {
        assertEquals(Systems.GBA, Romm.platformOf("gba"))
        assertEquals(Systems.NES, Romm.platformOf("famicom"))
        assertEquals(Systems.SNES, Romm.platformOf("sfam"))
        assertEquals(Systems.MD, Romm.platformOf("genesis"))
        assertEquals(Systems.PSX, Romm.platformOf("psx"))
        assertEquals(Systems.PSX, Romm.platformOf("ps1"))
        assertEquals(Systems.PSX, Romm.platformOf("playstation"))
        assertEquals(Systems.PSX, Romm.platformOf("sony-playstation"))
        assertNull(Romm.platformOf("ps2"))
    }

    @Test
    fun eachSystemGoesToItsEsDeFolder() {
        assertEquals("gba", Romm.folderNames("gba", Systems.GBA).first())
        assertEquals("megadrive", Romm.folderNames("genesis", Systems.MD).first())
        assertEquals(listOf("famicom", "nes"), Romm.folderNames("famicom", Systems.NES))
        assertEquals("snes", Romm.folderNames("snes", Systems.SNES).first())
    }

    @Test
    fun headersAreReadAsTheShelfReadsThem() {
        val gb = ByteArray(0x150)
        "POKEMON YEL".toByteArray().copyInto(gb, 0x134)
        "BYTE".toByteArray().copyInto(gb, 0x13f)
        gb[0x143] = 0x80.toByte()
        gb[0x14a] = 1
        val header = Romm.parseHeader(Systems.GBC, gb)!!
        assertEquals("POKEMON YEL", header.gbTitle)
        assertEquals("BYTE", header.gbCode)
        assertEquals(0x80, header.gbCgbFlag)
        assertFalse(header.gbJapan)
        val gba = ByteArray(0x150)
        "AXVE".toByteArray().copyInto(gba, 0xac)
        assertEquals("AXVE", Romm.parseHeader(Systems.GBA, gba)!!.code)
        assertNull(Romm.parseHeader(Systems.GB, ByteArray(16)))
    }

    @Test
    fun onlyGameBoyFilesBareOrZippedHaveAHeaderRead() {
        fun game(file: String, platform: String) = Romm.Game(1, platform, "gb", file, file, 1, "")
        assertTrue(Romm.wantsHeader(game("Tetris (World).gb", Systems.GB)))
        assertTrue(Romm.wantsHeader(game("Tetris (World).zip", Systems.GB)))
        assertFalse(Romm.wantsHeader(game("Tetris (World).7z", Systems.GB)))
        assertFalse(Romm.wantsHeader(game("Sonic (USA).md", Systems.MD)))
    }

    @Test
    fun theArtSetNamesMatchAsTheCarouselDoes() {
        val catalog = OfficialArtMatcher.Catalog.fromNames(Systems.GBA, mapOf(
            "11111111" to "Apotris (World) (v3.4.5)",
            "22222222" to "Apotris (World) (v4.1.0)",
            "33333333" to "Advance Wars (USA)",
            "44444444" to "Advance Wars (Europe)",
        ))
        assertEquals("22222222", OfficialArtMatcher.fromCatalog(Systems.GBA,
            "Apotris (Ultimate Remix Soundpack) (Tudd) (v1.1) (Aftermarket)", ByteArray(0), catalog) { it })
        assertEquals("33333333", OfficialArtMatcher.fromCatalog(Systems.GBA,
            "Advance Wars (USA) (Rev 1)", ByteArray(0), catalog) { it })
    }

    private fun zipOf(name: String, rom: ByteArray, stored: Boolean): ByteArray {
        val out = java.io.ByteArrayOutputStream()
        java.util.zip.ZipOutputStream(out).use { zip ->
            val entry = java.util.zip.ZipEntry(name)
            if (stored) {
                entry.method = java.util.zip.ZipEntry.STORED
                entry.size = rom.size.toLong()
                entry.compressedSize = rom.size.toLong()
                entry.crc = java.util.zip.CRC32().apply { update(rom) }.value
            }
            zip.putNextEntry(entry)
            zip.write(rom)
            zip.closeEntry()
        }
        return out.toByteArray()
    }

    @Test
    fun aZippedGamesHeaderIsReadFromTheZipsFirstBytes() {
        val rom = ByteArray(256 * 1024) { (it * 31 % 251).toByte() }
        "POKEMON YEL".toByteArray().copyInto(rom, 0x134)
        rom[0x143] = 0x80.toByte()
        for (stored in listOf(false, true)) {
            val zip = zipOf("Pokemon Yellow (USA).gbc", rom, stored)
            val head = Romm.zipHead(zip.copyOf(minOf(zip.size, 16 * 1024)))!!
            assertEquals(0x150, head.size)
            assertEquals("POKEMON YEL", Romm.parseHeader(Systems.GBC, head)!!.gbTitle)
        }
        assertNull(Romm.zipHead(zipOf("readme.txt", rom, false).copyOf(16 * 1024)))
        assertNull(Romm.zipHead(ByteArray(64)))
    }

    @Test
    fun pairingCodesGetTheirDash() {
        assertEquals("ABC", Romm.formatPairingCode("abc", grew = true))
        assertEquals("ABCD-", Romm.formatPairingCode("abcd", grew = true))
        assertEquals("ABCD", Romm.formatPairingCode("ABCD", grew = false))
        assertEquals("ABCD-E", Romm.formatPairingCode("ABCD-e", grew = true))
        assertEquals("ABCD-EFGH", Romm.formatPairingCode("abcdefghij", grew = true))
        assertNull(Romm.formatPairingCode("rmm_abc", grew = true))
        assertNull(Romm.formatPairingCode("rm", grew = true))
    }

    @Test
    fun hacksAndOtherRegionsWearTheirGamesLabel() {
        val names = mapOf(
            "00000001" to "Castlevania - Aria of Sorrow (USA)",
            "00000002" to "Castlevania - Aria of Sorrow (Europe) (En,Fr,De)",
            "00000003" to "Castlevania (USA)",
            "00000004" to "Super Mario World (USA)",
            "00000005" to "Super Mario World (Europe) (Rev 1)",
            "00000006" to "Crash Bandicoot XS (Europe) (En,Fr,De,Es,It,Nl)",
        )
        val catalog = OfficialArtMatcher.Catalog.fromNames(Systems.GBA, names)
        val byName = names.entries.associate { it.value.lowercase() to it.key }
        val keys = catalog.entries.map { it.titleKey }.filter { it.split(' ').size >= 2 }
            .distinct().sortedByDescending { it.length }
        fun crc(title: String) = ArtNames.match(Systems.GBA, title, byName, catalog, keys)
        assertEquals("00000002", crc("Castlevania - Aria of Sorrow (Europe) (En,Fr,De)"))
        assertEquals("00000001", crc("Castlevania - Aria of Sorrow (USA) (Recolor) (JonataGuitar) (v1.2)"))
        assertEquals("00000001", crc("Castlevania - Aria of Sorrow (Subset - Bonus)"))
        assertEquals("00000001", crc("Castlevania - Aria of Sorrow Reprise (Hack)"))
        assertNull(crc("Castlevania - Maria of Sorrow (Simple HUD) (Hack)"))
        assertEquals("00000004", crc("SMW - Grand Poo World 3 (Barbarian) (Hack)"))
        assertEquals("00000006", crc("Crash Bandicoot XS (USA)"))
        assertNull(crc("Celeste Classic (World) (v1.2) (Aftermarket)"))
    }

    @Test
    fun aServerThatNeverAnswersCostsTheLaunchOnlyItsBudget() {
        // RomM at home, the handheld elsewhere: the connection is taken,
        // nothing ever comes back (beta37).
        java.net.ServerSocket(0, 50, java.net.InetAddress.getLoopbackAddress()).use { silent ->
            val url = "http://127.0.0.1:${silent.localPort}/api/platforms"
            val started = System.nanoTime()
            val failed = try {
                Romm.within(300) { Romm.open(url, "GET", null).responseCode }
                false
            } catch (_: java.net.SocketTimeoutException) {
                true
            }
            val took = (System.nanoTime() - started) / 1_000_000
            assertTrue(failed)
            assertTrue("took ${took}ms", took < 2_000)
        }
    }

    @Test
    fun withoutABudgetTheUsualTimeoutsStay() {
        java.net.ServerSocket(0, 50, java.net.InetAddress.getLoopbackAddress()).use { silent ->
            val connection = Romm.open("http://127.0.0.1:${silent.localPort}/", "GET", null)
            assertEquals(10_000, connection.connectTimeout)
            assertEquals(30_000, connection.readTimeout)
            val bounded = Romm.within(500) { Romm.open("http://127.0.0.1:${silent.localPort}/", "GET", null) }
            assertTrue(bounded.connectTimeout in 1..500)
            assertTrue(bounded.readTimeout in 1..500)
        }
    }

    @Test
    fun aGameAndroidRenamedIsStillTheServersGame() {
        assertEquals("Zelda_ The Minish Cap (USA).gba", Romm.storedName("Zelda: The Minish Cap (USA).gba"))
        assertEquals("Who_ What_ (A_B).gb", Romm.storedName("Who? What* (A|B).gb"))
        assertEquals("Pokemon Emerald (USA).gba", Romm.storedName("Pokemon Emerald (USA).gba"))
        assertTrue(Romm.sameName("Zelda: The Minish Cap (USA)", "zelda_ the minish cap (usa)"))
        assertTrue(Romm.sameName("Pokemon Emerald (USA)", "Pokemon Emerald (USA)"))
        assertFalse(Romm.sameName("Pokemon Ruby (USA)", "Pokemon Emerald (USA)"))
    }

    private fun gba(core: String, shared: Boolean): RetroArchStorage.Target {
        val f = java.io.File("x")
        return RetroArchStorage.Target("content://roms/gba/Emerald.gba", "Emerald", core, f, f, f, f, f, f,
            null, null, true, "id", shared)
    }

    @Test
    fun withShareCoreSavesTheNewestOfBothCoresWins() {
        val saves = listOf(
            Romm.ServerSave(1, "Emerald.srm", "2026-11-18T10:00:00", "mgba", ""),
            Romm.ServerSave(2, "Emerald.srm", "2026-11-18T12:00:00", "gpsp", ""),
            Romm.ServerSave(3, "Emerald.rtc", "2026-11-18T13:00:00", "gpsp", ""),
        )
        // Shared: gpSP's newer save, never the clock.
        assertEquals(2L, RommSaves.newest(saves, gba("mGBA", true))?.id)
        // Not shared: mGBA's own, as before.
        assertEquals(1L, RommSaves.newest(saves, gba("mGBA", false))?.id)
        assertEquals(setOf("mgba", "gpsp"), RommSaves.emulators(gba("gpSP", true)))
        assertEquals(setOf("gpsp"), RommSaves.emulators(gba("gpSP", false)))
    }

    @Test
    fun anArcadePlatformGivesOnlyItsNeoGeoSets() {
        assertTrue(Romm.isArcade("arcade"))
        assertTrue(Romm.isArcade("FBNeo"))
        assertFalse(Romm.isArcade("neogeoaes"))
        assertNull(Romm.platformOf("arcade"))
        val known = setOf("mslug.zip", "Metal Slug (mslug).neo")
        assertTrue(Romm.isNeoGeoSet("mslug.zip") { it in known })
        assertTrue(Romm.isNeoGeoSet("Metal Slug (mslug).neo") { it in known })
        assertFalse(Romm.isNeoGeoSet("sf2.zip") { it in known })
        assertFalse(Romm.isNeoGeoSet("neogeo.zip") { true })
        assertFalse(Romm.isNeoGeoSet("mslug.7z") { true })
    }

    private fun neoGeo(core: String): RetroArchStorage.Target {
        val f = java.io.File("x")
        return RetroArchStorage.Target("content://roms/neogeo/mslug.zip", "mslug", core, f, f, f, f, f, f,
            null, null, false, "id")
    }

    @Test
    fun theFilesBesideANeoGeoSaveAreFoundByName() {
        val saves = listOf(
            Romm.ServerSave(1, "mslug.fs", "2026-11-28T10:00:00", "fbneo", ""),
            Romm.ServerSave(2, "mslug.memcard", "2026-11-28T11:00:00", "fbneo", ""),
            Romm.ServerSave(3, "mslug.memcard", "2026-11-28T12:00:00", "other", ""),
            Romm.ServerSave(4, "mslug.nv", "2026-11-28T09:00:00", "geolith", ""),
        )
        val fbneo = neoGeo("FinalBurn Neo")
        assertEquals(listOf("mslug.memcard"), fbneo.companions.map { it.first })
        // slot.'s core's own first, then another client's.
        assertEquals(2L, RommSaves.newestNamed(saves, fbneo, "mslug.memcard")?.id)
        assertEquals(1L, RommSaves.newest(saves, fbneo)?.id)
        val geolith = neoGeo("Geolith")
        assertEquals(listOf("mslug.nv", "mslug.srm"), geolith.companions.map { it.first })
        assertEquals(4L, RommSaves.newestNamed(saves, geolith, "mslug.nv")?.id)
        assertNull(RommSaves.newestNamed(saves, geolith, "mslug.srm"))
    }

    @Test
    fun playStationStatesSavesAndMultiDiscArchivesAreSupported() {
        assertEquals(32 * 1024 * 1024, Romm.MAX_STATE)
        assertTrue(Romm.MAX_STATE > Romm.MAX_SAVE)
        assertEquals(listOf("psx", "ps1", "playstation"), Romm.folderNames("sony-playstation", Systems.PSX))
        assertEquals("psx", Romm.folderNames("psx", Systems.PSX).first())

        val f = java.io.File("x")
        val psx = RetroArchStorage.Target("content://roms/psx/Crash.chd", "Crash", "SwanStation",
            f, f, f, f, f, f, null, null, false, "id")
        assertEquals("Crash.srm", psx.saveName)
        assertTrue(psx.companions.isEmpty())
        val saves = listOf(
            Romm.ServerSave(10, "Crash.srm", "2026-12-20T10:00:00", "swanstation", ""),
            Romm.ServerSave(11, "Crash.srm", "2026-12-20T12:00:00", "other", ""),
        )
        assertEquals(10L, RommSaves.newest(saves, psx)?.id)

        // Zip-slip protection and archive helpers for multi-file PSX RomM downloads.
        assertEquals("Disc 1.chd", Romm.safeZipRelativePath("./Disc 1.chd"))
        assertEquals("sub/Track 01.bin", Romm.safeZipRelativePath("sub\\Track 01.bin"))
        assertNull(Romm.safeZipRelativePath("../escape.chd"))
        assertNull(Romm.safeZipRelativePath("sub/../../escape.chd"))
        assertNull(Romm.safeZipRelativePath("/abs/path.chd"))
        assertNull(Romm.safeZipRelativePath("C:\\disc.bin"))
        assertNull(Romm.safeZipRelativePath("bad\u0000name.bin"))
        assertTrue(Romm.isArchiveJunk("__MACOSX/._Disc 1.chd"))
        assertTrue(Romm.isArchiveJunk(".DS_Store"))
        assertFalse(Romm.isArchiveJunk("Disc 1.chd"))

        assertEquals(
            listOf("Disc 1.chd", "Disc 2.chd"),
            Romm.stripCommonRoot(listOf("FF7/Disc 1.chd", "FF7/Disc 2.chd"))
        )
        assertEquals(
            "Disc 1.chd\nDisc 2.chd\n",
            Romm.autoM3uContent(listOf("Disc 2.chd", "Disc 1.chd"))
        )
        assertEquals(
            "Game (Disc 1).cue\nGame (Disc 2).cue\n",
            Romm.autoM3uContent(listOf("Game (Disc 2).cue", "Game (Disc 2).bin", "Game (Disc 1).cue", "Game (Disc 1).bin"))
        )
        assertNull(Romm.autoM3uContent(listOf("Game.m3u", "Disc 1.chd", "Disc 2.chd")))
        assertNull(Romm.autoM3uContent(listOf("Game.cue", "Game.bin")))

        assertEquals("Game.m3u", Romm.selectPrimaryPsxFile(listOf("Disc 1.chd", "Game.m3u", "Disc 2.chd")))
        assertEquals("Game.cue", Romm.selectPrimaryPsxFile(listOf("Game.bin", "Game.cue")))
        assertEquals("Game.chd", Romm.selectPrimaryPsxFile(listOf("Game.chd", "readme.txt")))
        assertNull(Romm.selectPrimaryPsxFile(listOf("readme.txt", "cover.png")))
    }

    @Test
    fun rommResourcePathsAreValidatedAndSpacesEncoded() {
        assertEquals(
            "roms/405/2447/physical/physical.png",
            Romm.safeResourcePath("roms/405/2447/physical/physical.png")
        )
        assertEquals(
            "roms/405/2447/physical/physical.png",
            Romm.safeResourcePath("/roms/405/2447/physical/physical.png")
        )
        assertEquals(
            "roms/405/2447/physical/physical.png?ts=2026-12-23%2012:34:56",
            Romm.safeResourcePath("roms/405/2447/physical/physical.png?ts=2026-12-23 12:34:56")
        )
        assertEquals(
            "roms/405/2447/physical/my%20disc.png",
            Romm.safeResourcePath("/roms/405/2447/physical/my disc.png")
        )
        assertEquals(
            "roms/405/2447/physical/Mr..png",
            Romm.safeResourcePath("roms/405/2447/physical/Mr..png")
        )
        assertNull(Romm.safeResourcePath(""))
        assertNull(Romm.safeResourcePath("   "))
        assertNull(Romm.safeResourcePath("/"))
        assertNull(Romm.safeResourcePath("///evil.example/x.png"))
        assertNull(Romm.safeResourcePath("//evil.example/x.png"))
        assertNull(Romm.safeResourcePath("http://evil.example/x.png"))
        assertNull(Romm.safeResourcePath("https://evil.example/x.png"))
        assertNull(Romm.safeResourcePath("javascript:alert(1)"))
        assertNull(Romm.safeResourcePath("roms/../etc/passwd"))
        assertNull(Romm.safeResourcePath("../roms/405/2447/physical/physical.png"))
        assertNull(Romm.safeResourcePath("roms/./2447/physical.png"))
        assertNull(Romm.safeResourcePath("roms/405//2447/physical.png"))
        assertNull(Romm.safeResourcePath("roms\\405\\2447\\physical.png"))
        assertNull(Romm.safeResourcePath("roms/405/2447/physical.png\u0000"))
        assertNull(Romm.safeResourcePath("roms/405/2447/physical.png\n"))
        assertNull(Romm.safeResourcePath("roms/405/2447/physical.png\r\nX-Test: 1"))
        assertNull(Romm.safeResourcePath("roms/405/2447/\tphysical.png"))
        assertNull(Romm.safeResourcePath("roms/405/2447/physical.png\u007f"))
    }

    @Test
    fun physicalPathIsExtractedFromRomDetailJson() {
        assertEquals(
            "roms/405/2447/physical/physical.png",
            Romm.physicalPath(JSONObject("""{"gamelist_metadata":{"physical_path":"roms/405/2447/physical/physical.png"}}"""))
        )
        assertEquals(
            "roms/405/2447/physical/disc.webp?ts=2026-12-23%2008:00:00",
            Romm.physicalPath(JSONObject("""{"gamelist_metadata":{"physical_path":"/roms/405/2447/physical/disc.webp?ts=2026-12-23 08:00:00"}}"""))
        )
        assertNull(Romm.physicalPath(JSONObject("""{"gamelist_metadata":{"physical_path":null}}""")))
        assertNull(Romm.physicalPath(JSONObject("""{"gamelist_metadata":{}}""")))
        assertNull(Romm.physicalPath(JSONObject("""{"gamelist_metadata":null}""")))
        assertNull(Romm.physicalPath(JSONObject("""{}""")))
        assertNull(Romm.physicalPath(JSONObject("""{"gamelist_metadata":{"physical_path":"https://evil.example/disc.png"}}""")))
        assertNull(Romm.physicalPath(JSONObject("""{"gamelist_metadata":{"physical_path":"roms/../secret.png"}}""")))
    }

    @Test
    fun cachedLibraryRoundTripsPlatformIdAndReadsLegacyTenElementRows() {
        val original = listOf(
            Romm.Game(2447L, Systems.PSX, "psx", "Crash.chd", "Crash", 123456L, "", "USA", "Rev 1", false, 405),
            Romm.Game(99L, Systems.GBA, "gba", "Tetris.gba", "Tetris", 4096L, "ABCD1234", "World", "", false, 7),
        )
        val encoded = Romm.encodeLibrary("http://example.invalid", "player", original, setOf(2447L))
        val (decoded, favorites) = Romm.decodeLibrary(encoded)
        assertEquals(2, decoded.size)
        assertEquals(405, decoded[0].platformId)
        assertEquals(2447L, decoded[0].id)
        assertEquals(Systems.PSX, decoded[0].platform)
        assertEquals(7, decoded[1].platformId)
        assertEquals(setOf(2447L), favorites)

        // Legacy 10-element cache row (no platformId at index 10) defaults to 0.
        val legacyRow = JSONArray()
            .put(500L).put(Systems.PSX).put("psx").put("Legacy.chd")
            .put("Legacy").put(65536L).put("").put("Europe").put("").put(false)
        assertEquals(10, legacyRow.length())
        val legacyJson = JSONObject()
            .put("server", "http://example.invalid")
            .put("user", "player")
            .put("games", JSONArray().put(legacyRow))
        val (legacyGames, legacyFavorites) = Romm.decodeLibrary(legacyJson)
        assertEquals(1, legacyGames.size)
        assertEquals(500L, legacyGames[0].id)
        assertEquals(0, legacyGames[0].platformId)
        assertNull(legacyFavorites)
    }

    @Test
    fun cachedPsxRommGamesMatchDownloadedRomsByNormalizedStem() {
        val cached = listOf(
            Romm.Game(2580L, Systems.PSX, "psx", "Silent Hill.chd", "Silent Hill", 306554022L, "CC0DE90C", "", "", false, 405),
            Romm.Game(2555L, Systems.PSX, "psx", "Oddworld - Abe's Exoddus", "Oddworld - Abe's Exoddus", 0L, "23EFC16F", "", "", true, 405),
            Romm.Game(2469L, Systems.PSX, "psx", "Crash Bandicoot.chd", "Crash Bandicoot", 464272975L, "209359D3", "", "", false, 405),
            Romm.Game(2467L, Systems.PSX, "psx", "Crash Bandicoot 2 - Cortex Strikes Back.chd", "Crash Bandicoot 2 - Cortex Strikes Back", 98488746L, "72C12F93", "", "", false, 405),
            Romm.Game(2450L, Systems.PSX, "psx", "Game: Subtitle.chd", "Game: Subtitle", 10L, "11111111", "", "", false, 405),
            Romm.Game(2451L, Systems.PSX, "psx", "Game: Subtitle.chd", "Game: Subtitle", 10L, "22222222", "", "", false, 405),
            Romm.Game(12L, Systems.GBA, "gba", "Silent Hill.gba", "Silent Hill", 10L, "AAAAAAAA", "", "", false, 7),
        )
        assertEquals(2580L, Romm.matchingCachedGame(Systems.PSX, "Silent Hill.chd", "Silent Hill", cached)?.id)
        assertEquals(2555L, Romm.matchingCachedGame(Systems.PSX, "Oddworld - Abe's Exoddus.m3u", "Oddworld - Abe's Exoddus", cached)?.id)
        assertEquals(2469L, Romm.matchingCachedGame(Systems.PSX, "Crash Bandicoot.chd", "Crash Bandicoot", cached)?.id)
        assertNull(Romm.matchingCachedGame(Systems.PSX, "Crash Bandicoot 3.chd", "Crash Bandicoot 3", cached))
        // Android-sanitized colon matches server name, and accept skips entries without a cached label.
        assertEquals(
            2451L,
            Romm.matchingCachedGame(Systems.PSX, "Game_ Subtitle.chd", "Game_ Subtitle", cached) { it.crc == "22222222" }?.id
        )
        // Platform must match.
        assertNull(Romm.matchingCachedGame(Systems.NES, "Silent Hill.nes", "Silent Hill", cached))
    }

    @Test
    fun folderBasedPsxGamesRouteThroughArchiveExtraction() {
        fun psx(id: Long, file: String, multi: Boolean = false) =
            Romm.Game(id, Systems.PSX, "psx", file, file, 100L, "", "USA", "", multi, 405)

        // RomM 5.x folder-based multi-disc games report multi=false and no extension.
        assertTrue(Romm.needsPsxArchive(psx(2540L, "Metal Gear Solid", multi = false)))
        assertTrue(Romm.needsPsxArchive(psx(2634L, "Xenogears", multi = false)))
        assertTrue(Romm.needsPsxArchive(psx(2555L, "Oddworld - Abe's Exoddus", multi = false)))
        // Folder names containing dots still lack a playable PSX extension.
        assertTrue(Romm.needsPsxArchive(psx(3000L, "R.C. Stunt Copter", multi = false)))
        // Zipped and explicitly multi-file entries always unpack.
        assertTrue(Romm.needsPsxArchive(psx(10L, "Final Fantasy VII.zip", multi = false)))
        assertTrue(Romm.needsPsxArchive(psx(11L, "Final Fantasy VII.ZIP", multi = false)))
        assertTrue(Romm.needsPsxArchive(psx(12L, "Crash.chd", multi = true)))
        // Single playable PSX disc files download directly.
        assertFalse(Romm.needsPsxArchive(psx(20L, "Crash.chd", multi = false)))
        assertFalse(Romm.needsPsxArchive(psx(21L, "Crash.pbp", multi = false)))
        assertFalse(Romm.needsPsxArchive(psx(22L, "Crash.cue", multi = false)))
        assertFalse(Romm.needsPsxArchive(psx(23L, "Crash.iso", multi = false)))
        assertFalse(Romm.needsPsxArchive(psx(24L, "Crash.m3u", multi = false)))
        assertFalse(Romm.needsPsxArchive(psx(25L, "Crash.CHD", multi = false)))
        // Non-PSX platforms never use PSX archive extraction.
        assertFalse(Romm.needsPsxArchive(Romm.Game(30L, Systems.GBA, "gba", "Extensionless", "Extensionless", 1L, "", multi = true)))

        // ZIP magic bytes (PK\x03\x04) and HTTP header detection.
        assertTrue(Romm.isZipHeader(byteArrayOf(0x50, 0x4B, 0x03, 0x04)))
        assertTrue(Romm.isZipHeader(byteArrayOf(0x50, 0x4B, 0x03, 0x04, 0x14, 0x00), 4))
        assertFalse(Romm.isZipHeader(byteArrayOf(0x50, 0x4B, 0x03), 3))
        assertFalse(Romm.isZipHeader("MComprHD".toByteArray()))
        assertFalse(Romm.isZipHeader(byteArrayOf(0x00, 0x50, 0x42, 0x50)))
        assertTrue(Romm.looksLikeZipResponse("application/zip", null))
        assertTrue(Romm.looksLikeZipResponse("application/x-zip-compressed; charset=binary", null))
        assertTrue(Romm.looksLikeZipResponse("application/octet-stream", "attachment; filename=\"Metal Gear Solid.zip\""))
        assertFalse(Romm.looksLikeZipResponse("application/octet-stream", "attachment; filename=\"Crash.chd\""))

        // RomM 5.x serves folder-based multi-disc archives without .zip; fall back to .zip for older RomM.
        assertEquals(
            listOf(
                "/api/roms/2540/content/Metal%20Gear%20Solid",
                "/api/roms/2540/content/Metal%20Gear%20Solid.zip",
            ),
            Romm.psxArchiveContentPaths(psx(2540L, "Metal Gear Solid"))
        )
        assertEquals(
            listOf("/api/roms/10/content/Final%20Fantasy%20VII.zip"),
            Romm.psxArchiveContentPaths(psx(10L, "Final Fantasy VII.zip"))
        )
    }

    @Test
    fun hasMultipleFilesFlagMarksRommGamesAsMulti() {
        assertFalse(Romm.isMultiGame(multi = false, hasMultipleFiles = false, fileCount = 0))
        assertFalse(Romm.isMultiGame(multi = false, hasMultipleFiles = false, fileCount = 1))
        assertTrue(Romm.isMultiGame(multi = true, hasMultipleFiles = false, fileCount = 0))
        assertTrue(Romm.isMultiGame(multi = false, hasMultipleFiles = true, fileCount = 0))
        assertTrue(Romm.isMultiGame(multi = false, hasMultipleFiles = false, fileCount = 2))
    }
}
