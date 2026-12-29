package fyi.slot.konkr

import android.content.Context
import android.net.ConnectivityManager
import android.net.NetworkCapabilities
import android.widget.Toast
import fyi.slot.konkr.MainActivity.Companion.TAG
import org.json.JSONObject

/* RetroAchievements on the Android side: the account page, sign-out and the network watch. */

/**
 * Read SAF ROM fingerprints exclusively off UI/audio/GL threads. Only
 * the complete ROM MD5 is forwarded to the native RA preparation queue.
 */
internal fun MainActivity.startRaSmartCache() {
    if (isDestroyed || RaAccount.configuredUser(filesDir) == null) return
    if (!raSmartRunning.compareAndSet(false, true)) return
    try {
        raSmartWorker.execute {
            try {
                val manager = getSystemService(Context.CONNECTIVITY_SERVICE) as? ConnectivityManager
                val caps = manager?.getNetworkCapabilities(manager.activeNetwork)
                if (caps?.hasCapability(NetworkCapabilities.NET_CAPABILITY_VALIDATED) != true)
                    return@execute
                val psxHasher: (Context, android.net.Uri, String) -> String? = { ctx, uri, filename ->
                    val cleanName = filename.substringAfterLast('/').substringAfterLast(':')
                    val ext = cleanName.substringAfterLast('.', "").lowercase(java.util.Locale.ROOT)
                    val romDir = java.io.File(ctx.cacheDir, "rom-cache")
                    val digest = GameKeys.digest(uri.toString())
                    val staged = when (ext) {
                        "cue", "m3u" -> java.io.File(java.io.File(romDir, digest), cleanName)
                            .takeIf { it.isFile }
                        "chd", "pbp", "iso" -> java.io.File(romDir, "$digest.$ext").takeIf { it.isFile }
                        else -> null
                    }
                    if (staged != null) {
                        nativeHashPsxFile(staged.absolutePath)
                    } else if (ext == "chd" || ext == "pbp" || ext == "iso") {
                        try {
                            ctx.contentResolver.openFileDescriptor(uri, "r")?.use { pfd ->
                                nativeHashPsxFile("/proc/self/fd/${pfd.fd}")
                            }
                        } catch (_: Exception) {
                            null
                        }
                    } else {
                        null
                    }
                }
                RaSmartCache.indexAndPrefetch(applicationContext, filesDir,
                    isPlaying = { nativeIsPlaying() },
                    awaitForeground = {
                        // While Android is asleep, keep already submitted HTTP
                        // cache downloads going, but park the SAF indexer.
                        synchronized(raSmartForeground) {
                            while (!resumed && !Thread.currentThread().isInterrupted) {
                                raSmartForeground.wait()
                            }
                        }
                        if (Thread.currentThread().isInterrupted)
                            throw InterruptedException()
                    },
                    submit = { hash, console -> nativeRaPrefetchHash(hash, console) },
                    psxHasher = psxHasher)
            } catch (_: Exception) {
                SlotLog.w(TAG, "RA Smart Cache indexing postponed")
            } finally {
                raSmartRunning.set(false)
            }
        }
    } catch (_: java.util.concurrent.RejectedExecutionException) {
        raSmartRunning.set(false)
    }
}

/** Android-confirmed internet access, not Wi-Fi enabled or cached RA metadata.
 * Snapshotted when the game-ready notice is queued; no HTTP request on UI.
 */
internal fun MainActivity.hasValidatedInternet(): Boolean = try {
    val manager = raConnectivity
        ?: (getSystemService(Context.CONNECTIVITY_SERVICE) as? ConnectivityManager)
    val capabilities = manager?.getNetworkCapabilities(manager.activeNetwork)
    capabilities?.hasCapability(NetworkCapabilities.NET_CAPABILITY_INTERNET) == true &&
        capabilities?.hasCapability(NetworkCapabilities.NET_CAPABILITY_VALIDATED) == true
} catch (_: RuntimeException) {
    false
}

internal fun MainActivity.startRaNetworkWatch() {
    try {
        val manager = getSystemService(Context.CONNECTIVITY_SERVICE) as? ConnectivityManager
            ?: return
        manager.registerDefaultNetworkCallback(raConnectivityCallback)
        raConnectivity = manager
    } catch (error: Exception) {
        // No background polling fallback: the HTTP engine already retries
        // with bounded exponential backoff when notifications are unavailable.
        SlotLog.w(TAG, "RA network reconnect callback unavailable")
    }
}

/** Snapshot provided by the native renderer, never a network operation. */
internal fun MainActivity.retroAchievementsStatus(): String {
    val raw = nativeRaStatus() ?: return "Syncing"
    return try {
        val json = JSONObject(raw)
        // One or two words saying exactly what the worker is doing.
        val detail = json.optString("detail", "None")
        when (json.optString("state", "Disabled")) {
            "Ready" -> "Online"
            "Syncing" -> when (detail) {
                "Games" -> "Caching games"
                "Badges" -> "Caching badges"
                "Retrying" -> "Retrying"
                else -> "Syncing"
            }
            "Offline" -> "Offline"
            "Attention" -> when (detail) {
                "Login" -> "Check login"
                "Server" -> "Server error"
                "Storage" -> "Storage error"
                else -> "Needs attention"
            }
            else -> "Inactive"
        }
    } catch (_: Exception) { "Unknown" }
}

