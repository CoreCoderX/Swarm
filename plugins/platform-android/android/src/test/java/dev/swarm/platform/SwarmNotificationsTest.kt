package dev.swarm.platform

import org.junit.Assert.assertEquals
import org.junit.Test

class SwarmNotificationsTest {
  @Test
  fun wifiOnlyMapsToWifiWaitingText() {
    assertEquals(
      R.string.notification_waiting_wifi,
      SwarmNotifications.waitingTextRes("wifi_only"),
    )
  }

  @Test
  fun batteryMapsToBatteryWaitingText() {
    assertEquals(
      R.string.notification_waiting_battery,
      SwarmNotifications.waitingTextRes("battery"),
    )
  }

  @Test
  fun lowStorageMapsToLowStorageWaitingText() {
    assertEquals(
      R.string.notification_waiting_low_storage,
      SwarmNotifications.waitingTextRes("low_storage"),
    )
  }

  @Test
  fun deviceIdleMapsToDeviceIdleWaitingText() {
    assertEquals(
      R.string.notification_waiting_device_idle,
      SwarmNotifications.waitingTextRes("device_idle"),
    )
  }

  @Test
  fun unknownReasonMapsToOtherWaitingText() {
    assertEquals(
      R.string.notification_waiting_other,
      SwarmNotifications.waitingTextRes("future_reason"),
    )
  }

  @Test
  fun emptyReasonMapsToOtherWaitingText() {
    assertEquals(
      R.string.notification_waiting_other,
      SwarmNotifications.waitingTextRes(""),
    )
  }
}
