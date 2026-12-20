package io.github.yacoanix.sidedeck

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class PanelOriginTest {
    @Test
    fun allowsOnlyLoopbackOnTheConfiguredPort() {
        assertTrue(PanelOrigin.isAllowed("http", "localhost", 47130, 47130))
        assertTrue(PanelOrigin.isAllowed("http", "127.0.0.1", 47130, 47130))
        assertTrue(PanelOrigin.isAllowed("http", "LOCALHOST", 47130, 47130))
        assertFalse(PanelOrigin.isAllowed("http", "localhost", 8080, 47130))
        assertFalse(PanelOrigin.isAllowed("http", "localhost", -1, 47130))
        assertFalse(PanelOrigin.isAllowed("https", "localhost", 47130, 47130))
        assertFalse(PanelOrigin.isAllowed("http", "example.com", 47130, 47130))
        assertFalse(PanelOrigin.isAllowed("http", "localhost.evil.com", 47130, 47130))
        assertFalse(PanelOrigin.isAllowed("file", "localhost", 47130, 47130))
        assertFalse(PanelOrigin.isAllowed("http", null, 47130, 47130))
        assertFalse(PanelOrigin.isAllowed(null, "localhost", 47130, 47130))
    }

    @Test
    fun validatesPorts() {
        assertTrue(PanelOrigin.isValidPort(47130))
        assertTrue(PanelOrigin.isValidPort(1024))
        assertTrue(PanelOrigin.isValidPort(65535))
        assertFalse(PanelOrigin.isValidPort(1023))
        assertFalse(PanelOrigin.isValidPort(65536))
        assertFalse(PanelOrigin.isValidPort(0))
    }

    @Test
    fun buildsTheLoopbackUrl() {
        assertEquals("http://localhost:47130/", PanelOrigin.url(47130))
    }
}
