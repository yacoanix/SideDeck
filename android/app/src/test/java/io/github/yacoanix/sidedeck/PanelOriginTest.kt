package io.github.yacoanix.sidedeck

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class PanelOriginTest {
    @Test
    fun showsThePanelOnlyForARealPageOfAPairedTarget() {
        assertTrue(PanelOrigin.shouldShowPanel(true, false, "https://127.0.0.1:47130/"))
        assertFalse(PanelOrigin.shouldShowPanel(false, false, "about:blank"))
        assertFalse(PanelOrigin.shouldShowPanel(false, false, "https://127.0.0.1:47130/"))
        assertFalse(PanelOrigin.shouldShowPanel(true, false, "about:blank"))
        assertFalse(PanelOrigin.shouldShowPanel(true, true, "https://127.0.0.1:47130/"))
        assertFalse(PanelOrigin.shouldShowPanel(true, false, null))
    }

    @Test
    fun allowsOnlyHttpsLoopbackOnTheConfiguredPort() {
        assertTrue(PanelOrigin.isAllowed("https", "127.0.0.1", 47130, 47130))
        assertFalse(PanelOrigin.isAllowed("https", "localhost", 47130, 47130))
        assertFalse(PanelOrigin.isAllowed("https", "[::1]", 47130, 47130))
        assertFalse(PanelOrigin.isAllowed("https", "LOCALHOST", 47130, 47130))
        assertFalse(PanelOrigin.isAllowed("https", "127.0.0.1", 8080, 47130))
        assertFalse(PanelOrigin.isAllowed("https", "127.0.0.1", -1, 47130))
        // Plain http is never loaded: it cannot be pinned.
        assertFalse(PanelOrigin.isAllowed("http", "127.0.0.1", 47130, 47130))
        assertFalse(PanelOrigin.isAllowed("https", "example.com", 47130, 47130))
        assertFalse(PanelOrigin.isAllowed("https", "localhost.evil.com", 47130, 47130))
        assertFalse(PanelOrigin.isAllowed("file", "127.0.0.1", 47130, 47130))
        assertFalse(PanelOrigin.isAllowed("https", null, 47130, 47130))
        assertFalse(PanelOrigin.isAllowed(null, "127.0.0.1", 47130, 47130))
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
        assertEquals("https://127.0.0.1:47130/", PanelOrigin.url(47130))
    }
}

class WifiOriginTest {
    @Test
    fun allowsOnlyHttpsOnThePairedHostAndPort() {
        val ok = { scheme: String?, host: String?, port: Int ->
            PanelOrigin.isAllowedWifi(scheme, host, port, "192.168.1.20", 47132)
        }
        assertTrue(ok("https", "192.168.1.20", 47132))
        assertFalse(ok("http", "192.168.1.20", 47132))
        assertFalse(ok("https", "192.168.1.21", 47132))
        assertFalse(ok("https", "192.168.1.20", 47130))
        assertFalse(ok("https", "192.168.1.20", -1))
        assertFalse(ok("https", "192.168.1.20.evil.com", 47132))
        assertFalse(ok("https", "127.0.0.1", 47132))
        assertFalse(ok("https", null, 47132))
        assertFalse(ok(null, "192.168.1.20", 47132))
    }

    @Test
    fun buildsTheWifiUrl() {
        assertEquals("https://192.168.1.20:47132/", PanelOrigin.wifiUrl("192.168.1.20", 47132))
    }

    @Test
    fun acceptsOnlyPrivateIpv4Addresses() {
        assertEquals("192.168.1.20", PanelOrigin.privateIpv4(" 192.168.1.20 "))
        assertEquals("10.0.0.5", PanelOrigin.privateIpv4("10.0.0.5"))
        assertEquals("172.16.0.1", PanelOrigin.privateIpv4("172.16.0.1"))
        assertNull(PanelOrigin.privateIpv4("172.32.0.1"))
        assertNull(PanelOrigin.privateIpv4("8.8.8.8"))
        assertNull(PanelOrigin.privateIpv4("127.0.0.1"))
        assertNull(PanelOrigin.privateIpv4("192.168.1"))
        assertNull(PanelOrigin.privateIpv4("192.168.1.256"))
        assertNull(PanelOrigin.privateIpv4("192.168.1.x"))
        assertNull(PanelOrigin.privateIpv4("evil.com"))
        assertNull(PanelOrigin.privateIpv4(""))
    }

    @Test
    fun parsesHostAndPort() {
        assertEquals("192.168.1.20" to 47132, PanelOrigin.parseHostPort("192.168.1.20"))
        assertEquals("192.168.1.20" to 50000, PanelOrigin.parseHostPort(" 192.168.1.20:50000 "))
        assertNull(PanelOrigin.parseHostPort("192.168.1.20:80"))
        assertNull(PanelOrigin.parseHostPort("192.168.1.20:abc"))
        assertNull(PanelOrigin.parseHostPort("8.8.8.8:47132"))
        assertNull(PanelOrigin.parseHostPort("192.168.1.20:47132:1"))
    }
}