internal fun MainActivity.refreshRaPanel(panel: RaPanelDialog, username: String) {
    scanner.execute {
        val hasPrevious = RaDiagnostics.lastSnapshot(username) != null
        val snapshot = RaDiagnostics.inspect(
            filesDir, username,
            onRulesReady = if (hasPrevious) null else { partial ->
                runOnUiThread {
                    if (!isDestroyed) panel.update(retroAchievementsStatus(), hasValidatedInternet(), partial)
                }
            }
        )
        runOnUiThread {
            if (!isDestroyed) panel.update(retroAchievementsStatus(), hasValidatedInternet(), snapshot)
        }
    }
}

/**
 * Confirm flush of earned awards, then await BOTH account-scoped native
 * workers before revoking credentials. Keep Slot running throughout.
 */
internal fun MainActivity.confirmRaSignOut(panel: RaPanelDialog, username: String) {
    if (nativeIsPlaying()) {
        SlotToast.makeText(this, "Eject your game before signing out.",
            Toast.LENGTH_LONG).show()
        return
    }
    scanner.execute {
        val pending = RaDiagnostics.pendingForSignOut(filesDir, username)
        runOnUiThread {
            if (isDestroyed) return@runOnUiThread
            val message = when {
                pending == null ->
                    "Couldn't check for unlocks waiting to sync. They stay on this console. " +
                        "Sign in as $username again to sync them."
                pending > 0 ->
                    "$pending unlocks are waiting to sync for $username. " +
                        "They stay on this console. Sign in again to sync them; " +
                        "very old unlocks may expire."
                else ->
                    "Sign out of $username? Your unlocks and downloaded game data stay on this console."
            }
            val confirm = SlotModalDialog(
                this,
                "SIGN OUT",
                "$message"
            )
            confirm.addButton("STAY SIGNED IN") { confirm.dismiss() }
            confirm.addButton("SIGN OUT") {
                val unsaved = runCatching {
                    JSONObject(nativeRaStatus() ?: "{}").optBoolean("unsaved", false)
                }.getOrDefault(false)
                if (unsaved) {
                    confirm.setError("Unlocks are still being saved. " +
                        "Try again in a moment.")
                } else {
                    confirm.dismiss()
                    flushRaBeforeSignOut(panel, username, 0)
                }
            }
            confirm.show()
        }
    }
}

/** Try up to ~2.5s without blocking the UI or the game/emulator threads. */
internal fun MainActivity.flushRaBeforeSignOut(panel: RaPanelDialog, username: String, attempt: Int) {
    if (isDestroyed || nativeIsPlaying()) return
    if (attempt >= 25) {
        SlotToast.makeText(this,
            "Unlocks saving. Sign-out cancelled.",
            Toast.LENGTH_LONG).show()
        return
    }
    view.queueEvent {
        val ready = nativeRaFlushReady()
        runOnUiThread {
            if (isDestroyed) return@runOnUiThread
            if (ready) {
                stopRaBeforeSignOut(panel, username, 0)
            } else {
                uiHandler.postDelayed({
                    flushRaBeforeSignOut(panel, username, attempt + 1)
                }, 100L)
            }
        }
    }
}

/**
 * Native stop is asynchronous: wait for the evaluator AND for any HTTPS
 * request already in progress, before deleting the old session token.
 * On failure/timeout, leave the account configured and its awards intact.
 */
internal fun MainActivity.stopRaBeforeSignOut(panel: RaPanelDialog, username: String, attempt: Int) {
    if (isDestroyed || nativeIsPlaying()) return
    if (attempt >= 150) {
        SlotToast.makeText(this,
            "Couldn't sign out. Restart slot.",
            Toast.LENGTH_LONG).show()
        return
    }
    view.queueEvent {
        val ready = nativeRaStopReady()
        runOnUiThread {
            if (isDestroyed) return@runOnUiThread
            if (!ready) {
                uiHandler.postDelayed({
                    stopRaBeforeSignOut(panel, username, attempt + 1)
                }, 100L)
                return@runOnUiThread
            }
            // The old-account workers have acknowledged termination.
            // Retain cached awards and game data for later sync.
            val success = RaAccount.beginSignOut(filesDir, username)
                && RaAccount.finishPendingSignOut(filesDir)
            if (success) {
                panel.dismiss()
                SlotToast.makeText(this,
                    "Signed out of RA. Unlocks kept.",
                    Toast.LENGTH_LONG).show()
                openRetroAchievementsAccount()
            } else {
                SlotToast.makeText(this,
                    "Sign-out unfinished. Unlocks kept.",
                    Toast.LENGTH_LONG).show()
            }
        }
    }
}

