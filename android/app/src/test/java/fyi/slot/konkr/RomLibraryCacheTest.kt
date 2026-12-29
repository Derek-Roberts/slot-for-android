package fyi.slot.konkr

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import java.io.File
import java.nio.file.Files

class RomLibraryCacheTest {
    @Test fun scanAcceptsSupportedExtensionsIndependentOfParentFolder() {
        for (ext in listOf("gba", "gb", "gbc", "zip", "GBA", "GBC", "ZIP",
                "nes", "fc", "unf", "sfc", "SMC", "md", "gen", "smd", "bin",
                "chd", "pbp", "cue", "iso", "m3u", "CHD", "M3U")) {
            assertTrue(RomLibrary.isSupportedRomExtension(ext))
        }
        for (ext in listOf("ps2", "psp", "7z", "sav", "")) {
            assertFalse(RomLibrary.isSupportedRomExtension(ext))
        }
    }

    @Test fun silentRefreshComparesActualChangesWithoutDependingOnIterationOrder() {
        fun rom(name: String) = RomLibrary.IndexEntry(
            "content://rom/$name", name, "$name.gba", "GBA",
            "ABCD", false, 12345L, 1700000000L)
        val a = rom("a")
        val b = rom("b")
        org.junit.Assert.assertTrue(RomLibrary.equivalentEntries(listOf(a, b), listOf(b, a)))
        org.junit.Assert.assertFalse(RomLibrary.equivalentEntries(listOf(a, b), listOf(a)))
        org.junit.Assert.assertFalse(RomLibrary.equivalentEntries(listOf(a), listOf(a, b)))
        org.junit.Assert.assertFalse(RomLibrary.equivalentEntries(
            listOf(a), listOf(a.copy(modified=1700000001L))))
        org.junit.Assert.assertFalse(RomLibrary.equivalentEntries(listOf(a, a), listOf(a, b)))
    }

    @Test fun newlyIndexedGbHeaderRefreshesLegacyShelfOnce() {
        val legacy = RomLibrary.IndexEntry(
            "content://rom/red", "Pokémon Red", "Pokemon Red.gb", "GB",
            "", false, 524288L, 1700000000L)
        val upgraded = legacy.copy(
            gbTitle = "POKEMON RED", gbCode = "", gbJapan = false, gbCgbFlag = 0)
        assertFalse(RomLibrary.equivalentEntries(listOf(legacy), listOf(upgraded)))
        assertTrue(RomLibrary.equivalentEntries(listOf(upgraded), listOf(upgraded.copy())))
        assertFalse(RomLibrary.equivalentEntries(
            listOf(upgraded), listOf(upgraded.copy(gbCgbFlag = 0xc0))))
    }

    @Test fun unchangedFileReusesHeaderSafely() {
        assertTrue(RomLibrary.canReuseHeader("Advance Wars", 8_388_608, 1_700_000_000_000,
            "Advance Wars", 8_388_608, 1_700_000_000_000))
    }

    @Test fun changedOrUnknownMetadataAlwaysReloadsHeader() {
        assertFalse(RomLibrary.canReuseHeader("Game", 1024, 1234, "Game", 1025, 1234))
        assertFalse(RomLibrary.canReuseHeader("Game", 1024, 1234, "Game", 1024, 1235))
        assertFalse(RomLibrary.canReuseHeader("Game", 1024, 1234, "Renamed", 1024, 1234))
        assertFalse(RomLibrary.canReuseHeader("Game", 1024, 1234, "Game", 1024, 0))
        assertFalse(RomLibrary.canReuseHeader("Game", 1024, 1234, "Game", -1, 1234))
        assertFalse(RomLibrary.canReuseHeader(null, 1024, 1234, "Game", 1024, 1234))
    }

