package coffee.crema.ui

import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

/** Review 05 P3-1: the restore notice names every sharing setting a restore kept. */
class RestoreGuardTest {
    @Test
    fun noNoticeWhenNothingWasHeld() {
        assertNull(heldSharingNotice(emptyList()))
        assertNull(heldSharingNotice(listOf("somethingElse")))
    }

    @Test
    fun noticeNamesEachHeldField() {
        assertEquals(
            "Kept this device's Visualizer upload privacy; change them in Settings › Sharing if you want the backup's.",
            heldSharingNotice(listOf("privacy")),
        )
        assertEquals(
            "Kept this device's Visualizer upload privacy, tasting notes in uploads and auto-upload; " +
                "change them in Settings › Sharing if you want the backup's.",
            heldSharingNotice(listOf("privacy", "includeNotes", "autoUpload")),
        )
    }

    // Final review 05 N-4a: directions and the profile flag are held too.
    @Test
    fun noticeNamesEveryFieldTheCoreCanHold() {
        val notice = heldSharingNotice(GUARDED_SHARING_FIELDS)!!
        for (label in listOf(
            "upload privacy", "tasting notes in uploads", "auto-upload", "profile in uploads",
            "shot sync direction", "bean sync direction", "roaster sync direction",
        )) {
            assertTrue("missing $label in: $notice", label in notice)
        }
    }

    // #661, review-759's nits: the webhook lines say only what would change.
    private val events = coffee.crema.core.WebhookEvents(
        shotCompleted = true, machineError = true, profileUploaded = false, scaleConnected = false, de1Connected = false,
    )
    private val mine = WebhookSettingsUi(enabled = true, url = "https://mine.example/h", events = events)

    @Test
    fun onlyTheEventsChangingNamesThemAndNoAddress() {
        val held = coffee.crema.core.HeldWebhook(true, mine.url, events.copy(machineError = false, scaleConnected = true), "mine.example")
        val body = heldWebhookMessage(held, mine)
        assertTrue(body, "• Send these events: Shot completed, Scale connected" in body)
        assertTrue(body, "address" !in body && "mine.example" !in body)
    }

    @Test
    fun theSwitchTurningOnWithTheSameUrlNamesTheHost() {
        val held = coffee.crema.core.HeldWebhook(true, mine.url, events, "mine.example")
        val lines = heldWebhookMessage(held, mine.copy(enabled = false)).lines()
        assertEquals("• Turn webhooks on, sending to:", lines[1])
        assertEquals("    mine.example", lines[2])
        assertEquals("    Full address: https://mine.example/h", lines[3])
    }

    @Test
    fun aNewAddressShowsTheHostFirstAndTurningOffIsSaid() {
        val held = coffee.crema.core.HeldWebhook(true, "https://other.example:8443/x", events, "other.example:8443")
        val lines = heldWebhookMessage(held, mine).lines()
        assertEquals("• Send events to a webhook at:", lines[1])
        assertEquals("    other.example:8443", lines[2])
        val off = heldWebhookMessage(coffee.crema.core.HeldWebhook(false, mine.url, events, "mine.example"), mine)
        assertTrue(off, "• Turn webhooks off" in off)
    }

    @Test
    fun aStoredUrlInAnotherSpellingIsNotANewAddress() {
        val held = coffee.crema.core.HeldWebhook(true, "https://mine.example/h", events.copy(scaleConnected = true), "mine.example")
        val body = heldWebhookMessage(held, mine.copy(url = "HTTPS://Mine.Example/h"))
        assertTrue(body, "mine.example" !in body && "Send these events" in body)
        val cleared = heldWebhookMessage(coffee.crema.core.HeldWebhook(false, "", events, null), mine)
        assertTrue(cleared, "• Clear the webhook URL" in cleared && "• Turn webhooks off" in cleared)
    }
}