/** What Menu > RetroAchievements shows: no token, no URI, no ledger. */
internal fun MainActivity.pushRaPage() {
    // slot. draws the progress tracker and challenges itself (beta16).
    nativeSetRaIndicatorPrefs(RaIndicatorPrefs.enabled(this, "progress"),
        RaIndicatorPrefs.enabled(this, "challenges"))
    try {
        val user = RaAccount.configuredUser(filesDir).orEmpty()
        val status = if (user.isEmpty()) "" else if (!hasValidatedInternet()) "Offline"
            else retroAchievementsStatus()
        nativeSetRaPage(JSONObject()
            .put("user", user)
            .put("status", status)
            .put("launch", RaIndicatorPrefs.enabled(this, "launch"))
            .put("progress", RaIndicatorPrefs.enabled(this, "progress"))
            .put("challenges", RaIndicatorPrefs.enabled(this, "challenges"))
            .toString())
    } catch (error: Exception) {
        SlotLog.w(TAG, "RetroAchievements page unavailable", error)
    }
}

/** The account panel uses the exact Slot label font instead of Android's AlertDialog. */
internal fun MainActivity.openRetroAchievementsAccount() {
    val existing = RaAccount.configuredUser(filesDir)
    if (existing != null) {
        lateinit var panel: RaPanelDialog
        panel = RaPanelDialog(
            activity = this, username = existing,
            onRefresh = { refreshRaPanel(panel, existing) },
            onSignOut = { confirmRaSignOut(panel, existing) },
            onDismiss = {
                activeRaPanel = null
                nativeExternalReturn()
            }
        )
        activeRaPanel = panel to existing
        panel.show()
        // Show last known values immediately when reopening the dashboard.
        // They are refreshed safely in the background on every opening.
        RaDiagnostics.lastSnapshot(existing)?.let {
            panel.update(retroAchievementsStatus(), hasValidatedInternet(), it)
        }
        refreshRaPanel(panel, existing)
        // Badge downloads continue in the native HTTP worker; update this
        // read-only dashboard automatically without requiring a new tap.
        val liveUpdates = object : Runnable {
            override fun run() {
                if (isDestroyed || !panel.isShowing()) return
                refreshRaPanel(panel, existing)
                uiHandler.postDelayed(this, 15_000L)
            }
        }
        uiHandler.postDelayed(liveUpdates, 15_000L)
        return
    }

    // A successful login transitions directly to the RA dashboard.
    var openingDashboard = false
    val login = SlotModalDialog(
        this,
        "RETROACHIEVEMENTS",
        "",
        onDismiss = { if (!openingDashboard) nativeExternalReturn() }
    )
    val username = login.addInput("USERNAME", "RetroAchievements username")
    val password = login.addInput("PASSWORD", "Password (not saved)", password = true)
    // Primary action first, then Cancel, in both visual and D-pad order.
    val signIn = login.addButton("SIGN IN") {
        val name = username.text.toString().trim()
        val secret = password.text.toString()
        if (name.isEmpty() || secret.isEmpty()) {
            login.setError("Enter both your RetroAchievements username and password.")
        } else {
            password.text.clear() // Don't leave credentials in the visible form.
            login.setError("Signing in…")
            login.setBusy(true)
            raLoginWorker.execute {
                val result = RaAccount.authenticateAndSave(filesDir, name, secret)
                runOnUiThread {
                    if (isDestroyed) return@runOnUiThread
                    when (result) {
                        is RaAccount.Result.Connected -> {
                            openingDashboard = true
                            login.dismiss()
                            nativeRaAccountConfigured()
                            startRaSmartCache()
                            openRetroAchievementsAccount()
                            SlotToast.makeText(this,
                                "Signed in as " + result.username +
                                    ". Preparing achievements…",
                                Toast.LENGTH_LONG).show()
                        }
                        is RaAccount.Result.Failed -> {
                            login.setBusy(false)
                            login.setError(result.message)
                        }
                    }
                }
            }
        }
    }
    login.addButton("CANCEL") { login.dismiss() }
    password.setOnEditorActionListener { _, actionId, _ ->
        if (actionId == android.view.inputmethod.EditorInfo.IME_ACTION_DONE) {
            signIn.performClick()
            true
        } else false
    }
    login.show()
}

internal fun MainActivity.refreshRaConnectivityOnScreen() {
    // ConnectivityManager may call us from a binder thread: touch views
    // only on main, and reuse the already scanned account snapshot.
    runOnUiThread {
        val (panel, user) = activeRaPanel ?: return@runOnUiThread
        if (panel.isShowing()) {
            RaDiagnostics.lastSnapshot(user)?.let { snapshot ->
                panel.update(retroAchievementsStatus(), hasValidatedInternet(), snapshot)
            }
        }
    }
}