    @Test fun aDownloadedGameJoinsTheIndexWithoutDroppingOrDoublingAny() {
        fun game(name: String, size: Long) = org.json.JSONObject()
            .put("uri", "content://rom/$name").put("title", name)
            .put("filename", "$name.gba").put("platform", "GBA")
            .put("size", size).put("modified", 1700000000L)
        val index = org.json.JSONArray().put(game("a", 1)).put(game("b", 2)).toString()
        val added = RomLibrary.mergeGames(index, listOf(game("c", 3)))!!
        val uris = RomLibrary.indexEntries(added).map { it.uri }
        org.junit.Assert.assertEquals(
            listOf("content://rom/a", "content://rom/b", "content://rom/c"), uris)
        // Saved again: the new read replaces the old one.
        val again = RomLibrary.indexEntries(RomLibrary.mergeGames(added, listOf(game("b", 9)))!!)
        org.junit.Assert.assertEquals(3, again.size)
        org.junit.Assert.assertEquals(9L, again.single { it.uri == "content://rom/b" }.size)
    }

    @Test fun aSavedGameAlreadyIndexedLeavesTheIndexTheSame() {
        val game = org.json.JSONObject().put("uri", "content://rom/a").put("title", "a")
            .put("filename", "a.gba").put("platform", "GBA").put("size", 1L)
            .put("modified", 1700000000L)
        val index = org.json.JSONArray().put(game).toString()
        val merged = RomLibrary.mergeGames(index, listOf(org.json.JSONObject(game.toString())))!!
        assertTrue(RomLibrary.sameIndex(index, merged))
    }

    @Test fun psxFoldersAreScannedWhileOtherPlayStationFoldersStaySkipped() {
        for (dir in listOf("psx", "ps1", "playstation")) {
            assertFalse(dir in RomLibrary.OTHER_SYSTEM_DIRECTORIES)
            assertFalse(dir in RomLibrary.IGNORED_DIRECTORIES)
        }
        assertTrue("ps2" in RomLibrary.OTHER_SYSTEM_DIRECTORIES)
        assertTrue("psp" in RomLibrary.OTHER_SYSTEM_DIRECTORIES)
    }

    @Test fun m3uPlaylistsAndCueSheetsHideReferencedDiscsAndTracksOnly() {
        val m3u = "\uFEFF#EXTM3U\n\n# Discs\n./Final Fantasy VII (USA) (Disc 1).chd\n" +
            "./discs\\Final Fantasy VII (USA) (Disc 2).cue\n"
        assertEquals(
            listOf(
                "./Final Fantasy VII (USA) (Disc 1).chd",
                "./discs/Final Fantasy VII (USA) (Disc 2).cue",
            ),
            RomLibrary.parseM3uEntries(m3u)
        )
        val cue = """
            REM Multi-track disc
            FILE "Castlevania (USA) (Track 1).bin" BINARY
              TRACK 01 MODE2/2352
                INDEX 01 00:00:00
            file Castlevania_Track2.img BINARY
              TRACK 02 AUDIO
                INDEX 01 00:00:00
            FILE "./tracks/Bonus Track.iso" BINARY
              TRACK 03 MODE1/2048
                INDEX 01 00:00:00
        """.trimIndent()
        assertEquals(
            listOf("Castlevania (USA) (Track 1).bin", "Castlevania_Track2.img", "./tracks/Bonus Track.iso"),
            RomLibrary.parseCueFiles(cue)
        )
        val refs = RomLibrary.classifyHiddenRefs(listOf(m3u), listOf(cue))
        assertTrue("final fantasy vii (usa) (disc 1).chd" in refs.inDir)
        assertTrue("castlevania (usa) (track 1).bin" in refs.inDir)
        assertTrue("castlevania_track2.img" in refs.inDir)
        // Subdirectory entries route into inSubdir (with ./ stripped) and
        // never leak their basenames into the parent directory.
        assertFalse("final fantasy vii (usa) (disc 2).cue" in refs.inDir)
        assertFalse("bonus track.iso" in refs.inDir)
        assertEquals(
            setOf("final fantasy vii (usa) (disc 2).cue"),
            refs.inSubdir["discs"]
        )
        assertEquals(
            setOf("bonus track.iso"),
            refs.inSubdir["tracks"]
        )
        assertEquals(
            setOf("final fantasy vii (usa) (disc 1).chd", "castlevania (usa) (track 1).bin", "castlevania_track2.img"),
            refs.inDir,
        )
        // Multi-level nested relative paths preserve tail segments.
        assertEquals("a/b/c.bin", RomLibrary.normalizeHiddenRef("./a/./b\\c.bin"))
        // Mega Drive .bin files not referenced by any .cue stay visible.
        assertFalse("sonic the hedgehog (usa).bin" in refs.inDir)
    }

