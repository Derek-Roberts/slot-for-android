package fyi.slot.konkr

import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test

class AnalogTriggersTest {
    @Test
    fun analogOnlyTriggerPressesAndReleasesWithHysteresis() {
        val triggers = AnalogTriggers()

        // Rest noise below threshold does nothing.
        assertNull(triggers.onAxis(7, 1, 0.10f))
        // Quick/partial pull past 0.30 registers R2 press without needing a digital KeyEvent.
        assertEquals(true, triggers.onAxis(7, 1, 0.45f))
        // Holding above 0.15 stays pressed (hysteresis).
        assertNull(triggers.onAxis(7, 1, 0.20f))
        // Dropping below 0.15 releases R2 once.
        assertEquals(false, triggers.onAxis(7, 1, 0.10f))
        assertNull(triggers.onAxis(7, 1, 0.0f))
    }

    @Test
    fun hybridAnalogAndDigitalTriggersNeverDoubleFireOrPrematurelyRelease() {
        val triggers = AnalogTriggers()

        // Analog axis crosses press threshold first -> emits L2 down once.
        assertEquals(true, triggers.onAxis(7, 0, 0.40f))
        // Hardware digital BTN_TL2 fires deeper in the pull -> suppressed.
        assertNull(triggers.onKey(7, AnalogTriggers.KEY_BUTTON_L2, true))
        // Digital key releases early while trigger is still pulled at 0.55 -> stays down.
        assertNull(triggers.onKey(7, AnalogTriggers.KEY_BUTTON_L2, false))
        assertNull(triggers.onAxis(7, 0, 0.20f))
        // Analog drops below release threshold -> emits L2 up once.
        assertEquals(false, triggers.onAxis(7, 0, 0.10f))
    }

    @Test
    fun digitalFirstStaysHeldUntilBothDigitalAndAnalogRelease() {
        val triggers = AnalogTriggers()

        assertEquals(true, triggers.onKey(7, AnalogTriggers.KEY_BUTTON_R2, true))
        assertNull(triggers.onAxis(7, 1, 0.70f))
        assertNull(triggers.onAxis(7, 1, 0.0f))
        assertEquals(false, triggers.onKey(7, AnalogTriggers.KEY_BUTTON_R2, false))
    }

    @Test
    fun resetAndRemoveDeviceClearTriggerState() {
        val triggers = AnalogTriggers()

        assertEquals(true, triggers.onAxis(7, 0, 0.80f))
        triggers.reset()
        assertEquals(true, triggers.onAxis(7, 0, 0.80f))
        triggers.removeDevice(7)
        assertEquals(true, triggers.onAxis(7, 0, 0.80f))
    }
}
