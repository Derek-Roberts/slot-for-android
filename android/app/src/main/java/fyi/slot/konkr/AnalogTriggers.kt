package fyi.slot.konkr

/**
 * Per-device fusion of analog trigger axes (AXIS_LTRIGGER/AXIS_BRAKE,
 * AXIS_RTRIGGER/AXIS_GAS) with digital KEYCODE_BUTTON_L2/R2 events.
 *
 * Keeps analog and digital sources separate and emits a press/release only
 * when their combined state (`keyDown || axisDown`) changes, so hybrid
 * hall-effect triggers (e.g. AYANEO Pocket Block) register light/quick taps
 * without double-firing or prematurely releasing.
 */
internal class AnalogTriggers {
    companion object {
        const val PRESS_THRESHOLD = 0.30f
        const val RELEASE_THRESHOLD = 0.15f
        const val KEY_BUTTON_L2 = 104
        const val KEY_BUTTON_R2 = 105
    }

    private class State(val deviceId: Int) {
        val keyDown = BooleanArray(2)
        val axisDown = BooleanArray(2)
        val sent = BooleanArray(2)
    }

    // Kept as a tiny ArrayList (1-4 controllers typical) so pure-JVM unit tests
    // run with no Android framework stubs and hot-path lookups never box Ints.
    private val devices = ArrayList<State>(4)

    private fun state(deviceId: Int): State {
        for (i in 0 until devices.size) {
            val s = devices[i]
            if (s.deviceId == deviceId) return s
        }
        return State(deviceId).also { devices.add(it) }
    }

    /** Update analog axis state for [index] (0 = L2, 1 = R2). Returns the new
     *  effective state when it changes, or null if unchanged. */
    fun onAxis(deviceId: Int, index: Int, value: Float): Boolean? {
        if (index !in 0..1 || value.isNaN()) return null
        val s = state(deviceId)
        s.axisDown[index] = if (s.axisDown[index]) value > RELEASE_THRESHOLD else value >= PRESS_THRESHOLD
        return transition(s, index)
    }

    /** Update digital key state for KEYCODE_BUTTON_L2 / KEYCODE_BUTTON_R2.
     *  Returns the new effective state when it changes, or null if unchanged. */
    fun onKey(deviceId: Int, keyCode: Int, pressed: Boolean): Boolean? {
        val index = when (keyCode) {
            KEY_BUTTON_L2 -> 0
            KEY_BUTTON_R2 -> 1
            else -> return pressed
        }
        val s = state(deviceId)
        s.keyDown[index] = pressed
        return transition(s, index)
    }

    private fun transition(s: State, index: Int): Boolean? {
        val effective = s.keyDown[index] || s.axisDown[index]
        if (effective == s.sent[index]) return null
        s.sent[index] = effective
        return effective
    }

    fun removeDevice(deviceId: Int) {
        for (i in 0 until devices.size) {
            if (devices[i].deviceId == deviceId) {
                devices.removeAt(i)
                return
            }
        }
    }

    fun reset() {
        devices.clear()
    }
}