    @Test fun opticalCacheEvictsOldestUnplayedDiscsAndOrphanTempsAndPrunesStaleFiles() {
        val root = Files.createTempDirectory("psx-cache-test").toFile()
        try {
            val d1 = "1".repeat(64)
            val d2 = "2".repeat(64)
            val d3 = "3".repeat(64)
            val d4 = "4".repeat(64)
            val d5 = "5".repeat(64)
            val oldest = File(root, "$d1.chd").apply { writeBytes(ByteArray(400)); setLastModified(1_000L) }
            val olderDir = File(root, d2).apply {
                mkdirs()
                File(this, "game.cue").writeBytes(ByteArray(100))
                File(this, "game.bin").writeBytes(ByteArray(300))
                setLastModified(2_000L)
            }
            val recent = File(root, "$d3.pbp").apply { writeBytes(ByteArray(400)); setLastModified(3_000L) }
            val active = File(root, "$d4.iso").apply { writeBytes(ByteArray(500)); setLastModified(4_000L) }
            val activeTmp = File(root, "$d4.tmp").apply { writeBytes(ByteArray(50)) }
            val orphanTmp = File(root, "$d5.tmp").apply { writeBytes(ByteArray(50)) }
            val warmTmp = File(root, "$d5.warm.tmp").apply { writeBytes(ByteArray(50)) }
            val cart = File(root, "${"a".repeat(64)}.gba").apply { writeBytes(ByteArray(900)); setLastModified(500L) }

            PsxDiscCache.trim(root, active, maxBytes = 1_000L)

            assertTrue("active disc must stay", active.isFile)
            assertTrue("active digest tmp must stay", activeTmp.isFile)
            assertFalse("orphaned launch tmp evicted", orphanTmp.exists())
            assertTrue("RomWarmCache warm.tmp untouched", warmTmp.isFile)
            assertTrue("most recent unplayed disc fits budget", recent.isFile)
            assertFalse("oldest disc folder evicted", olderDir.exists())
            assertFalse("oldest single disc evicted", oldest.exists())
            assertTrue("non-PSX cartridge file untouched", cart.isFile)

            // Prune unreferenced files and empty subdirectories inside a staged set.
            val stagedDir = File(root, d5).apply { mkdirs() }
            val keptM3u = File(stagedDir, "Game.m3u").apply { writeText("Disc 1.chd\n") }
            val keptDisc = File(stagedDir, "Disc 1.chd").apply { writeBytes(ByteArray(16)) }
            val staleSub = File(stagedDir, "removed").apply { mkdirs() }
            val staleDisc = File(staleSub, "Disc 2.chd").apply { writeBytes(ByteArray(16)) }
            PsxDiscCache.pruneUnreferenced(stagedDir, setOf(keptM3u, keptDisc))
            assertTrue(keptM3u.isFile)
            assertTrue(keptDisc.isFile)
            assertFalse("stale unreferenced disc pruned", staleDisc.exists())
            assertFalse("empty stale subdir pruned", staleSub.exists())

            assertEquals("Disc 1.chd", PsxDiscCache.normalizeRelativePath("", "./Disc 1.chd"))
            assertEquals("sub/Track 01.bin", PsxDiscCache.normalizeRelativePath("sub", "Track 01.bin"))
            assertNull(PsxDiscCache.normalizeRelativePath("", "../escape.bin"))
            assertNull(PsxDiscCache.normalizeRelativePath("sub", "/etc/passwd"))
            assertNull(PsxDiscCache.normalizeRelativePath("", "C:\\disc.bin"))
        } finally {
            root.deleteRecursively()
        }
    }
}
