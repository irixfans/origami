package fans.irix.origami

import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test

class GuestScreenLayoutTest {
    @Test fun portraitPhoneFitsThePictureAndBoundsItToAvailableSpace() {
        assertEquals(329.6f, guestPortraitHeight(412f, 700f, 1280, 1024)!!, 0.01f)
        assertEquals(200f, guestPortraitHeight(412f, 200f, 1280, 1024)!!, 0.01f)
        assertNull(guestPortraitHeight(412f, 700f, 0, 1024))
    }

    @Test fun aMissingHeadKeepsTheLastPictureSize() {
        val shown = heldGuestSize(0 to 0, 1280, 1024)
        assertEquals(shown, heldGuestSize(shown, 0, 0))
        assertEquals(1024 to 768, heldGuestSize(shown, 1024, 768))
    }
}
