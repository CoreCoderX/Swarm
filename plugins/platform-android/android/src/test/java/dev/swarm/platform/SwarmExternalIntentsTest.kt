package dev.swarm.platform

import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class SwarmExternalIntentsTest {
  @Test
  fun freshColdLaunchIsCaptured() {
    assertTrue(SwarmExternalIntents.shouldCaptureColdIntent(restoredFromSavedState = false, alreadyCaptured = false))
  }

  @Test
  fun restoredLaunchIntentIsSuppressed() {
    assertFalse(SwarmExternalIntents.shouldCaptureColdIntent(restoredFromSavedState = true, alreadyCaptured = false))
  }

  @Test
  fun secondCaptureInSameProcessIsSuppressed() {
    assertFalse(SwarmExternalIntents.shouldCaptureColdIntent(restoredFromSavedState = false, alreadyCaptured = true))
  }

  @Test
  fun restoredAndAlreadyCapturedIsSuppressed() {
    assertFalse(SwarmExternalIntents.shouldCaptureColdIntent(restoredFromSavedState = true, alreadyCaptured = true))
  }
}
