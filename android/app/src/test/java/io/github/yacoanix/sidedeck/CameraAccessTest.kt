package io.github.yacoanix.sidedeck

import org.junit.Assert.assertEquals
import org.junit.Test

class CameraAccessTest {
    @Test
    fun asksOnlyWhenThereIsACameraAndNoPermission() {
        assertEquals(CameraAccess.NO_CAMERA, CameraAccess.onTap(hasCamera = false, granted = true))
        assertEquals(CameraAccess.GRANTED, CameraAccess.onTap(hasCamera = true, granted = true))
        assertEquals(CameraAccess.ASK, CameraAccess.onTap(hasCamera = true, granted = false))
    }

    @Test
    fun tellsARefusalFromABlockedPermission() {
        assertEquals(CameraAccess.GRANTED, CameraAccess.afterRequest(true, granted = true, canAskAgain = false))
        assertEquals(CameraAccess.DENIED, CameraAccess.afterRequest(true, granted = false, canAskAgain = true))
        assertEquals(CameraAccess.DENIED_FOREVER, CameraAccess.afterRequest(true, granted = false, canAskAgain = false))
        // The dialog was dismissed without an answer.
        assertEquals(CameraAccess.DENIED, CameraAccess.afterRequest(false, granted = false, canAskAgain = false))
    }
}
